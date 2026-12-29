#!/bin/sh
# Turns AppIcon.svg into AppIcon.icns, and draws the README's pictures of the menu bar icon and of how Fwoop works
# (Tour.swift) with the app's own code. Also draws the picture for shared links (Social.swift). Only needed after changing
# how any of those look.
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

mkdir -p menu
cat > "$T/main.swift" <<'S'
import AppKit
import ImageIO
import UniformTypeIdentifiers
// One set for light pages and one for dark, in GitHub's text colors.
for (page, r, g, b) in [("light", 0x1F, 0x23, 0x28), ("dark", 0xF0, 0xF6, 0xFC)] {
    func picture(_ look: MenuIcon.Look) -> CGImage {
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 108, pixelsHigh: 108, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        let all = NSRect(x: 0, y: 0, width: 108, height: 108)
        MenuIcon.image(look).draw(in: all)
        NSColor(deviceRed: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: 1).setFill()
        all.fill(using: .sourceIn)
        return rep.cgImage!
    }
    let moving = (0..<MenuIcon.frames).map { picture(.moving($0)) }
    for (name, frames) in [("not-paired", [picture(.alone)]), ("paired", [picture(.paired)]), ("moving", moving), ("problem", [picture(.problem)])] {
        let file = URL(fileURLWithPath: "\(CommandLine.arguments[1])/\(name)-\(page).png")
        let out = CGImageDestinationCreateWithURL(file as CFURL, UTType.png.identifier as CFString, frames.count, nil)!
        if frames.count > 1 { CGImageDestinationSetProperties(out, [kCGImagePropertyPNGDictionary: [kCGImagePropertyAPNGLoopCount: 0]] as CFDictionary) }
        for f in frames { CGImageDestinationAddImage(out, f, frames.count > 1 ? [kCGImagePropertyPNGDictionary: [kCGImagePropertyAPNGDelayTime: 0.07]] as CFDictionary : nil) }
        guard CGImageDestinationFinalize(out) else { fatalError("couldn't write \(file.path)") }
    }
}
S
swiftc ../Sources/MenuIcon.swift "$T/main.swift" -o "$T/menu"
"$T/menu" menu

mkdir "$T/tour" && cp Tour.swift "$T/tour/main.swift"
swiftc -swift-version 5 $(ls ../Sources/*.swift | grep -v main.swift) "$T/tour/main.swift" -o "$T/draw-tour"
"$T/draw-tour" tour.png

swiftc Social.swift -o "$T/draw-social"
"$T/draw-social" social.png
