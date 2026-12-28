//! The conversation between two computers. It runs over any two-way stream, so the
//! same code serves the local network and SSH.
use crate::land::{self, free_path, Landing};
use anyhow::{anyhow, bail, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub trait Conn: Read + Write + Send {}
impl<T: Read + Write + Send> Conn for T {}

const MAX_MSG: usize = 1 << 20;
const MAX_TEXT: u64 = 16 << 20;
const CHUNK: usize = 256 << 10;
/// How long to look for exact copies. The other computer hangs up after a minute of silence.
const COMPARE: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    Ping,
    Pong { name: String },
    /// "Here come some things for you."
    Push,
    /// "Send me what's on your clipboard."
    Pull,
    /// Over SSH only, where the login already proves who is asking.
    Pair { name: String, key: String, secret: String },
    Paired { name: String, key: String },
    /// From this computer's own SSH helper to its running app.
    Landed {
        from: String,
        paths: Vec<PathBuf>,
        #[serde(default)]
        already: u64,
        #[serde(default)]
        replaced: u64,
    },
    /// The first item also says how many bytes are coming in total, so both ends can show how far along it is.
    /// Older copies leave `total` out and ignore it.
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

pub fn send<T: Serialize>(c: &mut (impl Write + ?Sized), m: &T) -> Result<()> {
    let b = serde_json::to_vec(m)?;
    if b.len() > MAX_MSG {
        bail!("message too large");
    }
    c.write_all(&(b.len() as u32).to_be_bytes())?;
    c.write_all(&b)?;
    Ok(())
}

pub fn recv<T: DeserializeOwned>(c: &mut (impl Read + ?Sized)) -> Result<T> {
    let mut len = [0u8; 4];
    c.read_exact(&mut len).context("the connection closed")?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_MSG {
        bail!("message too large");
    }
    let mut b = vec![0u8; len];
    c.read_exact(&mut b).context("the connection closed")?;
    Ok(serde_json::from_slice(&b)?)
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
    pub bytes: u64,
    /// 0 when the other copy is too old to say.
    pub total: u64,
    /// The first file or folder's name.
    pub name: &'a str,
}

#[derive(Default, Debug)]
pub struct Sent {
    pub files: u64,
    pub bytes: u64,
    total: u64,
    /// Whether the other side has been told the total yet.
    told: bool,
    name: String,
    /// Links and special files, which aren't sent. Reported so nothing goes missing silently.
    pub skipped: Vec<PathBuf>,
}

pub fn is_junk(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || name.starts_with("._")
}

impl Sent {
    fn announce(&mut self) -> Option<u64> {
        (!std::mem::replace(&mut self.told, true)).then_some(self.total)
    }
}

/// How many bytes there are to send. Only a guide, so anything unreadable is left for the sending to report.
fn measure(p: &Path) -> u64 {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => m.len(),
        Ok(m) if m.is_dir() => fs::read_dir(p).map_or(0, |all| {
            let wanted = all.flatten().filter(|e| !e.file_name().to_str().is_some_and(is_junk));
            wanted.fold(0, |sum: u64, e| sum.saturating_add(measure(&e.path())))
        }),
        _ => 0,
    }
}

