// Joins two copies of the app's own code through the real core, using private clipboards so
// yours is never read or changed. Also saves pictures of each window to the folder given.
import AppKit

setvbuf(stdout, nil, _IOLBF, 0) // So a crash doesn't swallow what came before it.
let args = CommandLine.arguments
let helper = URL(fileURLWithPath: args[1]), pictures = URL(fileURLWithPath: args[2])
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let root = FileManager.default.temporaryDirectory.appendingPathComponent("fwoop-app-\(UUID().uuidString)")
var failures = 0
func check(_ name: String, _ ok: Bool, _ extra: String = "") {
    print("\(ok ? "ok    " : "FAIL  ")\(name)\(ok || extra.isEmpty ? "" : "   \(extra)")")
    if !ok { failures += 1 }
}
func wait(_ seconds: Double = 8, _ done: () -> Bool) {
    let end = Date() + seconds
    while !done() && Date() < end { RunLoop.main.run(mode: .default, before: Date() + 0.02) }
}
let find = String(Int.random(in: 20000...40000))
func computer(_ n: String, more: [String: String] = [:]) -> Core {
    Core(helper: helper, environment: more.merging(["FWOOP_HOME": root.appendingPathComponent(n).path, "FWOOP_PORT": String(Int.random(in: 41000...60000)), "FWOOP_FIND_PORT": find, "FWOOP_TRASH": root.appendingPathComponent("trash").path]) { $1 })
}
func run(_ c: Core, _ a: [String], _ input: String? = nil) -> (JSON, String) {
    var out: Result<JSON, Error>?
    c.run(a, input: input) { out = $0 }
    wait { out != nil }
    switch out { case .success(let j)?: return (j, ""); case .failure(let e)?: return ([:], e.localizedDescription); case nil: return ([:], "timed out") }
}

/// Draws a view into a picture. With `keep`, it stays in the window it belongs to.
func save(_ v: NSView, _ name: String, dark: Bool, keep: Bool = false) {
    let look = NSAppearance(named: dark ? .darkAqua : .aqua)
    var temporary: NSWindow?
    if keep { v.window?.appearance = look } else {
        temporary = NSWindow(contentRect: v.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        temporary?.appearance = look
        temporary?.contentView = v
    }
    v.layoutSubtreeIfNeeded()
    guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
    if keep, let context = NSGraphicsContext(bitmapImageRep: rep) { // The window draws its own background, so add one.
        NSGraphicsContext.saveGraphicsState(); NSGraphicsContext.current = context
        look?.performAsCurrentDrawingAppearance { NSColor.windowBackgroundColor.setFill(); v.bounds.fill() }
        NSGraphicsContext.restoreGraphicsState()
    }
    v.cacheDisplay(in: v.bounds, to: rep)
    try? rep.representation(using: .png, properties: [:])?.write(to: pictures.appendingPathComponent("\(name).png"))
}

// Clipboards
let board = NSPasteboard(name: .init("fwoop-test-\(UUID().uuidString)"))
let folder = root.appendingPathComponent("My Folder"), plain = root.appendingPathComponent("--json")
try! FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
try! "inside".write(to: folder.appendingPathComponent("a.txt"), atomically: true, encoding: .utf8)
try! "odd name".write(to: plain, atomically: true, encoding: .utf8)
Clipboard.write(files: [folder, plain], to: board)
check("reads several copied files", (Clipboard.read(board)["files"] as? [String])?.count == 2, "\(Clipboard.read(board))")
Clipboard.write(text: "héllo", to: board)
check("reads copied text", Clipboard.read(board)["text"] as? String == "héllo")
let picture = NSImage(size: NSSize(width: 20, height: 10), flipped: false) { NSColor.red.setFill(); $0.fill(); return true }
board.clearContents(); board.setData(picture.tiffRepresentation!, forType: .tiff)
let image = (Clipboard.read(board)["files"] as? [String])?.first ?? ""
check("turns a copied picture into a PNG file", image.hasSuffix(".png") && NSImage(contentsOfFile: image) != nil, image)
board.clearContents()
check("an empty clipboard is empty", Clipboard.read(board).isEmpty)

// Pairing, with the real window and with the helper already running on both, as in the app
let a = computer("a"), b = computer("b")
_ = run(a, ["name", "Mac mini"]); _ = run(b, ["name", "MacBook"])
var ready = 0
for c in [a, b] {
    c.onEvent = { if $0["event"] as? String == "ready" { ready += 1 } }
    c.start(name: "ignored")
}
wait { ready == 2 }
let wa = PairWindow(core: a), wb = PairWindow(core: b)
var pairedA = "", pairedB = "", failedA: [String] = [], failedB: [String] = []
wa.onPaired = { pairedA = $0 }; wb.onPaired = { pairedB = $0 }
wa.onFailed = { failedA.append($0) }; wb.onFailed = { failedB.append($0) }
(wa.closeAfter, wb.closeAfter) = (0.5, 0.5)
wa.begin(); wb.begin()
let hasCode = { (w: PairWindow) in w.waiting.stringValue.hasPrefix("Waiting") }
wait { hasCode(wa) && hasCode(wb) }
check("the window says it's waiting, and how long is left", wa.waiting.stringValue.hasPrefix("Waiting for the other computer… 3:00") || wa.waiting.stringValue.hasPrefix("Waiting for the other computer… 2:5"), wa.waiting.stringValue)
let first = wa.waiting.stringValue
wait(3) { wa.waiting.stringValue != first }
check("the time left counts down", wa.waiting.stringValue != first)
save(wa.window.contentView!, "pair-waiting", dark: false, keep: true)
wb.field.stringValue = wb.code.stringValue; wb.pair()
check("your own code is explained, not tried", wb.progress.stringValue.contains("own code") && failedB.isEmpty)
wb.field.stringValue = "00000-00000"; wb.pair()
check("the window says it's looking", wb.progress.stringValue.hasPrefix("Looking") && !wb.field.isEnabled, wb.progress.stringValue)
wait(15) { !failedB.isEmpty }
check("a wrong code is explained, and you can try again", wb.progress.stringValue.contains("didn't work") && wb.field.isEnabled && !wb.paired, wb.progress.stringValue)
wait(2) { wa.waiting.stringValue.contains("wrong code") }
check("the other window mentions the wrong code and keeps waiting", wa.waiting.stringValue.contains("4 tries left") && wa.waiting.stringValue.contains("Waiting"), wa.waiting.stringValue)
save(wb.window.contentView!, "pair-wrong", dark: true, keep: true)
wb.field.stringValue = " \(wa.code.stringValue.lowercased())\n"; wb.pair()
wait(15) { !pairedA.isEmpty && !pairedB.isEmpty }
check("both windows show success before closing", pairedA == "MacBook" && pairedB == "Mac mini" && wa.result.stringValue == "Paired with MacBook" && wb.result.stringValue == "Paired with Mac mini", "\(pairedA) / \(pairedB)")
save(wb.window.contentView!, "pair-done", dark: false, keep: true)
check("a success isn't also called a failure", failedA.isEmpty && failedB.count == 1, "\(failedA) \(failedB)")
let list = Computers(core: a); var states: [String] = []
list.onChange = { _ in states.append(list.all.map { list.describe($0) }.joined()) }
list.check(); wait { states.last == "Reachable" }
check("the menu goes from checking to reachable", states.first == "Checking…" && states.last == "Reachable", "\(states)")
// A stand-in for the core that's blocked by macOS the first time it checks, and allowed after that.
let pretend = root.appendingPathComponent("pretend"), asked = root.appendingPathComponent("asked").path
try! """
#!/bin/sh
case "$*" in
*--check*) if [ -e "$ASKED" ]; then echo '{"peers":[{"name":"MacBook","via":"lan"}]}'
  else touch "$ASKED"; echo '{"peers":[{"name":"MacBook","why":"Allow Fwoop in Local Network settings"}]}'; fi;;
*) if [ -e "$ASKED.gone" ]; then echo '{"peers":[]}'; else echo '{"peers":[{"name":"MacBook"}]}'; fi;;
esac
""".write(to: pretend, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: pretend.path)
let placed = root.appendingPathComponent("placed")
try! "#!/bin/sh\necho '{\"peers\":[{\"name\":\"MacBook\",\"address\":\"book.example.com\",\"why\":\"Allow Fwoop in Local Network settings\"}]}'\n".write(to: placed, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: placed.path)
let fenced = Computers(core: Core(helper: pretend, environment: ["ASKED": asked]))
fenced.recheckAfter = 1; fenced.check(); wait { fenced.blocked }; let wasBlocked = fenced.blocked
let offWhileBlocked = !fenced.usable("MacBook"), placedStill = Computers(core: Core(helper: placed)); placedStill.check(); wait { placedStill.blocked }
check("a blocked computer is off limits, unless it has an address to try instead", offWhileBlocked && placedStill.blocked && placedStill.usable("MacBook") && !placedStill.usable("nobody"))
wait { !fenced.blocked }
check("and usable again once it's allowed", fenced.usable("MacBook"))
check("a blocked network is noticed, and clears itself once it's allowed", wasBlocked && !fenced.blocked && fenced.all.map { fenced.describe($0) } == ["Reachable"])
try! FileManager.default.removeItem(atPath: asked)
fenced.recheckAfter = 60; fenced.check(); wait { fenced.blocked }; let blockedAgain = fenced.blocked
FileManager.default.createFile(atPath: asked + ".gone", contents: nil)
fenced.refresh(); wait { fenced.all.isEmpty }
check("forgetting a blocked computer clears the warning", blockedAgain && fenced.all.isEmpty && !fenced.blocked)
let brief = PairWindow(core: computer("c", more: ["FWOOP_CODE_SECONDS": "1"])); var ranOut = ""
brief.onFailed = { ranOut = $0 }; brief.begin(); wait { !ranOut.isEmpty }
check("a code that runs out says so, and the window stays", ranOut.contains("ran out") && brief.waiting.stringValue.contains("ran out") && !brief.paired, ranOut)
save(brief.window.contentView!, "pair-ran-out", dark: false, keep: true)
let left = { () -> Int in
    let p = Process(), out = Pipe(); p.executableURL = URL(fileURLWithPath: "/usr/bin/pgrep"); p.arguments = ["-P", "\(getpid())", "-f", "fwoop pair"]; p.standardOutput = out
    try! p.run(); p.waitUntilExit(); return String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self).split(separator: "\n").count
}
wa.window.alphaValue = 0; wa.window.orderBack(nil) // Only a window that's open can close, so open it unseen.
wa.begin(); wait { hasCode(wa) }; let live = left()
wa.window.close(); wait(3) { left() == 0 }
check("closing the window ends its code", live == 1 && left() == 0, "\(live) then \(left())")

