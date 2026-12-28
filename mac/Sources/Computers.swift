import AppKit

/// The computers this Mac is paired with, and whether each one answers right now.
final class Computers {
    enum Status { case checking, reachable, away, blocked }
    struct One {
        let name: String
        /// Where it last answered on the local network, and its SSH address if it has one.
        let address: String?, host: String?
        var ssh: Bool { host != nil }
    }

    private let core: Core
    private(set) var all: [One] = []
    private var status: [String: Status] = [:]
    private var checking = false
    private var again: Timer?
    /// How soon to look again while macOS is blocking the network, so the warning clears itself once it's allowed.
    var recheckAfter = 15.0
    /// Called when the list or a status changes.
    var onChange: (_ listChanged: Bool) -> Void = { _ in }
    var names: [String] { all.map(\.name) }
    /// True if macOS is keeping Fwoop off the local network.
    var blocked: Bool { all.contains { status[$0.name] == .blocked } }

    /// False only when nothing can get through: macOS is blocking the network and there's no SSH to fall back on.
    func usable(_ name: String) -> Bool { all.contains { $0.name == name && ($0.ssh || status[name] != .blocked) } }

    init(core: Core) { self.core = core }

    /// Reads the list, which is quick.
    func refresh(then: @escaping () -> Void = {}) {
        core.run(["peers"]) { [weak self] in self?.take($0); then() }
    }

    /// Asks each one if it's there, which can take a few seconds. Only looks on the local network:
    /// trying SSH every time the menu opens could make a password manager pop up.
    func check() {
        guard !checking else { return }
        checking = true
        refresh { [weak self] in
            self?.core.run(["peers", "--check", "--via", "lan"]) { r in
                self?.checking = false
                self?.take(r, checked: true)
            }
        }
    }

    private func take(_ r: Result<JSON, Error>, checked: Bool = false) {
        guard case .success(let j) = r, let list = j["peers"] as? [JSON] else { return }
        let before = names
        all = list.compactMap { p in (p["name"] as? String).map { One(name: $0, address: p["addr"] as? String, host: p["ssh"] as? String) } }
        if checked {
            status = [:]
            for p in list { if let n = p["name"] as? String { status[n] = p["via"] is String ? .reachable : (p["why"] as? String)?.contains("Local Network") == true ? .blocked : .away } }
        }
        if checked {
            again?.invalidate()
            again = blocked ? Timer(timeInterval: recheckAfter, repeats: false) { [weak self] _ in self?.check() } : nil
            if let again { RunLoop.main.add(again, forMode: .common) }
        }
        onChange(names != before)
    }

    func describe(_ c: One) -> String {
        switch status[c.name] ?? .checking {
        case .checking: return "Checking…"
        case .reachable: return "Reachable"
        case .blocked: return c.ssh ? "Blocked by macOS, will try SSH" : "Blocked by macOS"
        case .away: return c.ssh ? "Offline, will try SSH" : "Offline"
        }
    }

    /// How Fwoop gets to it, for finding out what's wrong. The local network always comes first.
    func routes(_ c: One) -> [String] {
        let now = [.reachable, .checking].contains(status[c.name] ?? .checking)
        let local = c.address.map { "Local network: \(now ? "" : "last at ")\($0)" } ?? "Local network: not reached yet"
        return [local] + (c.host.map { ["SSH: \($0)"] } ?? [])
    }

    /// The name, then a green dot if it answers, or a few words if it doesn't.
    func title(_ c: One) -> NSAttributedString {
        let s = NSMutableAttributedString(string: c.name, attributes: [.font: NSFont.menuFont(ofSize: 0)])
        let here = status[c.name] == .reachable
        s.append(NSAttributedString(string: here ? "  ●" : "   " + describe(c), attributes: [
            .font: NSFont.menuFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: here ? NSColor.systemGreen : NSColor.secondaryLabelColor,
        ]))
        return s
    }

    /// Fills in a computer's row in the menu. The dot also says "Reachable" to screen readers and when pointed at.
    func fill(_ row: NSMenuItem, _ c: One) {
        row.attributedTitle = title(c)
        row.toolTip = status[c.name] == .reachable ? describe(c)
            : status[c.name] == .away ? "It may be asleep, on another network, or not running Fwoop." : nil
        row.setAccessibilityLabel("\(c.name), \(describe(c))")
    }
}
