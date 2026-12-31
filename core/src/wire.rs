//! The conversation between two computers. It runs over any two-way stream, so the
//! same code serves any connection.
//!
//! Files start with a list of what's coming. The other side answers with a hash of whatever it already has of
//! that, whole or in part, and only the rest is sent. That makes a changed folder quick, and lets a dropped
//! transfer carry on. Older copies don't know about lists, so they get and send everything.
use crate::land;
use anyhow::{anyhow, bail, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub trait Conn: Read + Write + Send {}
impl<T: Read + Write + Send> Conn for T {}

/// 2 and up can take a list, and 3 and up a command. Copies from before lists say nothing, which counts as 0.
pub const VERSION: u32 = 3;
const MAX_MSG: usize = 1 << 20;
pub const MAX_TEXT: u64 = 16 << 20;
/// It has to fit in one message.
pub const MAX_COMMAND: usize = 100_000;
pub const CHUNK: usize = 256 << 10;

/// One thing in a list.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Item {
    pub path: String,
    /// None for a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default)]
    pub exec: bool,
    #[serde(default)]
    pub mtime: Option<u64>,
}

/// The first `len` bytes of the list's file number `n`, which the receiver has.
#[derive(Serialize, Deserialize, Debug)]
pub struct Part {
    pub n: usize,
    pub len: u64,
    pub hash: String,
}

fn zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    /// "Are you there?" It also says how to get back, for a computer that a search doesn't reach.
    Ping {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
    Pong {
        name: String,
        #[serde(default)]
        v: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    /// "Here come some things for you."
    Push {
        #[serde(default)]
        v: u32,
    },
    /// "Send me what's on your clipboard." After a dropped connection, `again` names the transfer to carry on with.
    Pull {
        #[serde(default)]
        v: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        again: Option<String>,
    },
    /// "Run this in a terminal." Only for a computer that's allowed to. The whole command is in here, so a dropped
    /// connection can't leave half of one.
    Run { command: String },
    /// Only after both sides have proved they know the one-time code.
    Pair {
        name: String,
        key: String,
        secret: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    Paired {
        name: String,
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    /// To this computer's own running app: a code is showing, so pass on anyone who arrives with one. It counts
    /// for as long as the connection stays open.
    Showing { port: u16 },
    /// To this computer's own running app: what's waiting to be sent has changed, or may be able to go now.
    Later,
    /// To this computer's own running app: the list of paired computers has changed, so read it again.
    PeersChanged {
        #[serde(default)]
        added: Option<String>,
    },
    /// Everything that's coming, in as many messages as it takes. `id` stays the same when it's sent again.
    List { id: String, items: Vec<Item>, more: bool },
    /// What the receiver already has of it.
    Have { items: Vec<Part>, more: bool },
    /// The next file on the list is the same as the one you have.
    Same,
    /// "Still busy, don't hang up." Reading a very large file takes a while.
    Working,
    /// Without a list, the first item says how many bytes are coming in total. Older copies leave it out.
    Dir {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total: Option<u64>,
    },
    File {
        path: String,
        size: u64,
        exec: bool,
        mtime: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        total: Option<u64>,
        /// How much of it the receiver has, so what follows starts there.
        #[serde(default, skip_serializing_if = "zero")]
        from: u64,
    },
    Text { size: u64 },
    End { files: u64, bytes: u64 },
    Done {
        names: Vec<String>,
        /// How many of those were already there. Older copies leave it out.
        #[serde(default)]
        already: u64,
    },
    Error { msg: String },
}

/// The connection itself failed, so trying again may work.
#[derive(Debug)]
pub struct Lost {
    what: String,
    /// It went quiet, so there's no point waiting for a last word.
    pub silent: bool,
    /// What arrived is still here to carry on with.
    pub kept: bool,
    /// It was really a file here that changed or couldn't be read, partway through sending it. There's no way to
    /// say that in the middle of a file, so this gives up on the connection, and starts again with a new list.
    pub file: bool,
}
impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.what)
    }
}
impl std::error::Error for Lost {}

/// The other computer said no, and why.
#[derive(Debug)]
pub struct Refused(pub String);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Refused {}
impl Refused {
    /// An older copy that has never heard of lists.
    pub fn too_old(&self) -> bool {
        self.0.contains("unknown variant")
    }
}

