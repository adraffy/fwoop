import AppKit

/// One computer you can drop files on.
final class TileView: NSView {
    let name: String
    private let onDrop: ([URL]) -> Void
    private var hot = false { didSet { needsDisplay = true } }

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
        let config = NSImage.SymbolConfiguration(pointSize: 28, weight: .regular).applying(.init(paletteColors: [ink]))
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

    private func ended() {
        // Give the drop a moment to land before the tile goes away.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [weak self] in
            self?.panel?.orderOut(nil)
            self?.panel = nil
        }
    }

    static func stack(_ names: [String], onDrop: @escaping (String, [URL]) -> Void) -> NSView {
        let tiles = names.map { n in TileView(name: n) { onDrop(n, $0) } }
        let box = NSView(frame: NSRect(x: 0, y: 0, width: 132, height: 104 * tiles.count))
        for (i, t) in tiles.reversed().enumerated() {
            t.setFrameOrigin(NSPoint(x: 0, y: 104 * i))
            box.addSubview(t)
        }
        return box
    }

    private func show() {
        let names = names()
        let mouse = NSEvent.mouseLocation
        guard !names.isEmpty, let screen = NSScreen.screens.first(where: { $0.frame.contains(mouse) }) ?? .main else { return }
        let view = Tiles.stack(names) { [weak self] name, urls in self?.onDrop(name, urls) }
        let area = screen.visibleFrame
        let p = NSPanel(contentRect: NSRect(x: area.maxX - view.frame.width - 6, y: area.midY - view.frame.height / 2,
                                            width: view.frame.width, height: view.frame.height),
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
