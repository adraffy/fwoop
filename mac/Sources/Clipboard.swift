import AppKit

enum Clipboard {
    /// Whether macOS lets other computers' requests read this clipboard without a prompt each time.
    static var allowed: Bool {
        if #available(macOS 15.4, *) { return NSPasteboard.general.accessBehavior == .alwaysAllow }
        return true
    }

    /// What's on the clipboard, in the form the core expects.
    static func read(_ board: NSPasteboard = .general) -> JSON {
        if #available(macOS 15.4, *), board.accessBehavior == .alwaysDeny {
            return ["problem": "Fwoop isn't allowed to read the clipboard there; allow it in System Settings"]
        }
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        if let urls = board.readObjects(forClasses: [NSURL.self], options: options) as? [URL], !urls.isEmpty {
            return ["files": urls.map(\.path)]
        }
        // Spreadsheets offer a picture of the cells too, so text wins when both are there.
        if let text = board.string(forType: .string), !text.isEmpty { return ["text": text] }
        if let file = saveImage(board) { return ["files": [file.path]] }
        return [:]
    }

    private static func saveImage(_ board: NSPasteboard) -> URL? {
        var png = board.data(forType: .png)
        if png == nil, let tiff = board.data(forType: .tiff) {
            png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:])
        }
        guard let png else { return nil }
        let time = DateFormatter()
        time.locale = Locale(identifier: "en_US_POSIX")
        time.dateFormat = "yyyy-MM-dd 'at' HH.mm.ss"
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("Fwoop-\(UUID().uuidString)")
        let file = dir.appendingPathComponent("Image \(time.string(from: Date())).png")
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try png.write(to: file)
            return file
        } catch { return nil }
    }

    static func write(text: String, to board: NSPasteboard = .general) {
        board.clearContents()
        board.setString(text, forType: .string)
    }

    static func write(files: [URL], to board: NSPasteboard = .general) {
        board.clearContents()
        board.writeObjects(files as [NSURL])
    }
}
