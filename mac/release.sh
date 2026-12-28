#!/bin/sh
# Makes mac/build/release/Fwoop-VERSION-mac-CHIP.zip, ready for a GitHub release. The version comes from core/Cargo.toml.
# Also puts the same app in mac/build, so there's no old one left there to open by mistake.
set -e
cd "$(dirname "$0")"
OUT=build/release
rm -rf $OUT && mkdir -p $OUT
FWOOP_BUILD=$OUT ./build.sh
A=$OUT/Fwoop.app/Contents
V=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' $A/Info.plist)
[ "$($A/Helpers/fwoop --version)" = "fwoop $V" ] || { echo "The app and the core have different versions" >&2; exit 1; }
codesign --verify --deep --strict $OUT/Fwoop.app
# Nothing in a public download should say whose Mac built it.
if grep -raqF "$HOME" $OUT/Fwoop.app; then echo "Something in the app contains $HOME" >&2; exit 1; fi
case $(uname -m) in arm64) CHIP=apple-silicon ;; *) CHIP=intel ;; esac
ZIP=$OUT/Fwoop-$V-mac-$CHIP.zip
ditto -c -k --norsrc --keepParent $OUT/Fwoop.app "$ZIP"
echo "Made $(pwd)/$ZIP"
if pgrep -qf "$(pwd)/build/Fwoop.app/"; then
  echo "mac/build/Fwoop.app is running, so it's still the older one. Quit it and run mac/build.sh to replace it."
else
  rm -rf build/Fwoop.app && ditto $OUT/Fwoop.app build/Fwoop.app
fi
