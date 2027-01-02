//! Receiving. Everything is collected out of sight, and put in place only once it's all here.
use crate::config::Home;
use crate::land::{self, free_path, Landing};
use crate::staging::{is_id, Staging};
use crate::wire::{self, digest, net, next, safe_parts, send, Busy, Conn, Item, Lost, Msg, Part, Progress, CHUNK, DROPPED, MAX_TEXT};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Anything smaller is quicker to send again than to keep.
pub const KEEP_FROM: u64 = 10_000_000;
const MAX_ITEMS: usize = 2_000_000;
const MAX_NAMES: usize = 1 << 30;
/// How long to look for exact copies. The other computer hangs up after a minute of silence.
const COMPARE: Duration = Duration::from_secs(20);

/// Where things are going.
pub struct Target<'a> {
    pub home: &'a Home,
    pub dest: &'a Path,
    pub replace: bool,
    /// After a dropped connection, the transfer to carry on with. Anything else is refused.
    pub expect: Option<&'a str>,
    /// Only text will do. Anything else is refused before any of it is saved.
    pub text: bool,
    /// Takes the dot off hidden names, so nobody can add something like `.ssh` to your home folder unseen.
    pub unhide: bool,
}

const NOT_TEXT: &str = "the clipboard there has files or a picture, not text";

#[derive(Default, Debug)]
pub struct Received {
    /// Where everything is now, including what was already here.
    pub paths: Vec<PathBuf>,
    pub already: u64,
    pub replaced: u64,
    pub text: Option<String>,
    pub files: u64,
    pub bytes: u64,
    /// How many of those bytes were already here.
    pub reused: u64,
}

impl Received {
    fn landed(&mut self, l: Landing) {
        self.paths.push(match l {
            Landing::New(p) => p,
            Landing::Already(p) => {
                self.already += 1;
                p
            }
            Landing::Replaced(p) => {
                self.replaced += 1;
                p
            }
        });
    }

    /// Saves text that arrived as a file too, the same way as any other file.
    pub fn save_text(&mut self, to: &Target, name: &str) -> Result<()> {
        let Some(text) = &self.text else { return Ok(()) };
        let name = parts_of(name)?.join(" ");
        let (staging, bytes) = (Staging::open(to.home, to.dest, None)?, text.len() as u64);
        fs::write(staging.file(0), text).with_context(|| format!("can't save to {}", to.dest.display()))?;
        self.landed(land::land(&staging.file(0), to.dest, &name, to.replace, Some(Instant::now() + COMPARE))?);
        (self.files, self.bytes) = (1, bytes);
        Ok(())
    }
}

type Stamp = (u64, Option<SystemTime>);
fn stamp(m: &Metadata) -> Stamp {
    (m.len(), m.modified().ok())
}

enum Source {
    /// In the staging folder, under its number.
    Staged,
    /// Unchanged from one that's already in place, which is copied from there.
    Kept(PathBuf, Stamp),
}

struct Piece {
    item: Item,
    parts: Vec<String>,
    number: usize,
    source: Source,
    /// It came just now, so its date and permission are right.
    fresh: bool,
}

struct Offer {
    len: u64,
    kept: Option<(PathBuf, Stamp)>,
}

struct Receiving<'a> {
    to: &'a Target<'a>,
    staging: Option<Staging>,
    pieces: Vec<Piece>,
    /// With `unhide`, what each top name there is called here, and the names that are taken by then.
    tops: HashMap<String, String>,
    used: HashSet<String>,
    /// What each top name was compared with, if there was something.
    bases: HashMap<String, PathBuf>,
    listed: bool,
    id: String,
    total: u64,
    got: Received,
}

pub fn receive(c: &mut (impl Conn + ?Sized), to: &Target, progress: &mut dyn FnMut(Progress)) -> Result<Received> {
    crate::staging::sweep(to.home);
    let mut r = Receiving {
        to,
        staging: None,
        pieces: vec![],
        tops: HashMap::new(),
        used: HashSet::new(),
        bases: HashMap::new(),
        listed: false,
        id: String::new(),
        total: 0,
        got: Received::default(),
    };
    let arrived = match next(c) {
        Ok(Msg::List { .. }) if to.text => Err(anyhow!(NOT_TEXT)),
        Ok(Msg::List { id, items, more }) => r.with_list(c, id, items, more, progress),
        Ok(first) => r.without_list(c, first, progress),
        Err(e) => Err(e),
    };
    if let Err(mut e) = arrived {
        if let (Some(lost), Some(s)) = (e.downcast_mut::<Lost>(), &mut r.staging) {
            lost.kept = s.keep();
        }
        return Err(e);
    }
    r.finish(c)
}

/// What the other computer would send.
pub enum Clip {
    Text(String),
    Files(Vec<Item>),
}

/// Reads what's on offer, up to where files would start to arrive. Hanging up then is all it takes to say no.
pub fn look(c: &mut (impl Conn + ?Sized)) -> Result<Clip> {
    match next(c)? {
        Msg::Text { size } => read_text(c, size).map(Clip::Text),
        Msg::List { items, more, .. } => {
            let items = read_list(c, items, more)?;
            items.iter().try_for_each(|i| parts_of(&i.path).map(|_| ()))?;
            Ok(Clip::Files(items))
        }
        Msg::Dir { .. } | Msg::File { .. } => bail!("the copy of Fwoop there is too old to say what it has"),
        other => bail!("unexpected message: {other:?}"),
    }
}

