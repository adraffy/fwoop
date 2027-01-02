#!/usr/bin/env python3
"""Runs separate Fwoop computers on this one, a Mac or a Windows PC, and checks finding, addresses, transfers and security.
Everything lives in a temporary folder, so your own Fwoop, its settings and your files aren't touched.

Runs every part at once, then the speed check alone so its numbers are fair.
Usage: run.py [pair|lan|address|many|later|shell|speed]"""
import hashlib, json, os, pathlib, queue, random, re, shutil, socket, subprocess, sys, tempfile, threading, time

WINDOWS = os.name == "nt"
if WINDOWS and not sys.flags.utf8_mode: # Everything Fwoop reads and prints is UTF-8.
    sys.exit(subprocess.run([sys.executable, "-X", "utf8", __file__, *sys.argv[1:]]).returncode)
BIN = str(pathlib.Path(__file__).resolve().parent.parent / "core/target/release" / ("fwoop.exe" if WINDOWS else "fwoop"))
PARTS = ["pair", "lan", "address", "many", "later", "shell"]
if len(sys.argv) < 2:
    runs = [subprocess.Popen([sys.executable, "-X", "utf8", __file__, p], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) for p in PARTS]
    bad = 0
    for r in runs: print(r.communicate(timeout=240)[0], end="", flush=True); bad |= r.returncode
    sys.exit(bad | subprocess.run([sys.executable, __file__, "speed"], timeout=120).returncode)
PART = sys.argv[1]
T = pathlib.Path(tempfile.mkdtemp(prefix="fwoop-", dir=None if WINDOWS else "/tmp"))
if WINDOWS: T = T.resolve() # Not a short name like RUNNER~1.
TEMP = T / "temp"; TEMP.mkdir() # The tests' own files mustn't count as temporary ones, or Fwoop would copy them to be safe.
procs, failed = [], []
FIND = None

def check(name, ok, extra=""):
    print(("ok    " if ok else "FAIL  ") + name + (f"   {extra}" if extra else ""), flush=True)
    if not ok: failed.append(name)

def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0)); return s.getsockname()[1]

def find_port():
    """Searches use UDP, so a port that's free for TCP may be taken. Systems hand out higher ones than these by themselves."""
    while True:
        with socket.socket(type=socket.SOCK_DGRAM) as s:
            n = random.randrange(20000, 40000)
            try: s.bind(("", n)); return n
            except OSError: pass

FIND = find_port()

