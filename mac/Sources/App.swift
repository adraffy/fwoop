import AppKit
import Carbon.HIToolbox
import ServiceManagement

final class App: NSObject, NSApplicationDelegate, NSMenuDelegate, NSMenuItemValidation {
    private let core: Core, settings: UserDefaults, tool: CommandLineTool, toast: Toast, sounds: Sounds, updates: Updates, shell: Shell
    private lazy var computers = Computers(core: core)
    private lazy var pairing = PairWindow(core: core)
    private let tiles = Tiles(), moves = Moves()
    let pane = PastePane()
    private lazy var waiting = Waiting(moves: moves)
    private var item: NSStatusItem!
    var icon: MenuIcon!
    private var rows: [String: NSMenuItem] = [:]
    private weak var openMenu: NSMenu?
    private var menuBlocked = false
    private var inbox: URL?
    private var replacing = false { didSet { replaceRow?.state = replacing ? .on : .off } }
    private weak var replaceRow: NSMenuItem?
    private var peers: [String] { computers.names }
    private var problem: String? { didSet { showState() } }

    /// The active computer: the one with the checkmark, which the shortcuts and the top of the menu use.
    /// Only choosing another one changes it, so a shortcut never goes somewhere you don't expect.
    private var active: String? {
        get { settings.string(forKey: "favourite").flatMap { peers.contains($0) ? $0 : nil } ?? peers.first }
        set { settings.set(newValue, forKey: "favourite") }
    }

    init(core: Core = Core(helper: Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/fwoop")), settings: UserDefaults = .standard, tool: CommandLineTool = CommandLineTool(),
         toast: Toast = Toast(), sounds: Sounds? = nil, updates: Updates = Updates(), shell: Shell = Shell()) {
        self.core = core
        self.tool = tool
        self.toast = toast
        self.sounds = sounds ?? Sounds(settings: settings)
        self.settings = settings
        self.updates = updates
        self.shell = shell
        super.init()
        moves.onChange = { [weak self] in self?.movesChanged() }
        computers.onChange = { [weak self] in self?.computersChanged(list: $0) }
        waiting.onChange = { [weak self] in if let self, let menu = self.openMenu { self.menuNeedsUpdate(menu) } }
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
        computers.refresh { [weak self] in
            self?.refreshInbox()
            self?.computers.check() // Finds out early if macOS is blocking the network.
        }
        readReplacing()
        // Lets the others know this Mac is back, in case something is waiting for it. Wi-Fi can take a while to connect.
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            for s in [2.0, 10] { Timer.scheduledTimer(withTimeInterval: s, repeats: false) { _ in self?.computers.check(changed: true) } }
        }
        pairing.onPaired = { [weak self] name in
            self?.welcome(name)
            self?.listChanged(added: true)
        }
        pairing.onFailed = { [weak self] why in self?.toast.show("Pairing Failed", why, problem: true) }

        tiles.names = { [weak self] in self?.peers ?? [] }
        tiles.onDrop = { [weak self] name, urls in self?.send(urls.map(\.path), to: name) }
        tiles.start()
        pane.names = { [weak self] in self?.peers ?? [] }
        pane.onSend = { [weak self] name, what in
            let failed = { [weak self] in self?.pane.giveBack(what, for: name); return }
            switch what {
            case .files(let f): self?.send(f, to: name, failed: failed)
            case .note(let s): self?.transfer(["send", "--wait", "--text", "--to", name], input: s, to: name, failed: failed)
            case .clipboard(let s): self?.transfer(["send", "--clipboard", "--to", name], input: s, to: name, failed: failed)
            case .command(let s): self?.transfer(["send", "--shell", "--to", name], input: s, to: name, failed: failed)
            }
        }
        let mods = controlKey | optionKey
        let ok = [Hotkeys.add(key: kVK_ANSI_V, modifiers: mods) { [weak self] in self?.paste(from: self?.active) },
                  Hotkeys.add(key: kVK_ANSI_N, modifiers: mods) { [weak self] in self?.write(to: self?.active) }]
        if ok.contains(false) { toast.show("A shortcut is taken", "Another app already uses it. The menu still works.", problem: true) }
    }

    func applicationWillTerminate(_ n: Notification) {
        pairing.stop()
        core.stop()
    }