// Shortcuts such as ⌘V only work in a menu bar app if there's an Edit menu to carry them.
final class Catcher: NSObject, NSApplicationDelegate { var pasted = false; @objc func paste(_ s: Any?) { pasted = true } }
let catcher = Catcher(); app.delegate = catcher; app.mainMenu = EditMenu.make()
let press = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0, windowNumber: 0, context: nil, characters: "v", charactersIgnoringModifiers: "v", isARepeat: false, keyCode: 9)!
check("⌘V reaches text fields", app.mainMenu!.performKeyEquivalent(with: press) && catcher.pasted)

// The app on "MacBook"
var events: [JSON] = []
b.onEvent = { e in
    events.append(e)
    if e["event"] as? String == "clipboard_wanted", let id = e["id"] { b.reply(Clipboard.read(board).merging(["id": id]) { $1 }) }
}
var (j, why) = run(a, ["send", "--to", "MacBook", "--", folder.path, plain.path])
check("sends a folder, and a file with an awkward name", (j["names"] as? [String]) == ["My Folder", "--json"], why)
wait { events.contains { $0["event"] as? String == "received" } }
check("the other app is told", events.contains { $0["from"] as? String == "Mac mini" && ($0["paths"] as? [String])?.count == 2 })
let here = root.appendingPathComponent("here"); try! FileManager.default.createDirectory(at: here, withIntermediateDirectories: true)
Clipboard.write(files: [folder], to: board)
(j, why) = run(a, ["paste", "--from", "MacBook", here.path])
check("copy on one, paste a folder on the other", (try? String(contentsOf: here.appendingPathComponent("My Folder/a.txt"), encoding: .utf8)) == "inside", why)
board.clearContents(); board.setData(picture.tiffRepresentation!, forType: .tiff)
(j, why) = run(a, ["paste", "--from", "MacBook", here.path])
check("copy a picture, paste a PNG", (j["paths"] as? [String])?.first?.hasSuffix(".png") == true, why)
(j, why) = run(a, ["send", "--text", "--to", "MacBook"], "Groceries\nmilk")
check("a note arrives as a file", (j["names"] as? [String]) == ["Groceries.txt"], why)

// Drop tiles
let area = NSRect(x: 100, y: 50, width: 1000, height: 800) // A screen that isn't at zero, less its menu bar and Dock.
let spots = Tiles.Edge.allCases.map { e in Tiles.place(Tiles.stack(["A", "B"], across: e.across) { _, _ in }.frame.size, at: e, in: area) }
check("tiles sit in the middle of the chosen edge", spots.allSatisfy { area.contains($0) } && spots[0].minX == 106 && spots[1].maxX == 1094 && spots[2].maxY == 844 && spots[3].minY == 56
      && spots[0].midY == area.midY && spots[1].midY == area.midY && spots[2].midX == area.midX && spots[3].midX == area.midX, "\(spots)")
let order = { (across: Bool) in Tiles.stack(["A", "B"], across: across) { _, _ in }.subviews.map { ($0 as! TileView).name + "\(Int($0.frame.minX)),\(Int($0.frame.minY))" } }
check("they stack down the sides, and go side by side along the top and bottom", order(false) == ["A0,104", "B0,0"] && order(true) == ["A0,0", "B132,0"], "\(order(false)) \(order(true))")

// One-step paste. Nothing here presses a key for real.
let began = AutoPaste.Start(app: 500, time: Date())
func fits(_ app: pid_t?, finder: Bool = false, text: Bool = true, after: Double = 1) -> Bool { AutoPaste.fits(began, app: app, finder: finder, text: text, at: began.time + after) }
check("pastes for you in the app you asked from", fits(500) && fits(500, text: false))
check("never pastes into a different app, or none", !fits(501) && !fits(nil) && !AutoPaste.fits(.init(app: nil, time: Date()), app: nil, finder: false, text: true))
check("never pastes into Fwoop itself", !AutoPaste.fits(.init(app: getpid(), time: Date()), app: getpid(), finder: false, text: true))
check("leaves it on the clipboard if it took a while", !fits(500, after: 6))
check("Finder gets files but not text", fits(500, finder: true, text: false) && !fits(500, finder: true))
let keys = AutoPaste.press(); catcher.pasted = false
check("presses ⌘V and lets go", keys.map(\.type) == [.keyDown, .keyUp] && keys.allSatisfy { $0.flags.contains(.maskCommand) })
check("and apps take it as Paste", keys.first.flatMap { NSEvent(cgEvent: $0) }.map { app.mainMenu!.performKeyEquivalent(with: $0) } == true && catcher.pasted)
if !AutoPaste.allowed { // True on most Macs that run these tests, and the case that must keep working.
    var pressed: Bool?; AutoPaste.finish(.init(), text: true) { pressed = $0 }
    check("without permission, it's left for you to paste", pressed == false)
}

