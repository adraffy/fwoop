//! What this computer remembers: its own key, its name, and the computers it trusts.
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Home {
    pub dir: PathBuf,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    pub private: String,
    pub public: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    pub name: Option<String>,
    pub inbox: Option<PathBuf>,
    /// Whether something new takes the place of an older one with the same name, which goes to the Trash.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct Peer {
    pub name: String,
    /// Public key. This is the computer's identity: names and addresses can change.
    pub key: String,
    /// Shared by the two computers, used only to recognise each other on a network.
    pub secret: String,
    /// Where it last answered a search on the local network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_addr: Option<String>,
    /// Where it last connected from, which can be somewhere a search doesn't reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    /// A name or IP address you gave it, for when it's on another network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// What it's called on a local network, like Mac-mini.local. Only for showing: looking it up would tell everyone
    /// on the network which computer you're looking for, and a search doesn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Whether it may run commands here. That's as much as sitting at this computer, so it's off until someone
    /// here turns it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub commands: bool,
    /// From versions that could use SSH. The name in it becomes the address.
    #[serde(default, skip_serializing)]
    pub ssh: Option<String>,
}

/// Something to send once a computer can be reached.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Later {
    pub id: String,
    /// The other computer's key.
    pub to: String,
    pub since: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Files(Vec<PathBuf>),
    Note { name: String, text: String },
}

impl Later {
    pub fn text(&self) -> Option<&str> {
        match &self.what {
            What::Note { text, .. } => Some(text),
            What::Files(_) => None,
        }
    }
}

/// A name that's safe to show, or nothing.
pub fn local_name(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches(".local");
    let fine = (1..=63).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    fine.then(|| format!("{s}.local"))
}

/// What this computer is called on a local network.
pub fn host() -> Option<String> {
    static HOST: OnceLock<Option<String>> = OnceLock::new();
    let ask = || {
        // On a Mac, the usual host name can be one the network handed out.
        #[cfg(target_os = "macos")]
        let name = {
            let out = std::process::Command::new("/usr/sbin/scutil").args(["--get", "LocalHostName"]).output().ok()?;
            String::from_utf8(out.stdout).ok()?
        };
        #[cfg(not(target_os = "macos"))]
        let name = gethostname::gethostname().into_string().ok()?;
        local_name(&name)
    };
    HOST.get_or_init(ask).clone()
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn user_home() -> Result<PathBuf> {
    // On Windows, HOME is only set by tools from elsewhere, and may not be a Windows path.
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("can't find your home folder"))
}

/// Whether this is your home folder, however it's written. If that can't be told, it might be.
pub fn is_user_home(dir: &Path) -> bool {
    let same = || -> Result<bool> {
        let home = user_home()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (a, b) = (fs::metadata(dir)?, fs::metadata(home)?);
            Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
        }
        #[cfg(not(unix))]
        Ok(full_path(dir)? == full_path(&home)?)
    };
    same().unwrap_or(true)
}

/// The full path, after following any links. Windows puts `\\?\` in front, which many of its own programs can't open.
pub fn full_path(p: &Path) -> std::io::Result<PathBuf> {
    let full = fs::canonicalize(p)?;
    if !cfg!(windows) {
        return Ok(full);
    }
    Ok(match full.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if s.starts_with(r"UNC\") => PathBuf::from(format!(r"\{}", &s[3..])),
        Some(s) if s.as_bytes().get(1) == Some(&b':') => PathBuf::from(s),
        _ => full,
    })
}

/// Writes a private file in one step, so a crash never leaves half a file behind.
fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Makes sure a folder exists and can be written to. Only trying tells you what macOS allows.
fn writable(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut r = [0u8; 8];
    getrandom::fill(&mut r).map_err(|e| std::io::Error::other(e.to_string()))?;
    let probe = dir.join(format!(".fwoop-{}", hex::encode(r)));
    fs::create_dir(&probe)?;
    fs::remove_dir(&probe)
}

