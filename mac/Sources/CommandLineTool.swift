import Foundation

/// Puts `fwoop` on your path, so you can use it in Terminal. It's a link to the copy inside this app, which means
/// it's always the same version and has the same paired computers.
struct CommandLineTool {
    var helper = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/fwoop")
    /// Homebrew's folder usually belongs to you, so that needs no password. Every Mac looks in the other one.
    var folders = ["/opt/homebrew/bin", "/usr/local/bin"]

    private func link(_ folder: String) -> String { folder + "/fwoop" }
    private func target(_ folder: String) -> String? { try? FileManager.default.destinationOfSymbolicLink(atPath: link(folder)) }

    /// Whether `fwoop` runs this app's copy. If the app has moved, it doesn't, and installing again fixes it.
    var installed: Bool { folders.contains { target($0) == helper.path } }

    /// Where the link goes, and whether that needs a password.
    var place: (folder: String, password: Bool) {
        // One that points at an app that has moved comes first, or it would still be found before the new one.
        let old = folders.first { target($0) != nil }
        let free = folders.first { FileManager.default.isWritableFile(atPath: $0) }
        let folder = old ?? free ?? folders.last!
        return (folder, !FileManager.default.isWritableFile(atPath: folder))
    }

    /// Why it can't be installed, if it can't.
    var refusal: String? {
        let path = link(place.folder)
        if helper.path.contains("/AppTranslocation/") { return "Move Fwoop to your Applications folder and open it from there first." }
        let there = (try? FileManager.default.attributesOfItem(atPath: path)) != nil // Doesn't follow a link.
        if there, target(place.folder)?.hasSuffix(".app/Contents/Helpers/fwoop") != true { return "There's already something else at \(path)." }
        return nil
    }

    /// What installing does, as a shell command.
    var script: String {
        let quote = { (s: String) in "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'" }
        return "/bin/mkdir -p \(quote(place.folder)) && /bin/ln -sfn \(quote(helper.path)) \(quote(link(place.folder)))"
    }

    /// The same, with macOS asking for a password first.
    var asAdministrator: NSAppleScript? {
        let text = script.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
        return NSAppleScript(source: "do shell script \"\(text)\" with prompt \"Fwoop wants to install its command line tool.\" with administrator privileges")
    }

    /// Returns false if you cancelled.
    func install() throws -> Bool {
        if let refusal { throw Problem(message: refusal) }
        if place.password {
            var error: NSDictionary?
            asAdministrator?.executeAndReturnError(&error)
            if error?[NSAppleScript.errorNumber] as? Int == -128 { return false }
            if let why = error?[NSAppleScript.errorMessage] as? String { throw Problem(message: why) }
        } else {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/bin/sh")
            p.arguments = ["-c", script]
            try p.run()
            p.waitUntilExit()
        }
        guard installed else { throw Problem(message: "The link couldn't be made in \(place.folder).") }
        return true
    }
}
