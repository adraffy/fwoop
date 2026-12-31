import AppKit

/// A small message in the corner, with Fwoop's icon so it's clear who it's from. When files arrive it shows theirs
/// instead, and you can drag them straight out of it.
final class ToastView: NSView, NSDraggingSource {
    private let files: [URL]
    var onClick: () -> Void = {}

    init(title: String, detail: String, files: [URL], problem: Bool = false) {
        self.files = files
        super.init(frame: NSRect(x: 0, y: 0, width: 320, height: 68))
        let picture = NSImageView(image: files.first.map { NSWorkspace.shared.icon(forFile: $0.path) } ?? NSApp.applicationIconImage)
        let warning = NSImageView(image: NSImage(systemSymbolName: "exclamationmark.triangle.fill", accessibilityDescription: "Problem") ?? NSImage())
        warning.symbolConfiguration = .init(paletteColors: [.black, .systemYellow])
        warning.isHidden = !problem
        for v in [picture, warning] { v.imageScaling = .scaleProportionallyUpOrDown; v.unregisterDraggedTypes() }
        let a = NSTextField(labelWithString: title), b = NSTextField(wrappingLabelWithString: detail)
        a.font = .systemFont(ofSize: 13, weight: .semibold)
        b.font = .systemFont(ofSize: 11)
        b.textColor = .secondaryLabelColor
        b.maximumNumberOfLines = 2
        b.isSelectable = false
        a.lineBreakMode = .byTruncatingMiddle
        picture.frame = files.isEmpty ? NSRect(x: 10, y: 12, width: 44, height: 44) : NSRect(x: 14, y: 16, width: 36, height: 36)
        warning.frame = NSRect(x: 36, y: 9, width: 20, height: 20)
        a.frame = NSRect(x: 62, y: 40, width: 246, height: 18)
        b.frame = NSRect(x: 62, y: 8, width: 246, height: 30)
        for v in [picture, warning, a, b] { addSubview(v) }
    }
    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirty: NSRect) {
        let shape = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 14, yRadius: 14)
        NSColor.windowBackgroundColor.withAlphaComponent(0.98).setFill()
        shape.fill()
        NSColor.separatorColor.setStroke()
        shape.stroke()
    }

    // Every click belongs to the toast itself, not the labels on it.
    override func hitTest(_ p: NSPoint) -> NSView? { frame.contains(p) ? self : nil }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseUp(with event: NSEvent) { onClick() }
    override func mouseDragged(with event: NSEvent) {
        guard !files.isEmpty else { return }
        let items = files.map { url in
            let i = NSDraggingItem(pasteboardWriter: url as NSURL)
            i.setDraggingFrame(NSRect(x: 14, y: 16, width: 36, height: 36), contents: NSWorkspace.shared.icon(forFile: url.path))
            return i
        }
        beginDraggingSession(with: items, event: event, source: self)
    }
    func draggingSession(_ s: NSDraggingSession, sourceOperationMaskFor c: NSDraggingContext) -> NSDragOperation { [.copy, .move, .generic] }
    func draggingSession(_ s: NSDraggingSession, endedAt p: NSPoint, operation: NSDragOperation) {
        if operation != [] { window?.orderOut(nil) }
    }
}

class Toast {
    private var panel: NSPanel?
    private var hide: DispatchWorkItem?

    func show(_ title: String, _ detail: String, files: [URL] = [], problem: Bool = false, seconds: Double = 6, onClick: @escaping () -> Void = {}) {
        hide?.cancel()
        panel?.orderOut(nil)
        guard let area = NSScreen.main?.visibleFrame else { return }
        let view = ToastView(title: title, detail: detail, files: files, problem: problem)
        let p = NSPanel(contentRect: NSRect(x: area.maxX - 332, y: area.maxY - 80, width: 320, height: 68),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        p.level = .statusBar
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = true
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        p.contentView = view
        view.onClick = { [weak p] in
            p?.orderOut(nil)
            if !files.isEmpty { NSWorkspace.shared.activateFileViewerSelecting(files) }
            onClick()
        }
        p.orderFrontRegardless()
        panel = p
        let work = DispatchWorkItem { [weak p] in p?.orderOut(nil) }
        hide = work
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: work)
    }
}
