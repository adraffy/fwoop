#!/bin/sh
# Turns AppIcon.svg into AppIcon.icns. Only needed after changing the drawing.
set -e
cd "$(dirname "$0")"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
mkdir "$T/AppIcon.iconset"
cat > "$T/draw.swift" <<'S'
import AppKit
let picture = NSImage(contentsOfFile: CommandLine.arguments[1])!
// Nothing smaller than 256 pixels: macOS 26 and later puts a gray frame around small versions on non-Retina
// screens, but shrinks the big ones well by itself.
for size in [128, 256, 512] {
    for scale in [1, 2] where size * scale >= 256 {
        let px = size * scale
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        picture.draw(in: NSRect(x: 0, y: 0, width: px, height: px))
        let name = "icon_\(size)x\(size)\(scale == 2 ? "@2x" : "").png"
        try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[2] + "/" + name))
    }
}
S
swiftc "$T/draw.swift" -o "$T/draw"
"$T/draw" AppIcon.svg "$T/AppIcon.iconset"
iconutil -c icns "$T/AppIcon.iconset" -o AppIcon.icns
