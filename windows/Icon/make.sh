#!/bin/sh
# Turns the Mac's AppIcon.svg into Fwoop.ico, on a Mac. Only needed after changing the icon.
set -e
cd "$(dirname "$0")"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
# Icons on Windows fill their square, so this leaves out the margin macOS wants.
sed 's/viewBox="[^"]*"/viewBox="4 4 92 92"/' ../../mac/Icon/AppIcon.svg > "$T/icon.svg"
cat > "$T/draw.swift" <<'S'
import AppKit
let picture = NSImage(contentsOfFile: CommandLine.arguments[1])!
var head = Data([0, 0, 1, 0]), body = Data()
func add(_ n: Int, _ bytes: Int) { for i in 0..<bytes { head.append(UInt8(n >> (8 * i) & 255)) } }
let sizes = [16, 20, 24, 32, 40, 48, 64, 256]
add(sizes.count, 2)
for px in sizes {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
                               hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let g = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = g
    g.imageInterpolation = .high
    picture.draw(in: NSRect(x: 0, y: 0, width: px, height: px))
    g.flushGraphics()
    var one = Data()
    func put(_ n: Int, _ bytes: Int) { for i in 0..<bytes { one.append(UInt8(n >> (8 * i) & 255)) } }
    if px == 256 { one = rep.representation(using: .png, properties: [:])! } else {
        // Plain pixels, from the bottom row up, because some of Windows can't read small PNGs. Then an empty mask.
        for (n, b) in [(40, 4), (px, 4), (px * 2, 4), (1, 2), (32, 2), (0, 4), (0, 4), (0, 4), (0, 4), (0, 4), (0, 4)] { put(n, b) }
        for y in (0..<px).reversed() { for x in 0..<px {
            var c = [Int](repeating: 0, count: 4)
            rep.getPixel(&c, atX: x, y: y)
            let a = c[3], plain = { (v: Int) in a == 0 ? 0 : min(255, v * 255 / a) } // Pixels come multiplied by their opacity.
            for v in [plain(c[2]), plain(c[1]), plain(c[0]), a] { put(v, 1) }
        } }
        one.append(Data(count: (px + 31) / 32 * 4 * px))
    }
    for (n, b) in [(px & 255, 1), (px & 255, 1), (0, 1), (0, 1), (1, 2), (32, 2), (one.count, 4), (6 + 16 * sizes.count + body.count, 4)] { add(n, b) }
    body.append(one)
}
try! (head + body).write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
S
swiftc "$T/draw.swift" -o "$T/draw"
"$T/draw" "$T/icon.svg" Fwoop.ico
