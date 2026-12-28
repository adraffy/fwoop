mod config;
mod lan;
mod land;
mod pair;
mod receive;
mod secure;
mod serve;
mod ssh;
mod staging;
mod wire;

use anyhow::{anyhow, bail, Result};
use config::{Home, Peer};
use pair::Showing;
use serde_json::json;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use receive::{receive, Target, KEEP_FROM};
use wire::{Conn, Lost, Msg, Payload, Progress, Refused, Sent, VERSION};

const HELP: &str = "fwoop: send files, folders and text straight to your other computers

  fwoop pair                       show a code on this computer
  fwoop pair CODE                  enter it on the other one
  fwoop pair --ssh user@host       pair through SSH instead, no code needed

  fwoop send FILE...               send files or folders
  fwoop send --text [--name FILE]  send typed or piped text as a file
  fwoop send --clipboard           send piped text to the other clipboard
  fwoop paste [FOLDER]             fetch what's on the other computer's clipboard

  fwoop peers [--check]            list paired computers, and whether they answer
  fwoop forget NAME                stop trusting a computer
  fwoop name [NEW NAME]            show or change this computer's name
  fwoop folder [FOLDER]            show or change where received files go
  fwoop replace [on|off]           whether a new file replaces one with the same name (it goes to the Trash)
  fwoop version                    show which version this is
  fwoop serve                      keep running so other computers can reach this one

Options for send and paste:
  --to NAME, --from NAME           which computer (not needed when only one is paired)
  --via lan|ssh                    use only this connection (default: LAN, then SSH)
  --json                           machine-readable output

If the connection drops, a transfer tries to carry on by itself. If it stops, run the same command again.
";

struct Args {
    words: Vec<String>,
    json: bool,
    text: bool,
    clipboard: bool,
    check: bool,
    app: bool,
    to: Option<String>,
    via: Option<String>,
    name: Option<String>,
    ssh: Option<String>,
    ssh_command: Option<String>,
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Args> {
    let mut a = Args {
        words: vec![], json: false, text: false, clipboard: false, check: false, app: false,
        to: None, via: None, name: None, ssh: None, ssh_command: None,
    };
    while let Some(w) = it.next() {
        let mut value = || it.next().ok_or_else(|| anyhow!("{w} needs a value"));
        match w.as_str() {
            "--json" => a.json = true,
            "--text" => a.text = true,
            "--clipboard" => a.clipboard = true,
            "--check" => a.check = true,
            "--app" => a.app = true,
            "--to" | "--from" => a.to = Some(value()?),
            "--via" => a.via = Some(value()?),
            "--name" => a.name = Some(value()?),
            "--ssh" => a.ssh = Some(value()?),
            "--ssh-command" => a.ssh_command = Some(value()?),
            "--" => a.words.extend(it.by_ref()),
            "-V" | "--version" => a.words.insert(0, "version".into()),
            "-h" | "--help" => a.words.insert(0, "help".into()),
            _ if w.starts_with('-') && w.len() > 1 => bail!("unknown option {w}"),
            _ => a.words.push(w),
        }
    }
    Ok(a)
}

/// LAN first because it's fastest, then SSH if this computer was given an SSH address.
fn reach(home: &Home, peer: &Peer, via: Option<&str>, ask: bool) -> Result<(Box<dyn Conn>, &'static str)> {
    let over_ssh = || -> Result<(Box<dyn Conn>, &'static str)> {
        let host = peer.ssh.as_ref().ok_or_else(|| {
            anyhow!("{} has no SSH address; add one with `fwoop pair --ssh user@host`", peer.name)
        })?;
        Ok((Box::new(ssh::connect(host, peer.ssh_command.as_deref(), ask)?), "SSH"))
    };
    match via {
        Some("ssh") => over_ssh(),
        Some("lan") | None => match lan::connect(home, peer) {
            Ok(c) => Ok((Box::new(c), "LAN")),
            Err(_) if via.is_none() && peer.ssh.is_some() => over_ssh(),
            Err(e) => Err(anyhow!("can't reach {}: {e:#}", peer.name)),
        },
        Some(v) => bail!("--via must be lan or ssh, not {v}"),
    }
}

fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000_000 => format!("{:.1} GB", b as f64 / 1e9),
        b if b >= 1_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        b if b >= 1_000 => format!("{} KB", b / 1000),
        b => format!("{b} bytes"),
    }
}

/// Names a note after its first line.
fn note_name(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Note");
    let s: String = line
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .take(40)
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches('.').trim();
    format!("{}.txt", if s.is_empty() { "Note" } else { s })
}

fn stdin_text() -> Result<String> {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s)?;
    if s.is_empty() {
        bail!("no text to send");
    }
    Ok(s)
}

