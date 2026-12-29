import AppKit

/// What's waiting for computers that are away. The core keeps the list and sends each thing when it can. This shows
/// a line for each at the top of the menu, which turns into a line that counts once it's on its way.
final class Waiting {
    struct One: Equatable { let id: String, to: String, what: String }

    private(set) var all: [One] = []
    private var going: [String: Moves.One] = [:]
    private let moves: Moves
    /// The lines in the menu aren't right any more.
    var onChange: () -> Void = {}

    init(moves: Moves) { self.moves = moves }

    /// The ones that aren't being sent right now.
    var still: [One] { all.filter { going[$0.id] == nil } }

    func take(_ e: JSON) {
        let before = still
        let id = e["id"] as? String ?? ""
        switch e["event"] as? String {
        case "later":
            all = (e["items"] as? [JSON] ?? []).compactMap { i in
                guard let id = i["id"] as? String, let to = i["to"] as? String, let what = i["what"] as? String else { return nil }
                return One(id: id, to: to, what: what)
            }
        case "later_started": going[id] = moves.start("Sending to \(e["to"] as? String ?? "another computer")")
        case "later_progress": if let one = going[id], let step = e["step"] as? JSON { moves.update(one, step) }
        default: // Paused or ended.
            going.removeValue(forKey: id).map(moves.end)
            if e["event"] as? String == "later_ended" { all.removeAll { $0.id == id } }
        }
        if still != before { onChange() }
    }

    /// For when the core has restarted. It says again what's waiting.
    func stopped() {
        going.values.forEach(moves.end)
        going = [:]
    }

    /// A long list doesn't push the rest of the menu away.
    func add(to menu: NSMenu, target: AnyObject, cancel: Selector) {
        let still = self.still
        for one in still.prefix(5) {
            let row = NSMenuItem(title: Waiting.title(one), action: nil, keyEquivalent: ""), sub = NSMenu()
            for (title, id) in [("Cancel", one.id)] + (still.count > 1 ? [("Cancel All", "all")] : []) {
                let i = NSMenuItem(title: title, action: cancel, keyEquivalent: "")
                (i.target, i.representedObject) = (target, id)
                sub.addItem(i)
            }
            row.submenu = sub
            menu.addItem(row)
        }
        if still.count > 5 { menu.addItem(NSMenuItem(title: "And \(still.count - 5) more", action: nil, keyEquivalent: "")) }
        if !still.isEmpty { menu.addItem(.separator()) }
    }

    static func title(_ one: One) -> String {
        "Waiting for \(one.to): \(one.what.count > 36 ? one.what.prefix(20) + "…" + one.what.suffix(12) : one.what)"
    }
}
