#!/usr/bin/env python3
"""Runs two separate Fwoop computers on this Mac and checks LAN, SSH and security.
Everything lives in a temporary folder. The SSH server is private to this test and
only listens on 127.0.0.1, so your Mac's own settings and SSH keys aren't touched.

Runs every part at once, then the speed check alone so its numbers are fair.
Usage: run.py [lan|ssh|many|speed]"""
import getpass, hashlib, json, os, pathlib, shutil, socket, subprocess, sys, tempfile, threading, time

BIN = str(pathlib.Path(__file__).resolve().parent.parent / "core/target/release/fwoop")
PARTS = ["lan", "ssh", "many"]
if len(sys.argv) < 2:
    runs = [subprocess.Popen([sys.executable, __file__, p], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) for p in PARTS]
    bad = 0
    for r in runs: print(r.communicate(timeout=120)[0], end=""); bad |= r.returncode
    sys.exit(bad | subprocess.run([sys.executable, __file__, "speed"], timeout=120).returncode)
PART = sys.argv[1]
T = pathlib.Path(tempfile.mkdtemp(prefix="fwoop-", dir="/tmp"))
procs, failed = [], []
FIND = None

def check(name, ok, extra=""):
    print(("ok    " if ok else "FAIL  ") + name + (f"   {extra}" if extra else ""), flush=True)
    if not ok: failed.append(name)

def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0)); return s.getsockname()[1]

FIND = free_port()