/// Marks an error from the connection, as opposed to one from a file.
pub fn net<T>(r: io::Result<T>, what: &str) -> Result<T> {
    r.map_err(|e| {
        let eof = e.kind() == io::ErrorKind::UnexpectedEof;
        let silent = matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock);
        Lost { what: if eof { what.to_string() } else { format!("{what}: {e}") }, silent, kept: false, file: false }.into()
    })
}

const CLOSED: &str = "the connection closed";
pub const DROPPED: &str = "the connection dropped partway";

pub fn send<T: Serialize>(c: &mut (impl Write + ?Sized), m: &T) -> Result<()> {
    let b = serde_json::to_vec(m)?;
    if b.len() > MAX_MSG {
        bail!("message too large");
    }
    net(c.write_all(&(b.len() as u32).to_be_bytes()), DROPPED)?;
    net(c.write_all(&b), DROPPED)
}

pub fn flush(c: &mut (impl Write + ?Sized)) -> Result<()> {
    net(c.flush(), DROPPED)
}

pub fn recv<T: DeserializeOwned>(c: &mut (impl Read + ?Sized)) -> Result<T> {
    let mut len = [0u8; 4];
    net(c.read_exact(&mut len), CLOSED)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_MSG {
        bail!("message too large");
    }
    let mut b = vec![0u8; len];
    net(c.read_exact(&mut b), CLOSED)?;
    Ok(serde_json::from_slice(&b)?)
}

/// The next message that says something. A refusal becomes an error.
pub fn next(c: &mut (impl Read + ?Sized)) -> Result<Msg> {
    loop {
        match recv(c)? {
            Msg::Working => {}
            Msg::Error { msg } => return Err(Refused(msg).into()),
            m => return Ok(m),
        }
    }
}

/// Tells the other side every few seconds that this one is still busy.
pub struct Busy(Instant);
impl Busy {
    pub fn new() -> Busy {
        Busy(Instant::now())
    }
    pub fn tell(&mut self, c: &mut (impl Write + ?Sized)) -> Result<()> {
        if self.0.elapsed() > Duration::from_secs(5) {
            send(c, &Msg::Working)?;
            flush(c)?;
            self.0 = Instant::now();
        }
        Ok(())
    }
}

/// A hash of the first `len` bytes of a file, or None if it can't be read or is shorter than that.
pub fn digest(p: &Path, len: u64, busy: &mut dyn FnMut() -> Result<()>) -> Result<Option<String>> {
    let Ok(mut f) = File::open(p) else { return Ok(None) };
    let (mut h, mut left) = (Sha256::new(), len);
    let mut buf = vec![0u8; (4 * CHUNK).min(len.max(1) as usize)];
    while left > 0 {
        let want = buf.len().min(left as usize);
        if f.read_exact(&mut buf[..want]).is_err() {
            return Ok(None);
        }
        h.update(&buf[..want]);
        left -= want as u64;
        busy()?;
    }
    Ok(Some(hex::encode(h.finalize())))
}

#[derive(Debug, Clone)]
pub enum Payload {
    Files(Vec<PathBuf>),
    /// Text that becomes a file on the other side.
    Note { name: String, text: String },
    /// Text for the other side's clipboard.
    Text(String),
}

/// How far along a transfer is.
pub struct Progress<'a> {
    /// Includes what didn't need sending, because the other side had it.
    pub bytes: u64,
    /// 0 when the other copy is too old to say.
    pub total: u64,
    /// The first file or folder's name.
    pub name: &'a str,
    /// The list's id, or empty without a list.
    pub id: &'a str,
    /// Comparing what each side has. Nothing is moving yet.
    pub checking: bool,
}

#[derive(Default, Debug)]
pub struct Sent {
    pub files: u64,
    pub bytes: u64,
    /// How many of those bytes were already there.
    pub reused: u64,
    /// Links and special files, which aren't sent. Reported so nothing goes missing silently.
    pub skipped: Vec<PathBuf>,
}

pub fn is_junk(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || name.starts_with("._")
}

/// What to send, and the name each will have. Two things from different places can share a name, and
/// shouldn't end up as one, so the second gets a number.
fn named(paths: &[PathBuf]) -> Result<Vec<(PathBuf, String)>> {
    let mut used = HashSet::new();
    let one = |path: &PathBuf| {
        let full = crate::config::full_path(path).with_context(|| format!("can't open {}", path.display()))?;
        let name = full.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow!("can't send {}", path.display()))?;
        let name = land::numbered(name).find(|n| used.insert(n.to_lowercase())).unwrap();
        Ok((full, name))
    };
    paths.iter().map(one).collect()
}

