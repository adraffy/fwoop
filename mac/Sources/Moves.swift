import AppKit

/// What's on its way to or from other computers: a percentage beside the menu bar icon, and a line for each
/// at the top of the menu, which keeps counting while the menu is open.
final class Moves {
    final class One {
        fileprivate let what: String, id: Int?, row = NSMenuItem()
        fileprivate var bytes: Int64 = 0, total: Int64 = 0

        fileprivate init(_ what: String, id: Int?) {
            self.what = what
            self.id = id
            fill()
        }
        fileprivate func fill() {
            row.title = bytes == 0 ? what : "\(what): \(Moves.amount(bytes, of: total))"
            row.attributedTitle = NSAttributedString(string: row.title, attributes: [
                .font: NSFont.monospacedDigitSystemFont(ofSize: NSFont.menuFont(ofSize: 0).pointSize, weight: .regular),
                .foregroundColor: NSColor.secondaryLabelColor,
            ])
        }
    }

    private(set) var all: [One] = []
    private let line = NSMenuItem.separator()
    private weak var menu: NSMenu?
    var onChange: () -> Void = {}

    /// `id` is the core's number for something arriving.
    @discardableResult
    func start(_ what: String, id: Int? = nil) -> One {
        let one = One(what, id: id)
        all.append(one)
        menu?.insertItem(one.row, at: all.count - 1)
        if all.count == 1 { menu?.insertItem(line, at: 1) }
        onChange()
        return one
    }

    func arriving(_ id: Int) -> One? { all.first { $0.id == id } }

    /// Takes a report from the core. Other events don't have a total, so they change nothing.
    func update(_ one: One, _ e: JSON) {
        guard let bytes = e["bytes"] as? Int64, let total = e["total"] as? Int64 else { return }
        (one.bytes, one.total) = (bytes, total)
        one.row.toolTip = e["name"] as? String
        one.fill()
        onChange()
    }

    func end(_ one: One) {
        all.removeAll { $0 === one }
        one.row.menu?.removeItem(one.row)
        if all.isEmpty { line.menu?.removeItem(line) }
        onChange()
    }

    /// For when the core has restarted, so nothing it was receiving will ever finish.
    func endArriving() { all.filter { $0.id != nil }.forEach(end) }

    /// Puts the lines at the top of a menu that's being built.
    func add(to menu: NSMenu) {
        self.menu = menu
        all.forEach { menu.addItem($0.row) }
        if !all.isEmpty { menu.addItem(line) }
    }

    /// The words beside the icon: how much of everything is done. Quick transfers finish before there's anything to say.
    var label: String {
        let known = all.filter { $0.bytes > 0 }
        // These come from another computer, so add them up in a way that can't overflow.
        let bytes = known.reduce(0) { $0 + Double($1.bytes) }, total = known.reduce(0) { $0 + Double($1.total) }
        if known.isEmpty { return "" }
        if known.contains(where: { $0.total <= 0 }) { return " " + known.map { Moves.size($0.bytes) }.joined(separator: " + ") }
        let part = Int(min(100, 100 * bytes / total))
        return " " + (part < 10 ? "\u{2007}" : "") + "\(part)%" // A space as wide as a digit, so the menu bar doesn't jump.
    }

    /// "1.2 of 3.4 GB", "900 MB of 3.4 GB", or "1.2 GB" from an older copy that doesn't say the total.
    static func amount(_ bytes: Int64, of total: Int64) -> String {
        guard total > 0 else { return size(bytes) }
        let a = size(bytes).split(whereSeparator: \.isWhitespace), b = size(total).split(whereSeparator: \.isWhitespace)
        return (a.count == 2 && b.count == 2 && a[1] == b[1] ? String(a[0]) : size(bytes)) + " of " + size(total)
    }
    private static func size(_ n: Int64) -> String { ByteCountFormatter.string(fromByteCount: n, countStyle: .file) }
}
