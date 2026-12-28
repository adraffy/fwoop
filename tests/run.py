#!/usr/bin/env python3
"""Runs two separate Fwoop computers on this Mac and checks LAN, SSH and security.
Everything lives in a temporary folder. The SSH server is private to this test and
only listens on 127.0.0.1, so your Mac's own settings and SSH keys aren't touched.

Runs every part at once, then the speed check alone so its numbers are fair.
Usage: run.py [pair|lan|ssh|many|speed]"""
import getpass, hashlib, json, os, pathlib, re, select, shutil, socket, subprocess, sys, tempfile, threading, time

BIN = str(pathlib.Path(__file__).resolve().parent.parent / "core/target/release/fwoop")
PARTS = ["pair", "lan", "ssh", "many"]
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
        self.trash = T / f"{name}-trash"; self.trash.mkdir()     # so your real Trash is left alone
        self.env = {**os.environ, "FWOOP_HOME": str(self.home), "FWOOP_PORT": str(self.port), "FWOOP_FIND_PORT": str(FIND), "FWOOP_TRASH": str(self.trash), "FWOOP_RETRY_SECONDS": "2"}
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
        dead = subprocess.Popen([BIN, "pair", "--json", real], env=b.env, stdout=subprocess.PIPE, text=True) # Finishes later; it looks for a while.
        lone = T / "lone"; ask = lambda w: subprocess.run([BIN, w], env={**os.environ, "FWOOP_HOME": str(lone)}, capture_output=True, text=True).stdout
        toml = (pathlib.Path(BIN).parents[2] / "Cargo.toml").read_text(); v = re.search(r'^version = "(.*)"', toml, re.M)[1]
        check("it says its version", ask("version") == ask("--version") == f"fwoop {v}\n", ask("version").strip())
        check("asking for help or the version leaves nothing behind", "fwoop pair" in ask("help") and not lone.exists())
        check("keys are private files", oct((a.home / "identity.json").stat().st_mode & 0o777) == "0o600" and oct(a.home.stat().st_mode & 0o777) == "0o700")

    if PART in ("lan", "many"):
        a.serve()
    if PART == "pair":
        a.serve(); b.serve()      # as when the app is open on both
        def show(c, **env):
            p = subprocess.Popen([BIN, "pair", "--json"], env={**c.env, **env}, stdout=subprocess.PIPE, text=True); procs.append(p)
            return p, json.loads(p.stdout.readline())
        nobody = subprocess.Popen([BIN, "pair", "--json", "00000-00000"], env={**stranger.env, "FWOOP_FIND_PORT": str(free_port())}, stdout=subprocess.PIPE, text=True)
        quick, e = show(stranger, FWOOP_CODE_SECONDS="1")
        check("a code that runs out says so", e["seconds"] == 1 and "ran out" in json.loads(quick.stdout.readline())["message"])
        p, e = show(a); own, e2 = show(b)
        b.json("pair", "00000-00000")
        check("the computer showing a code hears about a wrong one", json.loads(p.stdout.readline()) == {"event": "wrong_code", "left": 4})
        check("entering a code leaves your own code alone", own.poll() is None and not select.select([own.stdout], [], [], 0)[0])
        r = b.json("pair", e["code"])
        check("pairs while both show a code and both apps are open", r == {"event": "paired", "name": "mini"} and json.loads(p.stdout.readline()) == {"event": "paired", "name": "book"}, str(r))
        hears = lambda c, name: wait(lambda: {"event": "peers", "added": name} in c.events)
        check("both apps hear about it without being asked", hears(a, "book") and hears(b, "mini"))
        own.terminate(); own.wait(5)
        for x, y in ((a, "book"), (b, "mini")):
            r = x.json("peers", "--check", "--via", "lan")["peers"]
            check(f"{x.name} sees {y} straight away, without a restart", [(q["name"], q["via"]) for q in r] == [(y, "LAN")], str(r))
            check(f"and says where {y} is", r[0]["addr"].endswith(f":{(a if y == 'mini' else b).port}") and r[0]["ssh"] is None, r[0]["addr"])
        p, e = show(a)
        for _ in range(5): stranger.json("pair", "00000-00000")
        said = [json.loads(l) for l in p.stdout]
        check("five wrong tries end the code", [s.get("left") for s in said[:-1]] == [4, 3, 2, 1] and "too many" in said[-1]["message"], str(said[-1]))

        # A computer that answers but can't be connected to, as behind a firewall.
        shut = free_port(); lonely = free_port()
        def answer():
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEPORT, 1); s.bind(("", lonely))
            s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton("239.255.77.83") + socket.inet_aton("127.0.0.1"))
            while True:
                m, who = s.recvfrom(64); s.sendto(m[:5] + b"p" + m[6:22] + shut.to_bytes(2, "big"), who)
        threading.Thread(target=answer, daemon=True).start()
        blocked = subprocess.Popen(["sandbox-exec", "-p", '(version 1)(allow default)(deny network-outbound (remote udp "*:*"))', BIN, "pair", "--json", "00000-00000"],
                                   env=stranger.env, stdout=subprocess.PIPE, text=True)
        r = stranger.json("pair", "00000-00000", env={"FWOOP_FIND_PORT": str(lonely)})
        check("a firewall isn't mistaken for a wrong code", "couldn't connect" in r["message"], r["message"])
        r = json.loads(blocked.communicate(timeout=20)[0]); check("says when macOS blocks the local network", "Local Network" in r["message"], r["message"])
        r = json.loads(nobody.communicate(timeout=20)[0]); # macOS may be blocking whatever started this test, in which case saying so is the right answer.
        def allowed():
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                try: s.sendto(b"x", ("239.255.77.83", lonely)); return True
                except OSError: return False
        want = "no other computer" if allowed() else "Local Network"
        check("says when nobody is showing a code", want in r["message"], r["message"])
        check("failed attempts save nothing", stranger.json("peers")["peers"] == [])

        # Where received files go. HOME points into this test's folder, so your real Downloads is safe.
        me = T / "me"; me.mkdir(); env = {k: v for k, v in os.environ.items() if k != "FWOOP_HOME"} | {"HOME": str(me)}
        folder = lambda *a: subprocess.run([BIN, "folder", *a], env=env, capture_output=True, text=True).stdout.strip()
        check("files go to Downloads unless you choose", folder() == folder("--check") == str(me / "Downloads"))
        (me / "Downloads").chmod(0o500)
        check("falls back if Downloads is off limits", folder("--check") == str(me / "Fwoop")); (me / "Downloads").chmod(0o700)
        check("checking a folder leaves nothing in it", tree(me / "Downloads") == {} and tree(me / "Fwoop") == {})
        new = T / "My Files"; new.mkdir(); (T / "one.txt").write_text("first")
        r = b.json("folder", new); a.json("send", T / "one.txt")
        check("a folder you choose is used at once", r["path"] == str(new.resolve()) and (new / "one.txt").read_text() == "first", str(r))
        r = b.json("folder", T / "missing"); check("a missing folder is refused", r["event"] == "error" and b.json("folder")["path"] == str(new.resolve()), r.get("message"))

    b_started = PART not in ("ssh", "pair")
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
        one = src / "one.txt"; got = lambda n: (b.inbox / n).read_text() if (b.inbox / n).is_file() else None
        before = tree(b.inbox); r = a.json("send", src / "Trip", one)
        check("an exact copy isn't added twice", tree(b.inbox) == before and r.get("already") == 2, str(r)[:200])
        check("and both sides hear about that", wait(lambda: any(e.get("already") == 2 and len(e["paths"]) == 2 for e in b.events)))
        one.write_text("other"); r = a.json("send", one)
        check("nothing is overwritten", (got("one.txt"), got("one 2.txt"), r.get("already")) == ("first", "other", 0), str(r)[:200])
        check("replacing is off until it's switched on", b.run("replace").stdout == "off\n" and b.run("replace", "on").stdout == "on\n" and b.run("replace", "maybe").returncode == 1)
        one.write_text("newest"); a.json("send", one)
        check("replacing puts the old one in the Trash", (got("one.txt"), got("one 2.txt"), got("one 3.txt"), tree(b.trash).keys()) == ("newest", "other", None, {"one.txt"}) and (b.trash / "one.txt").read_text() == "first")
        check("and the app hears about it", wait(lambda: any(e.get("replaced") == 1 for e in b.events)))
        (T / "v2/Trip").mkdir(parents=True); (T / "v2/Trip/only.txt").write_text("new"); a.json("send", T / "v2/Trip")
        check("a replaced folder goes to the Trash whole", tree(b.inbox / "Trip").keys() == {"only.txt"} and tree(b.trash / "Trip") == want)
        (T / "v3").mkdir(); (T / "v3/Trip").write_text("a file"); a.json("send", T / "v3/Trip")
        check("a file never replaces a folder", tree(b.inbox / "Trip").keys() == {"only.txt"} and got("Trip 2") == "a file")
        b.trash.chmod(0o500); one.write_text("last"); a.json("send", one); b.trash.chmod(0o700)
        check("if the Trash isn't available, both are kept", (got("one.txt"), got("one 3.txt")) == ("newest", "last"))
        r = a.json("send", "--text", input="Shopping: milk/eggs\nmore")
        check("a note becomes a named file", (b.inbox / "Shopping milk eggs.txt").read_text() == "Shopping: milk/eggs\nmore", str(r.get("names")))
        a.json("send", "--clipboard", input="for your clipboard")
        check("text reaches the other clipboard", wait(lambda: any(e.get("text") == "for your clipboard" for e in b.events)))
        b.clip = {"files": [str(src / "Trip")]}
        r = a.json("paste", here)
        check("copy there, paste here: folder", tree(here / "Trip") == want, str(r)[:160])
        r = a.json("paste", here); check("pasting it again doesn't add a second copy", r["already"] == 1 and [p.name for p in here.iterdir()] == ["Trip"], str(r)[:160])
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

        check("a used code is dead", json.loads(dead.communicate(timeout=20)[0])["event"] == "error")

        # Listen in on a real transfer through a tap in the middle.
        tap = socket.create_server(("127.0.0.1", 0)); wire = bytearray(); flip = {"on": False}
        # Drops the connection after so many bytes one way, a number of times. Or stalls it, as when Wi-Fi vanishes.
        cut = {"times": 0, "after": 0, "up": True, "stall": False}
        def relay():
            while True:
                c, _ = tap.accept()
                try: s = socket.create_connection(("127.0.0.1", b.port))
                except OSError: c.close(); continue
                def go(x, y, up):
                    total = 0
                    try:
                        while d := x.recv(65536):
                            if up == cut["up"] and cut["times"] and total > cut["after"]:
                                if cut["stall"]: time.sleep(3)
                                cut["times"] -= 1; cut["after"] = cut.get("then", cut["after"]); break
                            if len(wire) < 10_000_000: wire.extend(d)
                            d = bytearray(d)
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
        big = src / "big.bin"; big.write_bytes(os.urandom(5_000_000)); (b.inbox / "big.bin").write_text("old"); before = tree(b.inbox), tree(b.trash); flip["on"] = True; through()
        unfinished = lambda: json.loads(p.read_text()) if (p := b.home / "unfinished.json").exists() else {}
        cut.update(times=99, after=1_000_000)
        r = a.json("send", big); gone = wait(lambda: any(e["event"] == "receiving_ended" and e["problem"] for e in b.events))
        check("the app hears that it didn't finish", gone, str(b.events[-1]))
        check("if it keeps dropping, it says so and leaves nothing", r["event"] == "error" and (tree(b.inbox), tree(b.trash)) == before and unfinished() == {}, r.get("message"))
        cut.update(times=0); flip["on"] = True; through(); r = a.json("send", big)
        check("a tampered part is thrown away, and sent again", not flip["on"] and r["event"] == "sent" and (b.inbox / "big.bin").read_bytes() == big.read_bytes() and tree(b.trash).keys() - before[1].keys() == {"big.bin"}, str(r)[:200])

        # Dropped connections.
        def events(kind): return [e for e in b.events if e["event"] == kind]
        hidden = lambda d=b.inbox: list(d.glob(".fwoop-*"))
        def said(c, *args, **k): return [json.loads(l) for l in c.run(*args, "--json", **k).stdout.splitlines()]
        film = src / "film.mov"; film.write_bytes(os.urandom(60_000_000)); size = 60_000_000
        cut.update(times=2, after=20_000_000); through(); arrived = len(events("received")); out = said(a, "send", film); r = out[-1]
        check("a transfer that drops twice finishes by itself", r["event"] == "sent" and cut["times"] == 0 and (b.inbox / "film.mov").read_bytes() == film.read_bytes(), str(r)[:200])
        check("and carries on from where it was", size * 0.6 < r["reused"] < size, f"{r['reused'] / 1e6:.0f} of {size / 1e6:.0f} MB kept")
        check("the sender says it's reconnecting", [e["event"] for e in out if e["event"] in ("waiting", "checking")] == ["checking", "waiting", "checking", "waiting", "checking"], str([e["event"] for e in out]))
        time.sleep(0.2); check("the other app sees one transfer, and hears once", len(events("received")) == arrived + 1 and len(events("receiving_paused")) >= 2 and len({e["id"] for e in events("receiving") if e["name"] == "film.mov"}) <= 1)
        check("nothing is left over", not hidden() and unfinished() == {})

        film.write_bytes(os.urandom(size)); b.run("replace", "off"); cut.update(times=1, stall=True); through()
        p = subprocess.Popen([BIN, "send", str(film), "--json"], env=a.env, stdout=subprocess.PIPE, text=True); procs.append(p)
        wait(lambda: any(f.stat().st_size > 15_000_000 for f in b.inbox.glob(".fwoop-*/files/*")), 10); b.p.kill(); b.p.wait(5)
        r = json.loads(p.communicate(timeout=30)[0].splitlines()[-1])
        check("if the other computer goes away, it says how to carry on", r["event"] == "error" and "carry on" in r["message"] and len(hidden()) == 1 and not (b.inbox / "film 2.mov").exists(), r.get("message"))
        cut.update(times=0, stall=False); b.events.clear(); b.serve(); time.sleep(0.2); r = a.json("send", film)
        check("sending it again later carries on, even after a restart there", r["event"] == "sent" and r["reused"] > 10_000_000 and (b.inbox / "film 2.mov").read_bytes() == film.read_bytes() and not hidden(), str(r)[:200])

        film.write_bytes(os.urandom(size)); b.clip = {"files": [str(film)]}; b.events.clear(); cut.update(times=2, after=20_000_000, up=False); through()
        r = said(a, "paste", here)[-1]
        check("a paste that drops carries on too", r["event"] == "pasted" and r["reused"] > size * 0.6 and (here / "film.mov").read_bytes() == film.read_bytes() and not hidden(here), str(r)[:200])
        check("without asking for the clipboard again", len(events("clipboard_wanted")) == 1 and cut["times"] == 0)

        cut.update(times=99, up=True, then=0); film.write_bytes(os.urandom(size)); through(); a.json("send", film); left = hidden()
        b.stop(); b.env["FWOOP_KEEP_SECONDS"] = "1"; time.sleep(1.1); b.events.clear(); b.serve(); swept = wait(lambda: not hidden())
        check("what nobody carries on with is cleaned up", len(left) == 1 and swept and unfinished() == {}, f"{len(left)} left, then {len(hidden())}")
        cut.update(times=0)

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
        seen = len(b.events); r = c.json("send", src / "one.txt", "--via", "ssh", env=ssh)
        check("an exact copy over SSH isn't added twice", r.get("already") == 1 and not (b.inbox / "one 2.txt").exists() and wait(lambda: any(e.get("already") == 1 for e in b.events[seen:])), str(r)[:160])
        c.json("send", "--clipboard", "--via", "ssh", input="via ssh", env=ssh)
        check("text reaches the other clipboard over SSH", wait(lambda: any(e.get("text") == "via ssh" for e in b.events)))
        film = src / "film.mov"
        def drop(where, *args):
            """Ends the SSH program partway through, as when a connection dies."""
            film.write_bytes(os.urandom(200_000_000))
            p = subprocess.Popen([BIN, *map(str, args), "--via", "ssh", "--json"], env={**c.env, **ssh}, stdout=subprocess.PIPE, text=True); procs.append(p)
            wait(lambda: any(f.stat().st_size > 40_000_000 for f in where.glob(".fwoop-*/files/*")), 20)
            cut = subprocess.run(["pkill", "-P", str(p.pid)]).returncode == 0
            return cut, [json.loads(l) for l in p.communicate(timeout=60)[0].splitlines()]
        same = lambda p: hashlib.sha256(pathlib.Path(p).read_bytes()).digest() == hashlib.sha256(film.read_bytes()).digest()
        cut, out = drop(b.inbox, "send", film); r = out[-1]
        check("a send over SSH carries on after a drop", cut and r["event"] == "sent" and r["reused"] > 30_000_000 and {"event": "waiting"} in out and same(b.inbox / "film.mov") and not list(b.inbox.glob(".fwoop-*")), str(r)[:200])
        b.clip = {"files": [str(film)]}; b.events.clear(); cut, out = drop(here, "paste", here); r = out[-1]
        check("and so does a paste", cut and r["event"] == "pasted" and r["reused"] > 30_000_000 and same(here / "film.mov") and sum(e["event"] == "clipboard_wanted" for e in b.events) == 1, str(r)[:200])
        said = c.run("peers", "--check", "--via", "ssh", env=ssh).stdout
        check("it says which address SSH uses", "over SSH at book-ssh" in said and c.json("peers")["peers"][0]["ssh"] == "book-ssh", said.strip())
        r = c.json("send", src / "one.txt", env=ssh)
        check("the same pairing also works over LAN", r.get("via") == "LAN", str(r)[:160])
        # A Mac with the app in an odd place and no fwoop command. This stand-in for ssh runs the command here, with a bare
        # PATH and HOME in this test's folder, so your real settings are safe.
        far = T / "far home"; far.mkdir(); odd = T / "Odd Place/Fwoop.app/Contents/Helpers"; odd.mkdir(parents=True); shutil.copy2(BIN, odd / "fwoop")
        env = {k: v for k, v in os.environ.items() if k != "FWOOP_HOME"} | {"HOME": str(far), "PATH": "/usr/bin:/bin", "FWOOP_PORT": str(free_port()), "FWOOP_FIND_PORT": str(free_port())}
        script = T / "bare-ssh"; script.write_text("#!/usr/bin/env python3\nimport os, sys\n" + f"os.execve('/bin/sh', ['sh', '-c', sys.argv[-1]], {env!r})\n"); script.chmod(0o755)
        link = far / ".fwoop/fwoop"; bare = {"FWOOP_SSH": str(script)}; seeker = Computer("seeker")
        app = subprocess.Popen([odd / "fwoop", "serve", "--app", "--name", "far"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True); procs.append(app)
        app.stdout.readline(); r = seeker.json("pair", "--ssh", "me@far", env=bare)
        check("SSH finds the app wherever it is, without the fwoop command", r == {"event": "paired", "name": "far"} and os.readlink(link) == str((odd / "fwoop").resolve()), str(r))
        app.stdin.close(); app.wait(5); moved = T / "Moved/Fwoop.app/Contents/Helpers"; moved.mkdir(parents=True); (odd / "fwoop").rename(moved / "fwoop")
        app = subprocess.Popen([moved / "fwoop", "serve", "--app"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True); procs.append(app); app.stdout.readline()
        r = seeker.json("send", src / "one.txt", "--via", "ssh", env=bare)
        check("and again after the app moves", r["event"] == "sent" and os.readlink(link) == str((moved / "fwoop").resolve()), str(r)[:200])
        app.stdin.close(); app.wait(5)
        if not any(os.access(p, os.X_OK) for p in ("/opt/homebrew/bin/fwoop", "/usr/local/bin/fwoop", "/Applications/Fwoop.app/Contents/Helpers/fwoop")):
            link.unlink(); r = seeker.json("peers", "--check", "--via", "ssh", env=bare)["peers"][0]
            check("if it was never opened there, it says to open it", "Open the Fwoop app" in r["why"], r["why"])

        d = Computer("travel"); r = d.json("pair", "--ssh", "book-ssh", "--ssh-command", remote, env=ssh)
        check("the app hears when a computer pairs with it through SSH", r["event"] == "paired" and wait(lambda: {"event": "peers", "added": "travel"} in b.events), str(r))
        b.run("forget", "travel"); check("and when one is forgotten", wait(lambda: {"event": "peers", "added": None} in b.events))
        r = c.json("pair", "--ssh", "-oProxyCommand=touch /tmp/x", env=ssh); check("a host can't smuggle in SSH options", "valid" in r.get("message", ""))
        r = c.json("pair", "--ssh", "nowhere.invalid", env=ssh); check("a bad host gives a clear error", r["event"] == "error", r.get("message"))

    if PART == "speed":
        huge = T / "huge.bin"
        with open(huge, "wb") as fh:
            blk = os.urandom(1 << 20)
            for _ in range(300): fh.write(blk)
        for via in ("lan", "ssh"):
            (b.inbox / "huge.bin").unlink(missing_ok=True)
            out = [json.loads(l) for l in c.run("send", huge, "--via", via, "--json", env=ssh).stdout.splitlines()]; r = out[-1]
            steps = [(e["bytes"], e["total"], e["name"]) for e in out if e["event"] == "progress"]
            check(f"the sender can follow it over {via}", steps and steps == sorted(steps) and all(0 < n < t == 300 << 20 and w == "huge.bin" for n, t, w in steps), f"{len(steps)} reports")
            check(f"300 MB over {via}", r.get("bytes") == 300 << 20, f"{(300 << 20) / 1e6 / (r['ms'] / 1000):.0f} MB/s" if "ms" in r else str(r)[:160])
        r = c.json("send", huge); check("sending the same 300 MB again only compares it", r["reused"] == 300 << 20 and r["already"] == 1, f"{r['ms']} ms")
        steps = [(e["bytes"], e["total"], e["name"]) for e in b.events if e["event"] == "receiving"]
        check("the receiving app can follow it too", steps and all(0 < n <= t == 300 << 20 and w == "huge.bin" for n, t, w in steps), f"{len(steps)} reports")
    if PART == "many":
        many = T / "many"; many.mkdir()
        for i in range(5000): (many / f"{i}.txt").write_text(str(i))
        r = a.json("send", many); check("5,000 small files", r.get("files") == 5000 and tree(b.inbox / "many") == tree(many), f"{r.get('ms')} ms")
        (many / "7.txt").write_text("x"); (many / "new.txt").write_text("new"); r = a.json("send", many)
        check("after changing one and adding one, only those are sent", r["bytes"] - r["reused"] == 4 and tree(b.inbox / "many 2") == tree(many), f"{r.get('ms')} ms")
        b.run("replace", "on"); (many / "8.txt").unlink(); r = a.json("send", many)
        check("and with Replace on, the folder is brought up to date", r["bytes"] - r["reused"] == 4 and tree(b.inbox / "many") == tree(many) and len(tree(b.trash / "many")) == 5000, f"{r.get('ms')} ms")
        check("no leftovers", not list(b.inbox.glob(".fwoop-*")))
finally:
    for p in procs:
        if p.poll() is None: p.terminate()
    if failed and (T / "ssh/log").exists(): print((T / "ssh/log").read_text()[-1500:])
    shutil.rmtree(T, ignore_errors=True)
print(f"{PART}: {'all passed' if not failed else 'FAILED: ' + ', '.join(failed)}"); sys.exit(bool(failed))
