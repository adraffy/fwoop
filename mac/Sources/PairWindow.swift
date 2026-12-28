import AppKit

/// Shows this Mac's code and takes the other computer's, whichever you'd rather do. It stays open
/// and says what it's waiting for until there's a result, and only closes itself after a success.
final class PairWindow: NSObject, NSWindowDelegate {
    /// Called with the new computer's name.
    var onPaired: (String) -> Void = { _ in }
    /// Called with the reason, each time a code runs out or an attempt fails.
    var onFailed: (String) -> Void = { _ in }
    var closeAfter = 2.5

    private let core: Core
    private(set) var window: NSWindow!
    let code = NSTextField(labelWithString: "")
    let waiting = NSTextField(wrappingLabelWithString: "")
    let field = NSTextField()
    let progress = NSTextField(wrappingLabelWithString: "")
    let result = NSTextField(labelWithString: "")
    private let codeButton = NSButton(title: "Copy", target: nil, action: nil)
    private let prompt = NSTextField(labelWithString: "")
    private let pairButton = NSButton(title: "Pair", target: nil, action: nil)
    private let spinner = NSProgressIndicator()
    let address = NSTextField()
    let awayButton = NSButton(title: "", target: nil, action: nil)
    private var form: NSStackView!, success: NSStackView!

    private var showing: Process?, entering: Process?
    private var runsOut: Date?, timer: Timer?
    private var note = ""
    /// The same as PORT in lan.rs.
    static let port = 47801
    static let portNote = "Fwoop uses TCP port \(port) there. Add a different one, like name:5000, only if you've set one up."
    /// The other computer is on another network, so it needs an address.
    private var away = false { didSet { describeEntry() } }
    private(set) var paired = false

    init(core: Core) {
        self.core = core
        super.init()
        build()
    }

    func show() {
        if !window.isVisible {
            begin()
            window.center()
        }
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
    }

    /// Starts fresh with a new code.
    func begin() {
        stop()
        paired = false
        away = false
        field.stringValue = ""
        address.stringValue = ""
        form.isHidden = false
        success.isHidden = true
        say("", in: progress)
        newCode()
    }

    /// Ends the code and any attempt. Closing the window or quitting the app does this too.
    func stop() {
        timer?.invalidate()
        for p in [showing, entering] { p?.terminate() }
        (showing, entering, timer, runsOut) = (nil, nil, nil, nil)
        busy(false)
    }

    func windowWillClose(_ n: Notification) { stop() }

    // MARK: Showing a code

    private func newCode() {
        note = ""
        code.stringValue = "·····-·····"
        code.textColor = .tertiaryLabelColor
        codeButton.title = "Copy"
        codeButton.isEnabled = false
        say("Getting a code…", in: waiting)
        var mine: Process?
        mine = core.run(["pair"], event: { [weak self] e in
            guard let self, self.showing === mine else { return }
            switch e["event"] as? String {
            case "code":
                self.code.stringValue = e["code"] as? String ?? ""
                self.code.textColor = .labelColor
                self.codeButton.isEnabled = true
                self.runsOut = Date() + (e["seconds"] as? Double ?? 180)
                self.tick()
                let t = Timer(timeInterval: 1, repeats: true) { [weak self] _ in self?.tick() }
                RunLoop.main.add(t, forMode: .common)
                self.timer = t
            case "wrong_code":
                let left = e["left"] as? Int ?? 0
                self.note = "Someone entered a wrong code. \(left) \(left == 1 ? "try" : "tries") left.\n"
                self.tick()
            default: break
            }
        }) { [weak self] r in
            guard let self, self.showing === mine else { return }
            self.timer?.invalidate()
            (self.showing, self.timer, self.runsOut) = (nil, nil, nil)
            switch self.outcome(r) {
            case .success(let name): self.succeed(name)
            case .failure(let why):
                self.code.textColor = .tertiaryLabelColor
                self.codeButton.title = "New Code"
                self.codeButton.isEnabled = true
                self.say(why.message, in: self.waiting, bad: true)
                self.onFailed(why.message)
            }
        }
        showing = mine
    }

