//! What this computer remembers: its own key, its name, and the computers it trusts.
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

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

    pub fn inbox(&self) -> Result<PathBuf> {
        let dir = match self.settings()?.inbox {
            Some(d) => d,
            None if std::env::var_os("FWOOP_HOME").is_some() => self.dir.join("inbox"),
            None => user_home()?.join("Fwoop"),
        };
        fs::create_dir_all(&dir)?;
        Ok(dir)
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