/// Follows a transfer across connections, and decides whether to try once more after one drops.
struct Retry {
    json: bool,
    tick: Box<dyn FnMut(Progress)>,
    /// When something last got further than before.
    moved: Instant,
    best: u64,
    total: u64,
    id: String,
    /// The other side has answered the list, so it isn't too old for one.
    answered: bool,
    tries: u32,
}

impl Retry {
    fn new(json: bool) -> Retry {
        let tick = Box::new(serve::ticker(json));
        Retry { json, tick, moved: Instant::now(), best: 0, total: 0, id: String::new(), answered: false, tries: 0 }
    }

    fn hear(&mut self, p: Progress) {
        self.total = p.total;
        self.id = p.id.to_string();
        self.answered |= !p.checking;
        if p.bytes > self.best {
            self.best = p.bytes;
            self.moved = Instant::now();
        }
        (self.tick)(p)
    }

    /// Waits a moment and says yes, unless nothing has got through for too long. Only a transfer with a list
    /// can carry on without sending something twice.
    fn again(&mut self, e: &anyhow::Error) -> bool {
        if self.id.is_empty() || self.moved.elapsed() > serve::patience() {
            return false;
        }
        if self.json {
            serve::emit(json!({"event": "waiting"}));
        } else {
            eprintln!("{e:#}. Trying again...");
        }
        std::thread::sleep(Duration::from_millis((250 << self.tries.min(5)).min(5000)));
        self.tries += 1;
        true
    }

    fn gave_up(&self, e: anyhow::Error, name: &str, next: &str) -> anyhow::Error {
        if self.tries == 0 || e.downcast_ref::<Lost>().is_some_and(|l| l.file) {
            return e;
        }
        let carry_on = if self.total >= KEEP_FROM { next } else { "" };
        anyhow!("lost the connection to {name}{carry_on}")
    }
}

/// Sends everything over one connection. Returns what was sent, its names there, and how many it already had.
fn push(c: &mut dyn Conn, p: &Payload, v: u32, me: &str, retry: &mut Retry) -> Result<(Sent, Vec<String>, u64)> {
    wire::send(c, &Msg::Push { v })?;
    let sent = wire::send_payload(c, p, v, me, &mut |p| retry.hear(p));
    if let Err(e) = &sent {
        if !e.is::<Lost>() && !e.is::<Refused>() {
            // Something here went wrong. Tell the other side, so it doesn't wait for the rest.
            let _ = wire::send(c, &Msg::Error { msg: "it stopped on the other side".into() }).and_then(|_| wire::flush(c));
        }
        if !e.downcast_ref::<Lost>().is_some_and(|l| !l.silent) {
            return sent.map(|s| (s, vec![], 0));
        }
    }
    // If the other side gave up (a full disk, say), its reason beats our "connection closed".
    match (sent, wire::next(c)) {
        (_, Err(e)) if e.is::<Refused>() => Err(e),
        (Err(e), _) | (_, Err(e)) => Err(e),
        (Ok(s), Ok(Msg::Done { names, already })) => Ok((s, names, already)),
        _ => bail!("unexpected answer"),
    }
}

fn version_of(home: &Home, peer: &Peer, via: Option<&str>) -> Option<u32> {
    let (mut c, _) = reach(home, peer, via, false).ok()?;
    wire::send(&mut *c, &Msg::Ping).and_then(|_| wire::flush(&mut *c)).ok()?;
    match wire::next(&mut *c) {
        Ok(Msg::Pong { v, .. }) => Some(v),
        _ => None,
    }
}

