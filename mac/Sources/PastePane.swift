import AppKit

/// Return sends, Shift-Return adds a line, and pasting a picture or files attaches them.
final class PaneText: NSTextView {
    var onSend: () -> Void = {}
    var onAttach: ([String]) -> Void = { _ in }

    override func keyDown(with e: NSEvent) {
        if e.keyCode == 36, !e.modifierFlags.contains(.shift), !hasMarkedText() { onSend() } else { super.keyDown(with: e) }
    }
    override func paste(_ sender: Any?) {
        if let files = Clipboard.read()["files"] as? [String] { onAttach(files) } else { pasteAsPlainText(sender) }
    }
    // Menu bar apps have no Edit menu, so the usual shortcuts need a hand.
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        guard e.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command else { return super.performKeyEquivalent(with: e) }
        switch e.charactersIgnoringModifiers {
        case "v": paste(nil)
        case "c": copy(nil)
        case "x": cut(nil)
        case "a": selectAll(nil)
        case "z": undoManager?.undo()
        case "w": window?.close()
        default: return super.performKeyEquivalent(with: e)
        }
        return true
    }
    override func cancelOperation(_ sender: Any?) { window?.close() }
}

final class PastePane: NSObject {
    enum Item { case note(String), clipboard(String), files([String]) }
    var names: () -> [String] = { [] }
    var onSend: (String, Item) -> Void = { _, _ in }
    private(set) var panel: NSPanel!
    private let text = PaneText(frame: NSRect(x: 0, y: 0, width: 420, height: 180))
    private let who = NSPopUpButton()
    private let how = NSSegmentedControl(labels: ["As a file", "To clipboard"], trackingMode: .selectOne, target: nil, action: nil)
    private let hint = NSTextField(labelWithString: "")
    private var attached: [String] = []

    override init() {
        super.init()
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 452, height: 268), styleMask: [.titled, .closable, .utilityWindow, .resizable],
                        backing: .buffered, defer: false)
        panel.title = "Fwoop"
        panel.isReleasedWhenClosed = false
        panel.level = .floating
        panel.minSize = NSSize(width: 380, height: 220)

        text.font = .systemFont(ofSize: 14)
        text.isRichText = false
        text.allowsUndo = true
        text.isAutomaticQuoteSubstitutionEnabled = false
        text.isAutomaticDashSubstitutionEnabled = false
        text.textContainerInset = NSSize(width: 6, height: 8)
        text.autoresizingMask = [.width]
        text.isVerticallyResizable = true
        text.onSend = { [weak self] in self?.send() }
        text.onAttach = { [weak self] in self?.attach($0) }
        let scroll = NSScrollView()
        scroll.documentView = text
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder

        how.selectedSegment = 0
        hint.textColor = .secondaryLabelColor
        hint.font = .systemFont(ofSize: 11)
        hint.lineBreakMode = .byTruncatingMiddle
        hint.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let button = NSButton(title: "Send", target: self, action: #selector(send))
        button.bezelColor = .controlAccentColor
        let bar = NSStackView(views: [how, NSView(), who, button])
        let all = NSStackView(views: [scroll, hint, bar])
        all.orientation = .vertical
        all.alignment = .leading
        all.spacing = 8
        all.edgeInsets = NSEdgeInsets(top: 12, left: 16, bottom: 14, right: 16)
        panel.contentView = all
        NSLayoutConstraint.activate([
            scroll.widthAnchor.constraint(equalTo: all.widthAnchor, constant: -32),
            bar.widthAnchor.constraint(equalTo: all.widthAnchor, constant: -32),
            scroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 100),
        ])
        reset()
    }

    private func reset() {
        text.string = ""
        attached = []
        how.isEnabled = true
        hint.stringValue = "Return sends. Shift-Return adds a line."
    }

    func attach(_ files: [String]) {
        attached = files
        how.selectedSegment = 0
        how.isEnabled = false
        let first = (files[0] as NSString).lastPathComponent
        hint.stringValue = files.count == 1 ? "Ready to send: \(first)" : "Ready to send: \(first) and \(files.count - 1) more"
    }

    func refresh(selected: String?) {
        who.removeAllItems()
        who.addItems(withTitles: names())
        if let selected { who.selectItem(withTitle: selected) }
        who.isHidden = who.numberOfItems < 2
    }

    func show(selected: String?) {
        refresh(selected: selected)
        if !panel.isVisible { panel.center() }
        NSApp.activate(ignoringOtherApps: true)
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(text)
    }

    func fill(_ s: String) { text.string = s }

    @objc private func send() {
        guard let name = who.titleOfSelectedItem else { return }
        let s = text.string
        if !attached.isEmpty {
            onSend(name, .files(attached))
        } else if !s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            onSend(name, how.selectedSegment == 0 ? .note(s) : .clipboard(s))
        } else { return }
        reset()
        panel.close()
    }
}
