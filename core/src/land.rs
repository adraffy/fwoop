//! Puts what arrived where it belongs, without ever losing what's already there. An exact copy isn't added
//! again. Something different with the same name gets a number, or takes the old one's place if you chose
//! that, and then the old one goes to the Trash.
use crate::wire::is_junk;
use anyhow::{Context, Result};
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// "report.pdf", then "report 2.pdf", and so on.
pub fn numbered(name: &str) -> impl Iterator<Item = String> + '_ {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    std::iter::once(name.to_string()).chain((2u64..).map(move |n| format!("{stem} {n}{ext}")))
}

pub fn taken(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// The first of those names that isn't in use.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    numbered(name).map(|n| dir.join(n)).find(|p| !taken(p)).unwrap()
}

#[derive(Debug, PartialEq)]
pub enum Landing {
    New(PathBuf),
    /// You already had exactly this, so nothing was added.
    Already(PathBuf),
    /// Took the place of an older one, which is in the Trash.
    Replaced(PathBuf),
}

/// Moves something that has fully arrived into its folder. With `look`, checks for an exact copy first, but only
/// until then, because the other computer is waiting to hear that everything arrived.
pub fn land(from: &Path, dest: &Path, name: &str, replace: bool, look: Option<Instant>) -> Result<Landing> {
    if let Some(until) = look {
        let old = numbered(name).map(|n| dest.join(n)).take_while(|p| taken(p));
        if let Some(p) = old.take(if replace { 1 } else { usize::MAX }).find(|p| same(from, p, until)) {
            return Ok(Landing::Already(p));
        }
    }
    let first = dest.join(name);
    // If the old one can't go to the Trash, both stay.
    let replaced = replace && same_kind(from, &first) && trash(&first).is_ok();
    let to = free_path(dest, name);
    fs::rename(from, &to).with_context(|| format!("can't save {}", to.display()))?;
    Ok(if replaced && to == first { Landing::Replaced(to) } else { Landing::New(to) })
}

/// A file only takes the place of a file, and a folder of a folder. Links are left alone.
fn same_kind(a: &Path, b: &Path) -> bool {
    match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => a.is_file() && b.is_file() || a.is_dir() && b.is_dir(),
        _ => false,
    }
}

pub fn runnable(m: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o100 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        false
    }
}

/// How many things something is made of, counting itself and leaving out files like .DS_Store.
pub fn count(p: &Path) -> Option<usize> {
    if !fs::symlink_metadata(p).ok()?.is_dir() {
        return Some(1);
    }
    let mut n = 1;
    for e in fs::read_dir(p).ok()? {
        let e = e.ok()?;
        if !e.file_name().to_str().is_some_and(is_junk) {
            n += count(&e.path())?;
        }
    }
    Some(n)
}

/// Whether two files or folders hold exactly the same things. When in doubt, no.
fn same(a: &Path, b: &Path, until: Instant) -> bool {
    let look = || -> std::io::Result<bool> {
        let (x, y) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b)?);
        if x.is_dir() && y.is_dir() {
            let names = |p: &Path| -> std::io::Result<Vec<OsString>> {
                let all = fs::read_dir(p)?.map(|e| Ok(e?.file_name())).collect::<std::io::Result<Vec<_>>>()?;
                Ok(all.into_iter().filter(|n| !n.to_str().is_some_and(is_junk)).collect())
            };
            let mine = names(a)?;
            return Ok(mine.len() == names(b)?.len() && mine.iter().all(|n| same(&a.join(n), &b.join(n), until)));
        }
        if !x.is_file() || !y.is_file() || x.len() != y.len() || runnable(&x) != runnable(&y) {
            return Ok(false);
        }
        let (mut f, mut g) = (File::open(a)?, File::open(b)?);
        let size = (256 << 10).min(x.len().max(1) as usize);
        let (mut p, mut q) = (vec![0u8; size], vec![0u8; size]);
        while Instant::now() < until {
            let n = f.read(&mut p)?;
            if n == 0 {
                return Ok(true);
            }
            g.read_exact(&mut q[..n])?;
            if p[..n] != q[..n] {
                return Ok(false);
            }
        }
        Ok(false)
    };
    look().unwrap_or(false)
}