// The menu, built by the real app but never shown
let two = root.appendingPathComponent("two")
try! "#!/bin/sh\necho '{\"peers\":[{\"name\":\"MacBook\",\"via\":\"lan\",\"addr\":\"192.0.2.7\",\"host\":\"Book.local\"},{\"name\":\"Windows PC\",\"why\":\"Local Network\"}]}'\n".write(to: two, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: two.path)
// The command line tool, linked into pretend folders. Installing it with a password isn't tried for real.
let app1 = root.appendingPathComponent("It's \"here\"/Fwoop.app/Contents/Helpers/fwoop"), app2 = root.appendingPathComponent("moved/Fwoop.app/Contents/Helpers/fwoop")
let brew = root.appendingPathComponent("brew").path, local = root.appendingPathComponent("local/bin").path
for h in [app1, app2] {
    try! FileManager.default.createDirectory(at: h.deletingLastPathComponent(), withIntermediateDirectories: true)
    try! FileManager.default.createSymbolicLink(at: h, withDestinationURL: helper)
}
try! FileManager.default.createDirectory(atPath: brew, withIntermediateDirectories: true)
let tool = CommandLineTool(helper: app1, folders: [brew, local]), before = tool.installed, went = (try? tool.install()) == true
let help = Process(), helped = Pipe(); help.executableURL = URL(fileURLWithPath: brew + "/fwoop"); help.arguments = ["help"]; help.standardOutput = helped; try? help.run(); help.waitUntilExit()
check("installs a fwoop command that works, without a password if it can", !before && went && tool.installed && String(decoding: helped.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self).contains("fwoop send"))
let moved = CommandLineTool(helper: app2, folders: [local, brew]), stale = !moved.installed
check("after the app moves, the old link is replaced", stale && moved.place.folder == brew && (try? moved.install()) == true && moved.installed && !tool.installed)
let alone = CommandLineTool(helper: app1, folders: [local]), quoted = Process(); quoted.executableURL = URL(fileURLWithPath: "/bin/sh"); quoted.arguments = ["-c", alone.script]; try! quoted.run(); quoted.waitUntilExit()
var broken: NSDictionary?; let compiles = CommandLineTool(helper: app1, folders: ["/nowhere"]).asAdministrator?.compileAndReturnError(&broken) == true
check("the command it runs with a password is right, even with quotes in the path", alone.installed && compiles && CommandLineTool(helper: app1, folders: ["/nowhere"]).place.password, "\(String(describing: broken))")
for d in [brew, local] { try! FileManager.default.removeItem(atPath: d + "/fwoop") }; try! "mine".write(toFile: brew + "/fwoop", atomically: true, encoding: .utf8)
check("something else called fwoop is never replaced", tool.refusal?.contains("already something else") == true && (try? tool.install()) == nil && (try? String(contentsOfFile: brew + "/fwoop", encoding: .utf8)) == "mine")
try! FileManager.default.removeItem(atPath: brew + "/fwoop")

