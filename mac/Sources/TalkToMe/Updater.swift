import AppKit

/// Looks for a newer version: one small request for the VERSION-mac file of the latest GitHub release, 20 s after
/// start and then every 6 hours. It never downloads or installs anything by itself; the menu offers the new
/// installer and you decide.
@MainActor
final class Updater {
    let repo: String
    private(set) var newer: String?
    var onChange: @MainActor () -> Void = {}
    private var loop: Task<Void, Never>?

    init(repo: String) { self.repo = repo }

    var dmgURL: URL { URL(string: "https://github.com/\(repo)/releases/latest/download/TalkToMe-Mac.dmg")! }

    func start() {
        loop?.cancel()
        loop = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 20 * 1_000_000_000)
            while !Task.isCancelled {
                self?.check(manual: false) { _ in }
                try? await Task.sleep(nanoseconds: 6 * 3600 * 1_000_000_000)
            }
        }
    }

    func stop() { loop?.cancel() }

    /// done(nil) = couldn't reach GitHub.
    func check(manual: Bool, done: @escaping @MainActor (String?) -> Void) {
        let url = URL(string: "https://github.com/\(repo)/releases/latest/download/VERSION-mac")!
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 15)
        req.setValue("TalkToMe-Mac/\(Paths.version)", forHTTPHeaderField: "User-Agent")
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, _ in
            let latest = data.flatMap { String(data: $0, encoding: .utf8) }?.trimmingCharacters(in: .whitespacesAndNewlines)
            let ok = (resp as? HTTPURLResponse)?.statusCode == 200
            Task { @MainActor [weak self] in
                guard let self else { return }
                guard let latest, ok, !latest.isEmpty else {
                    done(nil)
                    return
                }
                let was = self.newer
                self.newer = Self.isNewer(latest, than: Paths.version) ? latest : nil
                if self.newer != was {
                    if let n = self.newer { Log.info("Version \(n) is available") }
                    self.onChange()
                }
                done(latest)
            }
        }.resume()
    }

    nonisolated static func isNewer(_ a: String, than b: String) -> Bool {
        let pa = a.split(separator: ".").map { Int($0) ?? 0 }, pb = b.split(separator: ".").map { Int($0) ?? 0 }
        for i in 0..<max(pa.count, pb.count) {
            let x = i < pa.count ? pa[i] : 0, y = i < pb.count ? pb[i] : 0
            if x != y { return x > y }
        }
        return false
    }

    func download() { NSWorkspace.shared.open(dmgURL) }
}