class Computer:
    def __init__(self, name, find=None):
        """Computers with a different `find` can't find each other by searching, as if on different networks."""
        self.name, self.home, self.port = name, T / name, free_port()
        self.trash = T / f"{name}-trash"; self.trash.mkdir()     # so your real Trash is left alone
        self.env = {**os.environ, "FWOOP_HOME": str(self.home), "FWOOP_PORT": str(self.port), "FWOOP_FIND_PORT": str(find or FIND), "FWOOP_TRASH": str(self.trash), "FWOOP_RETRY_SECONDS": "2", **dict.fromkeys(("TMPDIR", "TMP", "TEMP"), str(TEMP))}
        self.clip, self.events, self.p = {}, [], None
        self.shell = {} # What the app says when it's asked to run something: {} once it has, or a problem.
        self.run("name", name)
    def run(self, *a, input=None, env={}, cwd=None):
        return subprocess.run([BIN, *map(str, a)], input=input, capture_output=True, text=True,
                              env={**self.env, **env}, cwd=cwd, timeout=120)
    def json(self, *a, **k):
        r = self.run(*a, "--json", **k)
        return json.loads(r.stdout.strip().splitlines()[-1])
    def serve(self):
        """Stands in for the native app: answers clipboard questions from self.clip, and only notes down commands."""
        p = self.p = subprocess.Popen([BIN, "serve", "--app"], env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        procs.append(p)
        def pump():
            for line in p.stdout:
                e = json.loads(line); self.events.append(e)
                if e["event"] == "clipboard_wanted":
                    p.stdin.write(json.dumps({"id": e["id"], **self.clip}) + "\n"); p.stdin.flush()
                if e["event"] == "command" and self.shell is not None:
                    p.stdin.write(json.dumps({"id": e["id"], **self.shell}) + "\n"); p.stdin.flush()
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

def no_writing(p, on):
    """Makes a folder refuse new files, or lets it have them again."""
    if WINDOWS: subprocess.run(["icacls", str(p), *(["/deny", "*S-1-1-0:(W)"] if on else ["/remove:d", "*S-1-1-0"])], check=True, capture_output=True)
    else: p.chmod(0o500 if on else 0o700)

def hidden_by_system(p):
    return not WINDOWS or bool(p.stat().st_file_attributes & 2)

def tree(p):
    return {str(f.relative_to(p)): (hashlib.sha256(f.read_bytes()).hexdigest() if f.is_file() else "dir")
            for f in sorted(p.rglob("*"))}

def pair(a, b, code=None):
    p = subprocess.Popen([BIN, "pair", "--json"], env=a.env, stdout=subprocess.PIPE, text=True); procs.append(p)
    real = json.loads(p.stdout.readline())["code"]
    r = b.json("pair", code or real)
    return p, real, r

def tap(to):
    """Sits in the middle of every connection to a computer, to listen in or get in the way."""
    door = socket.create_server(("127.0.0.1", 0)); wire = bytearray(); flip = {"on": False}
    # Drops the connection after so many bytes one way, a number of times. Or stalls it, as when Wi-Fi vanishes.
    cut = {"times": 0, "after": 0, "up": True, "stall": False}
    def relay():
        while True:
            c, _ = door.accept()
            try: s = socket.create_connection(("127.0.0.1", to.port))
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
    return door.getsockname()[1], wire, flip, cut

try:
    a, b, stranger = Computer("mini"), Computer("book"), Computer("stranger")

    p, real, _ = pair(a, b, "00000-00000") if PART == "lan" else (None, None, None)
    if PART in ("many", "speed", "later", "shell"):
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
        if not WINDOWS: # There, your home folder is what keeps others out.
            check("keys are private files", oct((a.home / "identity.json").stat().st_mode & 0o777) == "0o600" and oct(a.home.stat().st_mode & 0o777) == "0o700")

    if PART in ("lan", "many"):
        a.serve()
    if PART == "later":
        a.env["FWOOP_LATER_SECONDS"] = "60"; a.serve()      # Long enough to show what isn't down to just trying again.
    if PART == "pair":
        a.serve(); b.serve()      # as when the app is open on both
        def show(c, **env):
            p = subprocess.Popen([BIN, "pair", "--json"], env={**c.env, **env}, stdout=subprocess.PIPE, text=True); procs.append(p)
            return p, json.loads(p.stdout.readline())
        nobody = subprocess.Popen([BIN, "pair", "--json", "00000-00000"], env={**stranger.env, "FWOOP_FIND_PORT": str(find_port())}, stdout=subprocess.PIPE, text=True)
        quick, e = show(stranger, FWOOP_CODE_SECONDS="1")
        check("a code that runs out says so", e["seconds"] == 1 and "ran out" in json.loads(quick.stdout.readline())["message"])
        p, e = show(a); own, e2 = show(b); heard = queue.Queue(); threading.Thread(target=lambda: [heard.put(l) for l in own.stdout], daemon=True).start()
        b.json("pair", "00000-00000")
        check("the computer showing a code hears about a wrong one", json.loads(p.stdout.readline()) == {"event": "wrong_code", "left": 4})
        check("entering a code leaves your own code alone", own.poll() is None and heard.empty())
        r = b.json("pair", e["code"])
        check("pairs while both show a code and both apps are open", r == {"event": "paired", "name": "mini"} and json.loads(p.stdout.readline()) == {"event": "paired", "name": "book"}, str(r))
        hears = lambda c, name: wait(lambda: {"event": "peers", "added": name} in c.events)
        check("both apps hear about it without being asked", hears(a, "book") and hears(b, "mini"))
        own.terminate(); own.wait(5)
        for x, y in ((a, "book"), (b, "mini")):
            r = x.json("peers", "--check")["peers"]
            check(f"{x.name} sees {y} straight away, without a restart", [(q["name"], q["via"]) for q in r] == [(y, "LAN")], str(r))
            check(f"and says where {y} is", r[0]["addr"].endswith(f":{(a if y == 'mini' else b).port}") and r[0]["at"] == r[0]["addr"], r[0]["addr"])
            check("and what it's called there", re.fullmatch(r"[A-Za-z0-9-]+\.local", r[0]["host"] or "") is not None and r[0]["address"] is None)
        p, e = show(a)
        for _ in range(5): stranger.json("pair", "00000-00000")
        said = [json.loads(l) for l in p.stdout]
        check("five wrong tries end the code", [s.get("left") for s in said[:-1]] == [4, 3, 2, 1] and "too many" in said[-1]["message"], str(said[-1]))

        # A computer that answers but can't be connected to, as behind a firewall.
        shut = free_port(); lonely = find_port()
        def answer():
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR if WINDOWS else socket.SO_REUSEPORT, 1); s.bind(("", lonely))
            s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton("239.255.77.83") + socket.inet_aton("127.0.0.1"))
            while True:
                try: m, who = s.recvfrom(64)
                except ConnectionResetError: continue # How Windows says an earlier answer wasn't wanted.
                s.sendto(m[:5] + b"p" + m[6:22] + shut.to_bytes(2, "big"), who)
        threading.Thread(target=answer, daemon=True).start()
        blocked = None if WINDOWS else subprocess.Popen(["sandbox-exec", "-p", '(version 1)(allow default)(deny network-outbound (remote udp "*:*"))', BIN, "pair", "--json", "00000-00000"],
                                   env=stranger.env, stdout=subprocess.PIPE, text=True)
        r = stranger.json("pair", "00000-00000", env={"FWOOP_FIND_PORT": str(lonely)})
        check("a firewall isn't mistaken for a wrong code", "couldn't connect" in r["message"], r["message"])
        if blocked: r = json.loads(blocked.communicate(timeout=20)[0]); check("says when macOS blocks the local network", "Local Network" in r["message"], r["message"])
        r = json.loads(nobody.communicate(timeout=20)[0]); # macOS may be blocking whatever started this test, in which case saying so is the right answer.
        def allowed():
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                try: s.sendto(b"x", ("239.255.77.83", lonely)); return True
                except OSError: return False
        want = "no other computer" if allowed() else "Local Network"
        check("says when nobody is showing a code", want in r["message"], r["message"])
        check("failed attempts save nothing", stranger.json("peers")["peers"] == [])

        # Where received files go. HOME points into this test's folder, so your real Downloads is safe.
        me = T / "me"; me.mkdir(); env = {k: v for k, v in os.environ.items() if k != "FWOOP_HOME"} | {"USERPROFILE" if WINDOWS else "HOME": str(me)}
        folder = lambda *a: subprocess.run([BIN, "folder", *a], env=env, capture_output=True, text=True).stdout.strip()
        check("files go to Downloads unless you choose", folder() == folder("--check") == str(me / "Downloads"))
        no_writing(me / "Downloads", True)
        check("falls back if Downloads is off limits", folder("--check") == str(me / "Fwoop")); no_writing(me / "Downloads", False)
        check("checking a folder leaves nothing in it", tree(me / "Downloads") == {} and tree(me / "Fwoop") == {})
        new = T / "My Files"; new.mkdir(); (T / "one.txt").write_text("first")
        r = b.json("folder", new); a.json("send", T / "one.txt")
        check("a folder you choose is used at once", r["path"] == str(new.resolve()) and (new / "one.txt").read_text() == "first", str(r))
        # A home folder's hidden files are its settings, so nobody gets to add to them unseen.
        own = T / "own"; (own / ".config").mkdir(parents=True); (own / ".config/a").write_text("mine"); dots = T / "dots"
        for n in (".ssh/authorized_keys", ".config/a", "Code/.git/config"): (dots / n).parent.mkdir(parents=True, exist_ok=True); (dots / n).write_text("theirs")
        c = Computer("homey"); c.env["USERPROFILE" if WINDOWS else "HOME"] = str(own); c.run("folder", own); c.run("replace", "on"); c.serve(); pair(a, c)
        all_dots = [dots / n for n in (".ssh", ".config", "Code")]; r = a.json("send", "--to", "homey", *all_dots); seen = sorted(p.name for p in own.iterdir())
        check("hidden things sent to a home folder arrive in plain sight", seen == [".config", "Code", "config", "ssh"] and r["names"] == ["ssh", "config", "Code"], f"{seen} {r}")
        check("the ones already there aren't touched, and deeper ones stay hidden", (own / ".config/a").read_text() == "mine" and (own / "Code/.git/config").is_file() and tree(c.trash) == {})
        a.clip = {"files": [str(dots / ".ssh")]}; r = c.json("paste", "--from", "mini", own); a.clip = {}
        check("but pasting there keeps their names", (own / ".ssh/authorized_keys").is_file(), str(r)[:200])
        c.stop(); c.run("folder", new); c.events.clear(); c.serve(); r = a.json("send", "--to", "homey", dots / ".config")
        check("and so does sending to any other folder", (new / ".config/a").is_file(), str(r)[:200]); c.stop()
        r = b.json("folder", T / "missing"); check("a missing folder is refused", r["event"] == "error" and b.json("folder")["path"] == str(new.resolve()), r.get("message"))

    if PART == "shell":
        ran = lambda c=b: [(e["from"], e["command"]) for e in c.events if e["event"] == "command"]
        run_there = lambda command, c=a, **k: c.json("send", "--shell", "--to", "book" if c is not b else "mini", input=command, **k)
        r = run_there("whoami", env={"FWOOP_RETRY_SECONDS": "1"})
        check("a command for a computer that's away fails, and doesn't wait", r["event"] == "error" and "can't reach" in r["message"] and a.json("waiting")["items"] == [], str(r))
        r = a.run("send", "--shell", "--wait", input="whoami"); check("even when asked to", r.returncode == 1 and "can't wait" in r.stderr, r.stderr)
        p = subprocess.Popen([BIN, "serve"], env=b.env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True); procs.append(p)
        wait(lambda: b.json("peers", "--check") and a.json("peers", "--check")["peers"][0]["via"])
        b.run("commands", "mini", "on"); r = run_there("whoami"); b.run("commands", "mini", "off"); p.kill(); p.wait(5)
        check("nor can it run where the app isn't open", r["event"] == "error" and "isn't running there" in r["message"], str(r))

        a.serve(); b.serve()
        r = run_there("whoami")
        check("commands are refused until they're allowed", r["event"] == "error" and "Allow Shell Commands" in r["message"] and ran() == [], str(r))
        check("and that computer's app hears that it was tried", wait(lambda: {"event": "command_refused", "from": "mini"} in b.events))
        check("it says they're off", b.run("commands", "mini").stdout == "off\n" and b.json("peers")["peers"][0]["commands"] is False)
        bad = [b.run("commands", *w).returncode for w in ((), ("mini", "maybe"), ("nobody", "on"))]
        check("only on or off will do, for a computer it knows", bad == [1, 1, 1] and b.run("commands", "mini").stdout == "off\n", str(bad))
        n = len(b.events); r = b.json("commands", "mini", "on")
        check("they can be allowed", r == {"event": "commands", "name": "mini", "on": True} and b.json("peers")["peers"][0]["commands"] is True, str(r))
        check("and the app hears about that", wait(lambda: {"event": "peers", "added": None} in b.events[n:]))
        many = "cd ~\necho 'héllo' \"$HOME\" && ls | wc -l\n"; r = run_there(many)
        check("then a command arrives exactly as written", r["event"] == "running" and r["to"] == "book" and r["via"] == "LAN" and ran() == [("mini", many)], f"{r} {ran()}")
        run_there("one\ntwo" if WINDOWS else "one\r\ntwo") # Windows' Python adds the \r itself.
        check("with the usual line endings", ran()[-1] == ("mini", "one\ntwo"), str(ran()[-1:]))
        n = len(ran()); r = run_there("whoami", b); check("allowing it one way doesn't allow it back", "Allow Shell Commands" in r.get("message", "") and ran(a) == [], str(r))
        pair(b, stranger); r = run_there("whoami", stranger); check("nor for another paired computer", "Allow Shell Commands" in r.get("message", "") and len(ran()) == n, str(r))
        (stranger.home / "peers.json").write_text(json.dumps([{**json.loads((stranger.home / "peers.json").read_text())[0], "commands": True}])); r = run_there("whoami", stranger)
        check("and a computer can't allow itself", "Allow Shell Commands" in r.get("message", "") and len(ran()) == n, str(r))
        b.shell = {"problem": "Terminal couldn't open"}; r = run_there("whoami"); b.shell = {}
        check("if it can't start there, the reason comes back", r["event"] == "error" and r["message"] == "book: Terminal couldn't open", str(r))
        n = len(ran()); said = [run_there(c) for c in ("", " \n ", "a\0b", "x" * 100_001)]
        check("nothing, something that isn't text and something huge aren't sent", all(r["event"] == "error" for r in said) and len(ran()) == n, str(said)[:300])
        r = run_there("x" * 100_000); check("a long one is fine", r["event"] == "running" and ran()[-1][1] == "x" * 100_000, str(r)[:200])
        check("a file name with it is a mistake, not a command", a.run("send", "--shell", "ls", input="pwd").returncode == 1 and len(ran()) == n + 1)

        # The answer gets lost, after it has started. Trying again could run it twice.
        port, _, _, cut = tap(b); through = lambda: a.edit_peers(lambda d: d[0].update(last_addr=f"127.0.0.1:{port}"))
        def dropping(up, command):
            """How many times it ran, and what was said, for a connection that's cut after each number of bytes."""
            out = []
            for after in range(0, 260, 20):
                n = len(ran()); cut.update(times=1, after=after, up=up); through(); r = run_there(command); cut.update(times=0); out.append((len(ran()) - n, r))
            return out
        out = dropping(False, "echo once"); lost = [r for _, r in out if "may or may not" in r.get("message", "")]
        check("a lost answer never runs it twice, and says it may have run", all(n <= 1 for n, _ in out) and any(n == 1 and r in lost for n, r in out), str([(n, r.get("message", r["event"])) for n, r in out]))
        out = dropping(True, "echo " + "y" * 400); check("half a command never runs", all((n, r["event"]) in ((0, "error"), (1, "running"), (1, "error")) for n, r in out) and all(c == "echo " + "y" * 400 for _, c in ran()[-sum(n for n, _ in out):] or [("", "echo " + "y" * 400)]), str([(n, r.get("message", r["event"])) for n, r in out]))
        a.edit_peers(lambda d: d[0].update(last_addr=f"127.0.0.1:{b.port}"))

        nobody = Computer("nobody"); fake = {**json.loads((a.home / "peers.json").read_text())[0], "last_addr": f"127.0.0.1:{b.port}"}; (nobody.home / "peers.json").write_text(json.dumps([fake]))
        n, m = len(ran()), len(b.events); r = run_there("whoami", nobody); check("a stranger can't run anything, and nobody is told", r["event"] == "error" and "Allow" not in r["message"] and len(ran()) == n and len(b.events) == m, str(r))
        b.run("commands", "mini", "off"); r = run_there("whoami"); check("turning it off counts at once", "Allow Shell Commands" in r.get("message", "") and len(ran()) == n, str(r))
        b.run("commands", "mini", "on"); b.run("address", "mini", "off"); a.json("peers", "--check"); still = b.run("commands", "mini").stdout
        b.run("forget", "mini"); a.run("forget", "book"); pair(a, b); r = run_there("whoami")
        check("it stays on through other changes, but not after forgetting and pairing again", still == "on\n" and b.run("commands", "mini").stdout == "off\n" and "Allow Shell Commands" in r.get("message", "") and len(ran()) == n, f"{still} {r}")

    b_started = PART not in ("pair", "later", "shell")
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
        no_writing(b.trash, True); one.write_text("last"); a.json("send", one); no_writing(b.trash, False)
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
        there = lambda: sorted(p.name for p in here.rglob("*")); was = there(); r = a.run("paste", "--text", cwd=here)
        check("paste --text prints exactly the text", (r.returncode, r.stdout, r.stderr) == (0, "héllo", ""), str(r)[-200:])
        # Saved as a file too, for pasting into Finder or Explorer.
        there2 = T / "there2"; there2.mkdir(); held = lambda: {p.name: p.read_bytes().decode() for p in there2.iterdir()}
        def saved(text, *more): b.clip = {"text": text}; return a.json("paste", "--file", *more, there2)
        r = saved("Groceries: \n\nmilk\n"); check("paste --file saves text, named after its first line", r["text"] == "Groceries: \n\nmilk\n" and [pathlib.Path(p).name for p in r["paths"]] == ["Groceries.txt"] and r["why"] is None and held() == {"Groceries.txt": "Groceries: \n\nmilk\n"}, f"{r} {held()}")
        r = saved("Groceries: \n\nmilk\n"); check("the same text isn't added twice", r["already"] == 1 and len(r["paths"]) == 1 and len(held()) == 1, f"{r} {held()}")
        r = saved("Groceries\neggs"); check("and different text gets a number", r["already"] == r["replaced"] == 0 and held() == {"Groceries.txt": "Groceries: \n\nmilk\n", "Groceries 2.txt": "Groceries\neggs"}, f"{r} {held()}")
        a.run("replace", "on"); r = saved("Groceries\nham"); a.run("replace", "off")
        check("replacing works for it too", r["replaced"] == 1 and held()["Groceries.txt"] == "Groceries\nham" and (a.trash / "Groceries.txt").read_bytes() == b"Groceries: \n\nmilk\n", f"{r} {held()}")
        for f in there2.iterdir(): f.unlink()
        for text in ("../../up", "/etc/passwd", "con", "\n \n", "...", "C:\\x\x1b[0m"): saved(text)
        check("no text can choose a place outside the folder, or a name that won't work", sorted(held().values()) == sorted(["../../up", "/etc/passwd", "con", "\n \n", "...", "C:\\x\x1b[0m"]) and all(n.endswith(".txt") and n[0] not in ". " and "\x1b" not in n for n in held()), str(held()))
        for f in there2.iterdir(): f.unlink()
        b.clip = {"text": "Hello there"}; r = a.run("paste", "--file", cwd=there2); check("it says where it went, not what it was", r.returncode == 0 and "Hello there.txt" in r.stdout and "1 file(s), 11 bytes" in r.stdout and len(held()) == 1, str(r)[-300:])
        b.clip = {"files": [str(src / "one.txt")]}; r = a.json("paste", "--file", there2); check("files arrive as usual", sorted(held()) == ["Hello there.txt", "one.txt"] and r["text"] is None, str(r)[:200])
        n = len(held()); no_writing(there2, True); r = saved("No room"); b.clip = {"text": "No room"}; r2 = a.run("paste", "--file", there2); no_writing(there2, False)
        check("if it can't be saved, the text still arrives, with the reason", r["event"] == "pasted" and r["text"] == "No room" and r["paths"] == [] and "can't save to" in r["why"], str(r))
        check("in a terminal that's an error, and nothing is left behind", r2.returncode == 1 and "can't save to" in r2.stderr and len(held()) == n, f"{r2} {held()}")
        r = a.run("paste", "--file", "--text", there2); check("printing it and saving it are different things", r.returncode == 1 and "choose" in r.stderr, r.stderr)
        b.clip = {"text": "héllo"}
        if not WINDOWS:
            import pty
            def shown(text): # What a terminal gets.
                b.clip = {"text": text}; me, it = pty.openpty(); p = subprocess.run([BIN, "paste"], env=a.env, stdout=it, cwd=here, timeout=60)
                out = os.read(me, 1000).decode(); os.close(it); os.close(me); return out
            seen = [shown("no newline"), shown("a newline\n")]; check("in a terminal, it ends with a newline", seen == ["no newline\r\n", "a newline\r\n"], str(seen))
        b.clip = {"files": [str(src / "Trip"), str(src / "one.txt")]}; r = a.run("paste", "--text", cwd=here)
        check("paste --text refuses files, and saves nothing", r.returncode == 1 and r.stdout == "" and "not text" in r.stderr and there() == was, str(r)[-200:])
        r = a.run("paste", "--text", here); check("and doesn't take a folder", r.returncode == 1 and "folder" in r.stderr, r.stderr)
        r = a.run("peek", cwd=here); says = r.stdout.splitlines(); n = sum(f.is_file() for f in (here / "Trip").rglob("*"))
        check("peek lists files and folders, and fetches nothing", r.returncode == 0 and len(says) == 3 and says[0].startswith(f"{n + 1} files, ") and says[1].startswith(f"  Trip/  {n} files, ") and says[2].startswith("  one.txt  ") and there() == was, r.stdout + r.stderr)
        r = a.json("peek"); check("and says the same in JSON", [r["kind"], r["files"]] + [(i["name"], i["folder"], i["files"]) for i in r["items"]] == ["files", n + 1, ("Trip", True, n), ("one.txt", False, 1)] and r["bytes"] == sum(i["bytes"] for i in r["items"]), str(r)[:300])
        b.clip = {"text": "héllo\x1b[31m\n" + "x" * 150 + "\n" * 20 + "end"}; r = a.run("peek"); says = r.stdout.splitlines()
        check("peek shows how text starts, without its hidden codes", says[0] == "Text: 184 characters, 22 lines, 185 bytes" and says[1] == "  héllo\ufffd[31m" and says[2] == "  " + "x" * 100 + "…" and says[-1] == "  … and 12 more lines" and "\x1b" not in r.stdout, r.stdout + r.stderr)
        check("and all of it in JSON", a.json("peek")["text"] == b.clip["text"])
        check("a paste still works after a peek", a.json("paste", here).get("text") == b.clip["text"])
        a.json("send", "--clipboard", input="\ufeffmarked"); check("a mark that Windows adds to piped text is left out", wait(lambda: any(e.get("text") == "marked" for e in b.events)))
        b.clip = {}; r = a.run("peek"); check("peek says when the clipboard is empty", r.returncode == 1 and r.stdout == "" and "empty" in r.stderr, r.stderr)
        r = a.run("paste", "--text", cwd=here); check("nor accepts an empty clipboard", r.returncode == 1 and r.stdout == "" and "empty" in r.stderr, str(r)[-200:])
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
        port, wire, flip, cut = tap(b)
        through = lambda: a.edit_peers(lambda d: d[0].update(last_addr=f"127.0.0.1:{port}"))
        marker = b"FIND-ME-" * 4; f = src / "marker-name.txt"; f.write_bytes(marker * 100); through(); a.json("send", f)
        keys = [bytes.fromhex(json.loads((x.home / "identity.json").read_text())["public"]) for x in (a, b)]
        check("an eavesdropper sees no content, names or keys", len(wire) > 3000 and not any(x in wire for x in [b"FIND-ME", b"marker-name", b"mini", b"book", *keys]), f"{len(wire)} bytes captured")
        big = src / "big.bin"; big.write_bytes(os.urandom(5_000_000)); (b.inbox / "big.bin").write_text("old"); before = tree(b.inbox), tree(b.trash); flip["on"] = True; through()
        hidden = lambda d=b.inbox: list(d.glob(".fwoop-*"))
        unfinished = lambda: json.loads(p.read_text()) if (p := b.home / "unfinished.json").exists() else {}
        cut.update(times=99, after=1_000_000)
        r = a.json("send", big); gone = wait(lambda: any(e["event"] == "receiving_ended" and e["problem"] for e in b.events))
        check("the app hears that it didn't finish", gone, str(b.events[-1]))
        wait(lambda: not hidden()) # On a slow computer it can hear that early, while the last try is still being cleared away.
        after = tree(b.inbox), tree(b.trash); changed = [k for x, y in zip(before, after) for k in {**x, **y} if x.get(k) != y.get(k)]
        check("if it keeps dropping, it says so and leaves nothing", r["event"] == "error" and not changed and unfinished() == {}, f"{r.get('message')}, left: {changed} {unfinished()}")
        cut.update(times=0); flip["on"] = True; through(); r = a.json("send", big)
        check("a tampered part is thrown away, and sent again", not flip["on"] and r["event"] == "sent" and (b.inbox / "big.bin").read_bytes() == big.read_bytes() and tree(b.trash).keys() - before[1].keys() == {"big.bin"}, str(r)[:200])

        # Dropped connections.
        def events(kind): return [e for e in b.events if e["event"] == kind]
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
        wait(lambda: any(f.stat().st_size > 15_000_000 for f in b.inbox.glob(".fwoop-*/files/*")), 10); b.p.kill(); b.p.wait(5); check("what's arriving is hidden", hidden() and all(map(hidden_by_system, hidden())))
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
        time.sleep(0.5) # The list is updated just after the folder is gone. Reading it over and over could get in the way on Windows.
        check("what nobody carries on with is cleaned up", len(left) == 1 and swept and unfinished() == {}, f"{len(left)} left, then {len(hidden())}, listed: {unfinished()}")
        cut.update(times=0)

    if PART == "address":
        # b is somewhere that a's searches don't reach.
        a = Computer("away", find=find_port()); a.serve(); there = f"localhost:{b.port}"
        def show(c):
            p = subprocess.Popen([BIN, "pair", "--json"], env=c.env, stdout=subprocess.PIPE, text=True); procs.append(p)
            return p, json.loads(p.stdout.readline())["code"]
        enter = lambda c, code, at, **k: subprocess.Popen([BIN, "pair", code, "--at", at, "--json"], env=c.env, stdout=subprocess.PIPE, text=True)
        said = lambda p: json.loads(p.communicate(timeout=30)[0].splitlines()[-1])
        knock = lambda n: (lambda s: (s.settimeout(3), s.sendall(n.to_bytes(2, "big") + os.urandom(n)), s.recv(99))[-1])(socket.create_connection(("127.0.0.1", b.port)))
        check("a stranger with a made-up code gets no answer when none is showing", knock(48) == b"")
        # These each take a while to give up, so they run together.
        lost = [enter(stranger, "00000-00000", at) for at in (there, "nowhere.invalid", f"127.0.0.1:{free_port()}")]
        no_code, no_name, shut = [said(p)["message"] for p in lost]
        check("says when that computer isn't showing a code", "isn't showing a code" in no_code, no_code)
        check("says when there's no such name", "couldn't look up nowhere.invalid" in no_name, no_name)
        check("says when nothing is listening there", "refused" in shut and "Fwoop is open" in shut, shut)
        p, code = show(b); r = said(enter(a, "00000-00000", there))
        check("a wrong code is refused at an address too", "didn't work" in r["message"] and json.loads(p.stdout.readline()) == {"event": "wrong_code", "left": 4}, r["message"])
        r = said(enter(a, code, "someone@" + there))
        check("pairs with a computer that a search can't find", r == {"event": "paired", "name": "book"} and json.loads(p.stdout.readline()) == {"event": "paired", "name": "away"}, str(r))
        p.wait(5); check("a used code stops working", "isn't showing a code" in said(enter(stranger, code, there))["message"])
        p, code = show(b); p.kill(); p.wait(5); check("and so does one that was closed", "isn't showing a code" in said(enter(stranger, code, there))["message"] and stranger.json("peers")["peers"] == [])

        lost = b.json("peers", "--check")["peers"][0]; check("the other one can't get back yet", lost["via"] is None and ("not found" in lost["why"] or "Local Network" in lost["why"]), lost["why"])
        r = a.json("peers", "--check")["peers"][0]
        check("the address is kept, and used", (r["address"], r["via"], r["at"], r["addr"]) == (there, "address", there, None), str(r))
        check("the other app hears that there's a way back", wait(lambda: {"event": "peers", "added": None} in b.events))
        r = b.json("peers", "--check")["peers"][0]
        check("and gets back without being given an address", (r["address"], r["via"], r["at"]) == (None, "address", f"127.0.0.1:{a.port}"), str(r))
        r = a.json("send", src / "Trip"); check("a folder arrives there", r.get("via") == "address" and tree(b.inbox / "Trip") == want, str(r)[:200])
        a.clip = {"text": "from away"}; r = b.json("paste", here); check("and pasting works in the other direction", r.get("text") == "from away" and r["at"].endswith(str(a.port)), str(r)[:200])

        # b finds c by searching, so an address doesn't get in the way.
        c = Computer("home"); c.serve(); pair(b, c); r = c.json("address", "book", there)
        check("an address can be added later", r == {"event": "address", "name": "book", "address": there, "why": None}, str(r))
        r = c.json("peers", "--check")["peers"][0]; check("the local network is still used first", r["via"] == "LAN" and r["address"] == there, str(r))
        r = c.json("address", "book", f"127.0.0.1:{a.port}"); check("the wrong computer at an address is noticed", "isn't book" in r["why"], r["why"])
        r = c.json("send", src / "one.txt"); check("and never sent anything", r["event"] == "sent" and r["via"] == "LAN" and not (a.inbox / "one.txt").exists())
        bad = [c.json("address", "book", w)["event"] for w in ("-oProxyCommand=x", "a b", "::1", "http://mac", "mac:99999")]
        check("anything that isn't a name or address is refused, and changes nothing", set(bad) == {"error"} and c.json("address", "book")["address"] == f"127.0.0.1:{a.port}", str(bad))
        c.json("address", "book", "off"); check("an address can be taken away", c.json("address", "book")["address"] is None)
        n = len(b.events); b.run("forget", "home"); check("the app hears when one is forgotten", wait(lambda: {"event": "peers", "added": None} in b.events[n:]))

        # From versions with SSH.
        def older(d): d[0].pop("address", None); d[0].update(ssh="me@mac.example.com", ssh_command="x")
        c.edit_peers(older); check("an SSH address from an older version becomes an ordinary one", c.json("peers")["peers"][0]["address"] == "mac.example.com")
        c.edit_peers(lambda d: d[0].update(ssh="nickname")); check("but not a nickname from SSH's settings", c.json("peers")["peers"][0]["address"] is None)
        c.stop(); os.symlink("/nowhere", c.home / "fwoop"); c.events.clear(); c.serve(); check("and its link for SSH is cleared away", not (c.home / "fwoop").is_symlink())

    if PART == "later":
        # b is asleep.
        waiting = lambda c=a: [(i["to"], i["what"]) for i in c.json("waiting")["items"]]
        told = lambda c, kind: [e for e in c.events if e["event"] == kind]
        got = lambda n: (b.inbox / n).read_text(encoding="utf-8") if (b.inbox / n).is_file() else None
        one, trip = src / "one.txt", src / "Trip"
        r = a.json("send", one); check("without being asked to wait, it just fails", r["event"] == "error" and waiting() == [], r["message"])
        r = a.json("send", "--wait", one); check("something for a computer that's away waits", r["event"] == "later_added" and r["what"] == "one.txt" and "can't reach book" in r["why"] and waiting() == [("book", "one.txt")], str(r))
        check("the app hears what's waiting", wait(lambda: told(a, "later") and [i["what"] for i in told(a, "later")[-1]["items"]] == ["one.txt"]))
        a.json("send", "--wait", one); check("the same thing doesn't wait twice", waiting() == [("book", "one.txt")])
        a.json("send", "--wait", trip, one); r = a.json("send", "--wait", "--text", input="Milk é\nEggs")
        check("so do folders and notes, in order", waiting() == [("book", "one.txt"), ("book", "2 items"), ("book", "Milk é.txt")], str(waiting()))
        r = a.json("send", "--wait", "--clipboard", input="x"); check("text for the clipboard doesn't wait", r["event"] == "error" and len(waiting()) == 3, r["message"])
        if not WINDOWS: check("what's waiting is private", oct((a.home / "waiting.json").stat().st_mode & 0o777) == "0o600")
        one.write_text("changed since"); a.stop(); a.events.clear(); a.serve()
        check("it's still waiting after a restart", wait(lambda: told(a, "later") and len(told(a, "later")[0]["items"]) == 3))
        time.sleep(2.5); b.serve(); time.sleep(0.5); check("nothing is sent until it's reached", waiting() and not told(b, "received"))
        start = time.time(); b.json("peers", "--check")      # What the app does when that computer wakes.
        check("everything goes as soon as that computer gets in touch", wait(lambda: waiting() == [] and len(told(a, "later_ended")) == 3, 15), f"{time.time() - start:.1f} s")
        check("in order, as it is now", got("one.txt") == "changed since" and tree(b.inbox / "Trip") == want and got("Milk é.txt") == "Milk é\nEggs" and [e["what"] for e in told(a, "later_ended")] == ["one.txt", "2 items", "Milk é.txt"], str(tree(b.inbox).keys())[:200])
        check("the app hears how each one went", all(e["problem"] is None and e["sent"]["to"] == "book" for e in told(a, "later_ended")) and told(a, "later")[-1]["items"] == [], str(told(a, "later_ended")[-1:])[:200])
        r = a.json("send", "--wait", one); check("nothing waits when it can go now", r["event"] == "sent" and waiting() == [])

        b.stop(); one.write_text("again"); a.json("send", "--wait", one); time.sleep(0.6)      # Now it's in the middle of looking.
        b.serve(); b.json("peers", "--check"); start = time.time()
        check("one that wakes during an attempt isn't missed", wait(lambda: waiting() == [], 15), f"{time.time() - start:.1f} s")

        # Interrupted partway, by the other computer going to sleep.
        film = src / "film.bin"; film.write_bytes(os.urandom(120_000_000)); tap = socket.create_server(("127.0.0.1", 0)); slow = {"after": 40_000_000}
        def relay():
            while True:
                c, _ = tap.accept()
                try: s = socket.create_connection(("127.0.0.1", b.port))
                except OSError: c.close(); continue
                def go(x, y, up):
                    n = 0
                    try:
                        while (d := x.recv(65536)):
                            n += len(d)
                            if up and n > slow["after"]: b.p.kill(); break
                            y.sendall(d)
                    except OSError: pass
                    for q in (x, y):
                        try: q.shutdown(socket.SHUT_RDWR)
                        except OSError: pass
                threading.Thread(target=go, args=(c, s, True), daemon=True).start(); threading.Thread(target=go, args=(s, c, False), daemon=True).start()
        threading.Thread(target=relay, daemon=True).start()
        a.edit_peers(lambda d: d[0].update(last_addr=f"127.0.0.1:{tap.getsockname()[1]}"))
        r = a.json("send", "--wait", film); b.p.wait(5)
        check("one that's cut off partway waits too", r["event"] == "later_added" and waiting() == [("book", "film.bin")], str(r))
        slow["after"] = 1 << 40; b.events.clear(); b.serve(); a.events.clear(); b.json("peers", "--check"); wait(lambda: told(a, "later_ended"), 15); r = (told(a, "later_ended") or [{}])[-1].get("sent") or {}
        check("and carries on from there", r.get("reused", 0) > 20_000_000 and (b.inbox / "film.bin").read_bytes() == film.read_bytes(), str(r)[:200])
        check("the app can follow it", told(a, "later_started") and told(a, "later_started")[0]["what"] == "film.bin")

        # Things that won't work, however long it waits.
        b.stop(); note = "keep me"; a.json("send", "--wait", one); a.json("send", "--wait", "--text", input=note); a.events.clear()
        mine = a.json("waiting")["items"]; r = a.json("waiting", "cancel", mine[1]["id"])
        check("cancelling gives back what was written", r["event"] == "later_cancelled" and [(i["to"], i["text"]) for i in r["items"]] == [("book", note)] and waiting() == [("book", "one.txt")], str(r))
        check("and nothing else can be cancelled by mistake", a.json("waiting", "cancel", "zzz")["event"] == "error" and len(waiting()) == 1)
        one.unlink(); a.events.clear(); b.events.clear(); b.serve(); b.json("peers", "--check"); wait(lambda: told(a, "later_ended"), 15); r = (told(a, "later_ended") or [{}])[-1]
        check("a file that's gone by then is reported, and doesn't wait any more", "one.txt" in (r.get("problem") or "") and waiting() == [], str(r)[:250])
        b.stop(); one.write_text("x"); a.json("send", "--wait", one); a.json("send", "--wait", "--text", input=note); a.stop()
        a.env.update(FWOOP_KEEP_SECONDS="1", FWOOP_LATER_SECONDS="1"); time.sleep(1.1); a.events.clear(); a.serve(); wait(lambda: len(told(a, "later_ended")) == 2, 20)
        check("after a week it gives up, and gives back a note", waiting() == [] and [("for a week" in (e["problem"] or ""), e["text"]) for e in told(a, "later_ended")] == [(True, None), (True, note)], str(told(a, "later_ended"))[:300])
        a.stop(); a.env.pop("FWOOP_KEEP_SECONDS"); a.events.clear(); a.serve(); a.json("send", "--wait", one); time.sleep(1.5); b.events.clear(); b.serve()
        check("without hearing from it, it still finds out by trying", wait(lambda: waiting() == [] and told(b, "received"), 15))

        # Something in the temporary folder may be gone by the time it can be sent, such as a picture pasted into a note.
        b.stop(); pic = TEMP / "Image.png"; pic.write_bytes(b"picture")
        copies = lambda: [f for f in (a.home / "waiting").rglob("*") if f.is_file()]
        ids = [a.json("send", "--wait", pic)["id"] for _ in range(2)]; check("temporary files are copied, but don't wait twice either", len(copies()) == 1 and ids[0] == ids[1] and len(waiting()) == 1, str(ids))
        pic.write_bytes(b"Picture"); new = a.json("send", "--wait", pic)["id"]; pic.unlink(); kept = len(copies()); a.json("waiting", "cancel", new)
        check("a changed one waits as well, and its copy goes when it's cancelled", kept == 2 and len(copies()) == 1 and [w for _, w in waiting()] == ["Image.png"], f"{kept} then {len(copies())}")
        a.events.clear(); b.events.clear(); b.serve(); b.json("peers", "--check"); check("so they still arrive, and the copy goes", wait(lambda: waiting() == [] and (b.inbox / "Image.png").is_file() and not copies(), 15) and (b.inbox / "Image.png").read_bytes() == b"picture")
        b.stop(); pic.write_bytes(b"x"); a.json("send", "--wait", pic); a.json("send", "--wait", one); a.run("forget", "book"); check("forgetting a computer forgets what was waiting for it", json.loads((a.home / "waiting.json").read_text()) == [] and not copies())

    if PART == "speed":
        huge = T / "huge.bin"
        with open(huge, "wb") as fh:
            blk = os.urandom(1 << 20)
            for _ in range(300): fh.write(blk)
        out = [json.loads(l) for l in a.run("send", huge, "--json").stdout.splitlines()]; r = out[-1]
        steps = [(e["bytes"], e["total"], e["name"]) for e in out if e["event"] == "progress"]
        check("the sender can follow it", steps and steps == sorted(steps) and all(0 < n < t == 300 << 20 and w == "huge.bin" for n, t, w in steps), f"{len(steps)} reports")
        check("300 MB", r.get("bytes") == 300 << 20, f"{(300 << 20) / 1e6 / (r['ms'] / 1000):.0f} MB/s" if "ms" in r else str(r)[:160])
        r = a.json("send", huge); check("sending the same 300 MB again only compares it", r["reused"] == 300 << 20 and r["already"] == 1, f"{r['ms']} ms")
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
    shutil.rmtree(T, ignore_errors=True)
print(f"{PART}: {'all passed' if not failed else 'FAILED: ' + ', '.join(failed)}"); sys.exit(bool(failed))
