//! The part that stays running. With `--app` it speaks JSON lines to the native app,
//! which owns everything tied to one system: the clipboard, hotkeys and windows.
use crate::config::{Home, Peer};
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

/// The app's answer to "what's on the clipboard?"
#[derive(Deserialize, Default)]
struct Clip {
    id: u64,
    #[serde(default)]
    files: Vec<PathBuf>,
    text: Option<String>,
    /// Why the app couldn't read the clipboard, in words for the person asking.
    problem: Option<String>,
}

pub struct App {
    attached: bool,
    waiting: Mutex<HashMap<u64, mpsc::Sender<Clip>>>,
    /// What's arriving, by transfer: the app's number for it, and how many connections it has taken so far.
    arriving: Mutex<HashMap<String, (u64, u64)>>,
    /// What each computer was in the middle of pasting, so it can carry on without asking for the clipboard again.
    pasting: Mutex<HashMap<(String, String), (Instant, Vec<PathBuf>)>>,
    next: AtomicU64,
}

pub fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

const OFTEN: Duration = Duration::from_millis(200);
/// How long an interrupted paste can carry on with what it was given.
const REMEMBER: Duration = Duration::from_secs(300);

/// How long to keep trying to reconnect while nothing gets through. FWOOP_RETRY_SECONDS makes it shorter, for tests.
pub fn patience() -> Duration {
    let sooner = std::env::var("FWOOP_RETRY_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    Duration::from_secs(sooner.min(120))
}

/// Reports progress to the app a few times a second. Quick transfers finish before the first report.
pub fn ticker(on: bool) -> impl FnMut(Progress) {
    let mut last = Instant::now();
    move |p| {
        if on && p.checking {
            emit(json!({"event": "checking"}));
        } else if on && last.elapsed() > OFTEN {
            emit(json!({"event": "progress", "bytes": p.bytes, "total": p.total, "name": p.name}));
            last = Instant::now();
        }
    }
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
    fn say(&self, v: Value) {
        if self.attached {
            emit(v);
        } else {
            eprintln!("{v}");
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

    fn clipboard(&self, from: &str) -> Result<Payload> {
        if !self.attached {
            bail!("the Fwoop app isn't running there, so its clipboard can't be read");
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.waiting.lock().unwrap().insert(id, tx);
        emit(json!({"event": "clipboard_wanted", "id": id, "from": from}));
        let got = rx.recv_timeout(Duration::from_secs(30));
        self.waiting.lock().unwrap().remove(&id);
        match got.map_err(|_| anyhow!("the app there didn't answer; it may be waiting for permission to read the clipboard"))? {
            Clip { problem: Some(p), .. } => bail!("{p}"),
            c if !c.files.is_empty() => Ok(Payload::Files(c.files)),
            Clip { text: Some(t), .. } if !t.is_empty() => Ok(Payload::Text(t)),
            _ => bail!("nothing to paste: the clipboard there is empty"),
        }
    }
}

pub fn run(home: Home, attached: bool) -> Result<()> {
    let id = home.identity()?;
    let port = std::env::var("FWOOP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(lan::PORT);
    let listener = lan::listen(port)?;
    let port = listener.local_addr()?.port();
    std::fs::write(home.dir.join("port"), port.to_string())?;
    let app = Arc::new(App { attached, waiting: Default::default(), arriving: Default::default(), pasting: Default::default(), next: AtomicU64::new(1) });

    #[cfg(unix)]
    let _ = home.leave_link();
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

fn serve_one(tcp: TcpStream, home: &Home, app: &Arc<App>, id: &crate::config::Identity) -> Result<()> {
    let peers = home.peers()?;
    let known = |k: &str| k == id.public || peers.iter().any(|p| p.key == k);
    let (mut c, key) = secure::accept(tcp, &id.private, known)?;
    let me = key == id.public;
    let from = peers.iter().find(|p| p.key == key).map_or("SSH".to_string(), |p| p.name.clone());
    let first = wire::recv(&mut c)?;
    if let Msg::Landed { from, paths, already, replaced } = &first {
        if me {
            app.say(json!({"event": "received", "from": from, "paths": paths, "already": already, "replaced": replaced}));
        }
        return Ok(());
    }
    if let Msg::PeersChanged { added } = &first {
        if me {
            app.say(json!({"event": "peers", "added": added}));
        }
        return Ok(());
    }
    answer(&mut c, first, home, (&from, &key), &id.public, app)
}

fn answer(c: &mut (impl Conn + ?Sized), first: Msg, home: &Home, (from, key): (&str, &str), me: &str, app: &Arc<App>) -> Result<()> {
    let result = (|| -> Result<()> {
        match first {
            Msg::Ping => wire::send(c, &Msg::Pong { name: home.name()?, v: VERSION }),
            Msg::Push { .. } => {
                let mut arrival = Arrival { app, from, transfer: String::new(), now: None, last: Instant::now() };
                let to = Target { home, dest: &home.inbox()?, replace: home.settings()?.replace, expect: None };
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
            _ => bail!("unexpected request"),
        }
    })();
    refuse(c, &result);
    c.flush()?;
    result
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
fn own_app(home: &Home) -> Result<secure::Secure> {
    let id = home.identity()?;
    let port: u16 = std::fs::read_to_string(home.dir.join("port"))?.trim().parse()?;
    let a = (Ipv4Addr::LOCALHOST, port).into();
    secure::dial(TcpStream::connect_timeout(&a, Duration::from_millis(500))?, &id.private, &id.public)
}

/// Lets the app know about something done outside it. If it isn't running, it finds out when it starts.
pub fn tell_app(home: &Home, m: &Msg) {
    if let Ok(mut app) = own_app(home) {
        let _ = wire::send(&mut app, m).and_then(|_| wire::flush(&mut app));
    }
}

struct Pipe;
impl std::io::Read for Pipe {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        std::io::stdin().lock().read(b)
    }
}
impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        std::io::stdout().lock().write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().lock().flush()
    }
}

/// The far end of an SSH connection. Handles one request, then exits.
pub fn stdio(home: Home) -> Result<()> {
    let mut c = std::io::BufWriter::new(Pipe);
    c.write_all(crate::ssh::HELLO)?;
    c.flush()?;
    let mut c = Both(std::io::BufReader::with_capacity(256 << 10, Pipe), c);
    let result = (|| -> Result<()> {
        match wire::recv(&mut c)? {
            Msg::Ping => wire::send(&mut c, &Msg::Pong { name: home.name()?, v: VERSION }),
            Msg::Pair { name, key, secret } => {
                let me = home.identity()?.public;
                let mut added = None;
                if key != me {
                    let new = Peer { name, key, secret, last_addr: None, ssh: None, ssh_command: None };
                    added = Some(home.save_peer(new)?.name);
                }
                wire::send(&mut c, &Msg::Paired { name: home.name()?, key: me })?;
                wire::flush(&mut c)?;
                if added.is_some() {
                    tell_app(&home, &Msg::PeersChanged { added });
                }
                Ok(())
            }
            Msg::Push { .. } => {
                let to = Target { home: &home, dest: &home.inbox()?, replace: home.settings()?.replace, expect: None };
                let got = receive(&mut c, &to, &mut |_| {})?;
                if let Some(t) = got.text {
                    let no_app = |_| anyhow!("the Fwoop app isn't running there, so its clipboard can't be set");
                    let mut app = own_app(&home).map_err(no_app)?;
                    wire::send(&mut app, &Msg::Push { v: VERSION })?;
                    wire::send_payload(&mut app, &Payload::Text(t), VERSION, "", &mut |_| {})?;
                    if let Msg::Error { msg } = wire::recv(&mut app)? {
                        bail!("{msg}");
                    }
                }
                if !got.paths.is_empty() {
                    let (paths, already, replaced) = (got.paths.clone(), got.already, got.replaced);
                    tell_app(&home, &Msg::Landed { from: "SSH".into(), paths, already, replaced });
                }
                wire::send(&mut c, &Msg::Done { names: names(&got.paths), already: got.already })
            }
            Msg::Pull { v, again } => {
                // Only the app can see the clipboard, so pass its answer straight through.
                let no_app = |_| anyhow!("the Fwoop app isn't running there, so its clipboard can't be read");
                let mut app = own_app(&home).map_err(no_app)?;
                wire::send(&mut app, &Msg::Pull { v, again })?;
                app.flush()?;
                pass_list(&mut app, &mut c)?;
                match std::io::copy(&mut app, &mut c) {
                    // The app closes its side when it has finished.
                    Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => wire::net(Err(e), wire::DROPPED),
                    _ => Ok(()),
                }
            }
            _ => bail!("unexpected request"),
        }
    })();
    refuse(&mut c, &result);
    c.flush()?;
    Ok(())
}

/// Carries the start of a paste between the app and the other computer: the list one way, and what's there already
/// the other. A text, or an older copy, has no list. After this, everything goes one way.
fn pass_list(app: &mut secure::Secure, c: &mut (impl Conn + ?Sized)) -> Result<()> {
    loop {
        let m = wire::recv(app)?;
        wire::send(c, &m)?;
        match m {
            Msg::List { more: true, .. } | Msg::Working => {}
            Msg::List { .. } => break,
            _ => return Ok(()),
        }
    }
    wire::flush(c)?;
    loop {
        let m = wire::recv(c)?;
        wire::send(app, &m)?;
        wire::flush(app)?;
        if !matches!(m, Msg::Have { more: true, .. } | Msg::Working) {
            return Ok(());
        }
    }
}

struct Both<R, W>(R, W);
impl<R: std::io::Read, W> std::io::Read for Both<R, W> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(b)
    }
}
impl<R, W: Write> Write for Both<R, W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.1.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.1.flush()
    }
}
