//! Finding and reaching paired computers on the local network.
//!
//! To find a computer we shout a random number plus a tag only that computer can
//! recognise. It answers with its port. Names and keys never go out in the open.
use crate::config::{Home, Peer};
use crate::secure::{self, Secure};
use anyhow::{anyhow, bail, Result};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 83);
const FIND_PORT: u16 = 47800;
pub const PORT: u16 = 47801;
const MAGIC: &[u8; 5] = b"FWOP1";

/// Tests use their own port so they never talk to a real Fwoop on this network.
fn find_port() -> u16 {
    std::env::var("FWOOP_FIND_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(FIND_PORT)
}

fn tag(secret: &str, parts: &[&[u8]]) -> [u8; 16] {
    let mut m = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes()[..16].try_into().unwrap()
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| anyhow!("{e}"))?;
    Ok(b)
}

/// Each address this computer has, with its network's broadcast address if it's on a real network.
fn interfaces() -> Vec<(Ipv4Addr, Option<Ipv4Addr>)> {
    let mut v: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) => Some((a.ip, a.broadcast.filter(|_| !a.ip.is_loopback()))),
            _ => None,
        })
        .collect();
    v.dedup();
    v
}

pub fn is_mine(ip: IpAddr) -> bool {
    interfaces().iter().any(|(mine, _)| IpAddr::V4(*mine) == ip)
}

const BLOCKED: &str = if cfg!(target_os = "macos") {
    "macOS is keeping Fwoop off the local network; turn Fwoop on in System Settings > Privacy & Security > Local Network"
} else {
    "something on this computer, such as a firewall, is keeping Fwoop off the local network"
};

/// Connects to a computer that has just answered a search.
pub fn dial_found(a: &SocketAddr) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(a, Duration::from_secs(2)).map_err(|e| {
        // It answered a moment ago, so "no route" means macOS refused, not that it's gone.
        let blocked = cfg!(target_os = "macos") && e.kind() == std::io::ErrorKind::HostUnreachable;
        if blocked { std::io::Error::new(std::io::ErrorKind::PermissionDenied, BLOCKED) } else { e }
    })
}

/// What a listener answers to.
pub enum Answer {
    Peers { home: Home, my_key: String },
    Pairing,
}

/// Answers "are you there?" until `stop` says otherwise.
pub fn answer_searches(answer: Answer, port: u16, stop: impl Fn() -> bool) -> Result<()> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, find_port())).into())?;
    let udp: UdpSocket = s.into();
    // An answer goes out as soon as someone asks. This is only how often to look up when nobody does: rarely
    // for the helper, which runs all day on a battery, and often while showing a code, to stop soon after.
    let nap = if matches!(answer, Answer::Pairing) { Duration::from_millis(500) } else { Duration::from_secs(5) };
    udp.set_read_timeout(Some(nap))?;
    let mut joined = HashSet::new();
    let mut looked: Option<Instant> = None;
    let mut buf = [0u8; 64];
    while !stop() {
        // Networks come and go: a laptop wakes up in a hotel. Keep checking.
        if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            let now: HashSet<_> = interfaces().into_iter().map(|(ip, _)| ip).collect();
            joined.retain(|ip| now.contains(ip));
            for ip in now {
                if !joined.contains(&ip) && udp.join_multicast_v4(&GROUP, &ip).is_ok() {
                    joined.insert(ip);
                }
            }
            looked = Some(Instant::now());
        }
        let Ok((n, from)) = udp.recv_from(&mut buf) else { continue };
        let msg = &buf[..n];
        if n < 22 || &msg[..5] != MAGIC {
            continue;
        }
        let (kind, nonce) = (msg[5], &msg[6..22]);
        let mut reply = MAGIC.to_vec();
        match (&answer, kind) {
            (Answer::Peers { home, my_key }, b'Q') if n == 38 => {
                let peers = home.peers().unwrap_or_default();
                let Some(p) = peers.iter().find(|p| tag(&p.secret, &[b"find", my_key.as_bytes(), nonce]) == msg[22..38])
                else {
                    continue;
                };
                reply.push(b'R');
                reply.extend(nonce);
                reply.extend(port.to_be_bytes());
                reply.extend(tag(&p.secret, &[b"here", my_key.as_bytes(), nonce, &port.to_be_bytes()]));
            }
            (Answer::Pairing, b'P') => {
                reply.push(b'p');
                reply.extend(nonce);
                reply.extend(port.to_be_bytes());
            }
            _ => continue,
        }
        let _ = udp.send_to(&reply, from);
    }
    Ok(())
}