let suite = "fwoop-test-\(UUID().uuidString)", whole = App(core: Core(helper: two), settings: UserDefaults(suiteName: suite)!, tool: tool), menu = NSMenu()
func titles(_ m: NSMenu) -> [String] { m.update(); return m.items.filter { !$0.isSeparatorItem }.map { ($0.isEnabled ? "" : "-") + ($0.state == .on ? "✓" : "") + ($0.attributedTitle?.string ?? $0.title) } }
func built() -> [String] { whole.menuNeedsUpdate(menu); return titles(menu) }
func under(_ s: String) -> [String] { menu.items.first { ($0.attributedTitle?.string ?? "").hasPrefix(s) }.map { titles($0.submenu!) } ?? [] }
whole.menuWillOpen(menu); wait { built().contains { $0.contains("●") } }
let shownMenu = built()
check("the active computer's actions come first, and it's checked", Array(shownMenu.dropFirst().prefix(5)) == ["Paste from", "Write…", "Send Files…", "✓MacBook  ●", "Windows PC   Blocked by macOS"], "\(shownMenu)")
check("it only shows shortcuts that work from anywhere", menu.items.filter { !$0.keyEquivalent.isEmpty }.map { $0.keyEquivalent } == ["v", "n"])
check("the green dot says Reachable to screen readers", menu.items.contains { $0.accessibilityLabel() == "MacBook, Reachable" && $0.toolTip == "Reachable" })
check("another computer has the same actions, gray if it can't be reached", under("Windows PC") == ["-Paste from", "-Write…", "-Send Files…", "Make Active", "Allow Shell Commands…", "Forget…", "-Local network: not reached yet", "Add Address…"] && under("MacBook") == ["Allow Shell Commands…", "Forget…", "-Local network: Book.local (192.0.2.7)", "Add Address…"], "\(under("Windows PC")) \(under("MacBook"))")
let far = root.appendingPathComponent("far")
try! "#!/bin/sh\necho '{\"peers\":[{\"name\":\"Old Mac\",\"why\":\"no answer\"},{\"name\":\"Server\",\"address\":\"server.example.com\",\"addr\":\"192.0.2.9:5000\",\"why\":\"no answer\"},{\"name\":\"Travel\",\"addr\":\"192.0.2.10\",\"via\":\"address\",\"at\":\"198.51.100.4\"}]}'\n".write(to: far, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: far.path)
let apart = Computers(core: Core(helper: far)); apart.check(); wait { apart.all.contains { apart.describe($0).hasPrefix("Offline") } }
let farRows = apart.all.map { c in let i = NSMenuItem(); apart.fill(i, c); return i }
check("one that doesn't answer is offline, and says why that might be", farRows.map { $0.attributedTitle!.string } == ["Old Mac   Offline", "Server   Offline", "Travel  ●"] && farRows.prefix(2).allSatisfy { $0.toolTip?.contains("asleep") == true } && apart.usable("Old Mac"), "\(farRows.map { $0.attributedTitle!.string })")
check("its submenu says where it was, and where it was reached instead", apart.all.map { apart.routes($0) } == [["Local network: not reached yet"], ["Local network: last at 192.0.2.9:5000"], ["Local network: last at 192.0.2.10", "Reached at: 198.51.100.4"]], "\(apart.all.map { apart.routes($0) })")
let roaming = root.appendingPathComponent("roaming")
try! "#!/bin/sh\ncase \"$*\" in *--check*) while [ ! -e \"$0.go\" ]; do sleep 0.05; done; echo '{\"peers\":[{\"name\":\"MacBook\",\"via\":\"lan\",\"addr\":\"192.0.2.44\"}]}';; *) echo '{\"peers\":[{\"name\":\"MacBook\",\"addr\":\"192.0.2.7\"}]}';; esac\n".write(to: roaming, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: roaming.path)
let moving = App(core: Core(helper: roaming), settings: UserDefaults(suiteName: suite)!, tool: tool), movingMenu = NSMenu()
func at() -> String? { movingMenu.items.first { $0.submenu != nil && $0.title != "Drop Zone" }?.submenu?.items.last { $0.action == nil }?.title }
moving.menuNeedsUpdate(movingMenu); moving.menuWillOpen(movingMenu); wait { at() == "Local network: 192.0.2.7" }; let first7 = at()
FileManager.default.createFile(atPath: roaming.path + ".go", contents: nil); wait { at() == "Local network: 192.0.2.44" }
check("the address updates while the menu is open", first7 == "Local network: 192.0.2.7" && at() == "Local network: 192.0.2.44" && movingMenu.items.first { $0.submenu != nil }!.submenu!.items.filter { $0.title.hasPrefix("Local") }.count == 1, "\(first7 ?? "-") \(at() ?? "-")")
moving.menuDidClose(movingMenu)
// What's moving, with reports like the ones the core sends. The menu stays built throughout, as when it's open.
func fromCore(_ e: JSON) -> JSON { try! JSONSerialization.jsonObject(with: JSONSerialization.data(withJSONObject: e)) as! JSON }
func report(_ id: Int, _ bytes: Int64, _ total: Int64) -> JSON { fromCore(["event": "receiving", "id": id, "from": "MacBook", "bytes": bytes, "total": total, "name": "movie.mov"]) }
let quiet = built()
whole.handle(report(7, 1_200_000_000, 3_400_000_000))
check("a big transfer appears in a menu that's already open", titles(menu) == ["-Receiving from MacBook: 1.2 of 3.4 GB"] + quiet && menu.items[1].isSeparatorItem && menu.items[0].toolTip == "movie.mov", "\(titles(menu))")
whole.handle(report(7, 2_000_000_000, 3_400_000_000))
check("and keeps counting, also when the menu is opened again", titles(menu).first == "-Receiving from MacBook: 2 of 3.4 GB" && built().first == titles(menu).first && titles(menu).count == quiet.count + 1, "\(titles(menu))")
whole.handle(report(8, 5_000_000, 0))
whole.handle(["event": "receiving_ended", "id": 7, "from": "MacBook", "problem": NSNull()])
check("each one leaves when it's done", titles(menu) == ["-Receiving from MacBook: 5 MB"] + quiet, "\(titles(menu))")
whole.handle(["event": "receiving_paused", "id": 8, "from": "MacBook"])
check("a dropped connection says it's reconnecting", titles(menu).first == "-Receiving from MacBook: reconnecting, 5 MB", "\(titles(menu))")
whole.handle(report(8, 6_000_000, 0))
check("and carries on in the same line", titles(menu) == ["-Receiving from MacBook: 6 MB"] + quiet, "\(titles(menu))")
whole.handle(["event": "ready"])
check("and nothing stays behind if the helper restarts", titles(menu) == quiet && !menu.items[0].isSeparatorItem, "\(titles(menu))")
let moves = Moves(); var labels: [String] = []; moves.onChange = { labels.append(moves.label) }
let up = moves.start("Sending to MBP 2025"), down = moves.start("Pasting from Mac mini")
func step(_ m: Moves.One, _ bytes: Int64, _ total: Int64) { moves.update(m, report(0, bytes, total)) }
step(up, 50, 1000); step(down, 700, 1000)
moves.update(up, fromCore(["event": "sent", "bytes": 1000])) // The last answer has no total, so it changes nothing.
moves.end(down); step(up, 1200, 1000); step(up, .max, .max); moves.end(up)
check("the percentage beside the icon covers everything moving", labels == ["", "", " \u{2007}5%", " 37%", " \u{2007}5%", " 100%", " 100%", ""], "\(labels)")
let comparing = Moves(), same = comparing.start("Sending to MBP"); comparing.update(same, ["event": "checking"])
check("comparing says so, with no percentage", same.row.title == "Sending to MBP: comparing" && comparing.label.isEmpty, same.row.title)
let unsure = Moves(); unsure.update(unsure.start("x"), report(0, 12_000_000, 0))
check("an older copy that doesn't say the total still shows how much", unsure.label == " 12 MB" && Moves.amount(900_000_000, of: 3_400_000_000) == "900 MB of 3.4 GB", unsure.label)
let zone = menu.items.first { $0.title == "Drop Zone" }!.submenu!.items
check("each side of the drop zone has its own picture, and one is checked", zone.map(\.title) == ["Left", "Right", "Top", "Bottom"] && Set(zone.compactMap { $0.image?.tiffRepresentation }).count == 4 && zone.filter { $0.state == .on }.count == 1, "\(zone.map(\.title))")
let needy = ["Allow Local Network…", "Enable One-Step Paste…", "Allow Pasting From Here…"], marked = menu.items.filter { $0.image != nil && $0.title != "Quit" }.map(\.title) // macOS gives Quit its own icon.
check("a raised hand marks what needs a macOS permission, and nothing else", marked == menu.items.map(\.title).filter(needy.contains) && marked.first == needy[0], "\(marked)")
let pictured = (zone + menu.items.filter { needy.contains($0.title) }), knows = NSMenuItem().responds(to: Selector(("setPreferredImageVisibility:")))
check("macOS is told to show those pictures, which it hides by default from version 27", pictured.count > 4 && (!knows || pictured.allSatisfy { $0.value(forKey: "preferredImageVisibility") as? Int == 1 }))
let make = menu.items.compactMap(\.submenu).flatMap(\.items).first { $0.title == "Make Active" }!
NSApp.sendAction(make.action!, to: make.target, from: make)
check("making it active moves the checkmark and the actions", built().contains("-Paste from") && built().contains("✓Windows PC   Blocked by macOS") && under("MacBook").first == "Paste from", "\(built())")
let keeper = computer("e"), choosing = App(core: keeper, settings: UserDefaults(suiteName: suite)!), other = NSMenu(); choosing.menuNeedsUpdate(other)
let swap = other.items.first { $0.title == "Replace Existing Files" }!, wasOff = swap.state == .off && run(keeper, ["replace"]).0["on"] as? Bool == false
NSApp.sendAction(swap.action!, to: swap.target, from: swap); wait { swap.state == .on }
let nowOn = swap.state == .on && run(keeper, ["replace"]).0["on"] as? Bool == true
NSApp.sendAction(swap.action!, to: swap.target, from: swap); wait { swap.state == .off }
check("replacing is off until you choose it, and can be switched back", wasOff && nowOn && swap.state == .off && run(keeper, ["replace"]).0["on"] as? Bool == false)
let abouts = [(0, 0), (1, 0), (2, 0), (0, 1), (0, 2)].map { App.about(fromCore(["already": $0, "replaced": $1]), count: 2) ?? "-" }
check("arrivals say if you had them, or where the old ones went", abouts == ["-", "You already had 1 of these.", "You already have these, so there are no second copies.", "The old one is in the Trash.", "2 old ones are in the Trash."] && App.about([:], count: 1) == nil, "\(abouts)")
let sents = [(["a"], 0, 0), (["a"], 1, 0), (["a", "b"], 1, 0), (["a", "b"], 1, 2), (["a"], 0, 1), ([], 0, 0)].map { n, had, links in App.sent(fromCore(["names": n, "already": had, "skipped": Array(repeating: "x", count: links)]), to: "MacBook") }.map { "\($0.title): \($0.detail)" }
check("and so does the computer that sent them", sents == ["Sent to MacBook: a", "MacBook already has it: a", "Sent to MacBook: 2 items. 1 already there.", "Sent to MacBook: 2 items. 1 already there. Skipped 2 links.", "Sent to MacBook: a. Skipped 1 link.", "Sent to MacBook: Text"], "\(sents)")
let saved = [(3_400_000_000, 3_388_000_000), (500, 400), (9_000_000, 9_000_000)].map { App.sent(fromCore(["names": ["Trip"], "bytes": $0, "reused": $1]), to: "MacBook").detail }
check("a send that was mostly there already says how little was sent", saved == ["Trip. Only 12 MB had to be sent.", "Trip", "Trip"], "\(saved)")
check("the menu offers the command line tool until it's installed", built().contains("Install Command Line Tool…") && (try? tool.install()) == true && !built().contains("Install Command Line Tool…"))
let cutOff = root.appendingPathComponent("cut-off")
try! "#!/bin/sh\necho '{\"event\":\"progress\",\"bytes\":5,\"total\":10,\"name\":\"a\"}'\n".write(to: cutOff, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: cutOff.path)
check("a send that stops halfway isn't called a success", run(Core(helper: cutOff), ["send"]).1 == "Fwoop stopped unexpectedly")
// Pairing and forgetting outside the app, as the fwoop command does. The app hears about it from the core.
final class SilentToast: Toast { var said: [String] = [], details: [String] = []; override func show(_ title: String, _ detail: String, files: [URL], problem: Bool, seconds: Double, onClick: @escaping () -> Void) { said.append(title); details.append(detail) } }
/// Runs what Terminal would, without opening a window or using your own shell's settings.
final class FakeShell: Shell {
    let home = root.appendingPathComponent("shell-home"); var opened: [URL] = [], output = "", mode = 0, problem: String?
    override func open(_ file: URL, done: @escaping (String?) -> Void) {
        opened.append(file); mode = (try? FileManager.default.attributesOfItem(atPath: file.path)[.posixPermissions] as? Int) ?? 0
        if let problem { return done(problem) }
        try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        try? "alias hi='echo an alias'\n".write(to: home.appendingPathComponent(".zshrc"), atomically: true, encoding: .utf8)
        let p = Process(), out = Pipe(); p.executableURL = file; p.environment = ["HOME": home.path, "SHELL": "/bin/zsh", "PATH": "/usr/bin:/bin"]
        p.standardInput = FileHandle.nullDevice; p.standardOutput = out; p.standardError = out
        do { try p.run(); output = String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self); done(nil) } catch { done("\(error)") }
    }
}
let shell = FakeShell()
var heard2: [Sounds.Kind] = []
let mine = computer("mine"), guest = computer("guest"), told = SilentToast()
let watching = App(core: mine, settings: UserDefaults(suiteName: suite)!, tool: tool, toast: told, sounds: Sounds(settings: UserDefaults(suiteName: suite)!, player: { heard2.append($0) }), shell: shell), watchingMenu = NSMenu()
watching.icon = MenuIcon { _ in }
var running = false, minePort = 0; mine.onEvent = { if $0["event"] as? String == "ready" { running = true; minePort = $0["port"] as? Int ?? 0 }; watching.handle($0) }
mine.start(name: "Mine"); wait { running }
func rows() -> [String] { watching.menuNeedsUpdate(watchingMenu); return titles(watchingMenu) }
let lonely = rows().contains("-Not Paired Yet") && watching.icon.look == .alone
var code = ""; mine.run(["pair"], event: { code = $0["code"] as? String ?? code }) { _ in }; wait { !code.isEmpty }
_ = run(guest, ["name", "Guest"]); _ = run(guest, ["pair", code]); wait { watching.icon.look == .paired }
check("pairing from the command line updates the icon and the menu by itself", lonely && watching.icon.look == .paired && rows().contains { $0.hasPrefix("✓Guest") } && told.said == ["Paired with Guest"], "\(watching.icon.look) \(rows()) \(told.said)")
_ = run(mine, ["forget", "Guest"]); wait { watching.icon.look == .alone }
check("and so does forgetting", watching.icon.look == .alone && rows().contains("-Not Paired Yet") && told.said.count == 1, "\(watching.icon.look) \(rows())")
// One that a search can't find, as on another network: it's given the address, and searches with a port of its own.
let far2 = Core(helper: helper, environment: ["FWOOP_HOME": root.appendingPathComponent("far-home").path, "FWOOP_PORT": String(Int.random(in: 41000...60000)), "FWOOP_FIND_PORT": String(Int.random(in: 20000...40000))])
_ = run(far2, ["name", "Far Mac"]); far2.onEvent = { _ in }; far2.start(name: "Far Mac")
let wf = PairWindow(core: far2); var pairedFar = ""; wf.onPaired = { pairedFar = $0 }; wf.begin()
code = ""; mine.run(["pair"], event: { code = $0["code"] as? String ?? code }) { _ in }; wait { !code.isEmpty }
let tucked = wf.address.isHidden, tall = wf.window.contentView!.fittingSize; wf.awayButton.performClick(nil)
save(wf.window.contentView!, "pair-away-empty", dark: false, keep: true)
wf.field.stringValue = code; wf.pair()
check("on another network, the window asks for an address before trying", tucked && !wf.address.isHidden && wf.field.isEnabled && wf.progress.stringValue.contains("port 47801") && wf.window.contentView!.fittingSize == tall, "\(wf.progress.stringValue)")
wf.address.stringValue = "300.1"; wf.pair(); let usual = wf.progress.stringValue; wait { wf.field.isEnabled }
check("it says which port it's using, unless you gave one", usual == "Connecting to 300.1 on port 47801…" && wf.progress.stringValue.contains("isn't a name"), "\(usual) \(wf.progress.stringValue)")
wf.address.stringValue = "127.0.0.1:\(minePort)"; wf.pair(); let trying = wf.progress.stringValue
save(wf.window.contentView!, "pair-away", dark: false, keep: true)
let squashed = [wf.code, wf.waiting, wf.progress, wf.field, wf.address, wf.awayButton].filter { $0.frame.height < $0.intrinsicContentSize.height - 0.5 }
check("and everything in the window still fits", squashed.isEmpty, "\(squashed.map { ($0.frame.height, $0.intrinsicContentSize.height) })")
wait(15) { !pairedFar.isEmpty }
check("and pairs with a computer that a search can't find", trying == "Connecting to 127.0.0.1:\(minePort)…" && pairedFar == "Mine", "\(trying) \(pairedFar) \(wf.progress.stringValue)")
_ = run(far2, ["peers", "--check"]); wait { rows().contains("✓Far Mac  ●") }
check("both can then reach each other", rows().contains("✓Far Mac  ●"), "\(rows())")
func farItems() -> [NSMenuItem] { _ = rows(); return watchingMenu.items.first { $0.title.hasPrefix("Far Mac") }?.submenu?.items ?? [] }
func giveAddress(_ s: String?) -> String? { // Returns the message about it.
    var was = ""; let n = told.said.count; watching.askAddress = { was = $1; return s }
    guard let i = farItems().first(where: { $0.title.contains("Address") && $0.isEnabled }) else { return "no item" }
    NSApp.sendAction(i.action!, to: i.target, from: i); if s == nil || s == was { wait(0.3) { false } } else { wait { told.said.count > n } }
    return told.said.count > n ? told.said.last : nil
}
let firstTitle = farItems().map(\.title), cancelled = giveAddress(nil), refused = giveAddress("300.1")
check("the menu can add an address, and says why one won't do", firstTitle.contains("Add Address…") && cancelled == nil && refused == "Address not saved", "\(firstTitle) \(cancelled ?? "-") \(refused ?? "-")")
let kept = giveAddress(" 127.0.0.1:1 "); wait { farItems().contains { $0.title == "Address: 127.0.0.1:1" } }; let changed = farItems().map(\.title)
check("one that doesn't answer is saved anyway, and its row is how to change it", kept == "Saved, but it doesn't work right now" && !changed.contains("Add Address…") && changed.last == "Address: 127.0.0.1:1", "\(kept ?? "-") \(changed)")
let gone1 = giveAddress(""); wait { farItems().contains { $0.title == "Add Address…" } }
check("and an address can be taken away", gone1 == "Address removed" && farItems().contains { $0.title == "Add Address…" }, "\(gone1 ?? "-") \(farItems().map(\.title))")