/// The same for the same things from the same computer, even if they've changed since.
fn id_of(who: &str, named: &[(PathBuf, String)]) -> String {
    let mut h = Sha256::new();
    h.update(who);
    for (_, name) in named {
        h.update([0]);
        h.update(name);
    }
    hex::encode(&h.finalize()[..8])
}

pub fn transfer_id(who: &str, paths: &[PathBuf]) -> Result<String> {
    Ok(id_of(who, &named(paths)?))
}

fn describe(full: &Path, path: &str) -> io::Result<Item> {
    let meta = fs::metadata(full)?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
    Ok(Item { path: path.to_string(), size: Some(meta.len()), exec: land::runnable(&meta), mtime })
}

fn walk(full: &Path, rel: &str, out: &mut Vec<(PathBuf, Item)>, skipped: &mut Vec<PathBuf>) -> Result<()> {
    let meta = fs::symlink_metadata(full)?;
    if meta.is_dir() {
        out.push((full.to_path_buf(), Item { path: rel.to_string(), size: None, exec: false, mtime: None }));
        let mut entries = fs::read_dir(full)
            .and_then(|all| all.collect::<io::Result<Vec<_>>>())
            .with_context(|| format!("can't read {}", full.display()))?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            match e.file_name().to_str() {
                Some(n) if is_junk(n) => {}
                Some(n) => walk(&e.path(), &format!("{rel}/{n}"), out, skipped)?,
                None => skipped.push(e.path()),
            }
        }
    } else if meta.is_file() {
        let item = describe(full, rel).with_context(|| format!("can't open {}", full.display()))?;
        out.push((full.to_path_buf(), item));
    } else {
        skipped.push(full.to_path_buf());
    }
    Ok(())
}

/// Sends the list, and finds out which files the other side has, whole or in part.
fn compare(c: &mut (impl Conn + ?Sized), id: &str, all: &[(PathBuf, Item)]) -> Result<HashMap<usize, u64>> {
    let (mut items, mut size) = (vec![], 0);
    for (_, i) in all {
        size += i.path.len() + 100;
        items.push(i.clone());
        if size > MAX_MSG / 4 {
            send(c, &Msg::List { id: id.to_string(), items: std::mem::take(&mut items), more: true })?;
            size = 0;
        }
    }
    send(c, &Msg::List { id: id.to_string(), items, more: false })?;
    flush(c)?;
    let (mut same, mut busy) = (HashMap::new(), Busy::new());
    loop {
        let Msg::Have { items, more } = next(c)? else { bail!("unexpected answer") };
        for p in items {
            let (full, item) = all.get(p.n).context("unexpected answer")?;
            if item.size.is_some_and(|s| p.len <= s) && digest(full, p.len, &mut || busy.tell(c))?.as_ref() == Some(&p.hash) {
                same.insert(p.n, p.len);
            }
        }
        if !more {
            return Ok(same);
        }
    }
}