    func handle(_ e: JSON) {
        let from = e["from"] as? String ?? "Another computer"
        switch e["event"] as? String {
        case "ready":
            problem = nil
            moves.endArriving()
            waiting.stopped()
        case "receiving":
            guard let id = e["id"] as? Int else { return }
            moves.update(moves.arriving(id) ?? moves.start("Receiving from \(from)", id: id), e)
        case "receiving_paused":
            // The other computer keeps trying for a while, and then this ends or carries on.
            if let id = e["id"] as? Int, let move = moves.arriving(id) { moves.update(move, e) }
        case "receiving_ended":
            // Something small never showed up here, so there's nothing to take away.
            guard let id = e["id"] as? Int, let move = moves.arriving(id) else { return }
            moves.end(move)
            if let why = e["problem"] as? String { toast.show("Receive Failed", "From \(from): \(why)", problem: true) }
        case "peers":
            // Paired or forgotten outside this app: with the fwoop command. Or there may be a new way to reach one.
            let added = e["added"] as? String
            if let added, pairing.window?.isVisible != true { welcome(added) } // The window has already said so.
            listChanged(added: added != nil)
        case "later", "later_started", "later_progress", "later_paused": waiting.take(e)
        case "later_ended":
            waiting.take(e)
            let to = e["to"] as? String ?? "Another computer"
            if let j = e["sent"] as? JSON { return sent(j, to: to) }
            toast.show("Send Failed", e["problem"] as? String ?? "", problem: true, seconds: 10)
            if let s = e["text"] as? String { pane.giveBack(.note(s), for: to) }
        case "problem": problem = e["message"] as? String
        case "clipboard_wanted":
            guard let id = e["id"] else { return }
            core.reply(Clipboard.read().merging(["id": id]) { $1 })
        case "text":
            icon?.burst()
            sounds.play(.receive)
            Clipboard.write(text: e["text"] as? String ?? "")
            toast.show("Text from \(from)", "It's on your clipboard.")
        case "command":
            guard let id = e["id"], let command = e["command"] as? String else { return }
            shell.run(command, from: from) { [weak self] problem in
                self?.core.reply(problem.map { ["id": id, "problem": $0] } ?? ["id": id])
                if let problem { self?.toast.show("Command Failed", "From \(from): \(problem)", problem: true); return }
                self?.icon?.burst()
                self?.sounds.play(.receive)
                self?.toast.show("Command from \(from)", App.firstLine(command), seconds: 10) { self?.shell.show() }
            }
        case "command_refused":
            toast.show("\(from) tried to run a command", "It isn't allowed to. To change that, choose \(from) in the menu.", problem: true, seconds: 10)
        case "received":
            let files = (e["paths"] as? [String] ?? []).map { URL(fileURLWithPath: $0) }
            guard let first = files.first else { return }
            icon?.burst()
            sounds.play(.receive)
            toast.show(App.title(first, of: files.count), "From \(from). \(App.about(e, count: files.count) ?? "Drag it out, or click to see it.")", files: files, seconds: 10)
        default: break
        }
    }

    private func welcome(_ name: String) {
        toast.show("Paired with \(name)", "Drag a file, and a drop zone appears at the edge of your screen.")
    }
    private func listChanged(added: Bool) {
        // Ask about Downloads now, while you're here, not when the first file arrives.
        if added { refreshInbox() }
        computers.check(changed: true)
    }

    static func firstLine(_ s: String) -> String {
        let lines = s.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        return (lines.first ?? "") + (lines.count > 1 ? " …" : "")
    }
    static func title(_ first: URL, of count: Int) -> String {
        count == 1 ? first.lastPathComponent : "\(first.lastPathComponent) and \(count - 1) more"
    }
    /// What to say about files that arrived when you had some of them before, or nil if they're all new.
    static func about(_ e: JSON, count: Int) -> String? {
        let already = e["already"] as? Int ?? 0, replaced = e["replaced"] as? Int ?? 0
        if already > 0, already == count { return count == 1 ? "You already have it, so there's no second copy." : "You already have these, so there are no second copies." }
        if replaced > 0 { return replaced == 1 ? "The old one is in the Trash." : "\(replaced) old ones are in the Trash." }
        return already > 0 ? "You already had \(already) of these." : nil
    }
    /// The same for the computer that sent them.
    static func sent(_ j: JSON, to name: String) -> (title: String, detail: String) {
        let skipped = (j["skipped"] as? [String])?.count ?? 0, already = j["already"] as? Int ?? 0
        let names = j["names"] as? [String] ?? []
        let what = names.isEmpty ? "Text" : names.count == 1 ? names[0] : "\(names.count) items"
        let nothingNew = already > 0 && already == names.count
        let bytes = j["bytes"] as? Int64 ?? 0, reused = j["reused"] as? Int64 ?? 0
        var more: [String] = []
        if already > 0, !nothingNew { more.append("\(already) already there.") }
        // Worth saying when it saved some waiting.
        if reused >= 1_000_000, reused < bytes { more.append("Only \(Moves.size(bytes - reused)) had to be sent.") }
        if skipped > 0 { more.append("Skipped \(skipped) link\(skipped == 1 ? "" : "s").") }
        return (nothingNew ? "\(name) already has it" : "Sent to \(name)", ([what + (more.isEmpty ? "" : ".")] + more).joined(separator: " "))
    }