// Pasting with Finder in front, where text becomes a file. Never without: that could press ⌘V in whatever is in front.
let looking = root.appendingPathComponent("Looking here"); try! FileManager.default.createDirectory(at: looking, withIntermediateDirectories: true)
let scrap = NSPasteboard(name: .init("fwoop-paste-\(UUID().uuidString)")); var shownThere: [String] = [], theirClip: JSON = [:]
watching.board = scrap; watching.folderInFront = { looking }; watching.showInFinder = { shownThere = $0.map(\.lastPathComponent) }
far2.onEvent = { if $0["event"] as? String == "clipboard_wanted", let id = $0["id"] { far2.reply(theirClip.merging(["id": id]) { $1 }) } }
func pasteThere(_ clip: JSON) -> String { // What the notice says, if there is one.
    theirClip = clip; shownThere = []; _ = rows(); let i = watchingMenu.items.first { $0.title == "Paste from" }!, n = told.said.count, m = heard2.count
    NSApp.sendAction(i.action!, to: i.target, from: i); wait(15) { heard2.count > m || told.said.count > n }
    return told.said.count > n ? "\(told.said.last!): \(told.details.last!)" : ""
}
let inLooking = { (n: String) in try? String(contentsOf: looking.appendingPathComponent(n), encoding: .utf8) }
let first1 = pasteThere(["text": "Groceries\nmilk"])
check("text pasted into Finder becomes a file there, and is on the clipboard too", first1 == "Groceries.txt: It's on your clipboard too." && inLooking("Groceries.txt") == "Groceries\nmilk" && shownThere == ["Groceries.txt"] && scrap.string(forType: .string) == "Groceries\nmilk", "\(first1) \(shownThere)")
let second1 = pasteThere(["text": "Groceries\nmilk"])
check("the same text again says you have it", second1 == "Groceries.txt: You already have it, so there's no second copy. It's on your clipboard too." && (try? FileManager.default.contentsOfDirectory(atPath: looking.path)) == ["Groceries.txt"], second1)
let third1 = pasteThere(["files": [plain.path]])
check("files still land there without touching the clipboard", third1 == "" && inLooking("--json") != nil && shownThere == ["--json"] && scrap.string(forType: .string) == "Groceries\nmilk", "\(third1) \(shownThere)")
chmod(looking.path, 0o500); let fourth1 = pasteThere(["text": "No room"]); chmod(looking.path, 0o700)
check("if the folder can't be written to, it's on the clipboard, and says why", fourth1.hasPrefix("Couldn't save it here: It's on your clipboard instead. The reason: can't save to ") && shownThere.isEmpty && scrap.string(forType: .string) == "No room" && (try? FileManager.default.contentsOfDirectory(atPath: looking.path).count) == 2, fourth1)
scrap.releaseGlobally(); far2.onEvent = { _ in }