/// `v` is the version the other side speaks, and `who` this computer's public key.
pub fn send_payload(
    c: &mut (impl Conn + ?Sized),
    p: &Payload,
    v: u32,
    who: &str,
    progress: &mut dyn FnMut(Progress),
) -> Result<Sent> {
    let mut sent = Sent::default();
    match p {
        Payload::Files(paths) => {
            let named = named(paths)?;
            let mut all = vec![];
            for (full, name) in &named {
                walk(full, name, &mut all, &mut sent.skipped)?;
            }
            let total = all.iter().fold(0u64, |sum, (_, i)| sum.saturating_add(i.size.unwrap_or(0)));
            let name = named.first().map_or("", |n| &n.1);
            let (id, have) = if v >= 2 {
                let id = id_of(who, &named);
                progress(Progress { bytes: 0, total, name, id: &id, checking: true });
                let have = compare(c, &id, &all)?;
                (id, have)
            } else {
                Default::default()
            };
            let mut buf = vec![0u8; CHUNK];
            for (n, (full, item)) in all.iter().enumerate() {
                let first = (v < 2 && n == 0).then_some(total);
                let Some(listed) = item.size else {
                    if v < 2 {
                        send(c, &Msg::Dir { path: item.path.clone(), total: first })?;
                    }
                    continue;
                };
                sent.files += 1;
                let mut from = have.get(&n).copied();
                if from == Some(listed) {
                    send(c, &Msg::Same)?;
                    sent.bytes += listed;
                    sent.reused += listed;
                    progress(Progress { bytes: sent.bytes, total, name, id: &id, checking: false });
                    continue;
                }
                let cant = || format!("can't open {}", full.display());
                let mut f = File::open(full).with_context(cant)?;
                let Item { path, size, exec, mtime } = describe(full, &item.path).with_context(cant)?;
                let size = size.unwrap_or(0);
                if size != listed {
                    from = None; // It has changed since the list was made.
                }
                let from = from.unwrap_or(0);
                f.seek(SeekFrom::Start(from))?;
                send(c, &Msg::File { path, size, exec, mtime, total: first, from })?;
                sent.bytes += from;
                sent.reused += from;
                let mut left = size - from;
                while left > 0 {
                    let want = buf.len().min(left as usize);
                    let n = match f.read(&mut buf[..want]) {
                        Ok(n) if n > 0 => n,
                        problem => {
                            let why = problem.err().map_or("it changed while it was being sent".into(), |e| e.to_string());
                            return Err(Lost { what: format!("can't send {}: {why}", full.display()), silent: true, kept: false, file: true }.into());
                        }
                    };
                    net(c.write_all(&buf[..n]), DROPPED)?;
                    left -= n as u64;
                    sent.bytes += n as u64;
                    progress(Progress { bytes: sent.bytes, total, name, id: &id, checking: false });
                }
            }
        }
        Payload::Note { name, text } => {
            let size = text.len() as u64;
            send(c, &Msg::File { path: name.clone(), size, exec: false, mtime: None, total: None, from: 0 })?;
            net(c.write_all(text.as_bytes()), DROPPED)?;
            sent.files = 1;
            sent.bytes = size;
        }
        Payload::Text(text) => {
            if text.len() as u64 > MAX_TEXT {
                bail!("that's too much text for a clipboard; send it as a file");
            }
            send(c, &Msg::Text { size: text.len() as u64 })?;
            net(c.write_all(text.as_bytes()), DROPPED)?;
        }
    }
    send(c, &Msg::End { files: sent.files, bytes: sent.bytes })?;
    flush(c)?;
    Ok(sent)
}

/// Turns a path from the other computer into safe names for this one.
/// Returns None if it tries to point anywhere outside the folder being received.
pub fn safe_parts(path: &str, windows: bool) -> Option<Vec<String>> {
    let parts = path
        .split('/')
        .map(|p| {
            if p.is_empty() || p == "." || p == ".." || p.contains('\0') {
                return None;
            }
            if !windows {
                return Some(p.to_string());
            }
            let mut s: String = p
                .chars()
                .map(|ch| if ch < ' ' || "<>:\"|?*\\".contains(ch) { '_' } else { ch })
                .collect();
            while s.ends_with('.') || s.ends_with(' ') {
                s.pop();
                s.push('_');
            }
            let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
            let numbered = |p: &str| {
                stem.strip_prefix(p).is_some_and(|r| r.len() == 1 && ('1'..='9').contains(&r.chars().next().unwrap()))
            };
            if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
                s.insert(0, '_');
            }
            Some(s)
        })
        .collect::<Option<Vec<_>>>()?;
    (parts.len() < 200).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_escape() {
        for bad in ["../x", "/etc/passwd", "a/../../b", "a//b", ".", "", "a/\0"] {
            assert!(safe_parts(bad, false).is_none(), "{bad:?}");
        }
        assert_eq!(safe_parts("a/b.txt", false).unwrap(), ["a", "b.txt"]);
    }

    #[test]
    fn windows_names_are_fixed() {
        let one = |s| safe_parts(s, true).unwrap().join("/");
        assert_eq!(one("12:30 notes?.txt"), "12_30 notes_.txt");
        assert_eq!(one("con.txt"), "_con.txt");
        assert_eq!(one("COM1"), "_COM1");
        assert_eq!(one("comet"), "comet");
        assert_eq!(one("ends."), "ends_");
        // On Windows a backslash or drive letter would otherwise change folders.
        assert_eq!(one("..\\..\\evil"), ".._.._evil");
        assert_eq!(one("C:\\x"), "C__x");
    }
}
