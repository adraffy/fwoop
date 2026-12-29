//! Files and notes for a computer that's away. They're listed in `~/.fwoop/waiting.json`, and the helper sends them once
//! the other computer can be reached, however long that takes, up to a week.
//!
//! It tries every so often, and straight away when that computer gets in touch, as the app there does when it wakes.
use crate::config::{full_path, now, Home, Later, Peer, What};
use crate::lan::random;
use crate::send::{deliver, Away};
use crate::serve::App;
use crate::wire::{digest, Payload};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const WEEK: u64 = 7 * 24 * 3600;

/// How often to try while something is waiting: less after the first hour, to spare the battery, because a computer that
/// wakes gets in touch by itself. FWOOP_LATER_SECONDS changes it, for tests.
fn often(all: &[Later]) -> Duration {
    let new = all.iter().any(|l| now().saturating_sub(l.since) < 3600);
    let usual = if new { 30 } else { 300 };
    Duration::from_secs(std::env::var("FWOOP_LATER_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(usual))
}

/// How long to keep trying. FWOOP_KEEP_SECONDS makes it shorter, for tests.
fn patience() -> u64 {
    std::env::var("FWOOP_KEEP_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(WEEK).min(WEEK)
}

impl Later {
    /// "report.pdf" or "3 items".
    pub fn label(&self) -> String {
        match &self.what {
            What::Files(f) if f.len() != 1 => format!("{} items", f.len()),
            What::Files(f) => f[0].file_name().map_or_else(|| f[0].display().to_string(), |n| n.to_string_lossy().to_string()),
            What::Note { name, .. } => name.clone(),
        }
    }

    fn payload(&self) -> Payload {
        match &self.what {
            What::Files(f) => Payload::Files(f.clone()),
            What::Note { name, text } => Payload::Note { name: name.clone(), text: text.clone() },
        }
    }
}

/// Pictures pasted into a note are in the temporary folder, which the system empties when it likes. So those are copied.
fn kept(home: &Home, id: &str, n: usize, file: &Path) -> Result<PathBuf> {
    let file = std::path::absolute(file)?;
    let temporary = full_path(&std::env::temp_dir()).is_ok_and(|t| full_path(&file).is_ok_and(|f| f.starts_with(t)));
    let (true, true, Some(name)) = (temporary, file.is_file(), file.file_name()) else { return Ok(file) };
    let dir = home.copies(id).join(n.to_string());
    fs::create_dir_all(&dir)?;
    fs::copy(&file, dir.join(name)).with_context(|| format!("can't keep a copy of {}", file.display()))?;
    Ok(dir.join(name))
}

/// The same files, where some of them are copies that `kept` made. Those have different paths, so it's what they hold that counts.
fn same_copies(home: &Home, old: &Later, new: &Later) -> bool {
    let (What::Files(a), What::Files(b)) = (&old.what, &new.what) else { return false };
    let twins = |x: &Path, y: &Path| {
        let (Ok(n), Ok(m)) = (x.strip_prefix(home.copies(&old.id)), y.strip_prefix(home.copies(&new.id))) else { return false };
        n == m && holds_the_same(x, y).unwrap_or(false)
    };
    old.to == new.to && a.len() == b.len() && a != b && a.iter().zip(b).all(|(x, y)| x == y || twins(x, y))
}

fn holds_the_same(a: &Path, b: &Path) -> Option<bool> {
    let (n, m) = (fs::metadata(a).ok()?.len(), fs::metadata(b).ok()?.len());
    let hash = |p| digest(p, n, &mut || Ok(())).ok().flatten();
    Some(n == m && hash(a)? == hash(b)?)
}

/// Deletes copies that a crash left behind. Not new ones, which may be about to go on the list.
fn sweep(home: &Home) {
    let all = home.later();
    for e in fs::read_dir(home.copies("")).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t.as_secs() > 3600));
        let id = e.file_name().to_string_lossy().to_string();
        if old && !all.iter().any(|l| l.id == id) {
            home.drop_copies(&id);
        }
    }
}

/// Files are only listed, so what's sent is whatever they hold by then. The same thing never waits twice.
pub fn add(home: &Home, peer: &Peer, payload: &Payload) -> Result<Later> {
    let id = hex::encode(random::<4>()?);
    let what = match payload {
        Payload::Files(f) => What::Files(f.iter().enumerate().map(|(n, f)| kept(home, &id, n, f)).collect::<Result<_>>()?),
        Payload::Note { name, text } => What::Note { name: name.clone(), text: text.clone() },
        Payload::Text(_) => bail!("this can't wait"),
    };
    let new = Later { id, to: peer.key.clone(), since: now(), what };
    let mut before = None;
    home.edit_later(|all| {
        before = all.iter().find(|l| same_copies(home, l, &new)).cloned();
        if before.is_none() {
            all.retain(|l| (&l.to, &l.what) != (&new.to, &new.what));
            all.push(new.clone());
        }
    })?;
    // The first copy stays, because it could be on its way already.
    if before.is_some() {
        home.drop_copies(&new.id);
    }
    Ok(before.unwrap_or(new))
}

