//! The hidden folder that holds things while they arrive. It's deleted afterwards, except when the connection
//! dropped partway through something big. Then it stays for a week, so the same transfer can carry on.
//!
//! Inside, `files` holds each file under a number, `list.json` says which number is what, and `lock` is locked
//! while a transfer is using it. The real names only appear in `tree`, once everything is here.
use crate::config::{now, Home};
use crate::lan::random;
use crate::wire::Item;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

const WEEK: u64 = 7 * 24 * 3600;
/// Another computer or a removed disk may have the folder, so don't forget about it straight away.
const FORGET: u64 = 30 * 24 * 3600;

pub struct Staging {
    home: Home,
    dest: PathBuf,
    /// Set when it's worth keeping after a dropped connection.
    id: Option<String>,
    dir: PathBuf,
    _lock: File,
    numbers: HashMap<String, usize>,
    next: usize,
    keep: bool,
}

pub fn is_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Only ever true for folders this file could have made, since they get deleted.
fn is_ours(home: &Home, dir: &Path) -> bool {
    let named = dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(".fwoop-")).is_some_and(|n| {
        n.split_once('-').is_some_and(|(id, end)| is_id(id) && end.len() == 8 && end.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    let real = |p: &Path| fs::symlink_metadata(p).ok().filter(|m| m.is_dir());
    let (Some(m), Some(mine)) = (real(dir), real(&home.dir)) else { return false };
    #[cfg(unix)]
    let same_owner = std::os::unix::fs::MetadataExt::uid(&m) == std::os::unix::fs::MetadataExt::uid(&mine);
    #[cfg(not(unix))]
    let same_owner = m.is_dir() == mine.is_dir();
    named && same_owner
}

/// Takes the lock, or returns None if another transfer has it.
fn hold(dir: &Path) -> Option<File> {
    let f = File::options().read(true).write(true).create(true).truncate(false).open(dir.join("lock")).ok()?;
    match f.try_lock() {
        Err(TryLockError::WouldBlock) => None,
        _ => Some(f), // Some disks can't lock. The hashes still catch a mix-up.
    }
}

/// A dot in front hides a folder everywhere but on Windows. If this doesn't work, it's only untidy.
fn hide(_dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let name: Vec<u16> = _dir.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the name ends with a zero, and outlives the call.
        unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(name.as_ptr(), windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN) };
    }
}

fn plain_len(p: &Path) -> Option<u64> {
    fs::symlink_metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len())
}

fn numbered_files(dir: &Path) -> Vec<(usize, u64)> {
    let all = fs::read_dir(dir.join("files")).into_iter().flatten().flatten();
    all.filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, plain_len(&e.path())?))).collect()
}

fn discard(home: &Home, dir: &Path) {
    let _ = fs::remove_dir_all(dir);
    if home.unfinished().contains_key(dir) {
        let _ = home.edit_unfinished(|u| { u.remove(dir); });
    }
}

impl Staging {
    /// With an `id`, looks for an earlier attempt at the same transfer to carry on with.
    pub fn open(home: &Home, dest: &Path, id: Option<&str>) -> Result<Staging> {
        let mut earlier: Vec<(u64, PathBuf)> = vec![];
        if let Some(id) = id {
            let start = format!(".fwoop-{id}-");
            for e in fs::read_dir(dest).into_iter().flatten().flatten() {
                if e.file_name().to_str().is_some_and(|n| n.starts_with(&start)) && is_ours(home, &e.path()) {
                    earlier.push((numbered_files(&e.path()).iter().map(|f| f.1).sum(), e.path()));
                }
            }
            earlier.sort();
        }
        let best = earlier.pop().map(|e| e.1);
        for (_, d) in earlier {
            if hold(&d).is_some() {
                discard(home, &d);
            }
        }
        let (dir, lock) = if let Some(found) = best.as_ref().and_then(|d| Some((d.clone(), hold(d)?))) {
            found
        } else {
            let id = id.map_or_else(|| Ok(hex::encode(random::<8>()?)), |s| anyhow::Ok(s.to_string()))?;
            let dir = dest.join(format!(".fwoop-{id}-{}", hex::encode(random::<4>()?)));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut b = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b.create(&dir).and_then(|_| fs::create_dir(dir.join("files"))).with_context(|| format!("can't save to {}", dest.display()))?;
            hide(&dir);
            let lock = hold(&dir).context("can't lock a new folder")?;
            if let Some(old) = &best {
                // The earlier attempt hasn't noticed yet that its connection is gone. Work on a copy, and leave
                // a note so that one is thrown away. On a Mac, copying like this takes no time or space.
                for (n, _) in numbered_files(old) {
                    let _ = fs::copy(old.join(format!("files/{n}")), dir.join(format!("files/{n}")));
                }
                let _ = fs::copy(old.join("list.json"), dir.join("list.json"));
                let _ = File::create(old.join("taken"));
            }
            (dir, lock)
        };
        let _ = fs::remove_dir_all(dir.join("tree"));
        let _ = fs::remove_file(dir.join("taken"));
        let have = numbered_files(&dir);
        let list: Vec<(usize, String)> = fs::read(dir.join("list.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Ok(Staging {
            home: home.clone(),
            dest: dest.to_path_buf(),
            id: id.map(String::from),
            next: have.iter().map(|f| f.0).chain(list.iter().map(|l| l.0)).max().map_or(0, |n| n + 1),
            numbers: list.into_iter().map(|(n, path)| (path, n)).collect(),
            dir,
            _lock: lock,
            keep: false,
        })
    }

