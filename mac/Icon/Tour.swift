// Draws tour.png, the README's picture of how Fwoop works, and social.png, which shows up with links to it on GitHub. The tiles, note window, icon and menu items come from
// the app's own code, with made-up computers, so running make.sh again keeps the picture true.
import AppKit

setbuf(stdout, nil)
NSApplication.shared.setActivationPolicy(.prohibited)
let light = NSAppearance(named: .aqua)!
func rgb(_ hex: Int, _ alpha: CGFloat = 1) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: alpha)
}
let grape = rgb(0x3B1A78), lilac = rgb(0xDCC8FF)

/// A canvas at twice the size, for sharp screens, with y going down.
func canvas(_ w: CGFloat, _ h: CGFloat, _ draw: () -> Void) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(w * 2), pixelsHigh: Int(h * 2), bitsPerSample: 8, samplesPerPixel: 4,
                               hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let c = NSGraphicsContext(bitmapImageRep: rep)!.cgContext
    c.translateBy(x: 0, y: h * 2); c.scaleBy(x: 2, y: -2)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: true)
    light.performAsCurrentDrawingAppearance(draw)
    NSGraphicsContext.restoreGraphicsState()
    return rep
}
/// A picture of one of the app's views.
func picture(_ v: NSView, background: NSColor? = nil) -> NSImage {
    if let w = v.window { w.appearance = light } else { v.appearance = light }
    v.layoutSubtreeIfNeeded()
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(v.bounds.width * 2), pixelsHigh: Int(v.bounds.height * 2), bitsPerSample: 8,
                               samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = v.bounds.size
    if let background {
        NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        light.performAsCurrentDrawingAppearance { background.setFill(); NSRect(origin: .zero, size: v.bounds.size).fill() }
        NSGraphicsContext.restoreGraphicsState()
    }
    light.performAsCurrentDrawingAppearance { v.cacheDisplay(in: v.bounds, to: rep) }
    let i = NSImage(size: v.bounds.size); i.addRepresentation(rep); return i
}
func place(_ i: NSImage, _ r: NSRect, _ alpha: CGFloat = 1) { i.draw(in: r, from: .zero, operation: .sourceOver, fraction: alpha, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue]) }
func tinted(_ i: NSImage, _ c: NSColor, _ size: NSSize) -> NSImage {
    NSImage(size: size, flipped: false) { r in i.draw(in: r); c.setFill(); r.fill(using: .sourceIn); return true }
}
func text(_ s: String, _ x: CGFloat, _ y: CGFloat, _ font: NSFont, _ color: NSColor) {
    (s as NSString).draw(at: NSPoint(x: x, y: y), withAttributes: [.font: font, .foregroundColor: color])
}
func width(_ s: String, _ font: NSFont) -> CGFloat { (s as NSString).size(withAttributes: [.font: font]).width }
func round(_ r: NSRect, _ radius: CGFloat) -> NSBezierPath { NSBezierPath(roundedRect: r, xRadius: radius, yRadius: radius) }
func raised(_ blur: CGFloat = 14, _ draw: () -> Void) {
    NSGraphicsContext.saveGraphicsState()
    let s = NSShadow(); s.shadowColor = rgb(0x1A0A38, 0.32); s.shadowBlurRadius = blur * 2; s.shadowOffset = NSSize(width: 0, height: -blur); s.set()
    draw()
    NSGraphicsContext.restoreGraphicsState()
}
func window(_ r: NSRect, _ title: String, _ inside: () -> Void) {
    raised { NSColor.white.setFill(); round(r, 11).fill() }
    NSGraphicsContext.saveGraphicsState()
    round(r, 11).addClip()
    rgb(0xF3F1F6).setFill(); NSRect(x: r.minX, y: r.minY, width: r.width, height: 28).fill()
    rgb(0xDFDBE6).setFill(); NSRect(x: r.minX, y: r.minY + 28, width: r.width, height: 0.5).fill()
    for (i, c) in [0xFF5F57, 0xFEBC2E, 0x28C840].enumerated() { rgb(c).setFill(); NSBezierPath(ovalIn: NSRect(x: r.minX + 11 + CGFloat(i) * 17, y: r.minY + 9, width: 10, height: 10)).fill() }
    let f = NSFont.systemFont(ofSize: 12, weight: .semibold)
    text(title, r.midX - width(title, f) / 2 + 12, r.minY + 6.5, f, rgb(0x4A4553))
    inside()
    NSGraphicsContext.restoreGraphicsState()
}
func keys(_ caps: [String], centeredAt x: CGFloat, _ y: CGFloat) {
    let f = NSFont.systemFont(ofSize: 17, weight: .medium), side: CGFloat = 36, gap: CGFloat = 6
    var left = x - (CGFloat(caps.count) * (side + gap) - gap) / 2
    for k in caps {
        let r = NSRect(x: left, y: y, width: side, height: side)
        raised(3) { rgb(0xCFC2E8).setFill(); round(r.offsetBy(dx: 0, dy: 2.5), 8).fill() }
        NSColor.white.setFill(); round(r, 8).fill()
        text(k, r.midX - width(k, f) / 2, r.minY + (k == "⌃" ? 11.5 : 7.5), f, grape) // That one is drawn high.
        left += side + gap
    }
}