/// Takes one off the list, or "all", and returns what they were so that nothing written is lost.
pub fn cancel(home: &Home, which: &str) -> Result<Vec<Value>> {
    let (names, mut gone) = (home.peers()?, vec![]);
    home.edit_later(|all| {
        all.retain(|l| {
            let stays = which != "all" && l.id != which;
            if !stays {
                let to = names.iter().find(|p| p.key == l.to).map(|p| p.name.clone());
                gone.push(json!({"id": l.id, "to": to, "what": l.label(), "text": l.text()}));
            }
            stays
        });
    })?;
    for g in &gone {
        home.drop_copies(g["id"].as_str().unwrap_or(""));
    }
    Ok(gone)
}

pub fn list(home: &Home) -> Result<Value> {
    let peers = home.peers()?;
    let items: Vec<Value> = home.later().iter().filter_map(|l| {
        let to = &peers.iter().find(|p| p.key == l.to)?.name;
        Some(json!({"id": l.id, "to": to, "what": l.label(), "since": l.since}))
    }).collect();
    Ok(json!({"event": "later", "items": items}))
}

#[derive(Default)]
pub struct Queue {
    nudged: Mutex<bool>,
    bell: Condvar,
    /// Which computers it's trying right now, by key, and whether there was another reason to try meanwhile.
    busy: Mutex<HashMap<String, bool>>,
}

impl Queue {
    /// Tries again now, because something has changed.
    pub fn nudge(&self) {
        *self.nudged.lock().unwrap() = true;
        self.bell.notify_all();
    }
}

/// Keeps going for as long as the helper does. With nothing waiting, it sleeps until it's nudged.
pub fn run(home: &Home, app: &Arc<App>) {
    sweep(home);
    loop {
        let all = home.later();
        let to: HashSet<String> = all.iter().map(|l| l.to.clone()).collect();
        for key in to {
            let mut busy = app.later.busy.lock().unwrap();
            if let Some(again) = busy.get_mut(&key) {
                *again = true;
                continue;
            }
            busy.insert(key.clone(), false);
            let (home, app) = (home.clone(), app.clone());
            std::thread::spawn(move || {
                send_waiting(&home, &app, &key);
                // It may have woken just as this was giving up.
                if app.later.busy.lock().unwrap().remove(&key) == Some(true) {
                    app.later.nudge();
                }
            });
        }
        let mut nudged = app.later.nudged.lock().unwrap();
        while !*nudged {
            if all.is_empty() {
                nudged = app.later.bell.wait(nudged).unwrap();
                continue;
            }
            let (n, out) = app.later.bell.wait_timeout(nudged, often(&all)).unwrap();
            nudged = n;
            if out.timed_out() {
                break;
            }
        }
        *nudged = false;
    }
}

/// Sends one computer everything that's waiting for it, oldest first, until it can't be reached.
fn send_waiting(home: &Home, app: &App, key: &str) {
    // Read again each time, because things can be added or cancelled meanwhile.
    while let Some(item) = home.later().into_iter().find(|l| l.to == key) {
        let Some(peer) = home.peers().unwrap_or_default().into_iter().find(|p| p.key == key) else { return };
        let mut started = false;
        let out = deliver(home, &peer, &item.payload(), |step| {
            if !started {
                app.say(json!({"event": "later_started", "id": item.id, "to": peer.name, "what": item.label()}));
                started = true;
            }
            app.say(json!({"event": "later_progress", "id": item.id, "step": step}));
        });
        let old = now().saturating_sub(item.since) >= patience();
        let (sent, problem) = match out {
            Ok(d) => (Some(d.report(&peer.name)), None),
            Err(e) if e.is::<Away>() && !old => {
                if started {
                    app.say(json!({"event": "later_paused", "id": item.id}));
                }
                return;
            }
            Err(e) if e.is::<Away>() => (None, Some(format!("{} couldn't be reached for a week", peer.name))),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        // If it can't be taken off the list, stop, or it would be sent over and over.
        let off = home.edit_later(|all| all.retain(|l| l.id != item.id));
        home.drop_copies(&item.id);
        let text = problem.is_some().then(|| item.text()).flatten();
        app.say(json!({"event": "later_ended", "id": item.id, "to": peer.name, "what": item.label(), "sent": sent, "problem": problem, "text": text}));
        app.show_later(home);
        if off.is_err() {
            return;
        }
    }
}