fn send(home: &Home, a: &Args) -> Result<()> {
    let payload = if a.clipboard {
        Payload::Text(stdin_text()?)
    } else if a.text {
        let text = stdin_text()?;
        Payload::Note { name: a.name.clone().unwrap_or_else(|| note_name(&text)), text }
    } else {
        if a.words.len() < 2 {
            bail!("nothing to send; give me a file or folder");
        }
        let files: Vec<PathBuf> = a.words[1..].iter().map(PathBuf::from).collect();
        if let Some(f) = files.iter().find(|f| !f.exists()) {
            bail!("{} doesn't exist", f.display());
        }
        Payload::Files(files)
    };
    let peer = home.pick(a.to.as_deref())?;
    let start = Instant::now();
    let (me, via) = (home.identity()?.public, a.via.as_deref());
    let files = matches!(payload, Payload::Files(_));
    let (mut retry, mut v) = (Retry::new(a.json), VERSION);
    let later = "; send it again to carry on from there";
    let (sent, names, mut already, via) = loop {
        let (mut c, how) = match reach(home, &peer, via, !a.json) {
            Ok(c) => c,
            Err(e) if retry.tries > 0 && retry.again(&e) => continue,
            Err(e) => return Err(retry.gave_up(e, &peer.name, later)),
        };
        match push(&mut *c, &payload, v, &me, &mut retry) {
            Ok((sent, names, already)) => break (sent, names, already, how),
            Err(e) => match e.downcast_ref::<Refused>() {
                Some(r) if r.too_old() && v > 0 => v = 0,
                Some(r) => bail!("{}: {r}", peer.name),
                // With a long list, an older copy can hang up before we hear why.
                None if v > 0 && files && !retry.answered && e.is::<Lost>() && version_of(home, &peer, via) == Some(0) => v = 0,
                None if v > 0 && e.is::<Lost>() && retry.again(&e) => {}
                None => return Err(retry.gave_up(e, &peer.name, later)),
            },
        }
    };
    if retry.tries > 0 && sent.reused == sent.bytes {
        already = 0; // It all arrived the first time, and only the answer got lost.
    }
    let ms = start.elapsed().as_millis() as u64;
    if a.json {
        serve::emit(json!({"event": "sent", "to": peer.name, "via": via, "files": sent.files,
            "bytes": sent.bytes, "reused": sent.reused, "names": names, "already": already, "skipped": sent.skipped, "ms": ms}));
    } else {
        println!("Sent to {} over {via}: {} file(s), {} in {:.1}s", peer.name, sent.files, human(sent.bytes), ms as f64 / 1000.0);
        if sent.reused > 0 {
            println!("{} of that was already there, so it wasn't sent", human(sent.reused));
        }
        if already > 0 {
            println!("{already} already there, so not added again");
        }
        for s in sent.skipped {
            println!("Skipped {} (a link or special file)", s.display());
        }
    }
    Ok(())
}

fn paste(home: &Home, a: &Args) -> Result<()> {
    let peer = home.pick(a.to.as_deref())?;
    let dest = a.words.get(1).map(PathBuf::from).unwrap_or(std::env::current_dir()?);
    if !dest.is_dir() {
        bail!("{} isn't a folder", dest.display());
    }
    let (replace, mut retry) = (home.settings()?.replace, Retry::new(a.json));
    let (got, via) = loop {
        let (mut c, how) = match reach(home, &peer, a.via.as_deref(), !a.json) {
            Ok(c) => c,
            Err(e) if retry.tries > 0 && retry.again(&e) => continue,
            Err(e) => return Err(retry.gave_up(e, &peer.name, "")),
        };
        let expect = (!retry.id.is_empty()).then(|| retry.id.clone());
        let to = Target { home, dest: &dest, replace, expect: expect.as_deref() };
        let got = wire::send(&mut *c, &Msg::Pull { v: VERSION, again: expect.clone() })
            .and_then(|_| wire::flush(&mut *c))
            .and_then(|_| receive(&mut *c, &to, &mut |p| retry.hear(p)));
        match got {
            Ok(got) => break (got, how),
            Err(e) if e.is::<Lost>() && retry.again(&e) => {}
            Err(e) if e.is::<Lost>() && retry.tries > 0 => return Err(retry.gave_up(e, &peer.name, "")),
            Err(e) => bail!("{}: {e:#}", peer.name),
        }
    };
    if a.json {
        serve::emit(json!({"event": "pasted", "from": peer.name, "via": via, "paths": got.paths,
            "text": got.text, "bytes": got.bytes, "reused": got.reused, "already": got.already, "replaced": got.replaced}));
    } else if let Some(t) = got.text {
        print!("{t}");
        std::io::stdout().flush()?;
    } else {
        println!("Pasted from {} over {via}: {} file(s), {}", peer.name, got.files, human(got.bytes));
        for p in got.paths {
            println!("  {}", p.display());
        }
    }
    Ok(())
}

fn peers(home: &Home, a: &Args) -> Result<()> {
    let list = home.peers()?;
    if list.is_empty() && !a.json {
        println!("No computers paired yet.");
    }
    let ping = |p: &Peer| -> Result<&'static str> {
        let (mut c, via) = reach(home, p, a.via.as_deref(), false)?;
        wire::send(&mut *c, &Msg::Ping)?;
        c.flush()?;
        match wire::recv(&mut *c)? {
            Msg::Pong { .. } => Ok(via),
            _ => bail!("unexpected answer"),
        }
    };
    // All at once, so one that's away doesn't hold up the rest.
    let found: Vec<(Option<&'static str>, Option<String>)> = std::thread::scope(|s| {
        let ping = &ping;
        let asked: Vec<_> = list.iter().map(|p| a.check.then(|| s.spawn(move || ping(p)))).collect();
        asked
            .into_iter()
            .map(|t| match t.map(|t| t.join()) {
                Some(Ok(Ok(via))) => (Some(via), None),
                Some(Ok(Err(e))) => (None, Some(format!("{e:#}"))),
                _ => (None, None),
            })
            .collect()
    });
    let now = home.peers()?; // Checking may have found one at a new address.
    let addr = |p: &Peer| now.iter().find(|n| n.key == p.key).and_then(lan::shown_addr);
    let mut out = vec![];
    for (p, (via, why)) in list.iter().zip(found) {
        if a.json {
            out.push(json!({"name": p.name, "ssh": p.ssh, "addr": addr(p), "via": via, "why": why}));
        } else if a.check {
            match (via, why) {
                (Some(v), _) => {
                    let at = if v == "SSH" { p.ssh.clone() } else { addr(p) };
                    println!("{}: reachable over {v} at {}", p.name, at.unwrap_or("an unknown address".into()))
                }
                (_, why) => println!("{}: not reachable ({})", p.name, why.unwrap_or("no answer".into())),
            }
        } else {
            println!("{}", p.name);
        }
    }
    if a.json {
        serve::emit(json!({"event": "peers", "peers": out}));
    }
    Ok(())
}

