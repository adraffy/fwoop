#!/usr/bin/env python3
"""Prints the license notices of the libraries built into fwoop, to go with every copy that's given out.
Usage: core/licenses.py [target], such as aarch64-apple-darwin"""
import json, pathlib, re, subprocess, sys

core = pathlib.Path(__file__).resolve().parent
target = sys.argv[1:] or re.findall(r"host: (\S+)", subprocess.check_output(["rustc", "-vV"], text=True))
cargo = lambda *a: subprocess.check_output(["cargo", *a], cwd=core, text=True)
tree = cargo("tree", "--target", target[0], "-e", "normal", "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target[0]))["packages"]

groups = {}
for p in packages:
    if (p["name"], "v" + p["version"]) not in used or p["name"] == "fwoop":
        continue
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and re.match(r"(licen[sc]e|copying|copyright|notice|unlicense)", f.name, re.I))
    # Where there's a choice, MIT is enough.
    mit = [f for f in files if "mit" in f.name.lower()]
    if mit and " OR " in (p["license"] or "") and " AND " not in p["license"]:
        files = mit
    text = "\n\n".join(f.read_text(errors="replace").strip() for f in files)
    if not text:
        text = f"By {', '.join(p['authors']) or 'its contributors'}. The full license is at {p['repository'] or 'https://crates.io/crates/' + p['name']}"
    groups.setdefault(text, []).append(f"{p['name']} {p['version']} ({p['license']})")

print("Fwoop is under the MIT license:\n\n" + (core.parent / "LICENSE").read_text().strip())
print("\nIt also includes the Rust standard library (MIT OR Apache-2.0, https://github.com/rust-lang/rust) and these libraries.")
for text, names in sorted(groups.items(), key=lambda g: g[1]):
    print("\n" + "-" * 80 + "\n" + "\n".join(sorted(names)) + "\n\n" + text)