// The real menu, from the app itself with two pretend computers.
let temp = FileManager.default.temporaryDirectory.appendingPathComponent("fwoop-tour-\(UUID().uuidString)")
try! FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
let pretend = temp.appendingPathComponent("core")
try! "#!/bin/sh\necho '{\"peers\":[{\"name\":\"MacBook\",\"via\":\"lan\"},{\"name\":\"Mac mini\",\"why\":\"no answer\"}]}'\n".write(to: pretend, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: pretend.path)
let tool = CommandLineTool(helper: pretend, folders: [temp.path]); _ = try! tool.install() // The usual menu, once everything is set up.
let suite = "fwoop-tour-\(UUID().uuidString)", app = App(core: Core(helper: pretend), settings: UserDefaults(suiteName: suite)!, tool: tool), menu = NSMenu()
let report: JSON = ["id": 1, "event": "receiving", "from": "MacBook", "bytes": Int64(1_200_000_000), "total": Int64(3_400_000_000), "name": "Trip.mov"]
app.handle(report)
app.menuNeedsUpdate(menu); app.menuWillOpen(menu)
let late = Date() + 8
while !menu.items.contains(where: { $0.attributedTitle?.string.contains("Offline") == true }) {
    guard Date() < late else { fatalError("the menu never filled in") }
    RunLoop.main.run(mode: .default, before: Date() + 0.05); app.menuNeedsUpdate(menu)
}
menu.update()
let moves = Moves(); moves.update(moves.start("Receiving from MacBook"), report)
UserDefaults.standard.removePersistentDomain(forName: suite); try? FileManager.default.removeItem(at: temp)

/// With `pointing`, it starts at the actions, and the pointer is on the first one.
func drawMenu(_ r: NSRect, pointing: Bool = false) {
    raised { NSColor.white.setFill(); round(r, 11).fill() }
    let font = NSFont.menuFont(ofSize: 13)
    var y = r.minY + 6
    // Leaves out what only needs doing once.
    let items = pointing ? menu.items.drop { !$0.title.hasPrefix("Paste") }.filter { $0.image == nil } : menu.items
    for i in items where y < r.maxY {
        if pointing && i == items.first {
            grape.setFill(); round(NSRect(x: r.minX + 5, y: y, width: r.width - 10, height: 22), 6).fill()
            text(i.title, r.minX + 28, y + 2.5, font, .white); text("⌃⌥V", r.maxX - 16 - width("⌃⌥V", font), y + 2.5, font, .white)
            y += 23; continue
        }
        if i.isSeparatorItem { rgb(0xE2DEE9).setFill(); NSRect(x: r.minX + 14, y: y + 5, width: r.width - 28, height: 1).fill(); y += 11; continue }
        if i.state == .on { text("✓", r.minX + 11, y + 2.5, .systemFont(ofSize: 12, weight: .semibold), .labelColor) }
        let icon = i.image.map { tinted($0, .labelColor, $0.size) }, indent: CGFloat = icon == nil ? 28 : 50
        if let icon { place(icon, NSRect(x: r.minX + 36 - icon.size.width / 2, y: y + 11 - icon.size.height / 2, width: icon.size.width, height: icon.size.height)) }
        (i.attributedTitle ?? NSAttributedString(string: i.title, attributes: [.font: font, .foregroundColor: i.isEnabled ? NSColor.labelColor : .tertiaryLabelColor])).draw(at: NSPoint(x: r.minX + indent, y: y + 2.5))
        if !i.keyEquivalent.isEmpty { let k = "⌃⌥" + i.keyEquivalent.uppercased(); text(k, r.maxX - 16 - width(k, font), y + 2.5, font, .tertiaryLabelColor) }
        if i.submenu != nil { text("›", r.maxX - 22, y - 0.5, .systemFont(ofSize: 17), .secondaryLabelColor) }
        y += 23
    }
}

