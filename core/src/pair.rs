//! Introducing two computers, once. After this they recognise each other's keys anywhere.
use crate::config::{self, Home, Identity, Peer};
use crate::secure::{self, Secure};
use crate::wire::{self, Msg};
use crate::{lan, serve};
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use sha2::Sha256;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LEN: usize = 10; // 50 bits: far too many to guess while the code is live.
const LIFETIME: Duration = Duration::from_secs(180);
const TRIES: usize = 5;
const LOOK_FOR: Duration = Duration::from_secs(8);

/// Tests can make codes run out sooner, but nothing can make them last longer.
fn lifetime() -> Duration {
    let set = std::env::var("FWOOP_CODE_SECONDS").ok().and_then(|s| s.parse().ok()).map(Duration::from_secs);
    set.map_or(LIFETIME, |s| s.min(LIFETIME))
}

fn new_code() -> Result<String> {
    Ok(lan::random::<LEN>()?.iter().map(|b| ALPHABET[(b % 32) as usize] as char).collect())
}

pub fn pretty(code: &str) -> String {
    format!("{}-{}", &code[..5], &code[5..])
}

/// Forgives lowercase, dashes, spaces and look-alike letters.
pub fn clean(code: &str) -> Result<String> {
    let c: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    if c.len() != LEN || !c.bytes().all(|b| ALPHABET.contains(&b)) {
        bail!("that code doesn't look right; it should be like 7K2QF-M9XRD");
    }
    Ok(c)
}

fn stretch(code: &str) -> [u8; 32] {
    pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(code.as_bytes(), b"fwoop-pair-v1", 200_000)
}

/// What to tell someone who is showing a code.
pub enum Showing<'a> {
    Code { code: &'a str, seconds: u64 },
    WrongCode { left: usize },
}