    /// Finds out where received files really go. With nothing paired there's no need for macOS to ask yet.
    private func refreshInbox(then: @escaping (URL) -> Void = { _ in }) {
        core.run(peers.isEmpty ? ["folder"] : ["folder", "--check"]) { [weak self] r in
            switch r {
            case .success(let j):
                guard let path = j["path"] as? String else { return }
                self?.inbox = URL(fileURLWithPath: path)
                then(URL(fileURLWithPath: path))
            case .failure(let e): self?.toast.show("Can't save received files", e.localizedDescription, problem: true, seconds: 10)
            }
        }
    }

    /// Keeps the icon and its tooltip in step with what's true now.
    private func showState() {
        guard let icon else { return }
        icon.paired = !peers.isEmpty
        icon.problem = problem != nil || computers.blocked
        item?.button?.toolTip = problem ?? (computers.blocked ? "macOS is keeping Fwoop off the local network"
            : active.map { "Fwoop: paired with \(peers.count == 1 ? $0 : "\(peers.count) computers, using \($0)")" } ?? "Fwoop: no computers paired yet")
    }

    private func computersChanged(list changed: Bool) {
        showState()
        guard let menu = openMenu else { return }
        if changed || menuBlocked != computers.blocked { menuNeedsUpdate(menu) }
        for c in computers.all {
            guard let row = rows[c.name] else { continue }
            computers.fill(row, c)
            row.submenu.map { showRoutes(c, in: $0) }
        }
        menu.update() // Grays out or brings back what depends on being able to connect.
    }

    // MARK: Moving things

    private func movesChanged() {
        guard let icon else { return }
        item?.button?.title = moves.label
        let moving = !moves.all.isEmpty
        guard moving != icon.moving else { return }
        if !moving { icon.burst(0.6) } // So even a tiny file gets its moment.
        icon.moving = moving
    }

    private func send(_ files: [String], to name: String, failed: @escaping () -> Void = {}) {
        transfer(["send", "--wait", "--to", name, "--"] + files, to: name, failed: failed)
    }

    func transfer(_ args: [String], input: String? = nil, to name: String, failed: @escaping () -> Void = {}) {
        let move = moves.start("Sending to \(name)")
        core.run(args, input: input, event: { [weak self] in self?.moves.update(move, $0) }) { [weak self] r in
            self?.moves.end(move)
            switch r {
            case .success(let j) where j["event"] as? String == "later_added": self?.willWait(j, for: name)
            case .success(let j) where j["event"] as? String == "running":
                self?.sounds.play(.send)
                self?.toast.show("Running on \(name)", App.firstLine(input ?? ""), seconds: 3)
            case .success(let j): self?.sent(j, to: name)
            case .failure(let e):
                self?.toast.show("Send Failed", e.localizedDescription, problem: true, seconds: 10)
                failed()
            }
        }
    }
    private func sent(_ j: JSON, to name: String) {
        let say = App.sent(j, to: name)
        sounds.play(.send)
        toast.show(say.title, say.detail, seconds: 3)
    }
    private func willWait(_ j: JSON, for name: String) {
        let what = j["what"] as? String ?? "It"
        if (j["why"] as? String)?.contains("Local Network") == true {
            toast.show("Waiting for \(name)", "macOS is blocking the local network. \(what) goes once that's allowed.", problem: true, seconds: 10)
        } else {
            toast.show("Waiting for \(name)", "\(what) goes when it's back. The menu can cancel it.")
        }
    }
    @objc private func cancelWaiting(_ i: NSMenuItem) {
        guard let id = i.representedObject as? String else { return }
        core.run(["waiting", "cancel", id]) { [weak self] r in
            guard case .success(let j) = r else { return } // It has just gone.
            for g in j["items"] as? [JSON] ?? [] {
                if let s = g["text"] as? String { self?.pane.giveBack(.note(s), for: g["to"] as? String ?? "", why: "Cancelled. Return sends it.") }
            }
        }
    }