/// Moves something to the Trash, or into the folder in FWOOP_TRASH so tests leave the real one alone.
fn trash(p: &Path) -> Result<()> {
    if let Some(dir) = std::env::var_os("FWOOP_TRASH") {
        let name = p.file_name().and_then(|n| n.to_str()).context("no name")?;
        return Ok(fs::rename(p, free_path(dir.as_ref(), name))?);
    }
    #[allow(unused_mut)]
    let mut c = trash::TrashContext::new();
    #[cfg(target_os = "macos")]
    {
        // The usual way asks Finder to do it, which would need one more permission.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        c.set_delete_method(DeleteMethod::NsFileManager);
    }
    Ok(c.delete(p)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn exact_copies_are_only_kept_once() {
        let root = std::env::temp_dir().join(format!("fwoop-land-{}", std::process::id()));
        let (new, dest) = (root.join("new"), root.join("dest"));
        fs::create_dir_all(&new).unwrap();
        fs::create_dir_all(&dest).unwrap();
        let soon = || Instant::now() + Duration::from_secs(20);
        let arrive = |text: &str, until| {
            fs::write(new.join("a.txt"), text).unwrap();
            land(&new.join("a.txt"), &dest, "a.txt", false, Some(until)).unwrap()
        };
        assert_eq!(arrive("one", soon()), Landing::New(dest.join("a.txt")));
        assert_eq!(arrive("one", soon()), Landing::Already(dest.join("a.txt")));
        assert_eq!(arrive("two", soon()), Landing::New(dest.join("a 2.txt"))); // As long, but different.
        assert_eq!(arrive("two", soon()), Landing::Already(dest.join("a 2.txt")));
        assert_eq!(arrive("two", Instant::now()), Landing::New(dest.join("a 3.txt"))); // Out of time, so keep it.

        let folder = |p: &Path, text: &str| {
            fs::create_dir_all(p.join("deep/empty")).unwrap();
            fs::write(p.join("deep/x"), text).unwrap();
        };
        let trip = |text: &str| {
            let _ = fs::remove_dir_all(new.join("Trip"));
            folder(&new.join("Trip"), text);
            land(&new.join("Trip"), &dest, "Trip", false, Some(soon())).unwrap()
        };
        assert_eq!(trip("x"), Landing::New(dest.join("Trip")));
        fs::write(dest.join("Trip/.DS_Store"), "Finder adds these").unwrap();
        assert_eq!(trip("x"), Landing::Already(dest.join("Trip")));
        fs::write(dest.join("Trip/mine.txt"), "added here").unwrap();
        assert_eq!(trip("x"), Landing::New(dest.join("Trip 2")));
        #[cfg(unix)]
        {
            // A link to an exact copy isn't one, and what it points to is never touched, even when replacing.
            fs::write(root.join("target"), "same").unwrap();
            std::os::unix::fs::symlink(root.join("target"), dest.join("link")).unwrap();
            fs::write(new.join("link"), "same").unwrap();
            assert_eq!(land(&new.join("link"), &dest, "link", true, Some(soon())).unwrap(), Landing::New(dest.join("link 2")));
            assert!(fs::symlink_metadata(dest.join("link")).unwrap().is_symlink());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    /// Uses the real Trash, so it only runs when asked for: cargo test real_trash -- --ignored
    #[test]
    #[ignore]
    fn real_trash() {
        let f = std::env::temp_dir().join(format!("fwoop-trash-test-{}.txt", std::process::id()));
        fs::write(&f, "Made by one of Fwoop's tests. Safe to delete.").unwrap();
        trash(&f).unwrap();
        assert!(!taken(&f));
        println!("in the Trash: {}", f.file_name().unwrap().to_str().unwrap());
    }
}
