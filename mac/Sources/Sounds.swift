import AppKit

/// The fwoop. It goes up when something has been sent, and comes down when something lands here. Problems are silent.
final class Sounds {
    enum Kind: String, CaseIterable { case send, receive }

    private let settings: UserDefaults, player: (Kind) -> Void

    init(settings: UserDefaults = .standard, folder: URL? = Bundle.main.resourceURL, player: ((Kind) -> Void)? = nil) {
        self.settings = settings
        let loaded = Sounds.load(from: folder)
        self.player = player ?? { kind in
            // One that's still playing starts over, or it would ignore the next one.
            loaded[kind]?.stop()
            loaded[kind]?.play()
        }
    }

    static func load(from folder: URL?) -> [Kind: NSSound] {
        var all: [Kind: NSSound] = [:]
        for k in Kind.allCases { all[k] = folder.flatMap { NSSound(contentsOf: $0.appendingPathComponent("\(k.rawValue).wav"), byReference: false) } }
        return all
    }

    var on: Bool {
        get { settings.object(forKey: "sounds") as? Bool ?? true }
        set { settings.set(newValue, forKey: "sounds") }
    }

    func play(_ kind: Kind) { if on { player(kind) } }
}
