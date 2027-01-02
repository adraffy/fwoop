mod config;
mod lan;
mod land;
mod later;
mod pair;
mod receive;
mod secure;
mod send;
mod serve;
mod staging;
mod wire;

use anyhow::{anyhow, bail, Result};
use config::{Home, Peer};
use lan::Route;
use pair::Showing;
use serde_json::json;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use receive::{look, receive, Clip, Target};
use send::{reach, Away, Retry};
use wire::{Lost, Msg, Payload, VERSION};

const HELP: &str = "fwoop: send files, folders and text straight to your other computers

  fwoop pair                       show a code on this computer
  fwoop pair CODE                  enter it on the other one
  fwoop pair CODE --at ADDRESS     when it's on another network: its name or IP address

  fwoop send FILE...               send files or folders
  fwoop send --text [--name FILE]  send typed or piped text as a file
  fwoop send --clipboard           send piped text to the other clipboard
  fwoop send --shell               run typed or piped text in a terminal there, if that computer allows it
  fwoop waiting [cancel ID|all]    list what's waiting for a computer that's away, or don't send it after all
  fwoop paste [FOLDER]             fetch what's on the other computer's clipboard
  fwoop paste --text               print the text on it, or fail if it isn't text
  fwoop paste --file [FOLDER]      fetch it, and save text as a file too
  fwoop peek                       show what's on it, without fetching any files

  fwoop peers [--check]            list paired computers, and whether they answer
  fwoop address NAME [ADDRESS|off] show or set where else to find a computer, besides this network
  fwoop commands NAME [on|off]     whether that computer may run commands on this one, which is off until you turn it on
  fwoop forget NAME                stop trusting a computer
  fwoop name [NEW NAME]            show or change this computer's name
  fwoop folder [FOLDER]            show or change where received files go
  fwoop replace [on|off]           whether a new file replaces one with the same name (it goes to the Trash)
  fwoop version                    show which version this is
  fwoop serve                      keep running so other computers can reach this one

Options for send, paste and peek:
  --to NAME, --from NAME           which computer (not needed when only one is paired)
  --wait                           if it can't be reached, send it once it's back
  --json                           machine-readable output

If the connection drops, a transfer tries to carry on by itself. If it stops, run the same command again.
";

struct Args {
    words: Vec<String>,
    json: bool,
    text: bool,
    file: bool,
    clipboard: bool,
    shell: bool,
    check: bool,
    app: bool,
    wait: bool,
    to: Option<String>,
    name: Option<String>,
    at: Option<String>,
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Args> {
    let mut a = Args {
        words: vec![], json: false, text: false, file: false, clipboard: false, shell: false, check: false, app: false, wait: false,
        to: None, name: None, at: None,
    };
    while let Some(w) = it.next() {
        let mut value = || it.next().ok_or_else(|| anyhow!("{w} needs a value"));
        match w.as_str() {
            "--json" => a.json = true,
            "--text" => a.text = true,
            "--file" => a.file = true,
            "--clipboard" => a.clipboard = true,
            "--shell" => a.shell = true,
            "--check" => a.check = true,
            "--app" => a.app = true,
            "--wait" => a.wait = true,
            "--to" | "--from" => a.to = Some(value()?),
            "--name" => a.name = Some(value()?),
            "--at" => a.at = Some(value()?),
            "--" => a.words.extend(it.by_ref()),
            "-V" | "--version" => a.words.insert(0, "version".into()),
            "-h" | "--help" => a.words.insert(0, "help".into()),
            _ if w.starts_with('-') && w.len() > 1 => bail!("unknown option {w}"),
            _ => a.words.push(w),
        }
    }
    Ok(a)
}

fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000_000 => format!("{:.1} GB", b as f64 / 1e9),
        b if b >= 1_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        b if b >= 1_000 => format!("{} KB", b / 1000),
        1 => "1 byte".into(),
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
    let s = s.trim_matches(|c| c == '.' || c == ' '); // A dot in front would hide it.
    format!("{}.txt", if s.is_empty() { "Note" } else { s })
}

fn stdin_text() -> Result<String> {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s)?;
    let s = serve::without_mark(&s).to_string();
    if s.is_empty() {
        bail!("no text to send");
    }
    Ok(s)
}

/// Shows how a transfer is going, as JSON or in words.
fn teller(json: bool) -> impl FnMut(serde_json::Value) {
    move |v| {
        if json {
            serve::emit(v);
        } else if v["event"] == "waiting" {
            eprintln!("{}. Trying again...", v["why"].as_str().unwrap_or("The connection dropped"));
        }
    }
}

