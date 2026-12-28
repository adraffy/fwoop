// Joins two copies of the app's own code through the real core, using private clipboards so
// yours is never read or changed. Also saves pictures of each window to the folder given.
import AppKit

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
func computer(_ n: String) -> Core {
    Core(helper: helper, environment: ["FWOOP_HOME": root.appendingPathComponent(n).path, "FWOOP_PORT": String(Int.random(in: 41000...60000)), "FWOOP_FIND_PORT": find])
}
func run(_ c: Core, _ a: [String], _ input: String? = nil) -> (JSON, String) {
    var out: Result<JSON, Error>?
    c.run(a, input: input) { out = $0 }
    wait { out != nil }
    switch out { case .success(let j)?: return (j, ""); case .failure(let e)?: return ([:], e.localizedDescription); case nil: return ([:], "timed out") }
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

// Pairing, with a dialog open the way the app does it
let a = computer("a"), b = computer("b")
_ = run(a, ["name", "Mac mini"]); _ = run(b, ["name", "MacBook"])
var closedItself = false, closedWhileOpen = false, joined = ""
a.run(["pair"], event: { e in
    guard let code = e["code"] as? String else { return }
    b.run(["pair", "--", code]) { r in if case .success(let j) = r { joined = j["name"] as? String ?? "" } }
    let end = Date() + 8 // Stands in for the open code window.
    while !closedItself && Date() < end { RunLoop.main.run(mode: .modalPanel, before: Date() + 0.02) }
    closedWhileOpen = closedItself // Before the loop above ends, not after.
}) { _ in closedItself = true }
wait { closedItself && !joined.isEmpty }
check("the code window can close itself", closedWhileOpen)
check("both Macs finish pairing", joined == "Mac mini", joined)

// The app on "MacBook"
var events: [JSON] = []
b.onEvent = { e in
    events.append(e)
    if e["event"] as? String == "clipboard_wanted", let id = e["id"] { b.reply(Clipboard.read(board).merging(["id": id]) { $1 }) }
}
b.start(name: "ignored")
wait { events.contains { $0["event"] as? String == "ready" } }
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

// Quitting
b.stop(); var gone = false
wait { let r = run(a, ["peers", "--check"]).0["peers"] as? [JSON]; gone = r?.first?["via"] is NSNull; return gone }
check("quitting the app stops its helper", gone)

// Pictures
func save(_ v: NSView, _ name: String, dark: Bool) {
    let w = NSWindow(contentRect: v.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    w.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
    w.contentView = v
    v.layoutSubtreeIfNeeded()
    guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
    v.cacheDisplay(in: v.bounds, to: rep)
    try? rep.representation(using: .png, properties: [:])?.write(to: pictures.appendingPathComponent("\(name).png"))
}
save(Tiles.stack(["Mac mini", "Neo's Windows PC in the office"]) { _, _ in }, "tiles", dark: false)
save(ToastView(title: "Quarterly report final version 3.pdf", detail: "From MacBook. Drag it out, or click to see it.", files: [URL(fileURLWithPath: image)], symbol: ""), "toast", dark: false)
save(ToastView(title: "Didn't send", detail: "can't reach MacBook: not found on this network", files: [], symbol: "exclamationmark.triangle"), "toast-error", dark: true)
let pane = PastePane(); pane.names = { ["Mac mini", "Windows PC"] }; pane.refresh(selected: "Windows PC")
pane.fill("Groceries\nmilk\neggs"); let v = pane.panel.contentView!; pane.panel.contentView = nil
save(v, "pane", dark: false)
try? FileManager.default.removeItem(at: root)
board.releaseGlobally()
print(failures == 0 ? "app: all passed" : "app: \(failures) FAILED")
exit(failures == 0 ? 0 : 1)
