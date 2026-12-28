//! Reaching a computer through SSH: run `fwoop stdio` there and talk through the pipe.
//! SSH handles the login and encryption, so nothing extra needs to be open on the other side.
use anyhow::{anyhow, bail, Context, Result};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

pub const HELLO: &[u8] = b"\nFWOOP-STDIO-1\n";

/// SSH sessions often have a bare PATH. The running app leaves a link in ~/.fwoop, wherever it is. The rest are for
/// copies from before that, and computers without the app.
const FIND_FWOOP: &str = "for t in \"$HOME/.fwoop/fwoop\" fwoop /opt/homebrew/bin/fwoop /usr/local/bin/fwoop /Applications/Fwoop.app/Contents/Helpers/fwoop \
\"$HOME/Applications/Fwoop.app/Contents/Helpers/fwoop\" \"$HOME/.cargo/bin/fwoop\"; do \
command -v \"$t\" >/dev/null 2>&1 && exec \"$t\" stdio; done; echo 'Fwoop was not found there. Open the Fwoop app on that computer once, then try again' >&2; exit 127";

pub struct Ssh {
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout: BufReader<ChildStdout>,
}

/// `ask` allows SSH to prompt for a password. The app can't show a prompt, so it passes false.
pub fn connect(host: &str, command: Option<&str>, ask: bool) -> Result<Ssh> {
    if host.is_empty() || host.starts_with('-') {
        bail!("\"{host}\" isn't a valid SSH host");
    }
    // FWOOP_SSH works like GIT_SSH_COMMAND, for unusual setups and tests.
    let custom = std::env::var("FWOOP_SSH").unwrap_or_else(|_| "ssh".into());
    let mut words = custom.split_whitespace();
    let mut cmd = Command::new(words.next().unwrap_or("ssh"));
    cmd.args(words).args(["-T", "-o", "ConnectTimeout=8", "-o", "ServerAliveInterval=15"]);
    if !ask {
        cmd.args(["-o", "BatchMode=yes"]);
    }
    let wrapped = format!("sh -c '{}'", FIND_FWOOP.replace('\'', "'\\''"));
    cmd.arg("--").arg(host).arg(command.unwrap_or(&wrapped));
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("can't start ssh")?;
    let mut err = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut s = vec![];
        let _ = (&mut err).take(8192).read_to_end(&mut s);
        let _ = io::copy(&mut err, &mut io::sink());
        String::from_utf8_lossy(&s).trim().to_string()
    });
    let mut ssh = Ssh {
        stdin: child.stdin.take().map(BufWriter::new),
        stdout: BufReader::new(child.stdout.take().unwrap()),
        child,
    };
    if ssh.wait_for_hello().is_err() {
        drop(ssh);
        let why = errors.join().unwrap_or_default();
        let last = why.lines().last().unwrap_or("no answer").to_string();
        return Err(anyhow!("SSH to {host} failed: {last}"));
    }
    Ok(ssh)
}

impl Ssh {
    /// Login scripts can print anything first, so skip ahead to our greeting.
    fn wait_for_hello(&mut self) -> Result<()> {
        let mut seen: Vec<u8> = vec![];
        let mut b = [0u8; 1];
        while seen.len() < 64 << 10 {
            self.stdout.read_exact(&mut b)?;
            seen.push(b[0]);
            if seen.ends_with(HELLO) {
                return Ok(());
            }
        }
        bail!("no greeting")
    }
}

impl Read for Ssh {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stdout.read(buf)
    }
}

impl Write for Ssh {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stdin.as_mut().unwrap().write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stdin.as_mut().unwrap().flush()
    }
}

impl Drop for Ssh {
    fn drop(&mut self) {
        self.stdin.take();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