/// Fwoop's icon at `left`, looking chosen, and the usual things on the right.
func menuBar(_ s: NSRect, _ left: CGFloat, _ label: String) {
    let f = NSFont.monospacedDigitSystemFont(ofSize: 13.5, weight: .medium)
    rgb(0x3B1A78, 0.13).setFill(); round(NSRect(x: left - 9, y: s.minY + 4, width: label.isEmpty ? 30 : 34 + width(label, f), height: 22), 6).fill()
    place(tinted(MenuIcon.image(label.isEmpty ? .paired : .moving(2)), .labelColor, NSSize(width: 18, height: 18)), NSRect(x: left - 3, y: s.minY + 6, width: 18, height: 18))
    text(label, left + 16, s.minY + 6.5, f, .labelColor)
    var x = s.maxX - 60
    text("9:41", x, s.minY + 6.5, f, .labelColor)
    for n in ["battery.75percent", "wifi"] {
        let i = NSImage(systemSymbolName: n, accessibilityDescription: nil)!.withSymbolConfiguration(.init(pointSize: 14, weight: .medium))!
        x -= i.size.width + 12; place(i, NSRect(x: x, y: s.minY + 15 - i.size.height / 2, width: i.size.width, height: i.size.height))
    }
}

let gap: CGFloat = 26, cell = NSSize(width: 470, height: 336), head: CGFloat = 62
let page = NSSize(width: cell.width * 2 + gap * 3, height: cell.height * 2 + gap * 3)
func panel(_ column: Int, _ row: Int, _ title: String, _ caption: String, _ draw: (NSRect) -> Void) {
    let x = gap + CGFloat(column) * (cell.width + gap), y = gap + CGFloat(row) * (cell.height + gap)
    text(title, x + 2, y - 2, .systemFont(ofSize: 21, weight: .bold), .white)
    text(caption, x + 2, y + 28, .systemFont(ofSize: 14.5), lilac)
    let stage = NSRect(x: x, y: y + head, width: cell.width, height: cell.height - head)
    NSGraphicsContext.saveGraphicsState()
    round(stage, 16).addClip()
    rgb(0xE2D4FC).setFill(); stage.fill() // Plain colors keep the file small.
    draw(stage)
    NSGraphicsContext.restoreGraphicsState()
}

