//! The part that stays running. With `--app` it speaks JSON lines to the native app,
//! which owns everything tied to one system: the clipboard, hotkeys and windows.
use crate::config::{Home, Peer};
use crate::wire::{self, Conn, Msg, Payload, Progress};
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
    next: AtomicU64,
}

pub fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

/// Reports progress to the app a few times a second. Quick transfers finish before the first report.
pub fn ticker(on: bool, about: Value) -> impl FnMut(Progress) {
    let mut last = Instant::now();
    move |p| {
        if on && last.elapsed().as_millis() > 200 {
            let mut e = about.clone();
            (e["bytes"], e["total"], e["name"]) = (p.bytes.into(), p.total.into(), p.name.into());
            emit(e);
            last = Instant::now();
        }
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
    let app = Arc::new(App { attached, waiting: Default::default(), next: AtomicU64::new(1) });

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

fn serve_one(tcp: TcpStream, home: &Home, app: &App, id: &crate::config::Identity) -> Result<()> {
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
    answer(&mut c, first, home, &from, app)
}

fn answer(c: &mut (impl Conn + ?Sized), first: Msg, home: &Home, from: &str, app: &App) -> Result<()> {
    let result = (|| -> Result<()> {
        match first {
            Msg::Ping => wire::send(c, &Msg::Pong { name: home.name()? }),
            Msg::Push => {
                let id = app.next.fetch_add(1, Ordering::Relaxed);
                let mut tick = ticker(app.attached, json!({"event": "receiving", "id": id, "from": from}));
                let got = wire::receive_payload(c, &home.inbox()?, home.settings()?.replace, &mut tick);
                if app.attached {
                    let problem = got.as_ref().err().map(|e| format!("{e:#}"));
                    emit(json!({"event": "receiving_ended", "id": id, "from": from, "problem": problem}));
                }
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
            Msg::Pull => {
                let p = app.clipboard(from)?;
                wire::send_payload(c, &p, &mut |_| {}).map(|_| ())
            }
            _ => bail!("unexpected request"),
        }
    })();
    if let Err(e) = &result {
        let _ = wire::send(c, &Msg::Error { msg: format!("{e:#}") });
    }
    c.flush()?;
    result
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
            Msg::Ping => wire::send(&mut c, &Msg::Pong { name: home.name()? }),
            Msg::Pair { name, key, secret } => {
                let me = home.identity()?.public;
                if key != me {
                    home.save_peer(Peer { name, key, secret, last_addr: None, ssh: None, ssh_command: None })?;
                }
                wire::send(&mut c, &Msg::Paired { name: home.name()?, key: me })
            }
            Msg::Push => {
                let got = wire::receive_payload(&mut c, &home.inbox()?, home.settings()?.replace, &mut |_| {})?;
                if let Some(t) = got.text {
                    let no_app = |_| anyhow!("the Fwoop app isn't running there, so its clipboard can't be set");
                    let mut app = own_app(&home).map_err(no_app)?;
                    wire::send(&mut app, &Msg::Push)?;
                    wire::send_payload(&mut app, &Payload::Text(t), &mut |_| {})?;
                    if let Msg::Error { msg } = wire::recv(&mut app)? {
                        bail!("{msg}");
                    }
                }
                if !got.paths.is_empty() {
                    if let Ok(mut app) = own_app(&home) {
                        let (paths, already, replaced) = (got.paths.clone(), got.already, got.replaced);
                        let _ = wire::send(&mut app, &Msg::Landed { from: "SSH".into(), paths, already, replaced });
                        let _ = app.flush();
                    }
                }
                wire::send(&mut c, &Msg::Done { names: names(&got.paths), already: got.already })
            }
            Msg::Pull => {
                // Only the app can see the clipboard, so pass its answer straight through.
                let no_app = |_| anyhow!("the Fwoop app isn't running there, so its clipboard can't be read");
                let mut app = own_app(&home).map_err(no_app)?;
                wire::send(&mut app, &Msg::Pull)?;
                app.flush()?;
                match std::io::copy(&mut app, &mut c) {
                    // The app closes its side when it has finished.
                    Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => Err(e.into()),
                    _ => Ok(()),
                }
            }
            _ => bail!("unexpected request"),
        }
    })();
    if let Err(e) = &result {
        let _ = wire::send(&mut c, &Msg::Error { msg: format!("{e:#}") });
    }
    c.flush()?;
    Ok(())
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
