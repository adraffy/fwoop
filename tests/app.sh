#!/bin/sh
# Tests the Mac app's code against the real core. Pass a folder to also save pictures of its windows.
set -e
cd "$(dirname "$0")/.."
OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
swiftc -swift-version 5 $(ls mac/Sources/*.swift | grep -v 'main.swift') mac/Tests/main.swift -o "$OUT/test"
"$OUT/test" "$PWD/core/target/release/fwoop" "${1:-$OUT}" "$PWD/mac/Sounds"