impl Home {
    pub fn open() -> Result<Home> {
        let dir = match std::env::var_os("FWOOP_HOME") {
            Some(d) => PathBuf::from(d),
            None => user_home()?.join(".fwoop"),
        };
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Home { dir })
    }

    /// Runs `f` while holding a lock, so the app and the command line can't overwrite each other.
    fn locked<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join("lock"))?;
        lock.lock()?;
        let out = f();
        let _ = lock.unlock();
        out
    }

    pub fn identity(&self) -> Result<Identity> {
        let path = self.dir.join("identity.json");
        self.locked(|| {
            // A damaged key is an error. Quietly making a new one would break every pairing.
            if path.exists() {
                return serde_json::from_slice(&fs::read(&path)?).context("identity.json is damaged");
            }
            let kp = crate::secure::new_keypair()?;
            let id = Identity { private: hex::encode(kp.private), public: hex::encode(kp.public) };
            write_private(&path, &serde_json::to_vec_pretty(&id)?)?;
            Ok(id)
        })
    }

    pub fn settings(&self) -> Result<Settings> {
        match fs::read(self.dir.join("settings.json")) {
            Ok(b) => serde_json::from_slice(&b).context("settings.json is damaged"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.locked(|| write_private(&self.dir.join("settings.json"), &serde_json::to_vec_pretty(s)?))
    }

    pub fn name(&self) -> Result<String> {
        if let Some(n) = self.settings()?.name {
            return Ok(n);
        }
        let host = gethostname::gethostname().to_string_lossy().to_string();
        Ok(host.trim_end_matches(".local").to_string())
    }

    /// Where received files should go.
    pub fn chosen_inbox(&self) -> Result<PathBuf> {
        Ok(match self.settings()?.inbox {
            Some(d) => d,
            None if std::env::var_os("FWOOP_HOME").is_some() => self.dir.join("inbox"),
            None => user_home()?.join("Downloads"),
        })
    }

    /// Where received files go right now. macOS can refuse access to Downloads, so unless you chose a folder yourself there's a second choice.
    pub fn inbox(&self) -> Result<PathBuf> {
        let dir = self.chosen_inbox()?;
        match writable(&dir) {
            Ok(()) => Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && self.settings()?.inbox.is_none() => {
                let other = user_home()?.join("Fwoop");
                writable(&other).with_context(|| format!("can't save to {}", other.display()))?;
                Ok(other)
            }
            Err(e) => Err(anyhow!("can't save to {}: {e}", dir.display())),
        }
    }

    pub fn set_inbox(&self, dir: &Path) -> Result<PathBuf> {
        let full = full_path(dir).with_context(|| format!("can't use {}", dir.display()))?;
        writable(&full).with_context(|| format!("can't save to {}", full.display()))?;
        let mut s = self.settings()?;
        s.inbox = Some(full.clone());
        self.save_settings(&s)?;
        Ok(full)
    }

    /// Hidden folders holding transfers that haven't finished, and when each was last used.
    pub fn unfinished(&self) -> BTreeMap<PathBuf, u64> {
        fs::read(self.dir.join("unfinished.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn edit_unfinished(&self, f: impl FnOnce(&mut BTreeMap<PathBuf, u64>)) -> Result<()> {
        self.locked(|| {
            let mut all = self.unfinished();
            f(&mut all);
            write_private(&self.dir.join("unfinished.json"), &serde_json::to_vec_pretty(&all)?)
        })
    }

    /// What's waiting for computers that are away, oldest first.
    pub fn later(&self) -> Vec<Later> {
        fs::read(self.dir.join("waiting.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Where copies are kept of things to send that may not be there later.
    pub fn copies(&self, id: &str) -> PathBuf {
        self.dir.join("waiting").join(id)
    }

    pub fn drop_copies(&self, id: &str) {
        if id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            let _ = fs::remove_dir_all(self.copies(id));
        }
    }

    pub fn edit_later(&self, f: impl FnOnce(&mut Vec<Later>)) -> Result<()> {
        self.locked(|| {
            let mut all = self.later();
            f(&mut all);
            write_private(&self.dir.join("waiting.json"), &serde_json::to_vec_pretty(&all)?)
        })
    }

    pub fn peers(&self) -> Result<Vec<Peer>> {
        let mut peers: Vec<Peer> = match fs::read(self.dir.join("peers.json")) {
            Ok(b) => serde_json::from_slice(&b).context("peers.json is damaged")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        for p in &mut peers {
            // One without a dot is probably a nickname from SSH's own settings.
            let old = p.ssh.take().and_then(|s| crate::lan::clean_address(&s).ok()).filter(|a| a.contains('.'));
            p.address = p.address.take().or(old);
        }
        Ok(peers)
    }

    fn edit_peers<T>(&self, f: impl FnOnce(&mut Vec<Peer>) -> T) -> Result<T> {
        self.locked(|| {
            let mut peers = self.peers()?;
            let out = f(&mut peers);
            write_private(&self.dir.join("peers.json"), &serde_json::to_vec_pretty(&peers)?)?;
            Ok(out)
        })
    }

    /// Adds a computer, or refreshes it if the key is already known. Returns the saved name.
    pub fn save_peer(&self, mut new: Peer) -> Result<Peer> {
        self.edit_peers(|peers| {
            if let Some(old) = peers.iter().find(|p| p.key == new.key) {
                new.last_addr = new.last_addr.or(old.last_addr.clone());
                new.seen = new.seen.or(old.seen.clone());
                new.address = new.address.or(old.address.clone());
                new.host = new.host.or(old.host.clone());
                new.commands |= old.commands;
            }
            peers.retain(|p| p.key != new.key);
            let base = new.name.clone();
            let mut n = 2;
            while peers.iter().any(|p| p.name.eq_ignore_ascii_case(&new.name)) {
                new.name = format!("{base} {n}");
                n += 1;
            }
            peers.push(new.clone());
            new
        })
    }

    /// Changes what's known about a computer. Writes the file only if that makes a difference, and says if it did.
    pub fn update_peer(&self, key: &str, f: impl Fn(&mut Peer)) -> Result<bool> {
        let new = |p: &Peer| {
            let mut n = p.clone();
            f(&mut n);
            n
        };
        if !self.peers()?.iter().any(|p| p.key == key && new(p) != *p) {
            return Ok(false);
        }
        self.edit_peers(|peers| peers.iter_mut().filter(|p| p.key == key).for_each(|p| *p = new(p)))?;
        Ok(true)
    }

    /// Where the running copy of Fwoop listens.
    pub fn port(&self) -> Option<u16> {
        fs::read_to_string(self.dir.join("port")).ok()?.trim().parse().ok()
    }

    pub fn forget(&self, name: &str) -> Result<bool> {
        let gone = self.edit_peers(|peers| {
            let before = peers.len();
            peers.retain(|p| !p.name.eq_ignore_ascii_case(name));
            peers.len() != before
        })?;
        if gone && !self.later().is_empty() {
            let known = self.peers()?;
            let mut gone = vec![];
            self.edit_later(|all| all.retain(|l| known.iter().any(|p| p.key == l.to) || { gone.push(l.id.clone()); false }))?;
            gone.iter().for_each(|id| self.drop_copies(id));
        }
        Ok(gone)
    }

    /// Finds the computer to talk to. With only one paired, there's nothing to choose.
    pub fn pick(&self, name: Option<&str>) -> Result<Peer> {
        let peers = self.peers()?;
        let names = || peers.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        match name {
            Some(n) => peers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(n))
                .cloned()
                .ok_or_else(|| anyhow!("no computer called \"{n}\" (paired: {})", names())),
            None => match peers.len() {
                0 => Err(anyhow!("no computers paired yet; run `fwoop pair` on one of them")),
                1 => Ok(peers[0].clone()),
                _ => Err(anyhow!("which computer? use --to with one of: {}", names())),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_names_are_only_names() {
        assert_eq!(local_name("Mac-mini\n").as_deref(), Some("Mac-mini.local"));
        assert_eq!(local_name("Mac-mini.local").as_deref(), Some("Mac-mini.local"));
        for bad in ["", ".local", "a.example.com", "a b", "a\u{202e}b", "<b>", &"a".repeat(64)] {
            assert_eq!(local_name(bad), None, "{bad}");
        }
    }
}
