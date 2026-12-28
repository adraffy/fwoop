//! Encrypted connections, using the Noise protocol.
//! Paired computers use IK: both sides prove they hold the key saved at pairing.
//! Pairing uses XXpsk3: both sides prove they know the one-time code.
use anyhow::{anyhow, bail, Result};
use snow::{Builder, HandshakeState, Keypair, TransportState};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const PAIRED: &str = "Noise_IK_25519_AESGCM_SHA256";
const PAIRING: &str = "Noise_XXpsk3_25519_AESGCM_SHA256";
const PROLOGUE: &[u8] = b"fwoop/1";
/// The size of the first message from someone with a code: a key and a seal. From a paired computer it's 96.
const PAIRING_FIRST: u16 = 32 + 16;
const MAX_FRAME: usize = 65535;
const MAX_PLAIN: usize = MAX_FRAME - 16;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Secure {
    tcp: TcpStream,
    noise: TransportState,
    plain: Vec<u8>,
    pos: usize,
    out: Vec<u8>,
    frame: Vec<u8>,
}

pub fn new_keypair() -> Result<Keypair> {
    Ok(Builder::new(PAIRED.parse()?).generate_keypair()?)
}

fn write_frame(tcp: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(data.len() + 2);
    buf.extend_from_slice(&(data.len() as u16).to_be_bytes());
    buf.extend_from_slice(data);
    tcp.write_all(&buf)
}

fn read_frame(tcp: &mut TcpStream, buf: &mut Vec<u8>) -> io::Result<()> {
    let mut len = [0u8; 2];
    tcp.read_exact(&mut len)?;
    buf.resize(u16::from_be_bytes(len) as usize, 0);
    tcp.read_exact(buf)
}

fn send_step(hs: &mut HandshakeState, tcp: &mut TcpStream) -> Result<()> {
    let mut buf = vec![0u8; 1024];
    let n = hs.write_message(&[], &mut buf)?;
    Ok(write_frame(tcp, &buf[..n])?)
}

fn recv_step(hs: &mut HandshakeState, tcp: &mut TcpStream) -> Result<()> {
    let (mut frame, mut buf) = (vec![], vec![0u8; MAX_FRAME]);
    read_frame(tcp, &mut frame)?;
    hs.read_message(&frame, &mut buf)?;
    Ok(())
}

fn prepare(tcp: &TcpStream) -> io::Result<()> {
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    tcp.set_write_timeout(Some(HANDSHAKE_TIMEOUT))
}

fn finish(tcp: TcpStream, hs: HandshakeState) -> Result<Secure> {
    tcp.set_read_timeout(Some(IDLE_TIMEOUT))?;
    tcp.set_write_timeout(Some(IDLE_TIMEOUT))?;
    let noise = hs.into_transport_mode()?;
    Ok(Secure { tcp, noise, plain: vec![], pos: 0, out: Vec::with_capacity(MAX_PLAIN), frame: vec![] })
}

fn remote_key(hs: &HandshakeState) -> Result<String> {
    Ok(hex::encode(hs.get_remote_static().ok_or_else(|| anyhow!("no key from the other side"))?))
}

/// Whether a caller has a pairing code, rather than being paired already. Looks without taking anything.
pub fn has_code(tcp: &TcpStream) -> io::Result<bool> {
    prepare(tcp)?;
    let (mut len, start) = ([0u8; 2], Instant::now());
    loop {
        match tcp.peek(&mut len)? {
            2 => return Ok(u16::from_be_bytes(len) == PAIRING_FIRST),
            0 => return Ok(false),
            _ if start.elapsed() > HANDSHAKE_TIMEOUT => return Ok(false),
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Connects to a computer we've paired with. Fails unless it holds the expected key.
pub fn dial(mut tcp: TcpStream, my_private: &str, their_public: &str) -> Result<Secure> {
    prepare(&tcp)?;
    let (mine, theirs) = (hex::decode(my_private)?, hex::decode(their_public)?);
    let mut hs = Builder::new(PAIRED.parse()?)
        .prologue(PROLOGUE)
        .local_private_key(&mine)
        .remote_public_key(&theirs)
        .build_initiator()?;
    send_step(&mut hs, &mut tcp)?;
    recv_step(&mut hs, &mut tcp)?;
    finish(tcp, hs)
}

/// Accepts a connection. `known` decides from the caller's key; strangers get no answer at all.
pub fn accept(mut tcp: TcpStream, my_private: &str, known: impl Fn(&str) -> bool) -> Result<(Secure, String)> {
    prepare(&tcp)?;
    let mine = hex::decode(my_private)?;
    let mut hs =
        Builder::new(PAIRED.parse()?).prologue(PROLOGUE).local_private_key(&mine).build_responder()?;
    recv_step(&mut hs, &mut tcp)?;
    let key = remote_key(&hs)?;
    if !known(&key) {
        bail!("refused a computer that isn't paired");
    }
    send_step(&mut hs, &mut tcp)?;
    Ok((finish(tcp, hs)?, key))
}

pub fn pair_dial(mut tcp: TcpStream, my_private: &str, psk: &[u8; 32]) -> Result<(Secure, String)> {
    prepare(&tcp)?;
    let mine = hex::decode(my_private)?;
    let mut hs = Builder::new(PAIRING.parse()?)
        .prologue(PROLOGUE)
        .local_private_key(&mine)
        .psk(3, psk)
        .build_initiator()?;
    send_step(&mut hs, &mut tcp)?;
    recv_step(&mut hs, &mut tcp)?;
    send_step(&mut hs, &mut tcp)?;
    let key = remote_key(&hs)?;
    Ok((finish(tcp, hs)?, key))
}

pub fn pair_accept(mut tcp: TcpStream, my_private: &str, psk: &[u8; 32]) -> Result<(Secure, String)> {
    prepare(&tcp)?;
    let mine = hex::decode(my_private)?;
    let mut hs = Builder::new(PAIRING.parse()?)
        .prologue(PROLOGUE)
        .local_private_key(&mine)
        .psk(3, psk)
        .build_responder()?;
    recv_step(&mut hs, &mut tcp)?;
    send_step(&mut hs, &mut tcp)?;
    recv_step(&mut hs, &mut tcp)?;
    let key = remote_key(&hs)?;
    Ok((finish(tcp, hs)?, key))
}

impl Secure {
    fn send_buffered(&mut self) -> io::Result<()> {
        if self.out.is_empty() {
            return Ok(());
        }
        self.frame.resize(MAX_FRAME, 0);
        let n = self.noise.write_message(&self.out, &mut self.frame).map_err(io::Error::other)?;
        self.out.clear();
        write_frame(&mut self.tcp, &self.frame[..n])
    }
}

impl Read for Secure {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.pos == self.plain.len() {
            let mut frame = std::mem::take(&mut self.frame);
            let got = read_frame(&mut self.tcp, &mut frame);
            self.frame = frame;
            got?;
            self.plain.resize(MAX_FRAME, 0);
            let n = self.noise.read_message(&self.frame, &mut self.plain).map_err(io::Error::other)?;
            self.plain.truncate(n);
            self.pos = 0;
        }
        let n = buf.len().min(self.plain.len() - self.pos);
        buf[..n].copy_from_slice(&self.plain[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

impl Write for Secure {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = buf.len().min(MAX_PLAIN - self.out.len());
        self.out.extend_from_slice(&buf[..n]);
        if self.out.len() == MAX_PLAIN {
            self.send_buffered()?;
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.send_buffered()?;
        self.tcp.flush()
    }
}