    private func paste(from name: String?) {
        guard let name else { return toast.show("No computers yet", "Pair one from the Fwoop menu.") }
        let start = AutoPaste.Start(), folder = folderInFront()
        let landing = folder ?? FileManager.default.temporaryDirectory.appendingPathComponent("Fwoop-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: landing, withIntermediateDirectories: true)
        let move = moves.start("Pasting from \(name)")
        // Finder has nowhere to put text, so there it becomes a file.
        core.run(["paste", "--from", name] + (folder == nil ? [] : ["--file"]) + ["--", landing.path], event: { [weak self] in self?.moves.update(move, $0) }) { [weak self] r in
            guard let self else { return }
            self.moves.end(move)
            switch r {
            case .success(let j):
                self.sounds.play(.receive)
                let text = j["text"] as? String, files = (j["paths"] as? [String] ?? []).map { URL(fileURLWithPath: $0) }
                if let text { Clipboard.write(text: text, to: self.board) }
                if folder != nil, let first = files.first {
                    self.showInFinder(files)
                    let say = [App.about(j, count: files.count), text == nil ? nil : "It's on your clipboard too."].compactMap { $0 }
                    if !say.isEmpty { self.toast.show(App.title(first, of: files.count), say.joined(separator: " "), files: files) }
                    return
                }
                if let why = j["why"] as? String { return self.toast.show("Couldn't save it here", "It's on your clipboard instead. The reason: \(why).", problem: true, seconds: 10) }
                if text != nil { return self.pasteHere(from: name, start) }
                Clipboard.write(files: files, to: self.board)
                self.pasteHere(from: name, start, files: files)
            case .failure(let e):
                self.toast.show("Paste Failed", e.localizedDescription, problem: true)
            }
        }
    }

    /// It's on the clipboard now. Finishes the job if that's allowed and you haven't moved on, or says how to.
    private func pasteHere(from name: String, _ start: AutoPaste.Start, files: [URL] = []) {
        AutoPaste.finish(start, text: files.isEmpty) { [weak self] pressed in
            if pressed {
                self?.toast.show("From \(name)", "It's on your clipboard too.", files: files, seconds: 2)
            } else if files.isEmpty {
                self?.toast.show("Copied from \(name)", "Press ⌘V to paste it.", seconds: 3)
            } else {
                self?.toast.show("Copied from \(name)", "Press ⌘V to paste, or drag it out.", files: files)
            }
        }
    }

    /// The folder you're looking at, when Finder is in front. Tests replace this, and the two after it.
    var folderInFront: () -> URL? = {
        guard NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.finder" else { return nil }
        let script = NSAppleScript(source: "tell application \"Finder\" to POSIX path of (insertion location as alias)")
        return script?.executeAndReturnError(nil).stringValue.map { URL(fileURLWithPath: $0) }
    }
    var showInFinder: ([URL]) -> Void = { NSWorkspace.shared.activateFileViewerSelecting($0) }
    var board = NSPasteboard.general

    private func write(to name: String?) {
        guard let name else { return toast.show("No computers yet", "Pair one from the Fwoop menu.") }
        pane.show(selected: name)
    }

    // MARK: Menu

    func menuWillOpen(_ menu: NSMenu) {
        openMenu = menu
        computers.check()
        readReplacing()
    }
    func menuDidClose(_ menu: NSMenu) { openMenu = nil }

    /// The end of a computer's submenu: gray lines that say where it is, and the address you gave it, which you can choose to change.
    private func showRoutes(_ c: Computers.One, in sub: NSMenu) {
        let mark = 1, old = sub.items.filter { $0.tag == mark }
        let address = NSMenuItem(title: c.address.map { "Address: \($0)" } ?? "Add Address…", action: #selector(editAddress(_:)), keyEquivalent: "")
        (address.target, address.representedObject) = (self, c.name)
        address.toolTip = c.address == nil ? "For when it's on another network." : "Choose this to change or remove it."
        let new = [NSMenuItem.separator()] + computers.routes(c).map({ NSMenuItem(title: $0, action: nil, keyEquivalent: "") }) + [address]
        if old.map(\.title) == new.map(\.title) { return } // Leave it alone while someone may be pointing at it.
        old.forEach(sub.removeItem)
        for i in new {
            i.tag = mark
            sub.addItem(i)
        }
    }

    /// Grays out what can't work now. The shortcuts still try, and then say what's wrong.
    func validateMenuItem(_ i: NSMenuItem) -> Bool {
        switch i.action {
        case #selector(pasteFrom(_:)), #selector(writeTo(_:)), #selector(chooseFiles(_:)):
            return (i.representedObject as? String).map(computers.usable) ?? false
        default: return true
        }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menuBlocked = computers.blocked
        menu.removeAllItems()
        rows = [:]
        func add(_ title: String, _ action: Selector?, key: String = "", mods: NSEvent.ModifierFlags = [], value: Any? = nil, to m: NSMenu? = nil) {
            let i = NSMenuItem(title: title, action: action, keyEquivalent: key)
            i.keyEquivalentModifierMask = mods
            i.target = self
            i.representedObject = value
            (m ?? menu).addItem(i)
        }
        /// Something that needs a macOS permission, marked with the raised hand System Settings uses for privacy.
        func addPermission(_ title: String, _ action: Selector) {
            add(title, action)
            menu.items.last?.show(NSImage(systemSymbolName: "hand.raised", accessibilityDescription: "Needs a macOS permission"))
        }
        /// What you can do with a computer. The active one's are at the top, with the shortcuts. The checkmark,
        /// or the submenu they're in, says which computer they're for.
        func addActions(_ name: String, to m: NSMenu? = nil) {
            let first = m == nil
            add("Paste from", #selector(pasteFrom(_:)), key: first ? "v" : "", mods: first ? [.control, .option] : [], value: name, to: m)
            add("Write…", #selector(writeTo(_:)), key: first ? "n" : "", mods: first ? [.control, .option] : [], value: name, to: m)
            add("Send Files…", #selector(chooseFiles(_:)), value: name, to: m)
        }
        moves.add(to: menu)
        waiting.add(to: menu, target: self, cancel: #selector(cancelWaiting(_:)))
        if let problem { add(problem, nil); menu.addItem(.separator()) }
        if menuBlocked { addPermission("Allow Local Network…", #selector(allowNetwork)); menu.addItem(.separator()) }
        if let active {
            addActions(active)
            menu.addItem(.separator())
            for c in computers.all {
                let p = c.name, i = NSMenuItem(title: p, action: nil, keyEquivalent: ""), sub = NSMenu()
                computers.fill(i, c)
                rows[p] = i
                i.state = p == active ? .on : .off
                if p != active {
                    addActions(p, to: sub)
                    sub.addItem(.separator())
                    add("Make Active", #selector(makeActive(_:)), value: p, to: sub)
                }
                add(c.commands ? "Allow Shell Commands" : "Allow Shell Commands…", #selector(toggleCommands(_:)), value: p, to: sub)
                sub.items.last?.state = c.commands ? .on : .off
                sub.items.last?.toolTip = "Whether \(p) can run something on this Mac, in a Terminal window."
                add("Forget…", #selector(forget(_:)), value: p, to: sub)
                showRoutes(c, in: sub)
                i.submenu = sub
                menu.addItem(i)
            }
        } else {
            add("Not Paired Yet", nil)
        }
        add("Pair…", #selector(pairComputer))
        menu.addItem(.separator())
        if !peers.isEmpty, !AutoPaste.allowed { addPermission("Enable One-Step Paste…", #selector(allowAutoPaste)) }
        if !Clipboard.allowed { addPermission("Allow Pasting From Here…", #selector(allowClipboard)) }
        if !tool.installed { add("Install Command Line Tool…", #selector(installTool)) }
        add("Show Files", #selector(openInbox))
        add("Change Folder…", #selector(chooseInbox))
        add("Replace Existing Files", #selector(toggleReplacing))
        replaceRow = menu.items.last
        replaceRow?.state = replacing ? .on : .off
        replaceRow?.toolTip = "When a file with the same name arrives, the old one goes to the Trash. When this is off, the new one gets a number, like “report 2.pdf”."
        if !peers.isEmpty {
            let i = NSMenuItem(title: "Drop Zone", action: nil, keyEquivalent: ""), sub = NSMenu()
            for e in Tiles.Edge.allCases {
                add(e.rawValue.capitalized, #selector(moveTiles(_:)), value: e.rawValue, to: sub)
                sub.items.last?.state = e == tiles.edge ? .on : .off
                sub.items.last?.show(e.picture)
            }
            i.submenu = sub
            menu.addItem(i)
        }
        add("Sounds", #selector(toggleSounds))
        menu.items.last?.state = sounds.on ? .on : .off
        add("Open at Login", #selector(toggleLogin))
        menu.items.last?.state = SMAppService.mainApp.status == .enabled ? .on : .off
        menu.addItem(.separator())
        if updates.checking { add("Checking for Updates", nil) } else {
            add("Check for Updates", #selector(checkForUpdates))
            if !updates.mine.isEmpty { menu.items.last?.attributedTitle = .menu("Check for Updates", aside: "   " + updates.mine) }
        }
        menu.addItem(NSMenuItem(title: "Quit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: ""))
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
    @objc private func pasteFrom(_ i: NSMenuItem) { paste(from: i.representedObject as? String) }
    @objc private func writeTo(_ i: NSMenuItem) { write(to: i.representedObject as? String) }
    @objc private func makeActive(_ i: NSMenuItem) {
        active = i.representedObject as? String
        showState()
    }
    @objc private func moveTiles(_ i: NSMenuItem) {
        guard let edge = (i.representedObject as? String).flatMap(Tiles.Edge.init) else { return }
        tiles.edge = edge
        tiles.preview()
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
                self?.toast.show("Received files go to \(url.lastPathComponent)", "Files you already have stay where they are.", seconds: 4)
            case .failure(let e): self?.toast.show("Couldn't change the folder", e.localizedDescription, problem: true)
            }
        }
    }
    private func readReplacing(_ change: [String] = []) {
        core.run(["replace"] + change) { [weak self] r in
            switch r {
            case .success(let j): if let on = j["on"] as? Bool { self?.replacing = on }
            case .failure(let e): if !change.isEmpty { self?.toast.show("Couldn't change that", e.localizedDescription, problem: true) }
            }
        }
    }
    @objc private func toggleReplacing() { readReplacing([replacing ? "off" : "on"]) }
    @objc private func toggleSounds() {
        sounds.on.toggle()
        sounds.play(.receive) // So you hear what you've switched on.
    }
    @objc private func toggleLogin() {
        do {
            if SMAppService.mainApp.status == .enabled { try SMAppService.mainApp.unregister() } else { try SMAppService.mainApp.register() }
        } catch { toast.show("Couldn't change that", error.localizedDescription, problem: true) }
    }
    /// Asks before letting another computer run things here. Tests replace it.
    lazy var confirmCommands: (_ name: String) -> Bool = { [weak self] name in
        self?.alert("Let \(name) run commands on this Mac?", "Whoever is using \(name) can then open a Terminal window here and do anything you can do on this Mac. Only allow this for a computer that nobody else uses.", "Allow").runModal() == .alertFirstButtonReturn
    }
    @objc private func toggleCommands(_ i: NSMenuItem) {
        guard let name = i.representedObject as? String, let now = computers.all.first(where: { $0.name == name })?.commands, now || confirmCommands(name) else { return }
        core.run(["commands", "--", name, now ? "off" : "on"]) { [weak self] r in
            self?.computers.refresh()
            switch r {
            case .success: self?.toast.show(now ? "\(name) can't run commands here now" : "\(name) can run commands here", now ? "You can allow it again in the menu." : "On \(name), choose Write, then Shell.")
            case .failure(let e): self?.toast.show("Couldn't change that", e.localizedDescription, problem: true)
            }
        }
    }
    @objc private func forget(_ i: NSMenuItem) {
        guard let name = i.representedObject as? String else { return }
        let a = alert("Forget \(name)?", "It won't be able to reach this Mac until you pair again. Forget this Mac there too.", "Forget")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        core.run(["forget", name]) { [weak self] _ in self?.computers.refresh() }
    }
    /// Asks for an address. Empty means there isn't one, and nil that you cancelled. Tests replace it.
    lazy var askAddress: (_ name: String, _ now: String) -> String? = { [weak self] name, now in
        guard let a = self?.alert("Address for \(name)", "On the same network, Fwoop finds it by itself. To reach it from anywhere else, enter its name or IP address, such as its Tailscale name. \(PairWindow.portNote)" + (now.isEmpty ? "" : " To stop using an address, leave this empty."), "Save") else { return nil }
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24))
        field.stringValue = now
        field.placeholderString = "mac.example.com"
        a.accessoryView = field
        a.window.initialFirstResponder = field
        return a.runModal() == .alertFirstButtonReturn ? field.stringValue : nil
    }
    @objc private func editAddress(_ i: NSMenuItem) {
        guard let name = i.representedObject as? String, let now = computers.all.first(where: { $0.name == name }),
              let typed = askAddress(name, now.address ?? "")?.trimmingCharacters(in: .whitespacesAndNewlines), typed != now.address ?? "" else { return }
        core.run(["address", "--", name, typed.isEmpty ? "off" : typed]) { [weak self] r in
            self?.computers.check(changed: true)
            switch r {
            case .failure(let e): self?.toast.show("Address not saved", e.localizedDescription, problem: true, seconds: 10)
            case .success(let j):
                guard let at = j["address"] as? String else { self?.toast.show("Address removed", "Fwoop only looks for \(name) on this network now."); return }
                if let why = j["why"] as? String {
                    self?.toast.show("Saved, but it doesn't work right now", why.prefix(1).uppercased() + why.dropFirst() + ".", problem: true, seconds: 12)
                } else { self?.toast.show("\(name) answers at \(at)", "Fwoop uses this when it isn't on the same network.") }
            }
        }
    }
    /// The first read makes macOS list Fwoop in its settings, where "always allow" can be chosen.
    @objc private func allowClipboard() {
        let a = alert("Let other computers paste from here", "When you paste on another computer, Fwoop reads this Mac's clipboard. macOS asks each time unless you choose Allow for Fwoop under Paste from Other Apps in System Settings.", "Continue")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        _ = NSPasteboard.general.string(forType: .string)
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard") { NSWorkspace.shared.open(url) }
    }

    /// macOS has no link straight to its Local Network page, so this opens the one above it.
    @objc private func allowNetwork() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension") { NSWorkspace.shared.open(url) }
        toast.show("Choose Local Network, then switch on Fwoop", "If it's already on, switch it off and on again.", seconds: 12)
    }

    @objc private func allowAutoPaste() {
        let a = alert("Enable one-step paste", "Fwoop can press ⌘V for you as soon as something arrives. macOS calls this Accessibility access. It lets an app control your Mac, and Fwoop only uses it to press ⌘V. Without it, press ⌘V yourself.\n\nNext, macOS asks. Choose Open System Settings and switch on Fwoop.", "Continue")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        AutoPaste.ask { [weak self] in
            self?.toast.show("One-step paste is on", "Press Control-Option-V to paste from your other computer.")
        }
    }

    @objc private func installTool() {
        if let why = tool.refusal { return toast.show("Can't install it", why, problem: true, seconds: 10) }
        let place = tool.place
        let a = alert("Install the fwoop command", "You can then type fwoop in Terminal to send, paste and pair, with the same paired computers as this app. It's a link to this app in \(place.folder), so it's always the same version.\(place.password ? " macOS asks for your password, because that folder is protected." : "")", "Install")
        guard a.runModal() == .alertFirstButtonReturn else { return }
        do {
            guard try tool.install() else { return }
            toast.show("Type fwoop in Terminal", "macOS may ask to let Terminal use the local network the first time.", seconds: 10)
        } catch { toast.show("Couldn't install it", error.localizedDescription, problem: true, seconds: 10) }
    }

    /// Asks before opening the browser. Tests replace it, so no dialog or browser opens there.
    lazy var offer: (_ new: String, _ old: String) -> Void = { [weak self] new, old in
        guard let a = self?.alert("Fwoop \(new) is available", "You have \(old). Download the new one, quit Fwoop and replace it. Your paired computers stay.\n\nmacOS blocks it at first, and one-step paste needs switching on again.", "Open Download Page"),
              a.runModal() == .alertFirstButtonReturn else { return }
        NSWorkspace.shared.open(Updates.page)
    }
    @objc private func checkForUpdates() {
        updates.check { [weak self] r in
            switch r {
            case .success(.newer(let new, let old)): self?.offer(new, old)
            case .success(.current(let v)): self?.toast.show("Fwoop is up to date", "\(v) is the newest version.")
            case .failure(let e): self?.toast.show("Couldn't check for updates", e.localizedDescription, problem: true, seconds: 10)
            }
        }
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
