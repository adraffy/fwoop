import AppKit

/// Runs a command from another computer in a Terminal window, where you can see it. The core has already checked that
/// the other computer may do this.
class Shell {
    /// The app that opened the last one, which is Terminal unless you've chosen another.
    private var terminal: NSRunningApplication?

    /// A file for Terminal to open. It says who the command is from, runs it with your own shell and settings, and leaves
    /// you at a prompt in the same window. Deleting itself first means a command with a password in it isn't left on disk.
    static func script(_ command: String, from name: String) -> String {
        func quoted(_ s: String) -> String { "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'" }
        return """
        #!/bin/sh
        rm -f -- "$0"
        cd
        trap : INT # Control-C stops the command, and not what comes after it.
        s=${SHELL:-/bin/zsh}
        case $s in */zsh) set -- -o interactivecomments;; *) set --;; esac
        printf '%s\\n\\n%s\\n\\n' \(quoted("From \(name):")) \(quoted(command))
        "$s" "$@" -ic \(quoted(command))
        exec "$s" -l

        """
    }

    /// Says why it couldn't start, or nil once it has. Only you can read the file.
    func run(_ command: String, from name: String, done: @escaping (String?) -> Void) {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("fwoop-\(UUID().uuidString.prefix(8)).command")
        guard FileManager.default.createFile(atPath: file.path, contents: Data(Shell.script(command, from: name).utf8), attributes: [.posixPermissions: 0o700]) else {
            return done("it couldn't make a file for Terminal there")
        }
        open(file) { problem in
            // Usually it's gone already. If Terminal never ran it, it shouldn't run later either.
            DispatchQueue.main.asyncAfter(deadline: .now() + (problem == nil ? 60 : 0)) { try? FileManager.default.removeItem(at: file) }
            done(problem)
        }
    }

    /// Opens it in Terminal, or whichever app you've chosen for these files, without taking you away from what you're
    /// doing. Otherwise what you're typing could end up in that window.
    func open(_ file: URL, done: @escaping (String?) -> Void) {
        let quietly = NSWorkspace.OpenConfiguration()
        quietly.activates = false
        quietly.addsToRecentItems = false
        NSWorkspace.shared.open(file, configuration: quietly) { [weak self] app, e in
            onMain {
                self?.terminal = app
                done(e.map { "Terminal couldn't open there: \($0.localizedDescription)" })
            }
        }
    }

    func show() { _ = terminal?.activate() }
}
