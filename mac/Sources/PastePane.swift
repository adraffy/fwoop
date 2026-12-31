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
    override func cancelOperation(_ sender: Any?) { window?.close() }
}

final class PastePane: NSObject {
    enum Item { case note(String), clipboard(String), command(String), files([String]) }
    /// Where text goes, in the order they're shown.
    enum Way: Int { case file, clipboard, shell }
    var names: () -> [String] = { [] }
    var onSend: (String, Item) -> Void = { _, _ in }
    private(set) var panel: NSPanel!
    private let text = PaneText(frame: NSRect(x: 0, y: 0, width: 420, height: 180))
    private let who = NSPopUpButton()
    private let how = NSSegmentedControl(labels: ["File", "Clipboard", "Shell"], trackingMode: .selectOne, target: nil, action: nil)
    private let button = NSButton(title: "Send", target: nil, action: nil)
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

        text.font = .monospacedSystemFont(ofSize: 13, weight: .regular) // Often code, a command or a link.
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

        for (n, tip) in ["It arrives as a text file.", "It replaces what's on the clipboard there.", "It runs in a new Terminal window there, if that computer allows it."].enumerated() { how.setToolTip(tip, forSegment: n) }
        (how.target, how.action) = (self, #selector(explain))
        hint.textColor = .secondaryLabelColor
        hint.font = .systemFont(ofSize: 11)
        hint.lineBreakMode = .byTruncatingMiddle
        hint.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        (button.target, button.action) = (self, #selector(send))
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

    var way: Way {
        get { Way(rawValue: how.selectedSegment) ?? .file }
        set { how.selectedSegment = newValue.rawValue; explain() }
    }

    private func reset() {
        text.string = ""
        attached = []
        how.isEnabled = true
        // Shell doesn't stay chosen, so the next thing you write isn't run by mistake.
        way = way == .clipboard ? .clipboard : .file
    }

    /// Says what Return does now.
    @objc private func explain() {
        button.title = way == .shell ? "Run" : "Send"
        hint.stringValue = way == .shell ? "Return runs it there. Shift-Return adds a line." : "Return sends. Shift-Return adds a line."
    }

    func attach(_ files: [String]) {
        attached = files
        way = .file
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
    var draft: String { text.string }
    var says: String { hint.stringValue }

    /// Puts back something that didn't send, so nothing you wrote is lost. Shows the window without
    /// taking you away from what you're doing now.
    func giveBack(_ what: Item, for name: String, why: String? = nil) {
        var why = why ?? "Send failed. Return tries again."
        func put(_ s: String, _ from: Way) {
            // With something else already here, what isn't a command must never end up being run.
            if text.string.isEmpty, attached.isEmpty { way = from } else if way == .shell, from != .shell { way = .file }
            text.string = text.string.isEmpty ? s : s + "\n\n" + text.string
        }
        switch what {
        case .files(let f):
            guard attached.isEmpty, text.string.isEmpty else { return }
            attach(f)
        case .note(let s): put(s, .file)
        case .clipboard(let s): put(s, .clipboard)
        case .command(let s):
            put(s, .shell)
            why = way == .shell ? "It may not have run. Return tries again." : "It may not have run."
        }
        if who.itemTitles.contains(name) { who.selectItem(withTitle: name) }
        hint.stringValue = why
        panel.orderFrontRegardless()
    }

    @objc private func send() {
        guard let name = who.titleOfSelectedItem else { return }
        let s = text.string
        if !attached.isEmpty {
            onSend(name, .files(attached))
        } else if !s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            onSend(name, way == .file ? .note(s) : way == .clipboard ? .clipboard(s) : .command(s))
        } else { return }
        reset()
        panel.close()
    }
}