let tour = canvas(page.width, page.height) {
    grape.setFill(); round(NSRect(origin: .zero, size: page), 24).fill()

    panel(0, 0, "Copy here, paste there", "Text, pictures, files and folders. Nothing is sent until you paste.") { s in
        let body = NSFont.systemFont(ofSize: 13), words = "Gate B12, boards 6:40"
        let a = NSRect(x: s.minX + 24, y: s.minY + 34, width: 178, height: 136), b = NSRect(x: s.maxX - 202, y: a.minY, width: 178, height: 136)
        window(a, "Mac mini") {
            rgb(0xE6E2EC).setFill()
            for (dy, w) in [(44.0, 120.0), (98, 138), (114, 90)] { round(NSRect(x: a.minX + 16, y: a.minY + dy, width: w, height: 7), 3.5).fill() }
            rgb(0xB9D7FF).setFill(); NSRect(x: a.minX + 14, y: a.minY + 63, width: width(words, body) + 4, height: 20).fill()
            text(words, a.minX + 16, a.minY + 65, body, .labelColor)
        }
        window(b, "MacBook") {
            rgb(0xE6E2EC).setFill(); round(NSRect(x: b.minX + 16, y: b.minY + 44, width: 96, height: 7), 3.5).fill()
            text(words, b.minX + 16, b.minY + 65, body, .labelColor)
            NSColor.controlAccentColor.setFill(); NSRect(x: b.minX + 18 + width(words, body), y: b.minY + 64, width: 1.5, height: 18).fill()
        }
        place(tinted(MenuIcon.image(.moving(2)), grape, NSSize(width: 46, height: 46)), NSRect(x: s.midX - 23, y: a.midY - 23, width: 46, height: 46))
        keys(["⌘", "C"], centeredAt: a.midX, s.maxY - 74)
        keys(["⌃", "⌥", "V"], centeredAt: b.midX, s.maxY - 74)
    }

    panel(1, 0, "Drag to the drop zone", "Let go on a computer, and it lands in Downloads there.") { s in
        let stack = Tiles.stack(["MacBook", "Mac mini"]) { _, _ in }
        stack.subviews.compactMap { $0 as? TileView }.first?.hot = true
        let r = NSRect(x: s.maxX - 142, y: s.midY - 104, width: 132, height: 208)
        raised(8) { place(picture(stack), r) }
        let folder = NSWorkspace.shared.icon(for: .folder), from = NSRect(x: s.minX + 44, y: s.minY + 130, width: 76, height: 76)
        place(folder, from, 0.35)
        let name = "Trip photos", f = NSFont.systemFont(ofSize: 13, weight: .medium)
        text(name, from.midX - width(name, f) / 2, from.maxY + 2, f, grape.withAlphaComponent(0.55))
        let held = NSRect(x: r.minX - 42, y: r.minY + 22, width: 76, height: 76)
        let path = NSBezierPath(); path.move(to: NSPoint(x: from.maxX + 10, y: from.midY - 8))
        path.curve(to: NSPoint(x: held.minX - 8, y: held.midY + 4), controlPoint1: NSPoint(x: from.maxX + 60, y: from.midY - 12), controlPoint2: NSPoint(x: held.minX - 60, y: held.midY + 14))
        path.lineWidth = 3; path.lineCapStyle = .round; path.setLineDash([1, 9], count: 2, phase: 0); grape.withAlphaComponent(0.6).setStroke(); path.stroke()
        raised(6) { place(folder, held, 0.95) }
        let arrow = NSCursor.arrow.image; place(arrow, NSRect(x: held.midX + 4, y: held.midY + 6, width: arrow.size.width * 1.4, height: arrow.size.height * 1.4))
    }

    panel(0, 1, "Write a note", "Press ⌃⌥N. It arrives as a file, or on the other clipboard.") { s in
        let pane = PastePane(); pane.names = { ["MacBook", "Mac mini"] }; pane.refresh(selected: "MacBook")
        pane.panel.setContentSize(NSSize(width: 404, height: 206))
        pane.fill("git clone https://github.com/adraffy/fwoop\ncd fwoop && mac/build.sh")
        let r = NSRect(x: s.midX - 202, y: s.midY - 117, width: 404, height: 234)
        window(r, "Fwoop") { place(picture(pane.panel.contentView!, background: .windowBackgroundColor), NSRect(x: r.minX, y: r.minY + 28, width: 404, height: 206)) }
    }

    panel(1, 1, "See how it's going", "Larger transfers show a percentage, with details in the menu.") { s in
        NSColor.white.withAlphaComponent(0.72).setFill(); NSRect(x: s.minX, y: s.minY, width: s.width, height: 30).fill()
        let left = s.minX + 128
        menuBar(NSRect(x: s.minX, y: s.minY, width: s.width, height: 30), left, moves.label)
        drawMenu(NSRect(x: left - 9, y: s.minY + 36, width: 300, height: 420))
    }
}
/// Draws at another size, from a corner.
func scaled(_ by: CGFloat, _ x: CGFloat, _ y: CGFloat, _ draw: () -> Void) {
    NSGraphicsContext.saveGraphicsState()
    let c = NSGraphicsContext.current!.cgContext
    c.translateBy(x: x, y: y); c.scaleBy(x: by, y: by); draw()
    NSGraphicsContext.restoreGraphicsState()
}
/// The name. Its F is the app icon's, with the numbers from AppIcon.svg, and the other letters are built the same way:
/// straight cuts, cut corners, and the same slant.
func name(_ size: CGFloat, _ x: CGFloat, _ y: CGFloat) {
    typealias P = (CGFloat, CGFloat)
    func shape(_ color: NSColor, _ all: [[P]]) {
        let p = NSBezierPath(); p.windingRule = .evenOdd
        for points in all { p.move(to: NSPoint(x: points[0].0, y: points[0].1)); points.dropFirst().forEach { p.line(to: NSPoint(x: $0.0, y: $0.1)) }; p.close() }
        color.setFill(); p.fill()
    }
    scaled(size, x, y) {
        NSGraphicsContext.current!.cgContext.concatenate(CGAffineTransform(a: 1, b: 0, c: -tan(10 * .pi / 180), d: 1, tx: 0, ty: 0))
        for (left, top) in [(19, 32), (11, 48), (21, 64)] as [P] { shape(rgb(0xC79BFF), [[(left, top), (32, top), (32, top + 5.5), (left, top + 5.5)]]) }
        shape(.white, [[(38, 21), (66, 21), (81, 36), (81, 46), (54, 46), (54, 54), (72, 54), (72, 67), (54, 67), (54, 81), (38, 81)]])
        shape(rgb(0xC79BFF), [[(66, 21), (81, 36), (66, 36)]])
        let t: CGFloat = 39, b: CGFloat = 81, cut: CGFloat = 9, wide: CGFloat = 37
        let w: [P] = [(0, t), (13, t), (17.5, 63), (22, t), (32, t), (36.5, 63), (41, t), (54, t), (45, b), (30.5, b), (27, 62), (23.5, b), (9, b)]
        let hole: [P] = [(16, t + 11), (wide - 16, t + 11), (wide - 13, t + 14), (wide - 13, b - 14), (wide - 16, b - 11), (16, b - 11), (13, b - 14), (13, t + 14)]
        let o: [P] = [(cut, t), (wide - cut, t), (wide, t + cut), (wide, b - cut), (wide - cut, b), (cut, b), (0, b - cut), (0, t + cut)]
        let p: [P] = [(0, t), (wide - cut, t), (wide, t + cut), (wide, b - cut), (wide - cut, b), (13, b), (13, b + 16), (0, b + 16)]
        for (at, points) in [(85, [w]), (140.5, [o, hole]), (181.5, [o, hole]), (222.5, [p, hole])] as [(CGFloat, [[P]])] {
            shape(.white, points.map { $0.map { ($0.0 + at, $0.1) } })
        }
    }
}

