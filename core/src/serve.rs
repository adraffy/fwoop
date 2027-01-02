//! The part that stays running. With `--app` it speaks JSON lines to the native app,
//! which owns everything tied to one system: the clipboard, hotkeys and windows.
use crate::config::Home;
use crate::receive::{receive, Received, Target};
use crate::wire::{self, Conn, Lost, Msg, Payload, Progress, VERSION};
use crate::{lan, secure};
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_CONNECTIONS: usize = 32;

/// The app's answer to "what's on the clipboard?" or "please run this".
#[derive(Deserialize, Default)]
struct Clip {
    id: u64,
    #[serde(default)]
    files: Vec<PathBuf>,
    text: Option<String>,
    /// Why the app couldn't do it, in words for the person asking.
    problem: Option<String>,
}

pub struct App {
    attached: bool,
    waiting: Mutex<HashMap<u64, mpsc::Sender<Clip>>>,
    /// What's arriving, by transfer: the app's number for it, and how many connections it has taken so far.
    arriving: Mutex<HashMap<String, (u64, u64)>>,
    /// What each computer was in the middle of pasting, so it can carry on without asking for the clipboard again.
    pasting: Mutex<HashMap<(String, String), (Instant, Vec<PathBuf>)>>,
    /// Where to pass on someone with a pairing code, while one is showing.
    code: Mutex<Option<u16>>,
    next: AtomicU64,
    pub later: crate::later::Queue,
}

pub fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

pub const OFTEN: Duration = Duration::from_millis(200);
/// How long an interrupted paste can carry on with what it was given.
const REMEMBER: Duration = Duration::from_secs(300);

/// How long to keep trying to reconnect while nothing gets through. FWOOP_RETRY_SECONDS makes it shorter, for tests.
pub fn patience() -> Duration {
    let sooner = std::env::var("FWOOP_RETRY_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    Duration::from_secs(sooner.min(120))
}

/// Something on its way here, as the app sees it. It stays one thing, however many connections it takes.
struct Arrival<'a> {
    app: &'a Arc<App>,
    from: &'a str,
    transfer: String,
    now: Option<(u64, u64)>,
    last: Instant,
}

impl Arrival<'_> {
    fn hear(&mut self, p: Progress) {
        if self.now.is_none() {
            self.transfer = p.id.to_string();
            let fresh = || (self.app.next.fetch_add(1, Ordering::Relaxed), 0);
            self.now = Some(if p.id.is_empty() { fresh() } else {
                let mut all = self.app.arriving.lock().unwrap();
                let a = all.entry(p.id.to_string()).or_insert_with(fresh);
                a.1 += 1;
                *a
            });
        }
        if self.app.attached && !p.checking && self.last.elapsed() > OFTEN {
            let id = self.now.unwrap().0;
            emit(json!({"event": "receiving", "id": id, "from": self.from, "bytes": p.bytes, "total": p.total, "name": p.name}));
            self.last = Instant::now();
        }
    }

    fn end(self, got: &Result<Received>) {
        let Some((id, round)) = self.now else { return };
        let Err(e) = got else { return self.app.arrived(&self.transfer, id, round, self.from, None) };
        let problem = format!("{e:#}");
        let Some(lost) = e.downcast_ref::<Lost>().filter(|_| !self.transfer.is_empty()) else {
            return self.app.arrived(&self.transfer, id, round, self.from, Some(problem));
        };
        // The other computer keeps trying for a while, so this isn't a failure yet.
        if self.app.arriving.lock().unwrap().get(&self.transfer) != Some(&(id, round)) {
            return;
        }
        self.app.say(json!({"event": "receiving_paused", "id": id, "from": self.from}));
        let problem = if lost.kept { "the connection dropped. Send it again to carry on from there".into() } else { problem };
        let (app, from) = (self.app.clone(), self.from.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(patience() + patience().min(Duration::from_secs(30)));
            app.arrived(&self.transfer, id, round, &from, Some(problem));
        });
    }
}

impl App {
    pub fn say(&self, v: Value) {
        if self.attached {
            emit(v);
        } else {
            eprintln!("{v}");
        }
    }

