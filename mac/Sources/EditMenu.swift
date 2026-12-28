import AppKit

/// Menu bar apps start without an Edit menu, and without one ⌘V and friends do nothing in any text
/// field. This one is never seen, but it makes the shortcuts work.
enum EditMenu {
    static func make() -> NSMenu {
        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        let window = NSMenu(title: "Window")
        window.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let all = NSMenu()
        for m in [NSMenu(title: "Fwoop"), edit, window] { // macOS treats the first one as the app's own menu.
            let i = NSMenuItem()
            i.submenu = m
            all.addItem(i)
        }
        return all
    }
}
