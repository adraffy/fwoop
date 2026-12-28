import AppKit

/// One computer you can drop files on.
final class TileView: NSView {
    let name: String
    private let onDrop: ([URL]) -> Void
    var hot = false { didSet { needsDisplay = true } }

    init(name: String, onDrop: @escaping ([URL]) -> Void) {
        self.name = name
        self.onDrop = onDrop
        super.init(frame: NSRect(x: 0, y: 0, width: 132, height: 104))
        registerForDraggedTypes([.fileURL])
        setAccessibilityLabel("Send to \(name)")
    }
    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirty: NSRect) {
        let shape = NSBezierPath(roundedRect: bounds.insetBy(dx: 4, dy: 4), xRadius: 18, yRadius: 18)
        (hot ? NSColor.controlAccentColor : NSColor.windowBackgroundColor.withAlphaComponent(0.96)).setFill()
        shape.fill()
        (hot ? NSColor.clear : NSColor.separatorColor).setStroke()
        shape.stroke()
        let ink = hot ? NSColor.white : NSColor.labelColor
        let config = NSImage.SymbolConfiguration(pointSize: 28, weight: .regular).applying(.init(paletteColors: hot ? [.controlAccentColor, ink] : [ink])) // The arrow, then its circle.
        if let icon = NSImage(systemSymbolName: hot ? "arrow.down.circle.fill" : "laptopcomputer", accessibilityDescription: nil)?
            .withSymbolConfiguration(config) {
            icon.draw(in: NSRect(x: bounds.midX - icon.size.width / 2, y: 46, width: icon.size.width, height: icon.size.height))
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        style.lineBreakMode = .byTruncatingTail
        (name as NSString).draw(in: NSRect(x: 14, y: 18, width: bounds.width - 28, height: 18), withAttributes: [
            .font: NSFont.systemFont(ofSize: 13, weight: .medium), .foregroundColor: ink, .paragraphStyle: style,
        ])
    }

    private func files(_ info: NSDraggingInfo) -> [URL] {
        info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }
    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { hot = true; return .copy }
    override func draggingExited(_ info: NSDraggingInfo?) { hot = false }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        hot = false
        let urls = files(info)
        if !urls.isEmpty { onDrop(urls) }
        return !urls.isEmpty
    }
}

/// Shows a tile per computer at the edge of the screen, only while files are being dragged.
final class Tiles {
    enum Edge: String, CaseIterable {
        case left, right, top, bottom
        /// A screen with that side filled in, like the ones in macOS's Move & Resize menu.
        var picture: NSImage? { NSImage(systemSymbolName: "rectangle.\(rawValue)half.filled", accessibilityDescription: nil) }
        /// Along the top or bottom, tiles go side by side.
        var across: Bool { self == .top || self == .bottom }
    }
    /// Which edge they appear at. Remembered.
    var edge: Edge {
        get { UserDefaults.standard.string(forKey: "tileEdge").flatMap(Edge.init) ?? .right }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: "tileEdge") }
    }
    var names: () -> [String] = { [] }
    var onDrop: (String, [URL]) -> Void = { _, _ in }
    private var panel: NSPanel?
    private var monitors: [Any] = []
    private var lastDrag = NSPasteboard(name: .drag).changeCount

    func start() {
        let dragged = NSEvent.addGlobalMonitorForEvents(matching: .leftMouseDragged) { [weak self] _ in self?.moved() }
        let up = NSEvent.addGlobalMonitorForEvents(matching: .leftMouseUp) { [weak self] _ in self?.ended() }
        monitors = [dragged, up].compactMap { $0 }
    }

    private func moved() {
        guard panel == nil else { return }
        let board = NSPasteboard(name: .drag)
        guard board.changeCount != lastDrag else { return }
        lastDrag = board.changeCount
        if board.types?.contains(.fileURL) == true { show() }
    }

    /// Gives a drop a moment to land before the tile goes away.
    private func ended() { hide(after: 0.4) }

    private func hide(after seconds: Double) {
        guard let p = panel else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in
            p.orderOut(nil)
            if self?.panel === p { self?.panel = nil }
        }
    }

    /// Shows the tiles for a moment without a drag, so you can see where they'll be.
    func preview() {
        panel?.orderOut(nil)
        panel = nil
        show()
        hide(after: 1.5)
    }

    static func stack(_ names: [String], across: Bool = false, onDrop: @escaping (String, [URL]) -> Void) -> NSView {
        let tiles = names.map { n in TileView(name: n) { onDrop(n, $0) } }
        let box = NSView(frame: NSRect(x: 0, y: 0, width: across ? 132 * tiles.count : 132, height: across ? 104 : 104 * tiles.count))
        for (i, t) in tiles.enumerated() { // The first computer is at the top, or on the left.
            t.setFrameOrigin(across ? NSPoint(x: 132 * i, y: 0) : NSPoint(x: 0, y: 104 * (tiles.count - 1 - i)))
            box.addSubview(t)
        }
        return box
    }

    /// Where tiles of this size go: the middle of the edge, clear of the menu bar and Dock.
    static func place(_ size: NSSize, at edge: Edge, in area: NSRect) -> NSRect {
        var p = NSPoint(x: area.midX - size.width / 2, y: area.midY - size.height / 2)
        switch edge {
        case .left: p.x = area.minX + 6
        case .right: p.x = area.maxX - size.width - 6
        case .top: p.y = area.maxY - size.height - 6
        case .bottom: p.y = area.minY + 6
        }
        return NSRect(origin: p, size: size)
    }

    private func show() {
        let names = names()
        let mouse = NSEvent.mouseLocation
        guard !names.isEmpty, let screen = NSScreen.screens.first(where: { $0.frame.contains(mouse) }) ?? .main else { return }
        let view = Tiles.stack(names, across: edge.across) { [weak self] name, urls in self?.onDrop(name, urls) }
        let p = NSPanel(contentRect: Tiles.place(view.frame.size, at: edge, in: screen.visibleFrame),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        p.level = .popUpMenu
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = true
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        p.contentView = view
        p.orderFrontRegardless()
        panel = p
    }
}