    /// Tells the app what's waiting for computers that are away.
    pub fn show_later(&self, home: &Home) {
        if let Ok(v) = crate::later::list(home) {
            self.say(v);
        }
    }

    /// Something finished arriving, or won't. Says nothing if a newer connection is carrying on with it.
    fn arrived(&self, transfer: &str, id: u64, round: u64, from: &str, problem: Option<String>) {
        if !transfer.is_empty() {
            let mut all = self.arriving.lock().unwrap();
            if all.get(transfer) != Some(&(id, round)) {
                return;
            }
            all.remove(transfer);
        }
        self.say(json!({"event": "receiving_ended", "id": id, "from": from, "problem": problem}));
    }

    /// What a computer was pasting when its connection dropped.
    fn was_pasting(&self, key: &str, transfer: &str) -> Option<Vec<PathBuf>> {
        let all = self.pasting.lock().unwrap();
        all.get(&(key.into(), transfer.into())).filter(|(t, _)| t.elapsed() < REMEMBER).map(|(_, paths)| paths.clone())
    }

    /// Asks the app for something, and waits for its answer. None if it takes too long.
    fn ask(&self, mut question: Value) -> Result<Option<Clip>> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.waiting.lock().unwrap().insert(id, tx);
        question["id"] = id.into();
        emit(question);
        let got = rx.recv_timeout(Duration::from_secs(30));
        self.waiting.lock().unwrap().remove(&id);
        match got {
            Ok(Clip { problem: Some(p), .. }) => bail!("{p}"),
            got => Ok(got.ok()),
        }
    }

    fn clipboard(&self, from: &str) -> Result<Payload> {
        if !self.attached {
            bail!("the Fwoop app isn't running there, so its clipboard can't be read");
        }
        let got = self.ask(json!({"event": "clipboard_wanted", "from": from}))?;
        match got.ok_or_else(|| anyhow!("the app there didn't answer; it may be waiting for permission to read the clipboard"))? {
            c if !c.files.is_empty() => Ok(Payload::Files(c.files)),
            Clip { text: Some(t), .. } if !t.is_empty() => Ok(Payload::Text(t)),
            _ => bail!("nothing to paste: the clipboard there is empty"),
        }
    }
}

/// Has the app run a command from another computer in a terminal, if that computer may do that. `allowed` comes from
/// the paired list as it is now, so turning it off counts at once.
fn run_command(app: &App, from: &str, allowed: bool, command: &str) -> Result<()> {
    if !allowed {
        app.say(json!({"event": "command_refused", "from": from}));
        bail!("not allowed yet. Turn on Allow Shell Commands in its Fwoop menu");
    }
    if !app.attached {
        bail!("the Fwoop app isn't running there, so it can't open a terminal");
    }
    if command.trim().is_empty() || command.contains('\0') || command.len() > wire::MAX_COMMAND {
        bail!("that isn't a command");
    }
    let got = app.ask(json!({"event": "command", "from": from, "command": command}))?;
    got.map(|_| ()).ok_or_else(|| anyhow!("the app there didn't answer, so it may or may not have run"))
}

pub fn run(home: Home, attached: bool) -> Result<()> {
    let id = home.identity()?;
    let port = std::env::var("FWOOP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(lan::PORT);
    let listener = lan::listen(port)?;
    let port = listener.local_addr()?.port();
    std::fs::write(home.dir.join("port"), port.to_string())?;
    let app = Arc::new(App { attached, waiting: Default::default(), arriving: Default::default(), pasting: Default::default(), code: Default::default(), next: AtomicU64::new(1), later: Default::default() });

    // Versions up to 0.1.2 left a link here for SSH logins.
    let link = home.dir.join("fwoop");
    if link.is_symlink() {
        let _ = std::fs::remove_file(link);
    }
    // Clears out what's left of transfers nobody carried on with, now and a few times a day.
    let h = home.clone();
    std::thread::spawn(move || loop {
        crate::staging::sweep(&h);
        std::thread::sleep(Duration::from_secs(6 * 3600));
    });
    let (h, key) = (home.clone(), id.public.clone());
    std::thread::spawn(move || {
        if let Err(e) = lan::answer_searches(lan::Answer::Peers { home: h, my_key: key }, port, || false) {
            emit(json!({"event": "problem", "message": format!("other computers can't find this one: {e}")}));
        }
    });
    if attached {
        let app = app.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(|l| l.ok()) {
                let line = without_mark(&line);
                if let Ok(c) = serde_json::from_str::<Clip>(&line) {
                    if let Some(tx) = app.waiting.lock().unwrap().remove(&c.id) {
                        let _ = tx.send(c);
                    }
                }
            }
            std::process::exit(0); // The app quit, so there's nobody left to work for.
        });
    }
    app.say(json!({"event": "ready", "name": home.name()?, "port": port}));
    app.show_later(&home);
    let (h, a) = (home.clone(), app.clone());
    std::thread::spawn(move || crate::later::run(&h, &a));

    let open = Arc::new(AtomicUsize::new(0));
    for tcp in listener.incoming().flatten() {
        if open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
            continue;
        }
        open.fetch_add(1, Ordering::Relaxed);
        let (home, app, id, open) = (home.clone(), app.clone(), id.clone(), open.clone());
        std::thread::spawn(move || {
            let _ = serve_one(tcp, &home, &app, &id);
            open.fetch_sub(1, Ordering::Relaxed);
        });
    }
    Ok(())
}