// Commands from the other computer
func allowing() -> NSMenuItem { farItems().first { $0.title.hasPrefix("Allow Shell") }! }
func chooseAllowing() { let i = allowing(); NSApp.sendAction(i.action!, to: i.target, from: i) }
var asking: [String] = [], answer = false; watching.confirmCommands = { asking.append($0); return answer }
told.said = []; let refused1 = run(far2, ["send", "--shell", "--to", "Mine"], "touch ran"); wait { !told.said.isEmpty }
check("a command isn't run until you allow it, and you hear about it", refused1.1.contains("Allow Shell Commands") && shell.opened.isEmpty && told.said == ["Far Mac tried to run a command"] && allowing().state == .off, "\(refused1) \(told.said)")
chooseAllowing(); wait(0.3) { false }; let still1 = allowing().state
check("allowing it asks first, and Cancel changes nothing", asking == ["Far Mac"] && still1 == .off && allowing().title.hasSuffix("…") && run(mine, ["commands", "Far Mac"]).0["on"] as? Bool == false)
answer = true; chooseAllowing(); wait { allowing().state == .on && told.said.last == "Far Mac can run commands here" }
check("then it's checked", allowing().state == .on && allowing().title == "Allow Shell Commands" && told.said.last == "Far Mac can run commands here", "\(told.said)")
let sounded = heard2.count, tricky = "# a note\nhi && echo \"it's $((6 * 7))\" 'héllo'\npwd"
let ran = run(far2, ["send", "--shell", "--to", "Mine"], tricky); wait { told.said.last == "Command from Far Mac" }
check("a command runs in your shell, in your home folder, with your settings", ran.0["event"] as? String == "running" && ["", "/private"].contains { shell.output == "From Far Mac:\n\n\(tricky)\n\nan alias\nit's 42 héllo\n\($0)\(shell.home.path)\n" }, "\(ran) \(shell.output)")
check("a notice says what it was, and only you could read the file, which is gone", told.details.last == "# a note …" && heard2.count == sounded + 1 && shell.mode == 0o700 && !FileManager.default.fileExists(atPath: shell.opened[0].path), "\(told.details.last ?? "-") \(shell.mode)")
shell.problem = "Terminal couldn't open there"; let unable = run(far2, ["send", "--shell", "--to", "Mine"], "pwd"); shell.problem = nil; wait(2) { !FileManager.default.fileExists(atPath: shell.opened[1].path) }
check("if it can't start, both sides hear why, and the file is gone", unable.1 == "Mine: Terminal couldn't open there" && told.said.last == "Command Failed" && heard2.count == sounded + 1 && !FileManager.default.fileExists(atPath: shell.opened[1].path), "\(unable) \(told.said)")
let odd = Shell.script("echo 'a'\\''b' \"$HOME\"", from: "It's $(whoami)'s `Mac`"); shell.open({ let f = root.appendingPathComponent("odd.command"); FileManager.default.createFile(atPath: f.path, contents: Data(odd.utf8), attributes: [.posixPermissions: 0o700]); return f }()) { _ in }
check("a computer's name can't run anything", shell.output.hasPrefix("From It's $(whoami)'s `Mac`:\n") && shell.output.contains("\na'b \(shell.home.path)\n"), shell.output)
chooseAllowing(); wait { allowing().state == .off && told.said.last == "Far Mac can't run commands here now" }; let count1 = shell.opened.count, off1 = run(far2, ["send", "--shell", "--to", "Mine"], "pwd")
check("turning it off needs no question, and counts at once", asking.count == 2 && allowing().state == .off && off1.1.contains("Allow Shell Commands") && shell.opened.count == count1, "\(off1)")
far2.stop()

// Sending to one that's away: it waits, and goes when that computer is back.
let letter = root.appendingPathComponent("letter.txt"); try! "Dear Mac".write(to: letter, atomically: true, encoding: .utf8)
func waitingRows() -> [String] { rows().filter { $0.hasPrefix("Waiting") } }
func cancelWaiting(_ title: String) { _ = rows(); let i = watchingMenu.items.first { $0.title.hasPrefix("Waiting") }!.submenu!.items.first { $0.title == title }!; NSApp.sendAction(i.action!, to: i.target, from: i) }
_ = run(mine, ["address", "Far Mac", "off"]); let calm = heard2.count
watching.transfer(["send", "--wait", "--to", "Far Mac", "--", letter.path], to: "Far Mac"); wait(20) { told.said.last == "Waiting for Far Mac" && !waitingRows().isEmpty }
check("a file for a Mac that's away waits, without a sound", told.said.last == "Waiting for Far Mac" && waitingRows() == ["Waiting for Far Mac: letter.txt"] && heard2.count == calm, "\(told.said.last ?? "-") \(waitingRows())")
watching.transfer(["send", "--wait", "--text", "--to", "Far Mac"], input: "Buy milk", to: "Far Mac"); wait(20) { waitingRows().count == 2 }
let both2 = waitingRows(); cancelWaiting("Cancel"); wait { waitingRows().count == 1 }; let afterFile = waitingRows(), draft1 = watching.pane.draft
cancelWaiting("Cancel"); wait { waitingRows().isEmpty }; wait { !watching.pane.draft.isEmpty }
check("the menu can cancel each one, and gives back a note", both2 == ["Waiting for Far Mac: letter.txt", "Waiting for Far Mac: Buy milk.txt"] && afterFile == ["Waiting for Far Mac: Buy milk.txt"] && draft1.isEmpty && waitingRows().isEmpty && watching.pane.draft == "Buy milk", "\(both2) \(afterFile) \(watching.pane.draft)")
watching.pane.fill(""); watching.pane.panel.orderOut(nil)
watching.transfer(["send", "--wait", "--to", "Far Mac", "--", letter.path], to: "Far Mac"); wait(20) { waitingRows().count == 1 }
var arrivedFar = 0; far2.onEvent = { if $0["event"] as? String == "received" { arrivedFar += 1 } }; far2.start(name: "Far Mac")
wait(2) { false }; _ = run(far2, ["peers", "--check"]) // What the app there does when it wakes.
wait(20) { told.said.last == "Sent to Far Mac" && arrivedFar == 1 }
check("it goes when that Mac gets in touch, and says so with a sound", told.said.last == "Sent to Far Mac" && arrivedFar == 1 && waitingRows().isEmpty && heard2.count == calm + 1 && heard2.last == .send, "\(told.said.last ?? "-") \(arrivedFar) \(waitingRows()) \(heard2.count - calm)")
far2.stop(); mine.stop()