fn read_text(c: &mut (impl Conn + ?Sized), size: u64) -> Result<String> {
    if size > MAX_TEXT {
        bail!("that's too much text for a clipboard");
    }
    let mut b = vec![0u8; size as usize];
    net(c.read_exact(&mut b), DROPPED)?;
    Ok(String::from_utf8(b)?)
}

fn read_list(c: &mut (impl Conn + ?Sized), mut items: Vec<Item>, mut more: bool) -> Result<Vec<Item>> {
    let length = |items: &[Item]| items.iter().map(|i| i.path.len()).sum::<usize>();
    let mut names = length(&items);
    while more {
        let Msg::List { items: rest, more: m, .. } = next(c)? else { bail!("unexpected message") };
        names += length(&rest);
        items.extend(rest);
        more = m;
        if items.len() > MAX_ITEMS || names > MAX_NAMES {
            bail!("too many files at once");
        }
    }
    Ok(items)
}

fn parts_of(path: &str) -> Result<Vec<String>> {
    safe_parts(path, cfg!(windows)).ok_or_else(|| anyhow!("refused an unsafe name: {path:?}"))
}

/// Finds something under `base` without following any links on the way.
fn inside(base: &Path, parts: &[String]) -> Option<(PathBuf, Metadata)> {
    let mut p = base.to_path_buf();
    let mut m = fs::symlink_metadata(&p).ok()?;
    for part in parts {
        if !m.is_dir() {
            return None;
        }
        p.push(part);
        m = fs::symlink_metadata(&p).ok()?;
    }
    Some((p, m))
}

/// Whether a file here can stand in for one that's coming. Not if reading it means downloading it from iCloud
/// or OneDrive first, or if it's locked, because its copy would be too.
fn usable(m: &Metadata, size: u64) -> bool {
    #[cfg(target_os = "macos")]
    const DATALESS: u32 = 0x4000_0000;
    #[cfg(target_os = "macos")]
    const LOCKED: u32 = 0x0002_0002; // By you, or by the system.
    #[cfg(target_os = "macos")]
    if std::os::macos::fs::MetadataExt::st_flags(m) & (DATALESS | LOCKED) != 0 {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::*;
        const NOT_HERE: u32 = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_OFFLINE;
        if std::os::windows::fs::MetadataExt::file_attributes(m) & (NOT_HERE | FILE_ATTRIBUTE_READONLY) != 0 {
            return false;
        }
    }
    m.is_file() && m.len() == size
}

fn seconds(m: &Metadata) -> Option<u64> {
    m.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

fn set_time(f: &File, mtime: Option<u64>) {
    if let Some(t) = mtime.and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s))) {
        let _ = f.set_modified(t);
    }
}

/// Gives a file that didn't need sending the date and permission it has on the other side.
fn dress(p: &Path, item: &Item) {
    // Unlike elsewhere, Windows only changes a date if asked for that when opening the file.
    #[cfg(windows)]
    let f = std::os::windows::fs::OpenOptionsExt::access_mode(&mut File::options(), windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES).open(p);
    #[cfg(not(windows))]
    let f = File::open(p);
    let Ok(f) = f else { return };
    set_time(&f, item.mtime);
    #[cfg(unix)]
    if f.metadata().is_ok_and(|m| land::runnable(&m) != item.exec) {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(fs::Permissions::from_mode(if item.exec { 0o755 } else { 0o644 }));
    }
}

/// A name without the dots that hide it.
fn unhidden(name: &str) -> String {
    let rest = name.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    // What's left may be a name that Windows keeps for itself.
    let safe = safe_parts(rest, cfg!(windows)).and_then(|p| p.into_iter().next());
    safe.unwrap_or_else(|| "hidden".into())
}