class Computer:
    def __init__(self, name):
        self.name, self.home, self.port = name, T / name, free_port()
        self.env = {**os.environ, "FWOOP_HOME": str(self.home), "FWOOP_PORT": str(self.port), "FWOOP_FIND_PORT": str(FIND)}
        self.clip, self.events, self.p = {}, [], None
        self.run("name", name)
    def run(self, *a, input=None, env={}, cwd=None):
        return subprocess.run([BIN, *map(str, a)], input=input, capture_output=True, text=True,
                              env={**self.env, **env}, cwd=cwd, timeout=120)
    def json(self, *a, **k):
        r = self.run(*a, "--json", **k)
        return json.loads(r.stdout.strip().splitlines()[-1])
    def serve(self):
        """Stands in for the native app: answers clipboard questions from self.clip."""
        p = self.p = subprocess.Popen([BIN, "serve", "--app"], env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        procs.append(p)
        def pump():
            for line in p.stdout:
                e = json.loads(line); self.events.append(e)
                if e["event"] == "clipboard_wanted":
                    p.stdin.write(json.dumps({"id": e["id"], **self.clip}) + "\n"); p.stdin.flush()
        threading.Thread(target=pump, daemon=True).start()
        wait(lambda: any(e["event"] == "ready" for e in self.events))
    def stop(self):
        self.p.stdin.close(); self.p.wait(5)
    def edit_peers(self, f):
        path = self.home / "peers.json"; d = json.loads(path.read_text()); f(d); path.write_text(json.dumps(d))
    @property
    def inbox(self): return self.home / "inbox"

def wait(f, t=5):
    end = time.time() + t
    while time.time() < end:
        if f(): return True
        time.sleep(0.05)
    return False

def tree(p):
    return {str(f.relative_to(p)): (hashlib.sha256(f.read_bytes()).hexdigest() if f.is_file() else "dir")
            for f in sorted(p.rglob("*"))}

def pair(a, b, code=None):
    p = subprocess.Popen([BIN, "pair", "--json"], env=a.env, stdout=subprocess.PIPE, text=True); procs.append(p)
    real = json.loads(p.stdout.readline())["code"]
    r = b.json("pair", code or real)
    return p, real, r

try:
    a, b, stranger = Computer("mini"), Computer("book"), Computer("stranger")

    p, real, _ = pair(a, b, "00000-00000") if PART == "lan" else (None, None, None)
    if PART in ("many",):
        pair(a, b)
    if PART == "lan":
        r = b.json("pair", "00000-00000")
        check("a wrong code is refused", r["event"] == "error" and not (b.home / "peers.json").exists(), r.get("message"))
        r = b.json("pair", real.lower().replace("-", " "))
        check("the right code pairs", r == {"event": "paired", "name": "mini"}, str(r))
        p.wait(5)
        check("both sides remember each other", b.json("peers")["peers"][0]["name"] == "mini" and a.json("peers")["peers"][0]["name"] == "book")
        check("a used code is dead", b.json("pair", real)["event"] == "error")
        lone = T / "lone"; subprocess.run([BIN, "help"], env={**os.environ, "FWOOP_HOME": str(lone)}, capture_output=True)
        check("asking for help leaves nothing behind", not lone.exists())
        check("keys are private files", oct((a.home / "identity.json").stat().st_mode & 0o777) == "0o600" and oct(a.home.stat().st_mode & 0o777) == "0o700")

    if PART in ("lan", "many"):
        a.serve()
    b_started = PART != "ssh"
    if b_started: b.serve()
    src = T / "src"; (src / "Trip/photos/empty").mkdir(parents=True)
    (src / "Trip/notes é 日本.txt").write_text("hello"); (src / "Trip/photos/a.bin").write_bytes(os.urandom(3_000_000))
    (src / "Trip/.DS_Store").write_text("junk"); (src / "Trip/zero").touch()
    run = src / "Trip/run.sh"; run.write_text("#!/bin/sh\n"); run.chmod(0o755)
    (src / "one.txt").write_text("first"); os.symlink("/etc/hosts", src / "Trip/link")
    want = tree(src / "Trip"); want.pop(".DS_Store"); want.pop("link")
    here = T / "here"; here.mkdir()
    if PART == "lan":
        r = a.json("send", src / "Trip", src / "one.txt")
        check("a folder and a file arrive intact", r.get("via") == "LAN" and tree(b.inbox / "Trip") == want and (b.inbox / "one.txt").read_text() == "first", str(r)[:200])
        check("links are reported, not silently lost", len(r.get("skipped", [])) == 1)
        check("programs stay runnable", os.access(b.inbox / "Trip/run.sh", os.X_OK))
        check("the app hears about it", wait(lambda: any(e["event"] == "received" and e["from"] == "mini" for e in b.events)))
        a.json("send", src / "one.txt")
        check("nothing is overwritten", (b.inbox / "one 2.txt").exists() and (b.inbox / "one.txt").exists())
        r = a.json("send", "--text", input="Shopping: milk/eggs\nmore")
        check("a note becomes a named file", (b.inbox / "Shopping milk eggs.txt").read_text() == "Shopping: milk/eggs\nmore", str(r.get("names")))
        a.json("send", "--clipboard", input="for your clipboard")
        check("text reaches the other clipboard", wait(lambda: any(e.get("text") == "for your clipboard" for e in b.events)))
        b.clip = {"files": [str(src / "Trip")]}
        r = a.json("paste", here)
        check("copy there, paste here: folder", tree(here / "Trip") == want, str(r)[:160])
        b.clip = {"text": "héllo"}
        check("copy there, paste here: text", a.json("paste", here).get("text") == "héllo")
        b.clip = {}
        r = a.json("paste", here); check("an empty clipboard says so", r["event"] == "error" and "empty" in r["message"], r["message"])

        known = json.loads((a.home / "peers.json").read_text())[0]
        r = stranger.json("peers"); check("a stranger knows nobody", r["peers"] == [])
        fake = {**known, "last_addr": f"127.0.0.1:{b.port}"}     # a stranger who learned b's key and address
        (stranger.home / "peers.json").write_text(json.dumps([fake]))
        n = len(tree(b.inbox)); r = stranger.json("send", src / "one.txt")
        check("a stranger can't send, even with the right address and key", r["event"] == "error" and len(tree(b.inbox)) == n, r["message"])
        b.clip = {"text": "secret"}; seen = len(b.events); r = stranger.json("paste", here)
        check("a stranger can't read the clipboard", r["event"] == "error" and not any(e["event"] == "clipboard_wanted" for e in b.events[seen:]))
        stranger.serve(); a.edit_peers(lambda d: d[0].update(last_addr=f"127.0.0.1:{stranger.port}"))
        n = len(b.events); r = a.json("send", src / "one.txt")
        check("a stranger who gets the old address is skipped, and the right one is found",
              r.get("event") == "sent" and r["to"] == "book" and not stranger.inbox.exists(), str(r)[:120])
        a.edit_peers(lambda d: d[0].update(last_addr="127.0.0.1:9"))
        r = a.json("send", src / "one.txt")
        check("a computer that moved is found again", r.get("event") == "sent", f"{r.get('ms')} ms")

        # Listen in on a real transfer through a tap in the middle.
        tap = socket.create_server(("127.0.0.1", 0)); wire = bytearray(); flip = {"on": False}
        def relay():
            while True:
                c, _ = tap.accept(); s = socket.create_connection(("127.0.0.1", b.port))
                def go(x, y, up):
                    total = 0
                    try:
                        while d := x.recv(65536):
                            wire.extend(d); d = bytearray(d)
                            if flip["on"] and up and total > 200_000: d[len(d) // 2] ^= 1; flip["on"] = False
                            total += len(d); y.sendall(d)
                    except OSError: pass
                    for q in (x, y):
                        try: q.shutdown(socket.SHUT_RDWR)
                        except OSError: pass
                threading.Thread(target=go, args=(c, s, True), daemon=True).start(); threading.Thread(target=go, args=(s, c, False), daemon=True).start()
        threading.Thread(target=relay, daemon=True).start()
        through = lambda: a.edit_peers(lambda d: d[0].update(last_addr=f"127.0.0.1:{tap.getsockname()[1]}"))
        marker = b"FIND-ME-" * 4; f = src / "marker-name.txt"; f.write_bytes(marker * 100); through(); a.json("send", f)
        keys = [bytes.fromhex(json.loads((x.home / "identity.json").read_text())["public"]) for x in (a, b)]
        check("an eavesdropper sees no content, names or keys", len(wire) > 3000 and not any(x in wire for x in [b"FIND-ME", b"marker-name", b"mini", b"book", *keys]), f"{len(wire)} bytes captured")
        big = src / "big.bin"; big.write_bytes(os.urandom(5_000_000)); before = tree(b.inbox); flip["on"] = True; through()
        r = a.json("send", big); time.sleep(0.3)
        check("a tampered transfer is thrown away", r["event"] == "error" and not flip["on"] and tree(b.inbox) == before, r.get("message"))

    if PART in ("ssh", "speed"):
        d = T / "ssh"; d.mkdir(mode=0o700); port = free_port()
        for k in ("host", "user"): subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", d / k], check=True)
        shutil.copy(d / "user.pub", d / "authorized_keys")
        (d / "sshd_config").write_text(f"ListenAddress 127.0.0.1\nPort {port}\nHostKey {d}/host\nAuthorizedKeysFile {d}/authorized_keys\nPidFile none\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nStrictModes no\n")
        host = " ".join((d / "host.pub").read_text().split()[:2]); (d / "known_hosts").write_text(f"[127.0.0.1]:{port} {host}\n")
        (d / "config").write_text(f"Host book-ssh\n HostName 127.0.0.1\n Port {port}\n User {getpass.getuser()}\n IdentityFile {d}/user\n IdentitiesOnly yes\n IdentityAgent none\n UserKnownHostsFile {d}/known_hosts\n GlobalKnownHostsFile /dev/null\n StrictHostKeyChecking yes\n")
        procs.append(subprocess.Popen(["/usr/sbin/sshd", "-D", "-e", "-f", d / "sshd_config"], stderr=open(d / "log", "w")))
        wait(lambda: socket.socket().connect_ex(("127.0.0.1", port)) == 0)
        ssh = {"FWOOP_SSH": f"ssh -F {d}/config"}
        remote = f"echo Welcome to book; FWOOP_FIND_PORT={FIND} FWOOP_HOME={b.home} FWOOP_PORT={b.port} '{BIN}' stdio"
        c = Computer("work")
        r = c.json("pair", "--ssh", "book-ssh", "--ssh-command", remote, env=ssh)
        check("pairs through SSH with no code", r == {"event": "paired", "name": "book"}, str(r)[:200] if r["event"] != "paired" else "")
    if PART == "ssh":
        n = len(tree(b.inbox)); r = c.json("send", src / "Trip", env=ssh)
        check("falls back to SSH when the app isn't running there", r.get("via") == "SSH" and tree(b.inbox / r["names"][0]) == want, str(r)[:160])
        r = c.json("paste", here, env=ssh); check("explains why the clipboard isn't available", "isn't running" in r.get("message", ""), r.get("message"))
        b.serve(); b.clip = {"files": [str(src / "Trip")]}
        r = c.json("paste", here, "--via", "ssh", env=ssh)
        check("copy there, paste here over SSH", r.get("via") == "SSH" and tree(pathlib.Path(r["paths"][0])) == want, str(r)[:160])
        seen = len(b.events); c.json("send", src / "one.txt", "--via", "ssh", env=ssh)
        check("the app hears about SSH arrivals", wait(lambda: any(e["event"] == "received" for e in b.events[seen:])))
        c.json("send", "--clipboard", "--via", "ssh", input="via ssh", env=ssh)
        check("text reaches the other clipboard over SSH", wait(lambda: any(e.get("text") == "via ssh" for e in b.events)))
        r = c.json("send", src / "one.txt", env=ssh)
        check("the same pairing also works over LAN", r.get("via") == "LAN", str(r)[:160])
        r = c.json("pair", "--ssh", "-oProxyCommand=touch /tmp/x", env=ssh); check("a host can't smuggle in SSH options", "valid" in r.get("message", ""))
        r = c.json("pair", "--ssh", "nowhere.invalid", env=ssh); check("a bad host gives a clear error", r["event"] == "error", r.get("message"))

    if PART == "speed":
        huge = T / "huge.bin"
        with open(huge, "wb") as fh:
            blk = os.urandom(1 << 20)
            for _ in range(300): fh.write(blk)
        for via in ("lan", "ssh"):
            r = c.json("send", huge, "--via", via, env=ssh)
            check(f"300 MB over {via}", r.get("bytes") == 300 << 20, f"{(300 << 20) / 1e6 / (r['ms'] / 1000):.0f} MB/s" if "ms" in r else str(r)[:160])
    if PART == "many":
        many = T / "many"; many.mkdir()
        for i in range(5000): (many / f"{i}.txt").write_text(str(i))
        r = a.json("send", many); check("5,000 small files", r.get("files") == 5000 and tree(b.inbox / "many") == tree(many), f"{r.get('ms')} ms")
        check("no leftovers", not list(b.inbox.glob(".fwoop-*")))
finally:
    for p in procs:
        if p.poll() is None: p.terminate()
    if failed and (T / "ssh/log").exists(): print((T / "ssh/log").read_text()[-1500:])
    shutil.rmtree(T, ignore_errors=True)
print(f"{PART}: {'all passed' if not failed else 'FAILED: ' + ', '.join(failed)}"); sys.exit(bool(failed))