fn send(home: &Home, a: &Args) -> Result<()> {
    if a.wait && a.clipboard {
        bail!("text for the other clipboard can't wait, because by then it could replace something else");
    }
    if a.shell {
        return send_command(home, a);
    }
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
    let out = match send::deliver(home, &peer, &payload, teller(a.json)) {
        Err(e) if e.is::<Away>() && a.wait => return wait_for(home, &peer, &payload, &e, a.json),
        Err(e) if e.is::<Away>() && !a.json && !a.clipboard => bail!("{e:#}. Add --wait to send it once {} is back", peer.name),
        out => out?,
    };
    if a.json {
        serve::emit(out.report(&peer.name));
        return Ok(());
    }
    let sent = out.sent;
    println!("Sent to {} at {}: {} file(s), {} in {:.1}s", peer.name, out.route.at, sent.files, human(sent.bytes), out.ms as f64 / 1000.0);
    if sent.reused > 0 {
        println!("{} of that was already there, so it wasn't sent", human(sent.reused));
    }
    if out.already > 0 {
        println!("{} already there, so not added again", out.already);
    }
    for s in sent.skipped {
        println!("Skipped {} (a link or special file)", s.display());
    }
    Ok(())
}

fn send_command(home: &Home, a: &Args) -> Result<()> {
    if a.wait {
        bail!("a command can't wait, because by then you may not expect it");
    }
    if a.text || a.clipboard || a.words.len() > 1 {
        bail!("--shell takes the command from what's typed or piped, and nothing else");
    }
    let command = stdin_text()?;
    if command.trim().is_empty() {
        bail!("no command to run");
    }
    let peer = home.pick(a.to.as_deref())?;
    let route = send::command(home, &peer, &command)?;
    if a.json {
        serve::emit(json!({"event": "running", "to": peer.name, "via": route.via, "at": route.at}));
    } else {
        println!("Running on {} at {}", peer.name, route.at);
    }
    Ok(())
}

/// Leaves something for the helper to send once the other computer is back.
fn wait_for(home: &Home, peer: &Peer, payload: &Payload, why: &anyhow::Error, json: bool) -> Result<()> {
    let item = later::add(home, peer, payload)?;
    serve::tell_app(home, &Msg::Later);
    if json {
        serve::emit(json!({"event": "later_added", "id": item.id, "to": peer.name, "what": item.label(), "why": format!("{why:#}")}));
    } else {
        let when = if serve::own_app(home).is_ok() { "as soon as it can" } else { "once Fwoop is open here and it can" };
        println!("{why:#}. {} will go {when}.", item.label());
    }
    Ok(())
}

fn waiting(home: &Home, a: &Args) -> Result<()> {
    let words: Vec<&str> = a.words[1..].iter().map(String::as_str).collect();
    match words[..] {
        [] => {
            let items = later::list(home)?;
            if a.json {
                serve::emit(items);
            } else if items["items"].as_array().is_none_or(|i| i.is_empty()) {
                println!("Nothing is waiting.");
            } else {
                for i in items["items"].as_array().into_iter().flatten() {
                    println!("{}  {} for {}", i["id"].as_str().unwrap_or(""), i["what"].as_str().unwrap_or(""), i["to"].as_str().unwrap_or(""));
                }
            }
        }
        ["cancel", which] => {
            let gone = later::cancel(home, which)?;
            if gone.is_empty() && which != "all" {
                bail!("nothing called {which} is waiting");
            }
            serve::tell_app(home, &Msg::Later);
            if a.json {
                serve::emit(json!({"event": "later_cancelled", "items": gone}));
            } else {
                println!("Cancelled {}.", gone.len());
            }
        }
        _ => bail!("try `fwoop waiting` or `fwoop waiting cancel ID`"),
    }
    Ok(())
}

