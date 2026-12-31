//! Gets something to another computer, carrying on across dropped connections.
use crate::config::{Home, Peer};
use crate::lan::{self, Route};
use crate::receive::KEEP_FROM;
use crate::secure::Secure;
use crate::serve;
use crate::wire::{self, Conn, Lost, Msg, Payload, Progress, Refused, Sent, MAX_COMMAND, VERSION};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// It can't be reached now, or the connection was lost for good. Doing the same again later may work, and never
/// sends anything twice.
#[derive(Debug)]
pub struct Away(String);
impl std::fmt::Display for Away {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Away {}

pub fn reach(home: &Home, peer: &Peer) -> Result<(Secure, Route)> {
    lan::connect(home, peer).map_err(|e| Away(format!("can't reach {}: {e:#}", peer.name)).into())
}

/// Follows a transfer across connections, and decides whether to try once more after one drops.
pub struct Retry<T: FnMut(Value)> {
    tell: T,
    told: Instant,
    /// When something last got further than before.
    moved: Instant,
    best: u64,
    total: u64,
    pub id: String,
    /// The other side has answered the list, so it isn't too old for one.
    answered: bool,
    pub tries: u32,
}

impl<T: FnMut(Value)> Retry<T> {
    /// `tell` hears how it's going.
    pub fn new(tell: T) -> Retry<T> {
        Retry { tell, told: Instant::now(), moved: Instant::now(), best: 0, total: 0, id: String::new(), answered: false, tries: 0 }
    }

    pub fn hear(&mut self, p: Progress) {
        self.total = p.total;
        self.id = p.id.to_string();
        self.answered |= !p.checking;
        if p.bytes > self.best {
            self.best = p.bytes;
            self.moved = Instant::now();
        }
        // A few times a second is enough. Quick transfers finish before the first report.
        if p.checking {
            (self.tell)(json!({"event": "checking"}));
        } else if self.told.elapsed() > serve::OFTEN {
            (self.tell)(json!({"event": "progress", "bytes": p.bytes, "total": p.total, "name": p.name}));
            self.told = Instant::now();
        }
    }

    /// Waits a moment and says yes, unless nothing has got through for too long. Only a transfer with a list
    /// can carry on without sending something twice.
    pub fn again(&mut self, e: &anyhow::Error) -> bool {
        if self.id.is_empty() || self.moved.elapsed() > serve::patience() {
            return false;
        }
        (self.tell)(json!({"event": "waiting", "why": format!("{e:#}")}));
        std::thread::sleep(Duration::from_millis((250 << self.tries.min(5)).min(5000)));
        self.tries += 1;
        true
    }

    pub fn gave_up(&self, e: anyhow::Error, name: &str, next: &str) -> anyhow::Error {
        if self.tries == 0 || e.downcast_ref::<Lost>().is_some_and(|l| l.file) {
            return e;
        }
        let carry_on = if self.total >= KEEP_FROM { next } else { "" };
        anyhow!("lost the connection to {name}{carry_on}")
    }
}

/// Sends everything over one connection. Returns what was sent, its names there, and how many it already had.
fn push<T: FnMut(Value)>(c: &mut dyn Conn, p: &Payload, v: u32, me: &str, retry: &mut Retry<T>) -> Result<(Sent, Vec<String>, u64)> {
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

/// Asks another computer to run something in a terminal there. It's only ever tried once, because a lost connection
/// doesn't say whether it ran.
pub fn command(home: &Home, peer: &Peer, command: &str) -> Result<Route> {
    if command.len() > MAX_COMMAND {
        bail!("that's too long for a command; send it as a file");
    }
    if command.contains('\0') {
        bail!("that isn't text, so it can't be run");
    }
    let (mut c, route) = reach(home, peer)?;
    let answer = wire::send(&mut c, &Msg::Run { command: command.replace("\r\n", "\n") })
        .and_then(|_| wire::flush(&mut c))
        .and_then(|_| wire::next(&mut c));
    match answer {
        Ok(Msg::Done { .. }) => Ok(route),
        Ok(_) => bail!("unexpected answer"),
        // An older copy hangs up on a message it doesn't know.
        Err(e) if e.is::<Lost>() && lan::ping(home, peer).is_ok_and(|(_, v)| v < 3) => {
            bail!("{} has an older Fwoop, which can't run commands. Update it there", peer.name)
        }
        Err(e) if e.is::<Lost>() => bail!("lost the connection to {}, so it may or may not have run", peer.name),
        Err(e) => bail!("{}: {e:#}", peer.name),
    }
}

pub struct Delivered {
    pub sent: Sent,
    /// What things ended up being called there.
    pub names: Vec<String>,
    /// How many were already there, so they weren't added again.
    pub already: u64,
    pub route: Route,
    pub ms: u64,
}

impl Delivered {
    pub fn report(&self, to: &str) -> Value {
        let s = &self.sent;
        json!({"event": "sent", "to": to, "via": self.route.via, "at": self.route.at, "files": s.files, "bytes": s.bytes,
            "reused": s.reused, "names": self.names, "already": self.already, "skipped": s.skipped, "ms": self.ms})
    }
}

/// Fails with `Away` if trying again later may work.
pub fn deliver(home: &Home, peer: &Peer, payload: &Payload, tell: impl FnMut(Value)) -> Result<Delivered> {
    let start = Instant::now();
    let me = home.identity()?.public;
    let files = matches!(payload, Payload::Files(_));
    let (mut retry, mut v) = (Retry::new(tell), VERSION);
    let later = "; send it again to carry on from there";
    let (sent, names, mut already, route) = loop {
        let (mut c, how) = match reach(home, peer) {
            Ok(c) => c,
            Err(e) if retry.tries > 0 && retry.again(&e) => continue,
            Err(e) if retry.tries > 0 && e.is::<Away>() => return Err(Away(format!("{:#}", retry.gave_up(e, &peer.name, later))).into()),
            Err(e) => return Err(e),
        };
        match push(&mut c, payload, v, &me, &mut retry) {
            Ok((sent, names, already)) => break (sent, names, already, how),
            Err(e) => match e.downcast_ref::<Refused>() {
                Some(r) if r.too_old() && v > 0 => v = 0,
                Some(r) => bail!("{}: {r}", peer.name),
                // With a long list, an older copy can hang up before we hear why.
                None if v > 0 && files && !retry.answered && e.is::<Lost>() && lan::ping(home, peer).is_ok_and(|(_, v)| v == 0) => v = 0,
                None if v > 0 && e.is::<Lost>() && retry.again(&e) => {}
                // Without a list, sending it again could add it twice. And if it was really a file here, waiting won't help.
                None if v > 0 && !retry.id.is_empty() && e.downcast_ref::<Lost>().is_some_and(|l| !l.file) => {
                    return Err(Away(format!("{:#}", retry.gave_up(e, &peer.name, later))).into());
                }
                None => return Err(retry.gave_up(e, &peer.name, later)),
            },
        }
    };
    if retry.tries > 0 && sent.reused == sent.bytes {
        already = 0; // It all arrived the first time, and only the answer got lost.
    }
    Ok(Delivered { sent, names, already, route, ms: start.elapsed().as_millis() as u64 })
}