pub fn send_payload(c: &mut (impl Conn + ?Sized), p: &Payload, progress: &mut dyn FnMut(Progress)) -> Result<Sent> {
    let mut sent = Sent::default();
    match p {
        Payload::Files(paths) => {
            let full = |p: &PathBuf| fs::canonicalize(p).map_or(0, |p| measure(&p));
            sent.total = paths.iter().fold(0, |sum: u64, p| sum.saturating_add(full(p)));
            let mut used = HashSet::new();
            for path in paths {
                let full = fs::canonicalize(path).with_context(|| format!("can't open {}", path.display()))?;
                let name = full
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| anyhow!("can't send {}", path.display()))?
                    .to_string();
                // Two things from different places can have the same name, and shouldn't end up as one.
                let name = land::numbered(&name).find(|n| used.insert(n.to_lowercase())).unwrap();
                if sent.name.is_empty() {
                    sent.name = name.clone();
                }
                send_tree(c, &full, &name, &mut sent, progress)?;
            }
        }
        Payload::Note { name, text } => {
            send(c, &Msg::File { path: name.clone(), size: text.len() as u64, exec: false, mtime: None, total: None })?;
            c.write_all(text.as_bytes())?;
            sent.files = 1;
            sent.bytes = text.len() as u64;
        }
        Payload::Text(text) => {
            if text.len() as u64 > MAX_TEXT {
                bail!("that's too much text for a clipboard; send it as a file");
            }
            send(c, &Msg::Text { size: text.len() as u64 })?;
            c.write_all(text.as_bytes())?;
        }
    }
    send(c, &Msg::End { files: sent.files, bytes: sent.bytes })?;
    c.flush()?;
    Ok(sent)
}

fn send_tree(
    c: &mut (impl Conn + ?Sized),
    full: &Path,
    rel: &str,
    sent: &mut Sent,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let meta = fs::symlink_metadata(full)?;
    if meta.is_dir() {
        send(c, &Msg::Dir { path: rel.to_string(), total: sent.announce() })?;
        let mut entries = fs::read_dir(full)
            .with_context(|| format!("can't read {}", full.display()))?
            .collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            match e.file_name().to_str() {
                Some(n) if is_junk(n) => {}
                Some(n) => send_tree(c, &e.path(), &format!("{rel}/{n}"), sent, progress)?,
                None => sent.skipped.push(e.path()),
            }
        }
    } else if meta.is_file() {
        let mut f = File::open(full).with_context(|| format!("can't open {}", full.display()))?;
        let meta = f.metadata()?;
        let size = meta.len();
        #[cfg(unix)]
        let exec = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o100 != 0
        };
        #[cfg(not(unix))]
        let exec = false;
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
        send(c, &Msg::File { path: rel.to_string(), size, exec, mtime, total: sent.announce() })?;
        let mut left = size;
        let mut buf = vec![0u8; CHUNK.min(size.max(1) as usize)];
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = f.read(&mut buf[..want])?;
            if n == 0 {
                bail!("{} got shorter while it was being sent; try again", full.display());
            }
            c.write_all(&buf[..n])?;
            left -= n as u64;
            sent.bytes += n as u64;
            progress(Progress { bytes: sent.bytes, total: sent.total, name: &sent.name });
        }
        sent.files += 1;
    } else {
        sent.skipped.push(full.to_path_buf());
    }
    Ok(())
}

