import AppKit
import Carbon.HIToolbox
import ServiceManagement

final class App: NSObject, NSApplicationDelegate, NSMenuDelegate {
    private let core = Core(helper: Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/fwoop"))
    private let toast = Toast(), tiles = Tiles(), pane = PastePane()
    private var item: NSStatusItem!
    private var peers: [String] = []
    private var problem: String?
    private var busy = 0

    /// The computer you used last, so the shortcuts never need to ask.
    private var favourite: String? {
        get { UserDefaults.standard.string(forKey: "favourite").flatMap { peers.contains($0) ? $0 : nil } ?? peers.first }
        set { UserDefaults.standard.set(newValue, forKey: "favourite") }
    }

    func applicationDidFinishLaunching(_ n: Notification) {
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.image = NSImage(systemSymbolName: "arrow.left.arrow.right.circle", accessibilityDescription: "Fwoop")
        item.button?.imagePosition = .imageLeading
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu

        core.onEvent = { [weak self] in self?.handle($0) }
        core.start(name: Host.current().localizedName ?? "Mac")
        refreshPeers()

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

    func applicationWillTerminate(_ n: Notification) { core.stop() }

    private func handle(_ e: JSON) {
        let from = e["from"] as? String ?? "Another computer"
        switch e["event"] as? String {
        case "ready": problem = nil
        case "problem": problem = e["message"] as? String
        case "clipboard_wanted":
            guard let id = e["id"] else { return }
            core.reply(Clipboard.read().merging(["id": id]) { $1 })
        case "text":
            Clipboard.write(text: e["text"] as? String ?? "")
            toast.show("Text from \(from)", "It's on your clipboard.", symbol: "doc.on.clipboard")
        case "received":
            let files = (e["paths"] as? [String] ?? []).map { URL(fileURLWithPath: $0) }
            guard let first = files.first else { return }
            let title = files.count == 1 ? first.lastPathComponent : "\(first.lastPathComponent) and \(files.count - 1) more"
            toast.show(title, "From \(from). Drag it out, or click to see it.", files: files, seconds: 10)
        default: break
        }
    }

    private func refreshPeers() {
        core.run(["peers"]) { [weak self] r in
            if case .success(let j) = r { self?.peers = (j["peers"] as? [JSON] ?? []).compactMap { $0["name"] as? String } }
        }
    }

    // MARK: Moving things

    private func progress(_ e: JSON) {
        guard e["event"] as? String == "progress", let b = e["bytes"] as? Int64 else { return }
        item.button?.title = " " + ByteCountFormatter.string(fromByteCount: b, countStyle: .file)
    }
    private func finished() {
        busy -= 1
        if busy == 0 { item.button?.title = "" }
    }

    private func send(_ files: [String], to name: String) {
        transfer(["send", "--to", name, "--"] + files, to: name)
    }

    private func transfer(_ args: [String], input: String? = nil, to name: String) {
        favourite = name
        busy += 1
        core.run(args, input: input, event: { [weak self] in self?.progress($0) }) { [weak self] r in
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
        busy += 1
        core.run(["paste", "--from", name, landing.path], event: { [weak self] in self?.progress($0) }) { [weak self] r in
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

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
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
            for p in peers {
                let i = NSMenuItem(title: p, action: nil, keyEquivalent: ""), sub = NSMenu()
                i.state = p == favourite && peers.count > 1 ? .on : .off
                add("Send Files…", #selector(chooseFiles(_:)), value: p, to: sub)
                if peers.count > 1 { add("Use for Shortcuts", #selector(setFavourite(_:)), value: p, to: sub) }
                add("Forget…", #selector(forget(_:)), value: p, to: sub)
                i.submenu = sub
                menu.addItem(i)
            }
            menu.addItem(.separator())
        }
        let pairing = NSMenu()
        add("Show a Code", #selector(showCode), to: pairing)
        add("Enter a Code…", #selector(enterCode), to: pairing)
        add("Use SSH…", #selector(pairSSH), to: pairing)
        let i = NSMenuItem(title: "Pair a Computer", action: nil, keyEquivalent: "")
        i.submenu = pairing
        menu.addItem(i)
        if !Clipboard.allowed { add("Let Other Computers Paste From Here…", #selector(allowClipboard)) }
        add("Open Received Files", #selector(openInbox))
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
    @objc private func setFavourite(_ i: NSMenuItem) { favourite = i.representedObject as? String }
    @objc private func openInbox() {
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Fwoop")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        NSWorkspace.shared.open(dir)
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
        core.run(["forget", name]) { [weak self] _ in self?.refreshPeers() }
    }
    /// The first read makes macOS list Fwoop in its settings, where "always allow" can be chosen.
    @objc private func allowClipboard() {
        let a = alert("Let other computers paste from here", "When you paste on another computer, Fwoop reads this Mac's clipboard. macOS asks each time unless you choose Allow for Fwoop under Paste from Other Apps in System Settings.", "Continue")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        _ = NSPasteboard.general.string(forType: .string)
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard") { NSWorkspace.shared.open(url) }
    }

    // MARK: Pairing

    private func alert(_ title: String, _ text: String, _ ok: String) -> NSAlert {
        let a = NSAlert()
        a.messageText = title
        a.informativeText = text
        a.addButton(withTitle: ok)
        a.addButton(withTitle: "Cancel")
        NSApp.activate(ignoringOtherApps: true)
        return a
    }
    private func paired(_ r: Result<JSON, Error>) {
        switch r {
        case .success(let j):
            refreshPeers()
            toast.show("Paired with \(j["name"] as? String ?? "it")", "Drag a file and drop it on the tile at the screen edge.", symbol: "link")
        case .failure(let e): toast.show("Didn't pair", e.localizedDescription, symbol: "exclamationmark.triangle")
        }
    }
    @objc private func showCode() {
        var shown: NSAlert?, cancelled = false
        var process: Process?
        process = core.run(["pair"], event: { [weak self] e in
            guard let self, let code = e["code"] as? String else { return }
            let a = self.alert(code, "On the other computer, choose Pair a Computer, then Enter a Code. This code works once, for 3 minutes.", "Copy Code")
            shown = a
            let answer = a.runModal()
            shown = nil
            if answer == .alertFirstButtonReturn { Clipboard.write(text: code) }
            if answer == .alertSecondButtonReturn { cancelled = true; process?.terminate() }
        }) { [weak self] r in
            if shown != nil { NSApp.abortModal() }
            if !cancelled { self?.paired(r) }
        }
    }
    private func ask(_ title: String, _ text: String, _ placeholder: String) -> String? {
        let a = alert(title, text, "Pair")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24))
        field.placeholderString = placeholder
        a.accessoryView = field
        a.window.initialFirstResponder = field
        guard a.runModal() == .alertFirstButtonReturn else { return nil }
        let s = field.stringValue.trimmingCharacters(in: .whitespaces)
        return s.isEmpty ? nil : s
    }
    @objc private func enterCode() {
        guard let code = ask("Enter the code", "It's showing on the other computer.", "7K2QF-M9XRD") else { return }
        core.run(["pair", "--", code]) { [weak self] in self?.paired($0) }
    }
    @objc private func pairSSH() {
        guard let host = ask("Pair through SSH", "Use a computer you can already log in to with an SSH key. Fwoop must be installed there.", "user@host") else { return }
        core.run(["pair", "--ssh", host]) { [weak self] in self?.paired($0) }
    }
}