fn run() -> Result<()> {
    let a = parse(std::env::args().skip(1))?;
    // Asking for help or the version shouldn't leave a settings folder behind.
    match a.words.first().map(String::as_str) {
        None | Some("help") => {
            print!("{HELP}");
            return Ok(());
        }
        Some("version") => {
            println!("fwoop {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }
    let home = Home::open()?;
    match a.words.first().map(String::as_str) {
        Some("pair") => {
            let peer = match (&a.ssh, a.words.get(1)) {
                (Some(host), _) => pair::over_ssh(&home, host, a.ssh_command.as_deref(), !a.json)?,
                (None, Some(code)) => pair::enter(&home, code)?,
                (None, None) => pair::show(&home, |s| match s {
                    Showing::Code { code, seconds } if a.json => {
                        serve::emit(json!({"event": "code", "code": code, "seconds": seconds}))
                    }
                    Showing::Code { code, seconds } => {
                        println!("On the other computer, run:\n\n  fwoop pair {code}\n\nWaiting ({} minutes)...", seconds / 60)
                    }
                    Showing::WrongCode { left } if a.json => serve::emit(json!({"event": "wrong_code", "left": left})),
                    Showing::WrongCode { left } => println!("Someone entered a wrong code. Tries left: {left}"),
                })?,
            };
            if a.json {
                serve::emit(json!({"event": "paired", "name": peer.name}));
            } else {
                println!("Paired with {}.", peer.name);
            }
            serve::tell_app(&home, &Msg::PeersChanged { added: Some(peer.name) });
            Ok(())
        }
        Some("send") => send(&home, &a),
        Some("paste") => paste(&home, &a),
        Some("peers") => peers(&home, &a),
        Some("forget") => {
            let n = a.words.get(1).ok_or_else(|| anyhow!("which computer?"))?;
            if !home.forget(n)? {
                bail!("no computer called \"{n}\"");
            }
            println!("Forgot {n}. Run `fwoop forget` there too, so it forgets this one.");
            serve::tell_app(&home, &Msg::PeersChanged { added: None });
            Ok(())
        }
        Some("name") => {
            if let Some(n) = a.words.get(1) {
                let mut s = home.settings()?;
                s.name = Some(n.clone());
                home.save_settings(&s)?;
            }
            println!("{}", home.name()?);
            Ok(())
        }
        Some("folder") => {
            let dir = match a.words.get(1) {
                Some(d) => home.set_inbox(d.as_ref())?,
                None if a.check => home.inbox()?,
                None => home.chosen_inbox()?,
            };
            if a.json {
                serve::emit(json!({"event": "folder", "path": dir}));
            } else {
                println!("{}", dir.display());
            }
            Ok(())
        }
        Some("replace") => {
            let mut s = home.settings()?;
            if let Some(w) = a.words.get(1) {
                s.replace = match w.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => bail!("choose on or off"),
                };
                home.save_settings(&s)?;
            }
            if a.json {
                serve::emit(json!({"event": "replace", "on": s.replace}));
            } else {
                println!("{}", if s.replace { "on" } else { "off" });
            }
            Ok(())
        }
        Some("serve") => {
            if let (Some(n), None) = (&a.name, home.settings()?.name) {
                let mut s = home.settings()?;
                s.name = Some(n.clone());
                home.save_settings(&s)?;
            }
            serve::run(home, a.app)
        }
        Some("stdio") => serve::stdio(home),
        None => unreachable!("handled above"),
        Some(w) => bail!("unknown command \"{w}\"; try `fwoop help`"),
    }
}

fn main() {
    if let Err(e) = run() {
        if std::env::args().any(|a| a == "--json") {
            serve::emit(json!({"event": "error", "message": format!("{e:#}")}));
        } else {
            eprintln!("fwoop: {e:#}");
        }
        std::process::exit(1);
    }
}