#[derive(Default, Debug)]
pub struct Received {
    /// Where everything is now, including what was already here.
    pub paths: Vec<PathBuf>,
    pub already: u64,
    pub replaced: u64,
    pub text: Option<String>,
    pub files: u64,
    pub bytes: u64,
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

/// Holds things while they arrive, and is deleted if the transfer doesn't finish.
struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn receive_payload(
    c: &mut (impl Conn + ?Sized),
    dest: &Path,
    replace: bool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Received> {
    let mut got = Received::default();
    let mut staging: Option<Staging> = None;
    let mut top: Vec<String> = vec![];
    let mut expected = 0;
    let mut buf = vec![0u8; CHUNK];
    loop {
        match recv::<Msg>(c)? {
            Msg::Dir { path, total } => {
                expected = total.unwrap_or(expected);
                let target = place(&mut staging, &mut top, dest, &path)?;
                fs::create_dir_all(target)?;
            }
            Msg::File { path, size, exec, mtime, total } => {
                expected = total.unwrap_or(expected);
                let target = place(&mut staging, &mut top, dest, &path)?;
                let parent = target.parent().unwrap();
                fs::create_dir_all(parent)?;
                // Two names can clash here even if they didn't there, e.g. "a.txt" and "A.txt".
                let target = free_path(parent, target.file_name().unwrap().to_str().unwrap());
                let name = target.file_name().unwrap().to_str().unwrap().to_string();
                if staging.as_ref().is_some_and(|s| s.0 == parent) && !top.contains(&name) {
                    top.push(name);
                }
                let mut o = fs::OpenOptions::new();
                o.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    o.mode(if exec { 0o755 } else { 0o644 });
                }
                #[cfg(not(unix))]
                let _ = exec;
                let mut f = o.open(&target)?;
                let mut left = size;
                while left > 0 {
                    let want = buf.len().min(left as usize);
                    c.read_exact(&mut buf[..want]).context("the connection dropped partway")?;
                    f.write_all(&buf[..want])?;
                    left -= want as u64;
                    got.bytes += want as u64;
                    progress(Progress { bytes: got.bytes, total: expected, name: &top[0] });
                }
                if let Some(s) = mtime {
                    if let Some(t) = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(s)) {
                        let _ = f.set_modified(t);
                    }
                }
                got.files += 1;
            }
            Msg::Text { size } => {
                if size > MAX_TEXT {
                    bail!("that's too much text for a clipboard");
                }
                let mut b = vec![0u8; size as usize];
                c.read_exact(&mut b).context("the connection dropped partway")?;
                got.text = Some(String::from_utf8(b)?);
            }
            Msg::End { files, bytes } => {
                if files != got.files || bytes != got.bytes {
                    bail!("some of it didn't arrive");
                }
                break;
            }
            Msg::Error { msg } => bail!("{msg}"),
            other => bail!("unexpected message: {other:?}"),
        }
    }
    if let Some(s) = &staging {
        let until = Instant::now() + COMPARE;
        for name in &top {
            let from = s.0.join(name);
            if fs::symlink_metadata(&from).is_ok() {
                got.paths.push(match land::land(&from, dest, name, replace, until)? {
                    Landing::New(p) => p,
                    Landing::Already(p) => {
                        got.already += 1;
                        p
                    }
                    Landing::Replaced(p) => {
                        got.replaced += 1;
                        p
                    }
                });
            }
        }
    }
    Ok(got)
}