fn paste(home: &Home, a: &Args) -> Result<()> {
    let peer = home.pick(a.to.as_deref())?;
    if a.text && a.file {
        bail!("choose --text to print the text, or --file to save it");
    }
    let dest = match a.words.get(1) {
        Some(_) if a.text => bail!("--text prints the text, so it doesn't take a folder"),
        Some(folder) => PathBuf::from(folder),
        None if a.text => PathBuf::new(), // Nothing gets saved.
        None => std::env::current_dir()?,
    };
    if !a.text && !dest.is_dir() {
        bail!("{} isn't a folder", dest.display());
    }
    let (replace, mut retry) = (home.settings()?.replace, Retry::new(teller(a.json)));
    let (mut got, route) = loop {
        let (mut c, how) = match reach(home, &peer) {
            Ok(c) => c,
            Err(e) if retry.tries > 0 && retry.again(&e) => continue,
            Err(e) => return Err(retry.gave_up(e, &peer.name, "")),
        };
        let expect = (!retry.id.is_empty()).then(|| retry.id.clone());
        let to = Target { home, dest: &dest, replace, expect: expect.as_deref(), text: a.text, unhide: false };
        let got = wire::send(&mut c, &Msg::Pull { v: VERSION, again: expect.clone() })
            .and_then(|_| wire::flush(&mut c))
            .and_then(|_| receive(&mut c, &to, &mut |p| retry.hear(p)));
        match got {
            Ok(got) => break (got, how),
            Err(e) if e.is::<Lost>() && retry.again(&e) => {}
            Err(e) if e.is::<Lost>() && retry.tries > 0 => return Err(retry.gave_up(e, &peer.name, "")),
            Err(e) => bail!("{}: {e:#}", peer.name),
        }
    };
    let mut unsaved = None;
    if let (true, Some(name)) = (a.file, got.text.as_deref().map(note_name)) {
        let to = Target { home, dest: &dest, replace, expect: None, text: false, unhide: false };
        match got.save_text(&to, &name) {
            // The app still has the text, so it can say why and put it on the clipboard instead.
            Err(e) if a.json => unsaved = Some(format!("{e:#}")),
            saved => saved?,
        }
    }
    if a.json {
        serve::emit(json!({"event": "pasted", "from": peer.name, "via": route.via, "at": route.at, "paths": got.paths,
            "text": got.text, "bytes": got.bytes, "reused": got.reused, "already": got.already, "replaced": got.replaced, "why": unsaved}));
    } else if let Some(t) = got.text.filter(|_| !a.file) {
        // Exactly the text, for whatever it's piped to. In a terminal, the prompt that follows needs its own line.
        let mut out = std::io::stdout().lock();
        out.write_all(t.as_bytes())?;
        if out.is_terminal() && !t.ends_with('\n') {
            out.write_all(b"\n")?;
        }
        out.flush()?;
    } else {
        println!("Pasted from {} at {}: {} file(s), {}", peer.name, route.at, got.files, human(got.bytes));
        for p in got.paths {
            println!("  {}", p.display());
        }
    }
    Ok(())
}

