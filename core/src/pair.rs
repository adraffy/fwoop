//! Introducing two computers, once. After this they recognise each other's keys anywhere.
use crate::config::{Home, Peer};
use crate::wire::{self, Msg};
use crate::{lan, secure, ssh};
use anyhow::{anyhow, bail, Result};
use sha2::Sha256;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LEN: usize = 10; // 50 bits: far too many to guess while the code is live.
const LIFETIME: Duration = Duration::from_secs(180);
const TRIES: usize = 5;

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

/// Shows a code and waits for the other computer to use it.
pub fn show(home: &Home, on_code: impl FnOnce(&str)) -> Result<Peer> {
    let id = home.identity()?;
    let code = new_code()?;
    let psk = stretch(&code);
    let listener = lan::listen(0)?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    std::thread::spawn(move || lan::answer_searches(lan::Answer::Pairing, port, || d.load(Ordering::Relaxed)));
    on_code(&pretty(&code));

    let start = Instant::now();
    let mut tries = 0;
    let out = loop {
        if start.elapsed() > LIFETIME {
            break Err(anyhow!("the code expired; run `fwoop pair` for a new one"));
        }
        let Ok((tcp, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        tcp.set_nonblocking(false)?;
        match secure::pair_accept(tcp, &id.private, &psk) {
            Ok((mut c, key)) => {
                let Msg::Pair { name, secret, .. } = wire::recv(&mut c)? else { bail!("unexpected answer") };
                let peer = Peer { name, key, secret, last_addr: None, ssh: None, ssh_command: None };
                let peer = home.save_peer(peer)?;
                wire::send(&mut c, &Msg::Paired { name: home.name()?, key: id.public.clone() })?;
                std::io::Write::flush(&mut c)?;
                break Ok(peer);
            }
            Err(_) => {
                tries += 1;
                if tries >= TRIES {
                    break Err(anyhow!("too many wrong tries; run `fwoop pair` for a new code"));
                }
            }
        }
    };
    done.store(true, Ordering::Relaxed);
    out
}

/// Uses a code shown on the other computer.
pub fn enter(home: &Home, code: &str) -> Result<Peer> {
    let psk = stretch(&clean(code)?);
    let id = home.identity()?;
    let found = lan::find_pairing(Duration::from_millis(1500))?;
    if found.is_empty() {
        bail!("no computer is showing a code on this network");
    }
    for addr in found {
        let secret = hex::encode(lan::random::<32>()?);
        let attempt = || -> Result<(String, String)> {
            let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
            let (mut c, key) = secure::pair_dial(tcp, &id.private, &psk)?;
            wire::send(&mut c, &Msg::Pair { name: home.name()?, key: id.public.clone(), secret: secret.clone() })?;
            std::io::Write::flush(&mut c)?;
            match wire::recv(&mut c)? {
                Msg::Paired { name, .. } => Ok((name, key)),
                _ => bail!("unexpected answer"),
            }
        };
        if let Ok((name, key)) = attempt() {
            return home.save_peer(Peer { name, key, secret, last_addr: None, ssh: None, ssh_command: None });
        }
    }
    bail!("that code didn't work; check it, or get a new one")
}

/// Pairs through an SSH login. No code needed: SSH already proves who both sides are.
pub fn over_ssh(home: &Home, host: &str, command: Option<&str>, ask: bool) -> Result<Peer> {
    let id = home.identity()?;
    let secret = hex::encode(lan::random::<32>()?);
    let mut c = ssh::connect(host, command, ask)?;
    wire::send(&mut c, &Msg::Pair { name: home.name()?, key: id.public.clone(), secret: secret.clone() })?;
    std::io::Write::flush(&mut c)?;
    match wire::recv(&mut c)? {
        Msg::Paired { key, .. } if key == id.public => bail!("that's this computer"),
        Msg::Paired { name, key } => home.save_peer(Peer {
            name,
            key,
            secret,
            last_addr: None,
            ssh: Some(host.to_string()),
            ssh_command: command.map(str::to_string),
        }),
        Msg::Error { msg } => bail!("{msg}"),
        _ => bail!("unexpected answer"),
    }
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