fn place(staging: &mut Option<Staging>, top: &mut Vec<String>, dest: &Path, path: &str) -> Result<PathBuf> {
    let parts = safe_parts(path, cfg!(windows)).ok_or_else(|| anyhow!("refused an unsafe name: {path:?}"))?;
    if staging.is_none() {
        let mut r = [0u8; 6];
        getrandom::fill(&mut r).map_err(|e| anyhow!("{e}"))?;
        let dir = dest.join(format!(".fwoop-{}", hex::encode(r)));
        fs::create_dir_all(&dir).with_context(|| format!("can't write to {}", dest.display()))?;
        *staging = Some(Staging(dir));
    }
    if !top.contains(&parts[0]) {
        top.push(parts[0].clone());
    }
    Ok(parts.iter().fold(staging.as_ref().unwrap().0.clone(), |p, n| p.join(n)))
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

    fn roundtrip(msgs: impl FnOnce(&mut Vec<u8>), dest: &Path) -> Result<Received> {
        let mut b = vec![];
        msgs(&mut b);
        receive_payload(&mut std::io::Cursor::new(b), dest, true, &mut |_| {})
    }

    #[test]
    fn both_ends_know_the_total() {
        let root = std::env::temp_dir().join(format!("fwoop-total-{}", std::process::id()));
        let (src, dest) = (root.join("Trip"), root.join("dest"));
        fs::create_dir_all(src.join("deep")).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("a"), [1; 300]).unwrap();
        fs::write(src.join("deep/b"), [2; 700]).unwrap();
        fs::write(src.join(".DS_Store"), [3; 50]).unwrap();
        fs::write(root.join("c"), [4; 24]).unwrap();
        let mut wire = std::io::Cursor::new(vec![]);
        let (mut out, mut back) = (vec![], vec![]);
        let all = Payload::Files(vec![src, root.join("c")]);
        send_payload(&mut wire, &all, &mut |p| out.push((p.bytes, p.total, p.name.to_string()))).unwrap();
        wire.set_position(0);
        receive_payload(&mut wire, &dest, false, &mut |p| back.push((p.bytes, p.total, p.name.to_string()))).unwrap();
        let want = [300, 1000, 1024].map(|n| (n, 1024, "Trip".to_string()));
        assert_eq!((&out[..], &back[..]), (&want[..], &want[..]));
        fs::remove_dir_all(&root).unwrap();
        // What an older copy sends has no total, and that's fine.
        let old = r#"{"t":"file","path":"a","size":1,"exec":false,"mtime":null}"#;
        assert!(matches!(serde_json::from_str(old).unwrap(), Msg::File { total: None, .. }));
    }

    #[test]
    fn things_with_the_same_name_all_arrive() {
        let root = std::env::temp_dir().join(format!("fwoop-same-{}", std::process::id()));
        let dest = root.join("dest");
        fs::create_dir_all(&dest).unwrap();
        for d in ["1", "2"] {
            fs::create_dir_all(root.join(d).join("Trip")).unwrap();
            fs::write(root.join(d).join("a.txt"), d).unwrap();
            fs::write(root.join(d).join("Trip/in"), d).unwrap();
        }
        let read = |n: &str| fs::read_to_string(dest.join(n)).unwrap();
        let mut wire = std::io::Cursor::new(vec![]);
        let all = ["1/a.txt", "2/a.txt", "1/Trip", "2/Trip"].map(|p| root.join(p)).to_vec();
        send_payload(&mut wire, &Payload::Files(all), &mut |_| {}).unwrap();
        wire.set_position(0);
        assert_eq!(receive_payload(&mut wire, &dest, false, &mut |_| {}).unwrap().paths.len(), 4);
        assert_eq!(["a.txt", "a 2.txt", "Trip/in", "Trip 2/in"].map(read), ["1", "2", "1", "2"]);
        // An older copy sends the same name twice, and names that only differ in case clash on most Macs.
        fs::remove_dir_all(&dest).unwrap();
        fs::create_dir_all(&dest).unwrap();
        let file = |p: &str| Msg::File { path: p.into(), size: 1, exec: false, mtime: None, total: None };
        let got = roundtrip(|b| {
            for (n, c) in [("a.txt", b"1"), ("a.txt", b"2"), ("A.txt", b"3")] {
                send(b, &file(n)).unwrap();
                b.extend(c);
            }
            send(b, &Msg::End { files: 3, bytes: 3 }).unwrap()
        }, &dest).unwrap();
        let mut have: Vec<_> = got.paths.iter().map(|p| fs::read_to_string(p).unwrap()).collect();
        have.sort();
        assert_eq!((have, fs::read_dir(&dest).unwrap().count()), (["1", "2", "3"].map(String::from).to_vec(), 3));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unfinished_or_unsafe_transfers_leave_nothing() {
        let dest = std::env::temp_dir().join(format!("fwoop-test-{}", std::process::id()));
        fs::create_dir_all(&dest).unwrap();
        let file = |p: &str, size| Msg::File { path: p.into(), size, exec: false, mtime: None, total: None };
        let cut = roundtrip(|b| { send(b, &file("a.txt", 10)).unwrap(); b.extend(b"abc") }, &dest);
        assert!(cut.is_err());
        let evil = roundtrip(|b| { send(b, &file("../evil", 0)).unwrap() }, &dest);
        assert!(evil.is_err());
        let no_end = roundtrip(|b| { send(b, &file("a.txt", 3)).unwrap(); b.extend(b"abc") }, &dest);
        assert!(no_end.is_err());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        fs::remove_dir_all(&dest).unwrap();
    }
}
