import AppKit
import Carbon.HIToolbox
import ServiceManagement

final class App: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private let core = Core(helper: Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/fwoop"))
    private lazy var computers = Computers(core: core)
    private lazy var pairing = PairWindow(core: core)
    private let toast = Toast(), tiles = Tiles(), pane = PastePane()
    private var item: NSStatusItem!
    private var icon: MenuIcon!
    private var rows: [String: NSMenuItem] = [:]
    private var menuOpen = false
    private var inbox: URL?
    private var peers: [String] { computers.names }
    private var problem: String? { didSet { showState() } }
    private var busy = 0

    /// The computer you used last, so the shortcuts never need to ask.
    private var favourite: String? {
        get { UserDefaults.standard.string(forKey: "favourite").flatMap { peers.contains($0) ? $0 : nil } ?? peers.first }
        set { UserDefaults.standard.set(newValue, forKey: "favourite") }
    }

    func applicationDidFinishLaunching(_ n: Notification) {
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.imagePosition = .imageLeading
        item.button?.font = .monospacedDigitSystemFont(ofSize: NSFont.menuBarFont(ofSize: 0).pointSize, weight: .regular)
        icon = MenuIcon { [weak self] in self?.item.button?.image = $0 }
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu

        core.onEvent = { [weak self] in self?.handle($0) }
        core.start(name: Host.current().localizedName ?? "Mac")
        computers.onChange = { [weak self] in self?.computersChanged(list: $0) }
        computers.refresh { [weak self] in
            self?.refreshInbox()
            self?.computers.check() // Finds out early if macOS is blocking the network.
        }
        pairing.onPaired = { [weak self] name in
            self?.toast.show("Paired with \(name)", "Drag a file and drop it on the tile at the screen edge.", symbol: "link")
            // Ask about Downloads now, while you're here, not when the first file arrives.
            self?.computers.refresh { self?.refreshInbox() }
        }
        pairing.onFailed = { [weak self] why in self?.toast.show("Didn't pair", why, symbol: "exclamationmark.triangle") }

        tiles.names = { [weak self] in self?.peers ?? [] }
        tiles.onDrop = { [weak self] name, urls in self?.send(urls.map(\.path), to: name) }
        tiles.start()
        pane.names = { [weak self] in self?.peers ?? [] }
        pane.onSend = { [weak self] name, what in
            switch what {
            case .files(let f): self?.send(f, to: name)
            case .note(let s): self?.transfer(["send", "--text", "--to", name], input: s, to: name)
            case .clipboard(let s): self?.transfer(["send", "--clipboard", "--to", name], input: s, to: name)
            }
        }
        let mods = controlKey | optionKey
        let ok = [Hotkeys.add(key: kVK_ANSI_V, modifiers: mods) { [weak self] in self?.pasteFromOther() },
                  Hotkeys.add(key: kVK_ANSI_N, modifiers: mods) { [weak self] in self?.openPane() }]
        if ok.contains(false) { toast.show("A shortcut is taken", "Another app already uses it. The menu still works.", symbol: "keyboard") }
    }

    func applicationWillTerminate(_ n: Notification) {
        pairing.stop()
        core.stop()
    }

    private func handle(_ e: JSON) {
        let from = e["from"] as? String ?? "Another computer"
        switch e["event"] as? String {
        case "ready": problem = nil
        case "problem": problem = e["message"] as? String
        case "clipboard_wanted":
            guard let id = e["id"] else { return }
            core.reply(Clipboard.read().merging(["id": id]) { $1 })
        case "text":
            icon.burst()
            Clipboard.write(text: e["text"] as? String ?? "")
            toast.show("Text from \(from)", "It's on your clipboard.", symbol: "doc.on.clipboard")
        case "received":
            let files = (e["paths"] as? [String] ?? []).map { URL(fileURLWithPath: $0) }
            guard let first = files.first else { return }
            icon.burst()
            let title = files.count == 1 ? first.lastPathComponent : "\(first.lastPathComponent) and \(files.count - 1) more"
            toast.show(title, "From \(from). Drag it out, or click to see it.", files: files, seconds: 10)
        default: break
        }
    }

    /// Finds out where received files really go. With nothing paired there's no need for macOS to ask yet.
    private func refreshInbox(then: @escaping (URL) -> Void = { _ in }) {
        core.run(peers.isEmpty ? ["folder"] : ["folder", "--check"]) { [weak self] r in
            switch r {
            case .success(let j):
                guard let path = j["path"] as? String else { return }
                self?.inbox = URL(fileURLWithPath: path)
                then(URL(fileURLWithPath: path))
            case .failure(let e): self?.toast.show("Can't save received files", e.localizedDescription, symbol: "exclamationmark.triangle", seconds: 10)
            }
        }
    }

    /// Keeps the icon and its tooltip in step with what's true now.
    private func showState() {
        guard let icon else { return }
        icon.paired = !peers.isEmpty
        icon.problem = problem != nil || computers.blocked
        item.button?.toolTip = problem ?? (computers.blocked ? "macOS is keeping Fwoop off the local network"
            : favourite.map { "Fwoop: paired with \(peers.count == 1 ? $0 : "\(peers.count) computers, using \($0)")" } ?? "Fwoop: no computers paired yet")
    }

    private func computersChanged(list changed: Bool) {
        showState()
        guard menuOpen, let menu = item.menu else { return }
        if changed { return menuNeedsUpdate(menu) }
        for c in computers.all { rows[c.name]?.attributedTitle = computers.title(c) }
    }

    // MARK: Moving things

    private func started(with name: String) {
        busy += 1
        icon.moving = true
        item.button?.title = MenuIcon.label(name)
    }
    private func progress(_ e: JSON, with name: String) {
        guard e["event"] as? String == "progress", let b = e["bytes"] as? Int64 else { return }
        item.button?.title = MenuIcon.label(name, bytes: b)
    }
    private func finished() {
        busy -= 1
        guard busy == 0 else { return }
        item.button?.title = ""
        icon.burst(0.6) // So even a tiny file gets its moment.
        icon.moving = false
    }

    private func send(_ files: [String], to name: String) {
        transfer(["send", "--to", name, "--"] + files, to: name)
    }

    private func transfer(_ args: [String], input: String? = nil, to name: String) {
        favourite = name
        showState()
        started(with: name)
        core.run(args, input: input, event: { [weak self] in self?.progress($0, with: name) }) { [weak self] r in
            self?.finished()
            switch r {
            case .success(let j):
                let skipped = (j["skipped"] as? [String])?.count ?? 0
                let names = j["names"] as? [String] ?? []
                let what = names.isEmpty ? "Text" : names.count == 1 ? names[0] : "\(names.count) items"
                self?.toast.show("Sent to \(name)", skipped == 0 ? what : "\(what). Skipped \(skipped) link\(skipped == 1 ? "" : "s").", seconds: 3)
            case .failure(let e):
                self?.toast.show("Didn't send", e.localizedDescription, symbol: "exclamationmark.triangle")
            }
        }
    }

    @objc private func pasteFromOther() {
        guard let name = favourite else { return toast.show("No computers yet", "Pair one from the Fwoop menu.", symbol: "link") }
        let folder = finderFolder()
        let landing = folder ?? FileManager.default.temporaryDirectory.appendingPathComponent("Fwoop-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: landing, withIntermediateDirectories: true)
        started(with: name)
        core.run(["paste", "--from", name, landing.path], event: { [weak self] in self?.progress($0, with: name) }) { [weak self] r in
            guard let self else { return }
            self.finished()
            switch r {
            case .success(let j):
                if let text = j["text"] as? String {
                    Clipboard.write(text: text)
                    return self.toast.show("Copied from \(name)", "Press ⌘V to paste it.", symbol: "doc.on.clipboard", seconds: 3)
                }
                let files = (j["paths"] as? [String] ?? []).map { URL(fileURLWithPath: $0) }
                if folder != nil { return NSWorkspace.shared.activateFileViewerSelecting(files) }
                Clipboard.write(files: files)
                self.toast.show("Copied from \(name)", "Press ⌘V to paste, or drag it out.", files: files)
            case .failure(let e):
                self.toast.show("Couldn't paste", e.localizedDescription, symbol: "exclamationmark.triangle")
            }
        }
    }

    /// The folder you're looking at, when Finder is in front.
    private func finderFolder() -> URL? {
        guard NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.finder" else { return nil }
        let script = NSAppleScript(source: "tell application \"Finder\" to POSIX path of (insertion location as alias)")
        return script?.executeAndReturnError(nil).stringValue.map { URL(fileURLWithPath: $0) }
    }

    @objc private func openPane() {
        guard !peers.isEmpty else { return toast.show("No computers yet", "Pair one from the Fwoop menu.", symbol: "link") }
        pane.show(selected: favourite)
    }

    // MARK: Menu

    func menuWillOpen(_ menu: NSMenu) {
        menuOpen = true
        computers.check()
    }
    func menuDidClose(_ menu: NSMenu) { menuOpen = false }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        rows = [:]
        func add(_ title: String, _ action: Selector?, key: String = "", mods: NSEvent.ModifierFlags = [], value: Any? = nil, to m: NSMenu? = nil) {
            let i = NSMenuItem(title: title, action: action, keyEquivalent: key)
            i.keyEquivalentModifierMask = mods
            i.target = self
            i.representedObject = value
            (m ?? menu).addItem(i)
        }
        if let problem { add(problem, nil); menu.addItem(.separator()) }
        if let favourite {
            add("Paste from \(favourite)", #selector(pasteFromOther), key: "v", mods: [.control, .option])
            add("Write or Paste a Note…", #selector(openPane), key: "n", mods: [.control, .option])
            menu.addItem(.separator())
            add("Paired Computers", nil)
            for c in computers.all {
                let p = c.name, i = NSMenuItem(title: p, action: nil, keyEquivalent: ""), sub = NSMenu()
                i.attributedTitle = computers.title(c)
                rows[p] = i
                i.state = p == favourite && peers.count > 1 ? .on : .off
                add("Send Files…", #selector(chooseFiles(_:)), value: p, to: sub)
                if peers.count > 1 { add("Use for Shortcuts", #selector(setFavourite(_:)), value: p, to: sub) }
                add("Forget…", #selector(forget(_:)), value: p, to: sub)
                i.submenu = sub
                menu.addItem(i)
            }
        } else {
            add("No Computers Paired Yet", nil)
        }
        add("Pair a Computer…", #selector(pairComputer))
        menu.addItem(.separator())
        if !Clipboard.allowed { add("Let Other Computers Paste From Here…", #selector(allowClipboard)) }
        add("Open Received Files", #selector(openInbox))
        add("Save Received Files To…", #selector(chooseInbox))
        add("Open at Login", #selector(toggleLogin))
        menu.items.last?.state = SMAppService.mainApp.status == .enabled ? .on : .off
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "Quit Fwoop", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
    }

    @objc private func chooseFiles(_ i: NSMenuItem) {
        guard let name = i.representedObject as? String else { return }
        let open = NSOpenPanel()
        open.canChooseDirectories = true
        open.allowsMultipleSelection = true
        open.prompt = "Send"
        open.message = "Send to \(name)"
        NSApp.activate(ignoringOtherApps: true)
        if open.runModal() == .OK { send(open.urls.map(\.path), to: name) }
    }
    @objc private func setFavourite(_ i: NSMenuItem) {
        favourite = i.representedObject as? String
        showState()
    }
    @objc private func openInbox() { refreshInbox { NSWorkspace.shared.open($0) } }
    @objc private func chooseInbox() {
        let open = NSOpenPanel()
        open.canChooseDirectories = true
        open.canChooseFiles = false
        open.canCreateDirectories = true
        open.directoryURL = inbox
        open.prompt = "Save Here"
        open.message = "Choose where files from your other computers go. Now: \(inbox.map { FileManager.default.displayName(atPath: $0.path) } ?? "Downloads")"
        NSApp.activate(ignoringOtherApps: true)
        guard open.runModal() == .OK, let url = open.url else { return }
        core.run(["folder", "--", url.path]) { [weak self] r in
            switch r {
            case .success:
                self?.inbox = url
                self?.toast.show("Received files go to \(url.lastPathComponent)", "Files you already have stay where they are.", symbol: "folder", seconds: 4)
            case .failure(let e): self?.toast.show("Couldn't change the folder", e.localizedDescription, symbol: "exclamationmark.triangle")
            }
        }
    }
    @objc private func toggleLogin() {
        do {
            if SMAppService.mainApp.status == .enabled { try SMAppService.mainApp.unregister() } else { try SMAppService.mainApp.register() }
        } catch { toast.show("Couldn't change that", error.localizedDescription, symbol: "exclamationmark.triangle") }
    }
    @objc private func forget(_ i: NSMenuItem) {
        guard let name = i.representedObject as? String else { return }
        let a = alert("Forget \(name)?", "It won't be able to reach this Mac until you pair again. Forget this Mac there too.", "Forget")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        core.run(["forget", name]) { [weak self] _ in self?.computers.refresh() }
    }
    /// The first read makes macOS list Fwoop in its settings, where "always allow" can be chosen.
    @objc private func allowClipboard() {
        let a = alert("Let other computers paste from here", "When you paste on another computer, Fwoop reads this Mac's clipboard. macOS asks each time unless you choose Allow for Fwoop under Paste from Other Apps in System Settings.", "Continue")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        _ = NSPasteboard.general.string(forType: .string)
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard") { NSWorkspace.shared.open(url) }
    }

    @objc private func pairComputer() { pairing.show() }

    private func alert(_ title: String, _ text: String, _ ok: String) -> NSAlert {
        let a = NSAlert()
        a.messageText = title
        a.informativeText = text
        a.addButton(withTitle: ok)
        a.addButton(withTitle: "Cancel")
        NSApp.activate(ignoringOtherApps: true)
        return a
    }
}
