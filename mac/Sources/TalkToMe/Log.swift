import Foundation

/// ~/Library/Logs/TalkToMe/talktome.log, capped like the Windows app (1 MB, 2 old files kept, ~3 MB max).
/// Never holds what you dictated: only timings, model names and errors.
enum Log {
    static let folder: URL = {
        let u = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/TalkToMe")
        try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        return u
    }()
    static let url = folder.appendingPathComponent("talktome.log")
    private static let queue = DispatchQueue(label: "talktome.log")
    private static let fmt: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd HH:mm:ss,SSS"
        return f
    }()

    static func info(_ msg: String) { write("INFO", msg) }
    static func warn(_ msg: String) { write("WARNING", msg) }
    static func error(_ msg: String) { write("ERROR", msg) }

    private static func write(_ level: String, _ msg: String) {
        let line = "\(fmt.string(from: Date())) \(level) \(msg)\n"
        queue.async {
            FileHandle.standardError.write(line.data(using: .utf8)!)
            rotateIfNeeded()
            if let h = try? FileHandle(forWritingTo: url) {
                h.seekToEndOfFile()
                h.write(line.data(using: .utf8)!)
                try? h.close()
            } else {
                try? line.data(using: .utf8)!.write(to: url)
            }
        }
    }

    private static func rotateIfNeeded() {
        let fm = FileManager.default
        guard let size = (try? fm.attributesOfItem(atPath: url.path))?[.size] as? Int, size > 1_000_000 else { return }
        let one = folder.appendingPathComponent("talktome.log.1"), two = folder.appendingPathComponent("talktome.log.2")
        try? fm.removeItem(at: two)
        try? fm.moveItem(at: one, to: two)
        try? fm.moveItem(at: url, to: one)
    }
}