    pub fn number(&mut self) -> usize {
        self.next += 1;
        self.next - 1
    }

    /// Gives every file on the list a number, the same as last time if it had one, and clears out the rest.
    pub fn start(&mut self, items: &[Item]) -> Result<Vec<usize>> {
        let mut out = vec![];
        for i in items {
            let old = i.size.and_then(|_| self.numbers.remove(&i.path));
            out.push(old.unwrap_or_else(|| self.number()));
        }
        let wanted: std::collections::HashSet<usize> = out.iter().copied().collect();
        for (n, _) in numbered_files(&self.dir) {
            if !wanted.contains(&n) {
                let _ = fs::remove_file(self.file(n));
            }
        }
        if self.id.is_some() {
            let list: Vec<(usize, &str)> = out.iter().copied().zip(items.iter().map(|i| i.path.as_str())).collect();
            fs::write(self.dir.join("list.json"), serde_json::to_vec(&list)?).context("can't save the list")?;
            // Written down before anything arrives, so it's cleaned up even if this program is stopped.
            self.home.edit_unfinished(|u| { u.insert(self.dir.clone(), now()); })?;
        }
        Ok(out)
    }

    pub fn file(&self, n: usize) -> PathBuf {
        self.dir.join(format!("files/{n}"))
    }
    /// How much of a file is here.
    pub fn len(&self, n: usize) -> Option<u64> {
        plain_len(&self.file(n))
    }
    pub fn tree(&self) -> PathBuf {
        self.dir.join("tree")
    }

    /// Called when the connection drops. Says whether there's something to carry on with.
    pub fn keep(&mut self) -> bool {
        self.keep = self.id.is_some() && !self.dir.join("taken").exists() && numbered_files(&self.dir).iter().any(|f| f.1 > 0);
        self.keep
    }

    /// Everything is in place, so what's left of earlier attempts can go too.
    pub fn done(self) {
        let Some(id) = &self.id else { return };
        let start = format!(".fwoop-{id}-");
        for e in fs::read_dir(&self.dest).into_iter().flatten().flatten() {
            let p = e.path();
            if p != self.dir && e.file_name().to_str().is_some_and(|n| n.starts_with(&start)) && is_ours(&self.home, &p) && hold(&p).is_some() {
                discard(&self.home, &p);
            }
        }
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.keep {
            discard(&self.home, &self.dir);
        }
    }
}

/// Deletes what's left of transfers nobody carried on with. FWOOP_KEEP_SECONDS makes that sooner, for tests.
pub fn sweep(home: &Home) {
    let sooner = std::env::var("FWOOP_KEEP_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(WEEK);
    for (dir, since) in home.unfinished() {
        let age = now().saturating_sub(since);
        if fs::symlink_metadata(&dir).is_err() {
            if age > FORGET {
                let _ = home.edit_unfinished(|u| { u.remove(&dir); });
            }
        } else if age >= sooner.min(WEEK) && is_ours(home, &dir) && hold(&dir).is_some() {
            discard(home, &dir);
        }
    }
}