/// Fails, rather than finding nothing, when the search couldn't leave this computer.
fn search(query: &[u8], wait: Duration, mut accept: impl FnMut(&[u8], SocketAddr) -> Option<SocketAddr>) -> Result<Option<SocketAddr>> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)).into())?;
    let _ = s.set_multicast_ttl_v4(1);
    let _ = s.set_multicast_loop_v4(true);
    let _ = s.set_broadcast(true);
    let to = |ip| socket2::SockAddr::from(SocketAddr::V4(SocketAddrV4::new(ip, find_port())));
    let (mut networks, mut sent) = (0, 0);
    let start = Instant::now();
    let mut asked = 0u32;
    let udp: UdpSocket = s.try_clone()?.into();
    udp.set_read_timeout(Some(Duration::from_millis(100)))?;
    let mut buf = [0u8; 64];
    while start.elapsed() < wait {
        // Wi-Fi drops these messages often enough that asking once isn't reliable.
        if start.elapsed() >= Duration::from_millis(300) * asked {
            for (ip, everyone) in interfaces() {
                let mut ok = s.set_multicast_if_v4(&ip).is_ok() && s.send_to(query, &to(GROUP)).is_ok();
                // Some routers drop multicast between Wi-Fi devices but pass broadcasts.
                if let Some(all) = everyone {
                    let passed = s.send_to(query, &to(all)).is_ok();
                    // macOS lets a blocked app broadcast, but not connect afterwards. Only multicast shows the block.
                    ok |= passed && !cfg!(target_os = "macos");
                    networks += 1;
                    sent += ok as u32;
                }
            }
            asked += 1;
        }
        if let Ok((n, from)) = udp.recv_from(&mut buf) {
            if let Some(found) = accept(&buf[..n], from) {
                return Ok(Some(found));
            }
        }
    }
    match (networks, sent) {
        (0, _) => bail!("this computer isn't connected to a network"),
        (_, 0) => bail!("{BLOCKED}"),
        _ => Ok(None),
    }
}

pub fn find(peer: &Peer, wait: Duration) -> Result<Option<SocketAddr>> {
    let nonce = random::<16>()?;
    let mut q = MAGIC.to_vec();
    q.push(b'Q');
    q.extend(nonce);
    q.extend(tag(&peer.secret, &[b"find", peer.key.as_bytes(), &nonce]));
    search(&q, wait, |m, from| {
        let ok = m.len() == 40
            && &m[..5] == MAGIC
            && m[5] == b'R'
            && m[6..22] == nonce
            && m[24..40] == tag(&peer.secret, &[b"here", peer.key.as_bytes(), &nonce, &m[22..24]]);
        ok.then(|| SocketAddr::new(from.ip(), u16::from_be_bytes([m[22], m[23]])))
    })
}

/// Everyone currently showing a pairing code. The code itself decides who is who.
pub fn find_pairing(wait: Duration) -> Result<Vec<SocketAddr>> {
    let nonce = random::<16>()?;
    let mut q = MAGIC.to_vec();
    q.push(b'P');
    q.extend(nonce);
    let mut found = vec![];
    let out = search(&q, wait, |m, from| {
        if m.len() == 24 && &m[..5] == MAGIC && m[5] == b'p' && m[6..22] == nonce {
            let a = SocketAddr::new(from.ip(), u16::from_be_bytes([m[22], m[23]]));
            if !found.contains(&a) {
                found.push(a);
            }
        }
        None
    });
    if found.is_empty() {
        out?;
    }
    Ok(found)
}

pub fn listen(port: u16) -> Result<TcpListener> {
    let any = Ipv4Addr::UNSPECIFIED;
    Ok(TcpListener::bind((any, port)).or_else(|_| TcpListener::bind((any, 0)))?)
}

/// The address a computer last answered at on the local network, without the port if it's the usual one.
pub fn shown_addr(peer: &Peer) -> Option<String> {
    let a = peer.last_addr.as_ref()?;
    Some(a.strip_suffix(&format!(":{PORT}")).unwrap_or(a).to_string())
}

/// Tries the last known address, then searches.
pub fn connect(home: &Home, peer: &Peer) -> Result<Secure> {
    let id = home.identity()?;
    if let Some(a) = peer.last_addr.as_ref().and_then(|a| a.parse().ok()) {
        if let Ok(tcp) = TcpStream::connect_timeout(&a, Duration::from_millis(400)) {
            if let Ok(c) = secure::dial(tcp, &id.private, &peer.key) {
                return Ok(c);
            }
        }
    }
    let a = find(peer, Duration::from_millis(1500))?.ok_or_else(|| anyhow!("not found on this network"))?;
    let c = secure::dial(dial_found(&a)?, &id.private, &peer.key)?;
    let _ = home.remember_addr(&peer.key, &a.to_string());
    Ok(c)
}