/// Joins a caller who has a code to the program that's showing one, which does the checking and counts wrong tries.
/// That way everything arrives at one port, so pairing works wherever the rest does.
fn pass_on(from: TcpStream, port: u16) -> Result<()> {
    let to = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(500))?;
    for t in [&from, &to] {
        t.set_read_timeout(Some(Duration::from_secs(10)))?;
        t.set_write_timeout(Some(Duration::from_secs(10)))?;
    }
    let carry = |mut a: TcpStream, mut b: TcpStream| {
        let _ = std::io::copy(&mut a, &mut b);
        let _ = b.shutdown(std::net::Shutdown::Write);
    };
    let (a, b) = (from.try_clone()?, to.try_clone()?);
    let other = std::thread::spawn(move || carry(a, b));
    carry(to, from);
    let _ = other.join();
    Ok(())
}

fn serve_one(tcp: TcpStream, home: &Home, app: &Arc<App>, id: &crate::config::Identity) -> Result<()> {
    if secure::has_code(&tcp)? {
        let port = *app.code.lock().unwrap();
        let Some(port) = port else {
            // No code is showing, so there's no answer. Reading it first ends the call just as for any stranger.
            let _ = std::io::copy(&mut std::io::Read::take(&tcp, 50), &mut std::io::sink());
            return Ok(());
        };
        return pass_on(tcp, port);
    }
    let ip = tcp.peer_addr()?.ip();
    let peers = home.peers()?;
    let known = |k: &str| k == id.public || peers.iter().any(|p| p.key == k);
    let (mut c, key) = secure::accept(tcp, &id.private, known)?;
    let me = key == id.public;
    let from = peers.iter().find(|p| p.key == key).map_or(String::new(), |p| p.name.clone());
    let first = wire::recv(&mut c)?;
    if let Msg::Showing { port } = first {
        if me {
            *app.code.lock().unwrap() = Some(port);
            while wire::recv::<Msg>(&mut c).is_ok() {} // Until the code is used, runs out or is closed.
            app.code.lock().unwrap().take_if(|p| *p == port);
        }
        return Ok(());
    }
    if let (Msg::Ping { host, port: Some(port) }, false) = (&first, me) {
        let (at, host) = (std::net::SocketAddr::new(ip, *port).to_string(), host.as_deref().and_then(crate::config::local_name));
        let new = home.update_peer(&key, |p| {
            p.seen = Some(at.clone());
            p.host = host.clone().or(p.host.take());
        })?;
        if new && peers.iter().any(|p| p.key == key && p.seen.is_none()) {
            app.say(json!({"event": "peers", "added": null})); // Now there may be a way back.
        }
    }
    if me {
        match &first {
            Msg::PeersChanged { added } => app.say(json!({"event": "peers", "added": added})),
            Msg::Later => {}
            _ => return answer(&mut c, first, home, (&from, &key), &id.public, app),
        }
        app.show_later(home); // Forgetting a computer also forgets what was waiting for it.
        app.later.nudge();
        return Ok(());
    }
    if home.later().iter().any(|l| l.to == key) {
        app.later.nudge(); // It's awake.
    }
    answer(&mut c, first, home, (&from, &key), &id.public, app)
}

