import Foundation

typealias JSON = [String: Any]

struct Problem: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

/// Runs on the main thread, even while a dialog is open. (The main dispatch queue would wait
/// for the dialog to close, so a pairing window could never close itself.)
func onMain(_ work: @escaping () -> Void) {
    RunLoop.main.perform(inModes: [.default, .modalPanel, .eventTracking], block: work)
    CFRunLoopWakeUp(CFRunLoopGetMain())
}

/// Talks to the Rust program inside the app. Networking, encryption and files live there;
/// this side only starts it and passes JSON lines back and forth.
final class Core {
    private let helper: URL
    private let environment: [String: String]
    private var server: Process?
    private var serverInput: FileHandle?
    private var stopping = false
    var onEvent: (JSON) -> Void = { _ in }

    init(helper: URL, environment: [String: String] = [:]) {
        self.helper = helper
        self.environment = ProcessInfo.processInfo.environment.merging(environment) { $1 }
    }

    private func launch(_ args: [String], input: Pipe?, line: @escaping (JSON) -> Void, exit: @escaping () -> Void) throws -> Process {
        let p = Process(), out = Pipe()
        p.executableURL = helper
        p.arguments = args
        p.environment = environment
        p.standardOutput = out
        p.standardInput = input ?? FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        try p.run()
        DispatchQueue.global(qos: .userInitiated).async {
            var buffer = Data()
            while case let chunk = out.fileHandleForReading.availableData, !chunk.isEmpty {
                buffer.append(chunk)
                while let end = buffer.firstIndex(of: 10) {
                    let one = Data(buffer[buffer.startIndex..<end])
                    buffer = Data(buffer[buffer.index(after: end)...])
                    if let json = try? JSONSerialization.jsonObject(with: one) as? JSON {
                        onMain { line(json) }
                    }
                }
            }
            p.waitUntilExit()
            onMain(exit)
        }
        return p
    }

    /// Keeps this Mac reachable. Restarts itself if it ever stops.
    func start(name: String) {
        stopping = false
        let input = Pipe()
        do {
            server = try launch(["serve", "--app", "--name", name], input: input, line: { [weak self] in self?.onEvent($0) }) { [weak self] in
                guard let self, !self.stopping else { return }
                DispatchQueue.main.asyncAfter(deadline: .now() + 3) { if !self.stopping { self.start(name: name) } }
            }
            serverInput = input.fileHandleForWriting
        } catch {
            onEvent(["event": "problem", "message": "Fwoop couldn't start: \(error.localizedDescription)"])
        }
    }

    func stop() {
        stopping = true
        try? serverInput?.close()
    }

    func reply(_ json: JSON) {
        guard var line = try? JSONSerialization.data(withJSONObject: json) else { return }
        line.append(10)
        try? serverInput?.write(contentsOf: line)
    }

    /// Runs one command, such as sending a file. "--json" goes first, since anything after "--" is a file name.
    /// `done` gets its last answer.
    @discardableResult
    func run(_ args: [String], input: String? = nil, event: @escaping (JSON) -> Void = { _ in },
             done: @escaping (Result<JSON, Error>) -> Void) -> Process? {
        var last: JSON = [:]
        let pipe = input.map { _ in Pipe() }
        do {
            let p = try launch([args[0], "--json"] + args.dropFirst(), input: pipe, line: { last = $0; event($0) }) {
                // If the last thing it said is how far it got, it never finished.
                if last.isEmpty || ["error", "progress", "checking", "waiting"].contains(last["event"] as? String ?? "") {
                    done(.failure(Problem(message: last["message"] as? String ?? "Fwoop stopped unexpectedly")))
                } else {
                    done(.success(last))
                }
            }
            if let pipe, let input {
                DispatchQueue.global().async {
                    try? pipe.fileHandleForWriting.write(contentsOf: Data(input.utf8))
                    try? pipe.fileHandleForWriting.close()
                }
            }
            return p
        } catch {
            done(.failure(error))
            return nil
        }
    }
}