/// Shows what `paste` would get. The list always comes before any file, so it stops there.
fn peek(home: &Home, a: &Args) -> Result<()> {
    if a.words.len() > 1 || a.text {
        bail!("peek only shows what's there; try `fwoop paste`");
    }
    let peer = home.pick(a.to.as_deref())?;
    let (mut c, route) = reach(home, &peer)?;
    let clip = wire::send(&mut c, &Msg::Pull { v: VERSION, again: None })
        .and_then(|_| wire::flush(&mut c))
        .and_then(|_| look(&mut c))
        .map_err(|e| anyhow!("{}: {e:#}", peer.name))?;
    let mut said = json!({"event": "clipboard", "from": peer.name, "via": route.via, "at": route.at});
    let mut out = vec![];
    match clip {
        Clip::Text(t) => {
            let (characters, lines) = (t.chars().count(), t.lines().count());
            out.push(format!("Text: {}, {}, {}", count(characters, "character"), count(lines, "line"), human(t.len() as u64)));
            out.extend(t.lines().take(10).map(|l| format!("  {}", plain(l, 100))));
            if lines > 10 {
                out.push(format!("  … and {}", count(lines - 10, "more line")));
            }
            said["kind"] = "text".into();
            said["characters"] = characters.into();
            said["lines"] = lines.into();
            said["bytes"] = t.len().into();
            said["text"] = t.into();
        }
        Clip::Files(all) => {
            // Everything in a folder counts towards the folder, which is listed first.
            let mut tops: Vec<(&str, bool, usize, u64, Option<u64>)> = vec![];
            for i in &all {
                let (top, size) = (i.path.split('/').next().unwrap_or(""), i.size.unwrap_or(0));
                match tops.last_mut().filter(|t| t.0 == top) {
                    Some(t) => (t.2, t.3) = (t.2 + i.size.is_some() as usize, t.3.saturating_add(size)),
                    None => tops.push((top, i.size.is_none(), i.size.is_some() as usize, size, i.mtime)),
                }
            }
            let (files, bytes) = (tops.iter().map(|t| t.2).sum::<usize>(), tops.iter().fold(0u64, |sum, t| sum.saturating_add(t.3)));
            out.push(format!("{}, {}", count(files, "file"), human(bytes)));
            for (name, folder, files, bytes, _) in tops.iter().take(20) {
                let inside = if *folder { format!("/  {},", count(*files, "file")) } else { " ".into() };
                out.push(format!("  {}{inside} {}", plain(name, 100), human(*bytes)));
            }
            if tops.len() > 20 {
                out.push(format!("  … and {} more", tops.len() - 20));
            }
            said["kind"] = "files".into();
            said["files"] = files.into();
            said["bytes"] = bytes.into();
            said["items"] = tops.iter().map(|(name, folder, files, bytes, changed)| json!({"name": name, "folder": folder, "files": files, "bytes": bytes, "modified": changed})).collect();
        }
    }
    if a.json {
        serve::emit(said);
    } else {
        println!("{}", out.join("\n"));
    }
    Ok(())
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// One line that's safe to show in a terminal, where hidden codes in copied text could do things.
fn plain(s: &str, most: usize) -> String {
    let mut out: String = s.chars().take(most).map(|c| if c == '\t' { ' ' } else if c.is_control() { '\u{fffd}' } else { c }).collect();
    if s.chars().nth(most).is_some() {
        out.push('…');
    }
    out
}

fn peers(home: &Home, a: &Args) -> Result<()> {
    let list = home.peers()?;
    if list.is_empty() && !a.json {
        println!("No computers paired yet.");
    }
    let ping = |p: &Peer| lan::ping(home, p).map(|(route, _)| route);
    // All at once, so one that's away doesn't hold up the rest.
    let found: Vec<(Option<Route>, Option<String>)> = std::thread::scope(|s| {
        let ping = &ping;
        let asked: Vec<_> = list.iter().map(|p| a.check.then(|| s.spawn(move || ping(p)))).collect();
        asked
            .into_iter()
            .map(|t| match t.map(|t| t.join()) {
                Some(Ok(Ok(route))) => (Some(route), None),
                Some(Ok(Err(e))) => (None, Some(format!("{e:#}"))),
                _ => (None, None),
            })
            .collect()
    });
    if a.check && !home.later().is_empty() {
        serve::tell_app(home, &Msg::Later); // Someone wants to know who's there, so it's a good time to try.
    }
    let now = home.peers()?; // Checking may have found one at a new address.
    let mut out = vec![];
    for (p, (route, why)) in list.iter().zip(found) {
        if a.json {
            let p = now.iter().find(|n| n.key == p.key).unwrap_or(p);
            let (via, at) = route.map(|r| (r.via, r.at)).unzip();
            out.push(json!({"name": p.name, "host": p.host, "address": p.address, "commands": p.commands, "via": via, "at": at, "why": why,
                "addr": p.last_addr.as_deref().map(lan::short)}));
        } else if a.check {
            match (route, why) {
                (Some(r), _) if r.via == "LAN" => println!("{}: reachable on this network at {}", p.name, r.at),
                (Some(r), _) => println!("{}: reachable at {}", p.name, r.at),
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

fn on_or_off(w: &str) -> Result<bool> {
    match w {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => bail!("choose on or off"),
    }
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
            let peer = match a.words.get(1) {
                Some(code) => pair::enter(&home, code, a.at.as_deref())?,
                None if a.at.is_some() => bail!("--at goes with the code that's showing on the other computer"),
                None => pair::show(&home, |s| match s {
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
            serve::tell_app(&home, &Msg::PeersChanged { added: Some(peer.name.clone()) });
            if !a.json {
                let _ = lan::ping(&home, &peer); // So the other one knows the way back. The app does this by itself.
            }
            Ok(())
        }
        Some("send") => send(&home, &a),
        Some("paste") => paste(&home, &a),
        Some("peek") => peek(&home, &a),
        Some("waiting") => waiting(&home, &a),
        Some("peers") => peers(&home, &a),
        Some("address") => {
            let mut peer = home.pick(Some(a.words.get(1).ok_or_else(|| anyhow!("which computer?"))?))?;
            let mut why = None;
            if let Some(w) = a.words.get(2) {
                let new = if w == "off" { None } else { Some(lan::clean_address(w)?) };
                home.update_peer(&peer.key, |p| p.address = new.clone())?;
                peer.address = new;
                serve::tell_app(&home, &Msg::PeersChanged { added: None });
                // Saved either way, since the other computer may just be asleep.
                why = peer.address.as_ref().and_then(|at| lan::connect_to(&home, &peer, at).err()).map(|e| format!("{e:#}"));
            }
            if a.json {
                serve::emit(json!({"event": "address", "name": peer.name, "address": peer.address, "why": why}));
            } else {
                println!("{}", peer.address.as_deref().unwrap_or("no address; it's only looked for on this network"));
                if let Some(why) = why {
                    println!("Saved, but it doesn't work right now: {why}");
                }
            }
            Ok(())
        }
        Some("commands") => {
            let mut peer = home.pick(Some(a.words.get(1).ok_or_else(|| anyhow!("which computer?"))?))?;
            if let Some(w) = a.words.get(2) {
                peer.commands = on_or_off(w)?;
                home.update_peer(&peer.key, |p| p.commands = peer.commands)?;
                serve::tell_app(&home, &Msg::PeersChanged { added: None });
            }
            if a.json {
                serve::emit(json!({"event": "commands", "name": peer.name, "on": peer.commands}));
            } else {
                println!("{}", if peer.commands { "on" } else { "off" });
            }
            Ok(())
        }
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
                s.replace = on_or_off(w)?;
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