impl Receiving<'_> {
    /// Where something goes, as the names of its folders and itself.
    fn place(&mut self, path: &str) -> Result<Vec<String>> {
        let mut parts = parts_of(path)?;
        if self.to.unhide {
            let top = &parts[0];
            if !self.tops.contains_key(top) {
                let plain = if top.starts_with('.') { unhidden(top) } else { top.clone() };
                // ".notes" and "notes" are still two different things.
                let free = land::numbered(&plain).find(|n| !self.used.contains(n)).unwrap();
                self.used.insert(free.clone());
                self.tops.insert(top.clone(), free);
            }
            parts[0] = self.tops[top].clone();
        }
        Ok(parts)
    }

    fn tell(&self, progress: &mut dyn FnMut(Progress), checking: bool) {
        let name = self.pieces.first().map_or("", |p| &p.parts[0]);
        progress(Progress { bytes: self.got.bytes, total: self.total, name, id: &self.id, checking });
    }

    /// From an older copy, or a note: each thing comes with its own description.
    fn without_list(&mut self, c: &mut (impl Conn + ?Sized), first: Msg, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        if self.to.expect.is_some() {
            bail!("what's on the clipboard there has changed");
        }
        let mut m = first;
        loop {
            match m {
                Msg::Dir { .. } | Msg::File { .. } if self.to.text => bail!(NOT_TEXT),
                Msg::Dir { path, total } => {
                    self.total = total.unwrap_or(self.total);
                    let item = Item { path, size: None, exec: false, mtime: None };
                    self.add(item)?;
                }
                Msg::File { path, size, exec, mtime, total, from: 0 } => {
                    self.total = total.unwrap_or(self.total);
                    let n = self.add(Item { path, size: Some(size), exec, mtime })?;
                    self.fill(c, n, 0, progress)?;
                }
                Msg::Text { size } => self.got.text = Some(read_text(c, size)?),
                Msg::End { files, bytes } => return self.check(files, bytes),
                other => bail!("unexpected message: {other:?}"),
            }
            m = next(c)?;
        }
    }

    fn add(&mut self, item: Item) -> Result<usize> {
        let parts = self.place(&item.path)?;
        if self.staging.is_none() {
            self.staging = Some(Staging::open(self.to.home, self.to.dest, None)?);
        }
        let number = self.staging.as_mut().unwrap().number();
        self.pieces.push(Piece { item, parts, number, source: Source::Staged, fresh: false });
        Ok(self.pieces.len() - 1)
    }

    fn check(&self, files: u64, bytes: u64) -> Result<()> {
        if files != self.got.files || bytes != self.got.bytes {
            bail!("some of it didn't arrive");
        }
        Ok(())
    }

    fn with_list(
        &mut self,
        c: &mut (impl Conn + ?Sized),
        id: String,
        items: Vec<Item>,
        more: bool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<()> {
        let items = read_list(c, items, more)?;
        if !is_id(&id) {
            bail!("unexpected message");
        }
        if self.to.expect.is_some_and(|e| e != id) {
            bail!("what's on the clipboard there has changed");
        }
        let parts = items.iter().map(|i| self.place(&i.path)).collect::<Result<Vec<_>>>()?;
        self.listed = true;
        self.total = items.iter().fold(0, |sum, i| sum.saturating_add(i.size.unwrap_or(0)));
        let mut staging = Staging::open(self.to.home, self.to.dest, (self.total >= KEEP_FROM).then_some(&*id))?;
        let numbers = staging.start(&items)?;
        self.staging = Some(staging);
        self.id = id;
        let all = items.into_iter().zip(parts).zip(numbers);
        self.pieces = all.map(|((item, parts), number)| Piece { item, parts, number, source: Source::Staged, fresh: false }).collect();
        self.tell(progress, true);
        let mut offers = self.offer(c)?;

        for n in 0..self.pieces.len() {
            let Some(size) = self.pieces[n].item.size else { continue };
            match next(c)? {
                Msg::Same => {
                    let offer = offers.remove(&n).filter(|o| o.len == size).context("unexpected message")?;
                    if let Some((p, s)) = offer.kept {
                        self.pieces[n].source = Source::Kept(p, s);
                    }
                    self.got.files += 1;
                    self.got.bytes += size;
                    self.got.reused += size;
                    self.tell(progress, false);
                }
                Msg::File { path, size, exec, mtime, from, .. } if path == self.pieces[n].item.path => {
                    if from > 0 && (from > size || !offers.get(&n).is_some_and(|o| o.len == from && o.kept.is_none())) {
                        bail!("unexpected message");
                    }
                    self.pieces[n].item = Item { path, size: Some(size), exec, mtime };
                    self.fill(c, n, from, progress)?;
                }
                other => bail!("unexpected message: {other:?}"),
            }
        }
        let Msg::End { files, bytes } = next(c)? else { bail!("unexpected message") };
        self.check(files, bytes)
    }

    /// The top names, in order, each with the pieces under it.
    fn groups(&self) -> Vec<(String, Vec<usize>)> {
        let mut at = HashMap::new();
        let mut out: Vec<(String, Vec<usize>)> = vec![];
        for (n, p) in self.pieces.iter().enumerate() {
            let i = *at.entry(p.parts[0].clone()).or_insert_with(|| {
                out.push((p.parts[0].clone(), vec![]));
                out.len() - 1
            });
            out[i].1.push(n);
        }
        out
    }

    /// Picks what to compare with: "Trip", "Trip 2" and so on, whichever looks most like what's coming.
    fn base(&self, top: &str, pieces: &[usize]) -> Option<PathBuf> {
        let there = land::numbered(top).map(|n| self.to.dest.join(n)).take_while(|p| land::taken(p));
        let mut there: Vec<_> = there.take(if self.to.replace { 1 } else { usize::MAX }).collect();
        if there.len() > 10 {
            there.drain(1..there.len() - 9); // The first and the latest are the likely ones.
        }
        let score = |base: &PathBuf| -> usize {
            let one = |n: &usize| {
                let p = &self.pieces[*n];
                let found = p.item.size.and_then(|s| inside(base, &p.parts[1..]).filter(|(_, m)| usable(m, s)));
                found.map_or(0, |(_, m)| if seconds(&m) == p.item.mtime { 3 } else { 1 })
            };
            pieces.iter().map(one).sum()
        };
        let mut best: Option<(usize, PathBuf)> = None;
        for p in there {
            let s = score(&p);
            if s > best.as_ref().map_or(0, |b| b.0) {
                best = Some((s, p));
            }
        }
        best.map(|b| b.1)
    }

    /// Tells the other side what's already here: what an earlier attempt left, or files that look unchanged.
    fn offer(&mut self, c: &mut (impl Conn + ?Sized)) -> Result<HashMap<usize, Offer>> {
        for (top, pieces) in self.groups() {
            if let Some(b) = self.base(&top, &pieces) {
                self.bases.insert(top, b);
            }
        }
        let staging = self.staging.as_ref().unwrap();
        let (mut offers, mut items, mut read, mut busy) = (HashMap::new(), vec![], 0, Busy::new());
        for (n, p) in self.pieces.iter().enumerate() {
            let Some(size) = p.item.size else { continue };
            let staged = staging.len(p.number).filter(|len| *len > 0 && *len <= size);
            let (path, len, kept) = if let Some(len) = staged {
                (staging.file(p.number), len, None)
            } else {
                let base = self.bases.get(&p.parts[0]).and_then(|b| inside(b, &p.parts[1..]));
                let Some((path, m)) = base.filter(|(_, m)| usable(m, size)) else { continue };
                (path.clone(), size, Some((path, stamp(&m))))
            };
            let Some(hash) = digest(&path, len, &mut || busy.tell(c))? else { continue };
            items.push(Part { n, len, hash });
            offers.insert(n, Offer { len, kept });
            read += len;
            // A few at a time, so the other side can check these while this one reads on.
            if items.len() >= 1000 || read > 64 << 20 {
                send(c, &Msg::Have { items: std::mem::take(&mut items), more: true })?;
                wire::flush(c)?;
                read = 0;
            }
        }
        send(c, &Msg::Have { items, more: false })?;
        wire::flush(c)?;
        Ok(offers)
    }

    /// Receives a file, or the rest of one.
    fn fill(&mut self, c: &mut (impl Conn + ?Sized), n: usize, from: u64, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let staging = self.staging.as_ref().unwrap();
        let (path, item) = (staging.file(self.pieces[n].number), self.pieces[n].item.clone());
        let mut o = fs::OpenOptions::new();
        if from == 0 {
            let _ = fs::remove_file(&path);
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, if item.exec { 0o755 } else { 0o644 });
        } else {
            o.write(true);
        }
        let cant = || format!("can't save to {}", self.to.dest.display());
        let mut f = o.open(&path).with_context(cant)?;
        f.set_len(from).and_then(|_| f.seek(SeekFrom::Start(from))).with_context(cant)?;
        self.got.bytes += from;
        self.got.reused += from;
        let mut left = item.size.unwrap_or(0) - from;
        let mut buf = vec![0u8; CHUNK.min(left.max(1) as usize)];
        while left > 0 {
            let want = buf.len().min(left as usize);
            net(c.read_exact(&mut buf[..want]), DROPPED)?;
            f.write_all(&buf[..want]).with_context(|| format!("can't save to {}", self.to.dest.display()))?;
            left -= want as u64;
            self.got.bytes += want as u64;
            self.tell(progress, false);
        }
        if from > 0 {
            dress(&path, &item);
        } else {
            set_time(&f, item.mtime);
        }
        self.pieces[n].fresh = true;
        self.got.files += 1;
        Ok(())
    }

    /// If nothing about this is new, where the one that's already here is.
    fn whole(&self, top: &str, pieces: &[usize]) -> Option<PathBuf> {
        let base = self.bases.get(top)?;
        let same = |n: &usize| {
            let p = &self.pieces[*n];
            let Some((_, m)) = inside(base, &p.parts[1..]) else { return false };
            match &p.source {
                Source::Kept(_, s) => stamp(&m) == *s && land::runnable(&m) == p.item.exec,
                Source::Staged => p.item.size.is_none() && m.is_dir(),
            }
        };
        (pieces.iter().all(same) && land::count(base) == Some(pieces.len())).then(|| base.clone())
    }

    /// Gives everything its real name, out of sight, and then puts it in place.
    fn finish(mut self, c: &mut (impl Conn + ?Sized)) -> Result<Received> {
        let Some(staging) = self.staging.take() else { return Ok(self.got) };
        let (tree, mut busy) = (staging.tree(), Busy::new());
        fs::create_dir_all(&tree)?;
        enum Ready {
            Already(PathBuf),
            Land { name: String, look: bool },
        }
        let mut ready = vec![];
        for (top, pieces) in self.groups() {
            if let Some(p) = self.whole(&top, &pieces) {
                ready.push(Ready::Already(p));
                continue;
            }
            let (mut names, mut seen, mut last) = (vec![], HashSet::new(), PathBuf::new());
            for n in &pieces {
                let p = &self.pieces[*n];
                let mut target = p.parts.iter().fold(tree.clone(), |t, x| t.join(x));
                if p.item.size.is_none() {
                    fs::create_dir_all(&target)?;
                } else {
                    let parent = target.parent().unwrap().to_path_buf();
                    if parent != last {
                        fs::create_dir_all(&parent)?;
                        last = parent.clone();
                    }
                    // Two names can clash here even if they didn't there, e.g. "a.txt" and "A.txt".
                    target = free_path(&parent, p.parts.last().unwrap());
                    match &p.source {
                        Source::Staged => fs::rename(staging.file(p.number), &target)?,
                        Source::Kept(old, s) => {
                            fs::copy(old, &target).with_context(|| format!("can't copy {}", old.display()))?;
                            if fs::symlink_metadata(old).ok().map(|m| stamp(&m)) != Some(*s) {
                                bail!("{} changed while this was arriving; try again", old.display());
                            }
                        }
                    }
                    if !p.fresh {
                        dress(&target, &p.item);
                    }
                    if self.listed {
                        let _ = busy.tell(c);
                    }
                }
                let name = target.strip_prefix(&tree)?.iter().next().unwrap().to_str().unwrap().to_string();
                if seen.insert(name.clone()) {
                    names.push(name);
                }
            }
            // A folder on a list has been compared already.
            let look = !self.listed || self.pieces[pieces[0]].item.size.is_some();
            ready.extend(names.into_iter().map(|name| Ready::Land { name, look }));
        }
        let until = Instant::now() + COMPARE;
        for r in ready {
            let landed = match r {
                Ready::Already(p) => Landing::Already(p),
                Ready::Land { name, look } => {
                    let from = tree.join(&name);
                    if !land::taken(&from) {
                        continue; // It went with another that only differs in upper and lower case.
                    }
                    land::land(&from, self.to.dest, &name, self.to.replace, look.then_some(until))?
                }
            };
            self.got.landed(landed);
        }
        staging.done();
        Ok(self.got)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{send_payload, Payload, Sent};
    use std::io::Read;
    use std::net::{Shutdown, TcpListener, TcpStream};

    /// A connection that drops after so many bytes have arrived.
    struct Cut(TcpStream, usize);
    impl Read for Cut {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.1 == 0 {
                let _ = self.0.shutdown(Shutdown::Both);
                return Err(std::io::ErrorKind::ConnectionReset.into());
            }
            let n = b.len().min(self.1);
            let n = self.0.read(&mut b[..n])?;
            self.1 -= n;
            Ok(n)
        }
    }
    impl Write for Cut {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }

    struct Room {
        root: PathBuf,
        dest: PathBuf,
        home: Home,
        unhide: bool,
    }
    impl Room {
        fn new(name: &str) -> Room {
            let root = std::env::temp_dir().join(format!("fwoop-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let (dest, home) = (root.join("dest"), Home { dir: root.join("home") });
            fs::create_dir_all(&dest).unwrap();
            fs::create_dir_all(&home.dir).unwrap();
            Room { root, dest, home, unhide: false }
        }
        fn write(&self, p: &str, b: &[u8]) -> PathBuf {
            let p = self.root.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b).unwrap();
            p
        }
        fn read(&self, p: &str) -> Vec<u8> {
            fs::read(self.dest.join(p)).unwrap()
        }
        fn hidden(&self) -> Vec<PathBuf> {
            let all = fs::read_dir(&self.dest).unwrap().flatten().map(|e| e.path());
            all.filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(".fwoop")).collect()
        }
        /// `script` plays the sender, and the connection drops once `cut` bytes have arrived.
        fn play<T: Send>(&self, replace: bool, cut: usize, script: impl FnOnce(&mut TcpStream) -> T + Send) -> (T, Result<Received>, Vec<(u64, u64, String)>) {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut there = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            let mut here = Cut(l.accept().unwrap().0, cut);
            let mut heard = vec![];
            std::thread::scope(|s| {
                let t = s.spawn(move || script(&mut there));
                let to = Target { home: &self.home, dest: &self.dest, replace, expect: None, text: false, unhide: self.unhide };
                let got = receive(&mut here, &to, &mut |p| {
                    if !p.checking {
                        heard.push((p.bytes, p.total, p.name.to_string()))
                    }
                });
                drop(here);
                (t.join().unwrap(), got, heard)
            })
        }
        fn send(&self, paths: &[&Path], v: u32, replace: bool, cut: usize) -> (Result<Sent>, Result<Received>) {
            let p = Payload::Files(paths.iter().map(|p| p.to_path_buf()).collect());
            let (sent, got, _) = self.play(replace, cut, |c| send_payload(c, &p, v, "me", &mut |_| {}));
            (sent, got)
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    const ALL: usize = usize::MAX;
    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2654435761) | 1;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect()
    }

    #[test]
    fn both_ends_know_the_total() {
        for v in [0, 2] {
            let r = Room::new(&format!("total{v}"));
            r.write("Trip/a", &[1; 300]);
            r.write("Trip/deep/b", &[2; 700]);
            r.write("Trip/.DS_Store", &[3; 50]);
            let all = Payload::Files(vec![r.root.join("Trip"), r.write("c", &[4; 24])]);
            let mut out = vec![];
            let (_, got, back) = r.play(false, ALL, |c| {
                send_payload(c, &all, v, "me", &mut |p| if !p.checking { out.push((p.bytes, p.total, p.name.to_string())) }).unwrap();
            });
            let want = [300, 1000, 1024].map(|n| (n, 1024, "Trip".to_string()));
            assert_eq!((&out[..], &back[..]), (&want[..], &want[..]));
            assert_eq!(got.unwrap().paths, [r.dest.join("Trip"), r.dest.join("c")]);
            assert_eq!((r.read("Trip/deep/b"), r.hidden()), (vec![2; 700], vec![]));
        }
        // What older copies say has no total, and no version.
        assert!(matches!(serde_json::from_str(r#"{"t":"file","path":"a","size":1,"exec":false,"mtime":null}"#).unwrap(), Msg::File { total: None, from: 0, .. }));
        assert!(matches!(serde_json::from_str(r#"{"t":"push"}"#).unwrap(), Msg::Push { v: 0 }));
    }

    #[test]
    fn things_with_the_same_name_all_arrive() {
        for v in [0, 2] {
            let r = Room::new(&format!("same{v}"));
            for d in ["1", "2"] {
                r.write(&format!("{d}/a.txt"), d.as_bytes());
                r.write(&format!("{d}/Trip/in"), d.as_bytes());
            }
            let all = ["1/a.txt", "2/a.txt", "1/Trip", "2/Trip"].map(|p| r.root.join(p));
            assert_eq!(r.send(&all.each_ref().map(|p| p.as_path()), v, false, ALL).1.unwrap().paths.len(), 4);
            assert_eq!(["a.txt", "a 2.txt", "Trip/in", "Trip 2/in"].map(|n| r.read(n)), [b"1", b"2", b"1", b"2"]);
        }
        // An older copy sends the same name twice, and names that only differ in case clash on most Macs.
        let r = Room::new("same-old");
        let (_, got, _) = r.play(false, ALL, |c| {
            for (n, b) in [("a.txt", b"1"), ("a.txt", b"2"), ("A.txt", b"3")] {
                send(c, &Msg::File { path: n.into(), size: 1, exec: false, mtime: None, total: None, from: 0 }).unwrap();
                c.write_all(b).unwrap();
            }
            send(c, &Msg::End { files: 3, bytes: 3 }).unwrap();
        });
        let mut have: Vec<_> = got.unwrap().paths.iter().map(|p| fs::read(p).unwrap()).collect();
        have.sort();
        assert_eq!((have, fs::read_dir(&r.dest).unwrap().count()), (vec![b"1".to_vec(), b"2".to_vec(), b"3".to_vec()], 3));
    }

    fn file(path: &str, size: u64, from: u64) -> Msg {
        Msg::File { path: path.into(), size, exec: false, mtime: None, total: None, from }
    }
    fn list(all: &[(&str, Option<u64>)]) -> Msg {
        let items = all.iter().map(|(p, size)| Item { path: p.to_string(), size: *size, exec: false, mtime: None }).collect();
        Msg::List { id: "0123456789abcdef".into(), items, more: false }
    }

    #[test]
    fn unfinished_or_unsafe_transfers_leave_nothing() {
        let r = Room::new("unsafe");
        let try_it = |msgs: Vec<Msg>, tail: &'static [u8]| {
            let (_, got, _) = r.play(false, ALL, move |c| {
                for m in &msgs {
                    let _ = send(c, m);
                }
                let _ = c.write_all(tail);
                let _ = c.shutdown(Shutdown::Write);
                let _ = std::io::copy(c, &mut std::io::sink());
            });
            assert!(got.is_err());
            assert_eq!(fs::read_dir(&r.dest).unwrap().count(), 0);
            format!("{:#}", got.unwrap_err())
        };
        try_it(vec![file("a.txt", 10, 0)], b"abc");
        try_it(vec![file("a.txt", 3, 0)], b"abc"); // Everything but the end.
        try_it(vec![list(&[("a.txt", Some(10))]), file("a.txt", 10, 0)], b"abc");
        for bad in ["../evil", "/etc/evil", "Trip/../../evil"] {
            assert!(try_it(vec![file(bad, 0, 0)], b"").contains("unsafe"));
            assert!(try_it(vec![list(&[("Trip", None), (bad, Some(0))])], b"").contains("unsafe"));
        }
        // Claims about things that were never offered, or aren't on the list.
        try_it(vec![list(&[("a.txt", Some(3))]), Msg::Same], b"");
        try_it(vec![list(&[("a.txt", Some(3))]), file("a.txt", 3, 1)], b"bc");
        try_it(vec![list(&[("a.txt", Some(3))]), file("b.txt", 3, 0)], b"abc");
        try_it(vec![Msg::List { id: "../../x".into(), items: vec![], more: false }], b"");
        assert!(!r.root.join("evil").exists() && r.home.unfinished().is_empty());
    }

    #[test]
    fn carries_on_after_a_drop() {
        let r = Room::new("resume");
        let (big, small) = (noise(12_000_000, 1), noise(2_000_000, 2));
        r.write("Trip/a", &small);
        r.write("Trip/b", &big);
        r.write("Trip/c", &small);
        let trip = r.root.join("Trip");
        let (sent, got) = r.send(&[&trip], 2, false, 9_000_000);
        assert!(sent.is_err() && got.unwrap_err().downcast_ref::<Lost>().unwrap().kept);
        assert_eq!((r.hidden().len(), r.home.unfinished().len()), (1, 1));
        assert_eq!(fs::read_dir(&r.dest).unwrap().count(), 1); // Nothing in sight.
        // It drops again, gets a bit further, and then makes it.
        assert!(r.send(&[&trip], 2, false, 1_000_000).1.is_err());
        let (sent, got) = r.send(&[&trip], 2, false, ALL);
        let (sent, got) = (sent.unwrap(), got.unwrap());
        // Each drop loses at most the block that was on its way.
        assert!(sent.reused > 10_000_000 - 2 * CHUNK as u64 - 10_000 && sent.reused == got.reused && sent.bytes == 16_000_000, "{sent:?}");
        assert!(r.read("Trip/a") == small && r.read("Trip/b") == big && r.read("Trip/c") == small);
        assert!(r.hidden().is_empty() && r.home.unfinished().is_empty());
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(r.dest.join("Trip/b")).unwrap().permissions()) & 0o777, 0o644);

        // The part that arrived has changed since, so that file starts over. Nothing gets mixed.
        fs::remove_dir_all(r.dest.join("Trip")).unwrap();
        assert!(r.send(&[&trip], 2, false, 9_000_000).1.is_err());
        let other = noise(12_000_000, 3);
        r.write("Trip/b", &other);
        let sent = r.send(&[&trip], 2, false, ALL).0.unwrap();
        assert!(r.read("Trip/b") == other && sent.reused == 2_000_000, "{sent:?}");

        // So has the size, and one of the files is gone.
        fs::remove_dir_all(r.dest.join("Trip")).unwrap();
        assert!(r.send(&[&trip], 2, false, 9_000_000).1.is_err());
        r.write("Trip/b", &big[..11_000_000]);
        fs::remove_file(trip.join("a")).unwrap();
        r.send(&[&trip], 2, false, ALL).1.unwrap();
        assert!(r.read("Trip/b") == big[..11_000_000] && !r.dest.join("Trip/a").exists() && r.hidden().is_empty());
    }

    #[test]
    fn hidden_names_arrive_in_plain_sight_if_asked() {
        for v in [0, 2] {
            let mut r = Room::new(&format!("hidden{v}"));
            r.write(".ssh/keys", b"theirs");
            r.write(".notes/a", b"1");
            r.write("notes/a", b"2");
            r.write("Trip/.git/config", b"inside");
            r.write(".zshrc", b"theirs");
            r.write("dest/.zshrc", b"mine");
            r.write("dest/.ssh/keys", b"mine");
            let all = [".ssh", ".notes", "notes", "Trip", ".zshrc"].map(|p| r.root.join(p));
            let all = all.each_ref().map(|p| p.as_path());
            r.unhide = true;
            // Replacing is for things with the same name, which these no longer have.
            let got = r.send(&all, v, true, ALL).1.unwrap();
            assert_eq!(got.paths, ["ssh", "notes", "notes 2", "Trip", "zshrc"].map(|n| r.dest.join(n)));
            assert_eq!((got.replaced, r.read(".ssh/keys"), r.read(".zshrc")), (0, b"mine".to_vec(), b"mine".to_vec()));
            assert_eq!(["ssh/keys", "notes/a", "notes 2/a", "Trip/.git/config"].map(|n| r.read(n)), [&b"theirs"[..], b"1", b"2", b"inside"]);
            // The ones that are here already are found under the names they got.
            assert_eq!(r.send(&all, v, false, ALL).1.unwrap().already, 5);
            r.unhide = false;
            assert_eq!(r.send(&all[..1], v, false, ALL).1.unwrap().paths, [r.dest.join(".ssh 2")]);
        }
        assert_eq!([".ssh", "..x", ". x", "...", ".a.b"].map(unhidden), ["ssh", "x", "x", "hidden", "a.b"]);
        #[cfg(windows)]
        assert_eq!(unhidden(".con"), "_con");
    }

    #[test]
    fn a_file_that_shrinks_while_it_is_sent_never_ends_up_wrong() {
        let r = Room::new("shrink");
        let f = r.write("a", &noise(30_000_000, 1));
        let p = Payload::Files(vec![f.clone()]);
        let (sent, got, _) = r.play(false, ALL, |c| send_payload(c, &p, 2, "me", &mut |p| {
            if p.bytes > 0 {
                File::options().write(true).open(&f).unwrap().set_len(20_000_000).unwrap();
            }
        }));
        assert!(sent.unwrap_err().downcast_ref::<Lost>().unwrap().file);
        assert!(got.unwrap_err().downcast_ref::<Lost>().unwrap().kept && !r.dest.join("a").exists());
        let sent = r.send(&[&f], 2, false, ALL).0.unwrap();
        assert!(r.read("a") == noise(30_000_000, 1)[..20_000_000] && r.hidden().is_empty(), "{sent:?}");
    }

    #[test]
    fn small_ones_start_over() {
        let r = Room::new("small");
        let f = r.write("a", &noise(500_000, 1));
        assert!(!r.send(&[&f], 2, false, 200_000).1.unwrap_err().downcast_ref::<Lost>().unwrap().kept);
        assert!(r.hidden().is_empty() && r.home.unfinished().is_empty());
    }

    #[test]
    fn a_new_connection_takes_over_from_a_stuck_one() {
        let r = Room::new("stuck");
        let f = r.write("a", &noise(12_000_000, 1));
        assert!(r.send(&[&f], 2, false, 5_000_000).1.is_err());
        let id = wire::transfer_id("me", &[f.clone()]).unwrap();
        let mut stuck = Staging::open(&r.home, &r.dest, Some(&id)).unwrap(); // Holds the lock, as if still waiting.
        let sent = r.send(&[&f], 2, false, ALL).0.unwrap();
        assert!(sent.reused > 4_000_000 && r.read("a") == noise(12_000_000, 1));
        assert!(!stuck.keep()); // It knows it has been replaced.
        drop(stuck);
        assert!(r.hidden().is_empty() && r.home.unfinished().is_empty());
    }

    #[test]
    fn a_changed_folder_only_sends_the_changes() {
        let r = Room::new("changed");
        for n in 0..20 {
            r.write(&format!("Trip/sub/{n}"), &noise(100_000, n));
        }
        fs::create_dir_all(r.root.join("Trip/empty")).unwrap();
        r.write("Trip/none", b"");
        let trip = r.root.join("Trip");
        r.send(&[&trip], 2, false, ALL).1.unwrap();
        let (sent, got) = r.send(&[&trip], 2, false, ALL);
        assert_eq!((sent.unwrap().reused, got.unwrap().already), (2_000_000, 1)); // Nothing new at all.
        r.write("Trip/sub/7", &noise(100_000, 99)); // As long as before.
        r.write("Trip/sub/new", b"new");
        fs::remove_file(trip.join("sub/3")).unwrap();
        let (sent, got) = r.send(&[&trip], 2, false, ALL);
        assert_eq!((sent.unwrap().reused, got.unwrap().paths), (1_800_000, vec![r.dest.join("Trip 2")]));
        assert!(r.read("Trip 2/sub/7") == noise(100_000, 99) && r.read("Trip 2/sub/new") == b"new" && r.read("Trip 2/sub/8") == noise(100_000, 8));
        assert!(r.dest.join("Trip 2/empty").is_dir() && !r.dest.join("Trip 2/sub/3").exists() && r.read("Trip/sub/7") == noise(100_000, 7));
        // The one it's most like is found, and something added there makes it different.
        assert_eq!(r.send(&[&trip], 2, false, ALL).1.unwrap().already, 1);
        r.write("dest/Trip 2/mine", b"mine");
        assert_eq!(r.send(&[&trip], 2, false, ALL).1.unwrap().paths, [r.dest.join("Trip 3")]);
        // Changing the copy never changes the one it was copied from.
        r.write("dest/Trip 3/sub/8", b"edited");
        assert!(r.read("Trip 2/sub/8") == noise(100_000, 8) && r.hidden().is_empty());
        // The date and permission come from the sender, even when the contents don't have to.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(trip.join("sub/9"), fs::Permissions::from_mode(0o755)).unwrap();
            let got = r.send(&[&trip], 2, false, ALL).1.unwrap();
            assert!(got.reused >= 1_800_000 && got.already == 0);
            assert!(land::runnable(&fs::metadata(got.paths[0].join("sub/9")).unwrap()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed_to_compare() {
        let r = Room::new("links");
        r.write("private/x", b"secret");
        r.write("dest/Trip/ok", b"okay");
        std::os::unix::fs::symlink(r.root.join("private"), r.dest.join("Trip/sub")).unwrap();
        let all = list(&[("Trip", None), ("Trip/sub", None), ("Trip/sub/x", Some(6)), ("Trip/ok", Some(4))]);
        let (have, ..) = r.play(false, ALL, |c| {
            send(c, &all).unwrap();
            next(c).unwrap()
        });
        let Msg::Have { items, more: false } = have else { panic!() };
        assert_eq!(items.iter().map(|p| p.n).collect::<Vec<_>>(), [3]);
        // A folder that only looks like one of ours, or belongs to something else, is left alone.
        for n in [".fwoop-notes", ".fwoop-0123456789abcdef-xyz", "Trip"] {
            fs::create_dir_all(r.dest.join(n)).unwrap();
            r.home.edit_unfinished(|u| { u.insert(r.dest.join(n), 0); }).unwrap();
        }
        let old = r.dest.join(".fwoop-0123456789abcdef-01234567");
        std::os::unix::fs::symlink(r.root.join("private"), &old).unwrap();
        r.home.edit_unfinished(|u| { u.insert(old.clone(), 0); }).unwrap();
        crate::staging::sweep(&r.home);
        assert!(r.root.join("private/x").exists() && r.dest.join(".fwoop-notes").exists() && r.dest.join("Trip/ok").exists());
        fs::remove_file(&old).unwrap();
        fs::create_dir_all(old.join("files")).unwrap();
        crate::staging::sweep(&r.home);
        assert!(!old.exists() && !r.home.unfinished().contains_key(&old));
    }
}
