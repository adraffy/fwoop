import Foundation

/// Asks GitHub for the newest version, and only when you choose Check for Updates. Nothing else in Fwoop contacts
/// the internet. It doesn't download anything: that's for you to do, on the release's page.
final class Updates {
    enum Answer: Equatable { case current(String), newer(String, than: String) }
    typealias Fetch = (URLRequest, @escaping (Data?, URLResponse?, Error?) -> Void) -> Void

    /// Fixed, so nothing in the answer can send you somewhere else.
    static let page = URL(string: "https://github.com/adraffy/fwoop/releases/latest")!
    static let question = URL(string: "https://api.github.com/repos/adraffy/fwoop/releases/latest")!

    /// The version that's running.
    let mine: String
    private let fetch: Fetch
    private(set) var checking = false

    init(mine: String = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "", fetch: @escaping Fetch = Updates.ask) {
        self.mine = mine
        self.fetch = fetch
    }

    /// Keeps no cookies or history.
    static func ask(_ r: URLRequest, _ then: @escaping (Data?, URLResponse?, Error?) -> Void) {
        let s = URLSession(configuration: .ephemeral)
        s.dataTask(with: r, completionHandler: then).resume()
        s.finishTasksAndInvalidate()
    }

    func check(_ then: @escaping (Result<Answer, Error>) -> Void) {
        guard !checking else { return }
        checking = true
        var r = URLRequest(url: Updates.question, timeoutInterval: 15)
        r.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        r.setValue("Fwoop", forHTTPHeaderField: "User-Agent") // GitHub wants a name. The usual one also gives your macOS version.
        fetch(r) { [weak self] data, response, error in
            onMain {
                guard let self else { return }
                self.checking = false
                then(Result { try self.read(data, (response as? HTTPURLResponse)?.statusCode, error) })
            }
        }
    }

    private func read(_ data: Data?, _ status: Int?, _ error: Error?) throws -> Answer {
        if let error { throw error }
        switch status {
        case 200?: break
        case 403?, 429?: throw Problem(message: "GitHub is limiting how often this network can ask. Try again in an hour.")
        default: throw Problem(message: "GitHub answered with error \(status ?? 0). Try again later.")
        }
        guard let data, let j = try? JSONSerialization.jsonObject(with: data) as? JSON, let tag = j["tag_name"] as? String,
              let new = Updates.numbers(tag), let old = Updates.numbers(mine) else { throw Problem(message: "GitHub's answer wasn't a version number.") }
        let show = { (n: [Int]) in n.map(String.init).joined(separator: ".") }
        return old.lexicographicallyPrecedes(new) ? .newer(show(new), than: show(old)) : .current(show(old))
    }

    /// "v0.10.0" as [0, 10, 0], so it counts as newer than 0.9.0. Nil for anything that isn't exactly three numbers.
    static func numbers(_ s: String) -> [Int]? {
        let parts = (s.hasPrefix("v") ? String(s.dropFirst()) : s).split(separator: ".", omittingEmptySubsequences: false)
        let n = parts.compactMap { p in p.count <= 6 && p.allSatisfy { $0.isASCII && $0.isNumber } ? Int(p) : nil }
        return parts.count == 3 && n.count == 3 ? n : nil
    }
}
