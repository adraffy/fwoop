mod config;
mod lan;
mod land;
mod pair;
mod secure;
mod serve;
mod ssh;
mod wire;

use anyhow::{anyhow, bail, Result};
use config::{Home, Peer};
use pair::Showing;
use serde_json::json;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Instant;
use wire::{Conn, Msg, Payload};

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
  fwoop serve                      keep running so other computers can reach this one

Options for send and paste:
  --to NAME, --from NAME           which computer (not needed when only one is paired)
  --via lan|ssh                    use only this connection (default: LAN, then SSH)
  --json                           machine-readable output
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
    let (mut c, via) = reach(home, &peer, a.via.as_deref(), !a.json)?;
    wire::send(&mut *c, &Msg::Push)?;
    let sent = wire::send_payload(&mut *c, &payload, &mut serve::ticker(a.json, json!({"event": "progress"})));
    // If the other side gave up (a full disk, say), its reason beats our "connection closed".
    let reply = wire::recv::<Msg>(&mut *c);
    let (sent, names, already) = match (sent, reply) {
        (_, Ok(Msg::Error { msg })) => bail!("{}: {msg}", peer.name),
        (Err(e), _) => return Err(e),
        (Ok(s), Ok(Msg::Done { names, already })) => (s, names, already),
        (_, Err(e)) => return Err(e),
        _ => bail!("unexpected answer"),
    };
    let ms = start.elapsed().as_millis() as u64;
    if a.json {
        serve::emit(json!({"event": "sent", "to": peer.name, "via": via, "files": sent.files,
            "bytes": sent.bytes, "names": names, "already": already, "skipped": sent.skipped, "ms": ms}));
    } else {
        println!("Sent to {} over {via}: {} file(s), {} in {:.1}s", peer.name, sent.files, human(sent.bytes), ms as f64 / 1000.0);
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
    let (mut c, via) = reach(home, &peer, a.via.as_deref(), !a.json)?;
    wire::send(&mut *c, &Msg::Pull)?;
    c.flush()?;
    let got = wire::receive_payload(&mut *c, &dest, home.settings()?.replace, &mut serve::ticker(a.json, json!({"event": "progress"}))).map_err(|e| anyhow!("{}: {e:#}", peer.name))?;
    if a.json {
        serve::emit(json!({"event": "pasted", "from": peer.name, "via": via, "paths": got.paths,
            "text": got.text, "bytes": got.bytes, "already": got.already, "replaced": got.replaced}));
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
    let mut out = vec![];
    for (p, (via, why)) in list.iter().zip(found) {
        if a.json {
            out.push(json!({"name": p.name, "ssh": p.ssh, "via": via, "why": why}));
        } else if a.check {
            match (via, why) {
                (Some(v), _) => println!("{}: reachable over {v}", p.name),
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
    // Asking for help shouldn't leave a settings folder behind.
    if matches!(a.words.first().map(String::as_str), None | Some("help")) {
        print!("{HELP}");
        return Ok(());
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
