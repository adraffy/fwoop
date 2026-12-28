#!/bin/sh
# Builds mac/build/Fwoop.app. Needs Rust and Apple's command line tools.
set -e
cd "$(dirname "$0")"
# The one version number for every platform.
V=$(sed -n 's/^version = "\(.*\)"/\1/p' ../core/Cargo.toml | head -1)
# Keeps this Mac's folder names out of the program. Set this way because RUSTFLAGS would turn off the hardware encryption
# that core/.cargo/config.toml turns on.
(cd ../core && cargo build --release --quiet --config "target.'cfg(all())'.rustflags=['--remap-path-prefix=$HOME=~']")
# Built beside the old one and swapped in at the end, so a copy that's running isn't pulled apart.
B=${FWOOP_BUILD:-build}
N=$B/new/Fwoop.app A=$B/new/Fwoop.app/Contents
rm -rf $B/new && mkdir -p $A/MacOS $A/Helpers $A/Resources
cp ../core/target/release/fwoop $A/Helpers/fwoop
cp Icon/AppIcon.icns Sounds/send.wav Sounds/receive.wav $A/Resources/
../core/licenses.py > $A/Resources/Licenses.txt
swiftc -O -swift-version 5 -target "$(uname -m)-apple-macosx13.0" Sources/*.swift -o $A/MacOS/FwoopApp
cat > $A/Info.plist <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Fwoop</string>
<key>CFBundleIdentifier</key><string>local.fwoop.app</string>
<key>CFBundleExecutable</key><string>FwoopApp</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$V</string>
<key>CFBundleVersion</key><string>$V</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>LSUIElement</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Fwoop connects straight to your other computers on this network.</string>
<key>NSDownloadsFolderUsageDescription</key><string>Fwoop saves files from your other computers here, and sends files you copy from here.</string>
<key>NSDesktopFolderUsageDescription</key><string>Fwoop sends files you copy from here to your other computers.</string>
<key>NSDocumentsFolderUsageDescription</key><string>Fwoop sends files you copy from here to your other computers.</string>
<key>NSAppleEventsUsageDescription</key><string>Fwoop asks Finder which folder you're looking at, so pasted files land there.</string>
</dict></plist>
P
# Signed for this Mac only. Sharing it widely would need an Apple developer account.
codesign --force --sign - $A/Helpers/fwoop
codesign --force --sign - $N
rm -rf $B/Fwoop.app && mv $N $B/Fwoop.app && rmdir $B/new
echo "Built $(pwd)/$B/Fwoop.app"