// The same, from made-up reports: one that's cut off partway, one that can't be sent, and a long list.
let laterItems = { (n: Int) -> JSON in fromCore(["event": "later", "items": (1...n).map { ["id": "\($0)", "to": "MacBook", "what": $0 == 1 ? "A very long name for a quarterly report, final.pdf" : "\($0).txt"] }]) }
watching.handle(laterItems(7)); let long = rows(); let firstRows = Array(long.prefix(6))
check("a long list doesn't take over the menu", firstRows == ["Waiting for MacBook: A very long name for…t, final.pdf", "Waiting for MacBook: 2.txt", "Waiting for MacBook: 3.txt", "Waiting for MacBook: 4.txt", "Waiting for MacBook: 5.txt", "-And 2 more"], "\(firstRows)")
watching.handle(laterItems(2)); watching.handle(fromCore(["event": "later_started", "id": "1", "to": "MacBook", "what": "x"]))
watching.handle(fromCore(["event": "later_progress", "id": "1", "step": ["event": "progress", "bytes": 1_000_000, "total": 4_000_000, "name": "x"]]))
let onItsWay = Array(rows().prefix(2)); watching.handle(fromCore(["event": "later_paused", "id": "1"])); let backAgain = Array(rows().prefix(2))
check("one that's on its way counts, and waits again if it's cut off", onItsWay == ["-Sending to MacBook: 1 of 4 MB", "Waiting for MacBook: 2.txt"] && backAgain.allSatisfy { $0.hasPrefix("Waiting") }, "\(onItsWay) \(backAgain)")
watching.handle(fromCore(["event": "later_ended", "id": "2", "to": "MacBook", "what": "2.txt", "sent": NSNull(), "problem": "MacBook couldn't be reached for a week", "text": "my words"]))
check("one that never went is reported, and what was written comes back", told.said.last == "Send Failed" && watching.pane.draft == "my words" && waitingRows().count == 1, "\(told.said.last ?? "-") \(watching.pane.draft)")
watching.pane.panel.orderOut(nil)

