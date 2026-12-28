import AppKit
import ApplicationServices
import Carbon.HIToolbox

/// Presses ⌘V for you once something has arrived from another computer, so pasting takes one step.
/// macOS only lets an app press keys if it has the Accessibility permission. Without it, things wait
/// on the clipboard for you to paste.
enum AutoPaste {
    static var allowed: Bool { AXIsProcessTrusted() }

    /// Where you were when you asked, so nothing is ever pasted into a different app.
    struct Start {
        var app = NSWorkspace.shared.frontmostApplication?.processIdentifier
        var time = Date()
    }

    /// Only if you're still in the same app, and it was quick enough that you're surely still waiting for it.
    static func fits(_ start: Start, app now: pid_t?, finder: Bool, text: Bool, at time: Date = Date()) -> Bool {
        guard let app = start.app, app == now, app != getpid() else { return false }
        if finder && text { return false } // Finder has nowhere to put text.
        return time.timeIntervalSince(start.time) < 5
    }

    /// Calls back with whether it pressed ⌘V.
    static func finish(_ start: Start, text: Bool, done: @escaping (Bool) -> Void) {
        guard allowed else { return done(false) }
        let front = NSWorkspace.shared.frontmostApplication
        guard fits(start, app: front?.processIdentifier, finder: front?.bundleIdentifier == "com.apple.finder", text: text) else { return done(false) }
        // You may still be holding Control and Option from the shortcut, which would make it a different one.
        let held = CGEventSource.flagsState(.hidSystemState).intersection([.maskControl, .maskAlternate, .maskShift, .maskCommand])
        guard held.isEmpty else {
            let t = Timer(timeInterval: 0.03, repeats: false) { _ in finish(start, text: text, done: done) }
            return RunLoop.main.add(t, forMode: .common)
        }
        let keys = press()
        keys.forEach { $0.post(tap: .cghidEventTap) }
        done(!keys.isEmpty)
    }

    /// ⌘V going down and up.
    static func press() -> [CGEvent] {
        let source = CGEventSource(stateID: .privateState), v = key(for: "v")
        return [true, false].compactMap {
            let e = CGEvent(keyboardEventSource: source, virtualKey: v, keyDown: $0)
            e?.flags = .maskCommand
            return e
        }
    }

    /// The key that types a letter on the current keyboard. V isn't in the same place on every layout.
    static func key(for letter: String) -> CGKeyCode {
        let usual = CGKeyCode(kVK_ANSI_V)
        guard let layout = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
              let raw = TISGetInputSourceProperty(layout, kTISPropertyUnicodeKeyLayoutData) else { return usual }
        let data = Unmanaged<CFData>.fromOpaque(raw).takeUnretainedValue() as Data
        return data.withUnsafeBytes { bytes in
            guard let table = bytes.bindMemory(to: UCKeyboardLayout.self).baseAddress else { return usual }
            // With ⌘ held, as some layouts switch to QWERTY for shortcuts.
            for code in [usual] + (0..<128).map({ CGKeyCode($0) }) {
                var dead: UInt32 = 0, length = 0, typed = [UniChar](repeating: 0, count: 4)
                let ok = UCKeyTranslate(table, code, UInt16(kUCKeyActionDown), UInt32(cmdKey >> 8), UInt32(LMGetKbdType()),
                                        OptionBits(kUCKeyTranslateNoDeadKeysMask), &dead, typed.count, &length, &typed)
                if ok == noErr, String(utf16CodeUnits: typed, count: length).lowercased() == letter { return code }
            }
            return usual
        }
    }

    // MARK: Asking

    private static var waiting: Timer?

    /// Shows macOS's own prompt, then watches for the answer. `done` runs once it's allowed.
    static func ask(done: @escaping () -> Void) {
        // A rebuilt Fwoop looks like a different app to macOS, which then ignores the old switch even though it
        // still shows as on. Clearing our own entry first makes the prompt and the switch work again.
        if let id = Bundle.main.bundleIdentifier, !allowed {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/tccutil")
            p.arguments = ["reset", "Accessibility", id]
            p.standardOutput = FileHandle.nullDevice
            p.standardError = FileHandle.nullDevice
            if (try? p.run()) != nil { p.waitUntilExit() }
        }
        _ = AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary)
        waiting?.invalidate()
        let end = Date() + 300
        let t = Timer(timeInterval: 1, repeats: true) { t in
            if allowed { t.invalidate(); done() } else if Date() > end { t.invalidate() }
        }
        RunLoop.main.add(t, forMode: .common)
        waiting = t
    }
}