// 1280 by 640 pixels, which GitHub asks for. Big and simple, because chats show it small.
let social = canvas(640, 320) {
    grape.setFill(); NSRect(x: 0, y: 0, width: 640, height: 320).fill()
    // The tagline fits under "Fwoo", beside the p's tail. It and the keys line up with the foot of the F.
    name(1.39, 33, 48)
    let small = NSFont.systemFont(ofSize: 24, weight: .medium)
    text("Copy here, paste there", 64.5, 190 - small.ascender, small, lilac)
    scaled(1.3, 66, 230) {
        keys(["⌘", "C"], centeredAt: 39, 0); keys(["⌃", "⌥", "V"], centeredAt: 181, 0)
        text("→", 91, 4, .systemFont(ofSize: 22, weight: .medium), lilac)
    }
    rgb(0xF3EDFF).setFill(); NSRect(x: 0, y: 0, width: 640, height: 40).fill()
    scaled(40.0 / 30, 0, 0) { menuBar(NSRect(x: 0, y: 0, width: 480, height: 30), 316, "") }
    scaled(1.18, 409, 48) { drawMenu(NSRect(x: 0, y: 0, width: 182, height: 300), pointing: true) }
}
for (n, picture) in [tour, social].enumerated() {
    try! picture.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[n + 1]))
}
exit(0)