// Updates. A stand-in answers for GitHub, so nothing here uses the internet.
var questions: [URLRequest] = [], reply: ((Data?, URLResponse?, Error?) -> Void)?
let news = SilentToast(), dated = App(core: Core(helper: two), settings: UserDefaults(suiteName: suite)!, tool: tool, toast: news, updates: Updates(mine: "0.9.0", fetch: { questions.append($0); reply = $1 })), datedMenu = NSMenu()
var offers: [String] = []; dated.offer = { offers.append("\($0) over \($1)") }
func updateItem() -> NSMenuItem { dated.menuNeedsUpdate(datedMenu); return datedMenu.items.first { $0.title.contains("Updates") }! }
func chooseUpdate(_ status: Int, _ body: String, _ error: Error? = nil) {
    let i = updateItem(), before = news.said.count + offers.count
    NSApp.sendAction(i.action!, to: i.target, from: i)
    reply?(error == nil ? Data(body.utf8) : nil, HTTPURLResponse(url: Updates.question, statusCode: status, httpVersion: nil, headerFields: nil), error)
    wait { news.said.count + offers.count > before }
}
dated.menuWillOpen(datedMenu); _ = updateItem(); wait(0.3) { false }; dated.menuDidClose(datedMenu)
check("Fwoop never asks about updates by itself", questions.isEmpty)
let pick = updateItem(); NSApp.sendAction(pick.action!, to: pick.target, from: pick)
let during = updateItem(); check("the menu says when it's checking, and can't ask twice", during.title == "Checking for Updates" && during.action == nil && questions.count == 1)
reply?(Data(#"{"tag_name":"v0.10.0","html_url":"https://example.com/bad"}"#.utf8), HTTPURLResponse(url: Updates.question, statusCode: 200, httpVersion: nil, headerFields: nil), nil); wait { !offers.isEmpty }
check("a newer version is offered, with nothing about you in the question", offers == ["0.10.0 over 0.9.0"] && news.said.isEmpty && updateItem().title == "Check for Updates   0.9.0" && questions[0].url == Updates.question && questions[0].value(forHTTPHeaderField: "User-Agent") == "Fwoop" && questions[0].httpBody == nil, "\(offers)")
for tag in ["v0.9.0", "v0.8.12"] { chooseUpdate(200, "{\"tag_name\":\"\(tag)\"}") }
check("the same or an older version is up to date", news.said == ["Fwoop is up to date", "Fwoop is up to date"] && offers.count == 1, "\(news.said)")
news.said = []; chooseUpdate(200, "<html>"); chooseUpdate(200, #"{"tag_name":"v9; rm"}"#); chooseUpdate(403, "{}"); chooseUpdate(500, ""); chooseUpdate(0, "", URLError(.notConnectedToInternet))
check("being offline or a bad answer says so, and never offers anything", news.said == Array(repeating: "Couldn't check for updates", count: 5) && offers.count == 1, "\(news.said)")
check("only real version numbers count", Updates.numbers("v1.20.3")! == [1, 20, 3] && ["", "v1", "1.2", "1.2.3.4", "1.2.x", "1..3", "1.2.-3", "vv1.2.3", "1.2.3-beta", "1.2.99999999999"].allSatisfy { Updates.numbers($0) == nil })

// Sounds. Nothing here plays one for real: a stand-in writes down which it would be.
let clips = Sounds.load(from: URL(fileURLWithPath: args[3]))
check("both sounds load, and are short", clips.count == 2 && clips.values.allSatisfy { $0.duration > 0.1 && $0.duration < 0.3 }, "\(clips.mapValues(\.duration))")
let answers = root.appendingPathComponent("answers")
try! "#!/bin/sh\ncase \"$*\" in *good*) echo '{\"event\":\"sent\",\"names\":[\"a\"]}';; *) echo '{\"event\":\"error\",\"message\":\"no\"}';; esac\n".write(to: answers, atomically: true, encoding: .utf8)
try! FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: answers.path)
var heard: [Sounds.Kind] = []; let hush = SilentToast(), prefs = UserDefaults(suiteName: suite)!
let noisy = App(core: Core(helper: answers), settings: prefs, tool: tool, toast: hush, sounds: Sounds(settings: prefs, player: { heard.append($0) })), noisyMenu = NSMenu()
func soundsItem() -> NSMenuItem { noisy.menuNeedsUpdate(noisyMenu); return noisyMenu.items.first { $0.title == "Sounds" }! }
func flip() { let i = soundsItem(); NSApp.sendAction(i.action!, to: i.target, from: i) }
let arrival = fromCore(["event": "received", "from": "MacBook", "paths": ["/tmp/a"]])
noisy.transfer(["good"], to: "MacBook"); wait { hush.said.count == 1 }
noisy.handle(arrival)
check("a send goes up and an arrival comes down", heard == [.send, .receive] && hush.said == ["Sent to MacBook", "a"] && soundsItem().state == .on, "\(heard) \(hush.said)")
noisy.transfer(["bad"], to: "MacBook"); wait { hush.said.count == 3 }
check("a problem makes no sound", heard.count == 2 && hush.said.last == "Send Failed", "\(heard) \(hush.said)")
flip(); noisy.handle(arrival)
check("switching sounds off keeps it quiet, and the message still shows", heard.count == 2 && hush.said.count == 4 && soundsItem().state == .off && !Sounds(settings: prefs).on, "\(heard)")
flip(); check("switching them on plays one", heard == [.send, .receive, .receive] && soundsItem().state == .on, "\(heard)")
whole.menuDidClose(menu); UserDefaults.standard.removePersistentDomain(forName: suite)

// The menu bar icon
var shown: [NSImage] = []
let icon = MenuIcon { shown.append($0) }
check("the icon starts striped, for not paired", icon.look == .alone && shown.count == 1)
icon.paired = true
check("pairing makes it solid", icon.look == .paired)
icon.moving = true; var looks = Set<MenuIcon.Look>()
wait(0.6) { looks.insert(icon.look); return false }
let still = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
check("it moves while something is sending", still ? looks.count == 1 : looks.count > 4, "\(looks.count) frames")
icon.moving = false
check("and stops when that's done", icon.look == .paired)
icon.burst(0.2); let burst = icon.look; wait(1) { icon.look == .paired }
check("an arrival streams for a moment", burst != .paired && icon.look == .paired)
icon.problem = true
check("a problem shows", icon.look == .problem)
let every: [MenuIcon.Look] = [.alone, .paired, .moving(2), .moving(5), .problem]
let flat = every.map { MenuIcon.image($0).tiffRepresentation! }
check("every state looks different, and suits light and dark menu bars", Set(flat).count == every.count && every.allSatisfy { MenuIcon.image($0).isTemplate })

// Quitting
a.stop(); b.stop(); var gone = false
wait { let r = run(a, ["peers", "--check"]).0["peers"] as? [JSON]; gone = r?.first?["via"] is NSNull; return gone }
check("quitting the app stops its helper", gone)

// Pictures
save(Tiles.stack(["Mac mini", "Neo's Windows PC in the office"]) { _, _ in }, "tiles", dark: false)
let lines = NSStackView(views: (list.all.map(list.title) + apart.all.map(apart.title)).map { NSTextField(labelWithAttributedString: $0) })
lines.orientation = .vertical; lines.alignment = .leading; lines.edgeInsets = NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10); lines.frame = NSRect(origin: .zero, size: lines.fittingSize)
save(lines, "menu-computers", dark: false)
let sides = NSStackView(views: zone.map { let r = NSStackView(views: [NSImageView(image: $0.image!), NSTextField(labelWithString: $0.title)]); r.orientation = .horizontal; return r })
sides.orientation = .vertical; sides.alignment = .leading; sides.edgeInsets = NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10); sides.frame = NSRect(origin: .zero, size: sides.fittingSize)
save(sides, "menu-drop-zone", dark: false)
save(ToastView(title: "Quarterly report final version 3.pdf", detail: "From MacBook. Drag it out, or click to see it.", files: [URL(fileURLWithPath: image)]), "toast", dark: false)
app.applicationIconImage = NSImage(contentsOfFile: "mac/Icon/AppIcon.icns")
save(ToastView(title: "Sent to MacBook", detail: "Quarterly report.pdf", files: []), "toast-sent", dark: false)
save(ToastView(title: "Sent to MacBook", detail: "Quarterly report.pdf", files: []), "toast-sent-dark", dark: true)
save(ToastView(title: "Send Failed", detail: "can't reach MacBook: not found on this network", files: [], problem: true), "toast-error-light", dark: false)
save(ToastView(title: "Send Failed", detail: "can't reach MacBook: not found on this network", files: [], problem: true), "toast-error", dark: true)
let writing = PastePane(); writing.names = { ["MacBook"] }; writing.refresh(selected: nil); writing.panel.alphaValue = 0
var sent: PastePane.Item?; writing.onSend = { sent = $1 }
func button(_ v: NSView) -> NSButton? { (v as? NSButton).flatMap { ["Send", "Run"].contains($0.title) ? $0 : nil } ?? v.subviews.lazy.compactMap(button).first }
writing.fill("a long note"); button(writing.panel.contentView!)?.performClick(nil)
let emptied = writing.draft.isEmpty; if let sent { writing.giveBack(sent, for: "MacBook") }
check("a note that didn't send comes back", emptied && writing.draft == "a long note" && writing.panel.isVisible)
writing.fill("another"); if let sent { writing.giveBack(sent, for: "MacBook") }
check("without losing what you've written since", writing.draft == "a long note\n\nanother")
func press(_ s: String, _ way: PastePane.Way) -> String { writing.fill(s); writing.way = way; let says = "\(button(writing.panel.contentView!)!.title): \(writing.says)"; button(writing.panel.contentView!)?.performClick(nil); return says }
let asShell = press("brew upgrade", .shell); var command = ""; if case .command(let s)? = sent { command = s }
check("with Shell chosen, it says Run, and what you wrote is run", asShell == "Run: Return runs it there. Shift-Return adds a line." && command == "brew upgrade", "\(asShell) \(command)")
check("the next thing you write isn't run by mistake", writing.way == .file && button(writing.panel.contentView!)!.title == "Send" && writing.says.hasPrefix("Return sends"), "\(writing.way)")
writing.giveBack(sent!, for: "MacBook"); let back = (writing.draft, writing.way, writing.says)
check("a command that didn't run comes back, still as one", back.0 == "brew upgrade" && back.1 == .shell && back.2 == "It may not have run. Return tries again.", "\(back)")
writing.giveBack(.note("Dear diary"), for: "MacBook"); let mixed = writing.way; writing.fill("a note I'm writing"); writing.way = .file; writing.giveBack(.command("ls"), for: "MacBook")
check("but never together with something that isn't", mixed == .file && writing.way == .file && writing.draft == "ls\n\na note I'm writing", "\(mixed) \(writing.way)")
let asClip = press("for the clipboard", .clipboard); check("Clipboard stays chosen", asClip.hasPrefix("Send: Return sends") && writing.way == .clipboard); writing.panel.close()
let pane = PastePane(); pane.names = { ["Mac mini", "Windows PC"] }; pane.refresh(selected: "Windows PC")
func box(_ v: NSView) -> PaneText? { (v as? PaneText) ?? v.subviews.lazy.compactMap(box).first }
pane.fill("ssh me@book 'ls -la'\nmilk"); check("the note box uses a monospaced font", box(pane.panel.contentView!)?.font?.isFixedPitch == true)
 let v = pane.panel.contentView!; pane.panel.contentView = nil
save(v, "pane", dark: false); pane.fill("brew upgrade && brew cleanup"); pane.way = .shell; save(v, "pane-shell", dark: false)
for (dark, name) in [(false, "menu-icons-light"), (true, "menu-icons-dark")] {
    let row = NSStackView(views: every.flatMap { look in
        [72.0, 18.0].map { size in
            let v = NSImageView(image: MenuIcon.image(look)); v.imageScaling = .scaleProportionallyUpOrDown; v.contentTintColor = .labelColor
            v.widthAnchor.constraint(equalToConstant: size).isActive = true; v.heightAnchor.constraint(equalToConstant: size).isActive = true
            return v
        }
    })
    row.edgeInsets = NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10); row.frame = NSRect(origin: .zero, size: row.fittingSize)
    let box = NSBox(frame: row.frame); box.boxType = .custom; box.borderWidth = 0; box.fillColor = dark ? NSColor(white: 0.12, alpha: 1) : NSColor(white: 0.93, alpha: 1); box.contentViewMargins = .zero; box.contentView = row
    save(box, name, dark: dark)
}
try? FileManager.default.removeItem(at: root)
board.releaseGlobally()
print(failures == 0 ? "app: all passed" : "app: \(failures) FAILED")
exit(failures == 0 ? 0 : 1)
