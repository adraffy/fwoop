//! What this computer remembers: its own key, its name, and the computers it trusts.
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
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

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Peer {
    pub name: String,
    /// Public key. This is the computer's identity: names and addresses can change.
    pub key: String,
    /// Shared by the two computers, used only to recognise each other on a network.
    pub secret: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_addr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_command: Option<String>,
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn user_home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("can't find your home folder"))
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

    /// Leaves a link to this program where an SSH login can find it, since the app can be in any folder.
    #[cfg(unix)]
    pub fn leave_link(&self) -> Result<()> {
        let (me, link) = (std::env::current_exe()?.canonicalize()?, self.dir.join("fwoop"));
        if fs::read_link(&link).ok().as_ref() != Some(&me) {
            let new = self.dir.join(format!("fwoop.tmp{}", std::process::id()));
            let _ = fs::remove_file(&new);
            std::os::unix::fs::symlink(&me, &new)?;
            fs::rename(&new, &link)?; // In one step, so there's always one to find.
        }
        Ok(())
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

    /// Where received files go right now. macOS can refuse access to Downloads, and always does for
    /// some SSH logins, so unless you chose a folder yourself there's a second choice.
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
        let full = fs::canonicalize(dir).with_context(|| format!("can't use {}", dir.display()))?;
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

    pub fn peers(&self) -> Result<Vec<Peer>> {
        match fs::read(self.dir.join("peers.json")) {
            Ok(b) => serde_json::from_slice(&b).context("peers.json is damaged"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.into()),
        }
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
                new.ssh = new.ssh.or(old.ssh.clone());
                new.ssh_command = new.ssh_command.or(old.ssh_command.clone());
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

    pub fn remember_addr(&self, key: &str, addr: &str) -> Result<()> {
        if self.peers()?.iter().any(|p| p.key == key && p.last_addr.as_deref() == Some(addr)) {
            return Ok(());
        }
        self.edit_peers(|peers| {
            if let Some(p) = peers.iter_mut().find(|p| p.key == key) {
                p.last_addr = Some(addr.to_string());
            }
        })
    }

    pub fn forget(&self, name: &str) -> Result<bool> {
        self.edit_peers(|peers| {
            let before = peers.len();
            peers.retain(|p| !p.name.eq_ignore_ascii_case(name));
            peers.len() != before
        })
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