/// Shows a code and waits for the other computer to use it.
pub fn show(home: &Home, tell: impl Fn(Showing)) -> Result<Peer> {
    let id = home.identity()?;
    let code = new_code()?;
    let psk = stretch(&code);
    let listener = lan::listen(0)?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    std::fs::write(home.dir.join("pairing-port"), port.to_string())?;
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    std::thread::spawn(move || lan::answer_searches(lan::Answer::Pairing, port, || d.load(Ordering::Relaxed)));
    // Someone who was given this computer's address arrives at the app's port, which passes them on to this one.
    let mut app = serve::own_app(home).ok();
    let mut nod = |m: &Msg| {
        if let Some(a) = &mut app {
            let _ = wire::send(a, m).and_then(|_| wire::flush(a));
        }
    };
    nod(&Msg::Showing { port });
    let mut nodded = Instant::now();
    tell(Showing::Code { code: &pretty(&code), seconds: lifetime().as_secs() });

    let start = Instant::now();
    let mut tries = 0;
    let out = loop {
        if start.elapsed() > lifetime() {
            break Err(anyhow!("nobody used the code within {} minutes, so it ran out", LIFETIME.as_secs() / 60));
        }
        if nodded.elapsed() > Duration::from_secs(10) {
            nod(&Msg::Working);
            nodded = Instant::now();
        }
        let Ok((tcp, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        tcp.set_nonblocking(false)?;
        match secure::pair_accept(tcp, &id.private, &psk) {
            Ok((mut c, key)) => {
                let Msg::Pair { name, secret, host, .. } = wire::recv(&mut c)? else { bail!("unexpected answer") };
                let host = host.as_deref().and_then(config::local_name);
                let peer = home.save_peer(Peer { name, key, secret, host, ..Default::default() })?;
                wire::send(&mut c, &Msg::Paired { name: home.name()?, key: id.public.clone(), host: config::host() })?;
                std::io::Write::flush(&mut c)?;
                break Ok(peer);
            }
            Err(_) => {
                tries += 1;
                if tries >= TRIES {
                    break Err(anyhow!("too many wrong tries, so the code stopped working"));
                }
                tell(Showing::WrongCode { left: TRIES - tries });
            }
        }
    };
    done.store(true, Ordering::Relaxed);
    out
}

const WRONG: &str = "that code didn't work; check it, or get a new one";

/// Uses a code shown on a computer at an address, for when a search doesn't reach it.
fn enter_at(home: &Home, id: &Identity, psk: &[u8; 32], address: &str) -> Result<Peer> {
    let address = lan::clean_address(address)?;
    let start = Instant::now();
    loop {
        let why = match lan::dial_address(&address) {
            Err(e) => e,
            Ok(tcp) => match secure::pair_dial(tcp, &id.private, psk) {
                Ok((_, key)) if key == id.public => bail!("{address} is this computer"),
                Ok((c, key)) => return introduce(home, id, c, key, Some(&address)).map_err(|_| anyhow!(WRONG)),
                Err(_) => anyhow!("{address} isn't showing a code; keep the code open there, and check that it has this version of Fwoop"),
            },
        };
        // The other code may not be up yet.
        if start.elapsed() > LOOK_FOR {
            return Err(why);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Uses a code shown on the other computer, which is on this network unless there's an address.
pub fn enter(home: &Home, code: &str, address: Option<&str>) -> Result<Peer> {
    let psk = stretch(&clean(code)?);
    let id = home.identity()?;
    if let Some(a) = address {
        return enter_at(home, &id, &psk, a);
    }
    // This computer may be showing a code of its own, which isn't the one we want.
    let own: Option<u16> = std::fs::read_to_string(home.dir.join("pairing-port")).ok().and_then(|p| p.trim().parse().ok());
    let start = Instant::now();
    let (mut tried, mut wrong, mut unreachable) = (HashSet::new(), false, None);
    loop {
        // Keep looking for a while: the other code may not be up yet, or macOS may be asking about the network.
        let found = lan::find_pairing(Duration::from_millis(700));
        let late = start.elapsed() > LOOK_FOR;
        for addr in found.as_deref().unwrap_or_default() {
            if tried.contains(&addr.port()) || (Some(addr.port()) == own && lan::is_mine(addr.ip())) {
                continue;
            }
            let tcp = match lan::dial_found(addr) {
                Ok(t) => t,
                Err(e) => {
                    unreachable = Some(e);
                    continue;
                }
            };
            // Each try counts against the code. A computer on both Wi-Fi and Ethernet answers from two
            // addresses, but its port is the same random number on both, so try each port once.
            tried.insert(addr.port());
            match secure::pair_dial(tcp, &id.private, &psk).and_then(|(c, key)| introduce(home, &id, c, key, None)) {
                Ok(peer) => return Ok(peer),
                Err(_) => wrong = true,
            }
        }
        if wrong {
            bail!(WRONG);
        }
        if late {
            if let Some(e) = unreachable {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    return Err(e.into());
                }
                bail!("found the other computer but couldn't connect to it, so a firewall may be blocking Fwoop there ({e})");
            }
            found?;
            bail!("no other computer is showing a code on this network; keep the code open there, and check that both are on the same network");
        }
    }
}

/// Swaps names and keys, once both sides have shown they know the code.
fn introduce(home: &Home, id: &Identity, mut c: Secure, key: String, address: Option<&str>) -> Result<Peer> {
    let secret = hex::encode(lan::random::<32>()?);
    wire::send(&mut c, &Msg::Pair { name: home.name()?, key: id.public.clone(), secret: secret.clone(), host: config::host() })?;
    wire::flush(&mut c)?;
    let Msg::Paired { name, host, .. } = wire::recv(&mut c)? else { bail!("unexpected answer") };
    let (host, address) = (host.as_deref().and_then(config::local_name), address.map(str::to_string));
    home.save_peer(Peer { name, key, secret, host, address, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_forgiving_but_strict() {
        let c = new_code().unwrap();
        assert_eq!(clean(&pretty(&c).to_lowercase()).unwrap(), c);
        assert_eq!(clean("oil00 00000").unwrap(), "0110000000");
        assert!(clean("12345").is_err());
        assert!(clean("UUUUU-UUUUU").is_err());
    }
}