fn answer(c: &mut (impl Conn + ?Sized), first: Msg, home: &Home, (from, key): (&str, &str), me: &str, app: &Arc<App>) -> Result<()> {
    let result = (|| -> Result<()> {
        match first {
            Msg::Ping { .. } => wire::send(c, &Msg::Pong { name: home.name()?, v: VERSION, host: crate::config::host() }),
            Msg::Push { .. } => {
                let mut arrival = Arrival { app, from, transfer: String::new(), now: None, last: Instant::now() };
                let dest = home.inbox()?;
                let unhide = crate::config::is_user_home(&dest);
                let to = Target { home, dest: &dest, replace: home.settings()?.replace, expect: None, text: false, unhide };
                let got = receive(c, &to, &mut |p| arrival.hear(p));
                arrival.end(&got);
                let got = got?;
                if let Some(text) = &got.text {
                    if !app.attached {
                        bail!("the Fwoop app isn't running there, so its clipboard can't be set");
                    }
                    app.say(json!({"event": "text", "from": from, "text": text}));
                }
                if !got.paths.is_empty() {
                    app.say(json!({"event": "received", "from": from, "paths": got.paths,
                        "already": got.already, "replaced": got.replaced}));
                }
                wire::send(c, &Msg::Done { names: names(&got.paths), already: got.already })
            }
            Msg::Pull { v, again } => {
                let p = match again.and_then(|id| app.was_pasting(key, &id)) {
                    Some(paths) => Payload::Files(paths),
                    None => app.clipboard(from)?,
                };
                let mut remember = None;
                if let (Payload::Files(paths), true) = (&p, v >= 2) {
                    let this = (key.to_string(), wire::transfer_id(me, paths)?);
                    let mut all = app.pasting.lock().unwrap();
                    all.retain(|_, (t, _)| t.elapsed() < REMEMBER);
                    all.insert(this.clone(), (Instant::now(), paths.clone()));
                    remember = Some(this);
                }
                let out = wire::send_payload(c, &p, v, me, &mut |_| {});
                if let Some(this) = remember {
                    let mut all = app.pasting.lock().unwrap();
                    if !matches!(&out, Err(e) if e.is::<Lost>()) {
                        all.remove(&this);
                    } else if let Some(t) = all.get_mut(&this) {
                        t.0 = Instant::now();
                    }
                }
                out.map(|_| ())
            }
            Msg::Run { command } => {
                let allowed = home.peers()?.iter().any(|p| p.key == key && p.commands);
                run_command(app, from, allowed, &command)?;
                wire::send(c, &Msg::Done { names: vec![], already: 0 })
            }
            _ => bail!("unexpected request"),
        }
    })();
    refuse(c, &result);
    c.flush()?;
    result
}

/// Windows programs often start what they pipe with an invisible mark that says which encoding it's in.
pub fn without_mark(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

/// Tells the other computer what went wrong here. Not when it's the connection, which should just end: after an
/// answer, the other side wouldn't try again.
fn refuse(c: &mut (impl Conn + ?Sized), result: &Result<()>) {
    if let Some(e) = result.as_ref().err().filter(|e| !e.is::<Lost>()) {
        let _ = wire::send(c, &Msg::Error { msg: format!("{e:#}") });
    }
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).collect()
}

/// Reaches the copy of Fwoop already running on this computer, as this same user.
pub fn own_app(home: &Home) -> Result<secure::Secure> {
    let id = home.identity()?;
    let port = home.port().ok_or_else(|| anyhow!("Fwoop isn't running"))?;
    let a = (Ipv4Addr::LOCALHOST, port).into();
    secure::dial(TcpStream::connect_timeout(&a, Duration::from_millis(500))?, &id.private, &id.public)
}

/// Lets the app know about something done outside it. If it isn't running, it finds out when it starts.
pub fn tell_app(home: &Home, m: &Msg) {
    if let Ok(mut app) = own_app(home) {
        let _ = wire::send(&mut app, m).and_then(|_| wire::flush(&mut app));
    }
}