    private func tick() {
        guard let runsOut else { return }
        let left = max(0, Int(runsOut.timeIntervalSinceNow.rounded(.up)))
        say("\(note)Waiting for the other computer… \(left / 60):\(String(format: "%02d", left % 60)) left", in: waiting)
    }

    @objc private func codeButtonPressed() {
        guard showing != nil else { return newCode() }
        Clipboard.write(text: code.stringValue)
        codeButton.title = "Copied"
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
            if self?.codeButton.title == "Copied" { self?.codeButton.title = "Copy" }
        }
    }

    // MARK: Entering the other one's

    @objc func pair() {
        let typed = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let place = away ? address.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) : ""
        guard entering == nil, !typed.isEmpty else { return }
        if away, place.isEmpty { window.makeFirstResponder(address); return }
        let plain = { (s: String) in s.uppercased().filter { $0.isLetter || $0.isNumber } }
        if plain(typed) == plain(code.stringValue) {
            return say("That's this computer's own code. Enter the one showing on the other computer.", in: progress, bad: true)
        }
        busy(true)
        say(away ? "Connecting to \(place)\(place.contains(":") ? "" : " on port \(Self.port)")…" : "Looking for the other computer…", in: progress)
        var mine: Process?
        mine = core.run(["pair"] + (away ? ["--at", place] : []) + ["--", typed]) { [weak self] r in
            guard let self, self.entering === mine else { return }
            self.entering = nil
            self.busy(false)
            switch self.outcome(r) {
            case .success(let name): self.succeed(name)
            case .failure(let why):
                self.say(why.message, in: self.progress, bad: true)
                self.window.makeFirstResponder(self.field)
                self.onFailed(why.message)
            }
        }
        entering = mine
    }

    private func busy(_ on: Bool) {
        field.isEnabled = !on
        pairButton.isEnabled = !on
        address.isEnabled = !on
        awayButton.isEnabled = !on
        if on { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
    }

    @objc private func toggleAway() {
        away.toggle()
        say(away ? Self.portNote : "", in: progress)
        window.makeFirstResponder(away && !field.stringValue.isEmpty ? address : field)
    }

    private func describeEntry() {
        address.isHidden = !away
        awayButton.title = away ? "It's on this network" : "It's on another network"
        awayButton.toolTip = away ? nil : "Then Fwoop can't find it by itself, so enter its name or IP address too."
    }

    // MARK: Results

    /// A stopped program's last word can be something other than a result, so check for one.
    private func outcome(_ r: Result<JSON, Error>) -> Result<String, Problem> {
        switch r {
        case .success(let j):
            if j["event"] as? String == "paired", let name = j["name"] as? String { return .success(name) }
            return .failure(Problem(message: "Pairing stopped unexpectedly."))
        case .failure(let e):
            let s = e.localizedDescription
            return .failure(Problem(message: s.prefix(1).uppercased() + s.dropFirst() + (s.hasSuffix(".") ? "" : ".")))
        }
    }

    private func succeed(_ name: String) {
        guard !paired else { return }
        stop()
        paired = true
        result.stringValue = "Paired with \(name)"
        form.isHidden = true
        success.isHidden = false
        onPaired(name)
        DispatchQueue.main.asyncAfter(deadline: .now() + closeAfter) { [weak self] in
            if self?.paired == true { self?.window.close() }
        }
    }

    private func say(_ s: String, in label: NSTextField, bad: Bool = false) {
        label.stringValue = s
        label.textColor = bad ? .systemRed : .secondaryLabelColor
    }

    // MARK: Layout

    private func build() {
        let width: CGFloat = 348
        func text(_ l: NSTextField, size: CGFloat, weight: NSFont.Weight = .regular, lines: CGFloat = 1) -> NSTextField {
            l.font = .systemFont(ofSize: size, weight: weight)
            l.preferredMaxLayoutWidth = width
            if lines > 1 { l.heightAnchor.constraint(equalToConstant: lines * 14).isActive = true } // So nothing jumps around.
            return l
        }
        code.font = .monospacedSystemFont(ofSize: 30, weight: .semibold)
        code.isSelectable = true
        codeButton.target = self
        codeButton.action = #selector(codeButtonPressed)
        let help = text(NSTextField(wrappingLabelWithString: "On the other computer, open Fwoop, choose Pair, and enter this code. On another network, it also needs this Mac's address, and has to be able to reach TCP port \(Self.port) on it."), size: 11)
        help.textColor = .secondaryLabelColor

        field.font = .monospacedSystemFont(ofSize: 15, weight: .regular)
        field.target = self
        field.action = #selector(pair)
        (field.cell as? NSTextFieldCell)?.sendsActionOnEndEditing = false // Only Return pairs, not clicking away.
        pairButton.target = self
        pairButton.action = #selector(pair)
        pairButton.keyEquivalent = "\r"
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        prompt.stringValue = "Or enter the code it's showing"
        field.placeholderString = "7K2QF-M9XRD"
        address.font = .systemFont(ofSize: 13)
        address.placeholderString = "Its name or IP address, like mac.example.com"
        address.target = self
        address.action = #selector(pair)
        (address.cell as? NSTextFieldCell)?.sendsActionOnEndEditing = false
        awayButton.isBordered = false
        awayButton.contentTintColor = .linkColor
        awayButton.font = .systemFont(ofSize: 11)
        awayButton.target = self
        awayButton.action = #selector(toggleAway)

        let line = NSBox()
        line.boxType = .separator
        let codeRow = NSStackView(views: [code, NSView(), codeButton])
        let entryRow = NSStackView(views: [field, spinner, pairButton])
        form = NSStackView(views: [
            text(NSTextField(labelWithString: "Enter this code on the other computer"), size: 13, weight: .semibold),
            codeRow, text(waiting, size: 11, lines: 2), help, line,
            text(prompt, size: 13, weight: .semibold), entryRow, address, text(progress, size: 11, lines: 4), awayButton,
        ])
        form.orientation = .vertical
        form.alignment = .leading
        form.spacing = 8
        form.setCustomSpacing(14, after: help)
        form.setCustomSpacing(14, after: line)

        let tick = NSImageView(image: NSImage(systemSymbolName: "checkmark.circle.fill", accessibilityDescription: "Success") ?? NSImage())
        tick.symbolConfiguration = .init(pointSize: 44, weight: .regular)
        tick.contentTintColor = .systemGreen
        result.lineBreakMode = .byTruncatingMiddle
        result.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let next = text(NSTextField(wrappingLabelWithString: "Drag a file to the drop zone at the screen edge, or copy on one computer and press ⌃⌥V on the other."), size: 11)
        next.textColor = .secondaryLabelColor
        next.alignment = .center
        success = NSStackView(views: [tick, text(result, size: 17, weight: .semibold), next])
        success.orientation = .vertical
        success.spacing = 12
        success.isHidden = true

        let all = NSView()
        for v in [form!, success!] {
            v.translatesAutoresizingMaskIntoConstraints = false
            all.addSubview(v)
        }
        for v in [codeRow, entryRow, address, line] { v.widthAnchor.constraint(equalToConstant: width).isActive = true }
        NSLayoutConstraint.activate([
            form.topAnchor.constraint(equalTo: all.topAnchor, constant: 18),
            form.bottomAnchor.constraint(lessThanOrEqualTo: all.bottomAnchor, constant: -16),
            form.leadingAnchor.constraint(equalTo: all.leadingAnchor, constant: 20),
            form.trailingAnchor.constraint(equalTo: all.trailingAnchor, constant: -20),
            form.widthAnchor.constraint(equalToConstant: width),
            success.centerYAnchor.constraint(equalTo: all.centerYAnchor),
            success.centerXAnchor.constraint(equalTo: all.centerXAnchor),
            success.widthAnchor.constraint(lessThanOrEqualToConstant: width),
        ])
        away = true // The tallest it gets, so it can be the same size in every state.
        all.heightAnchor.constraint(equalToConstant: all.fittingSize.height).isActive = true
        away = false
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width + 40, height: 360), styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = "Pair a Computer"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.contentView = all
        window.setContentSize(all.fittingSize)
    }
}
