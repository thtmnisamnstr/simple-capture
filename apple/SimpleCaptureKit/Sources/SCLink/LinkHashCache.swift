import Foundation
import SCLinkProtocol

/// SHA-256 of project files, cached by (path, size, modification time) as G.5 asks, and kept in a
/// file so a relaunch does not hash gigabytes again. Paths are relative to the projects folder:
/// a phone app's container moves when the app is updated.
public actor LinkHashCache {
    public struct Key: Hashable, Codable, Sendable {
        public var path: String
        public var size: Int64
        public var mtime_ns: Int64

        public init(path: String, size: Int64, mtime_ns: Int64) {
            self.path = path
            self.size = size
            self.mtime_ns = mtime_ns
        }
    }

    private struct File: Codable {
        var v = 1
        var entries: [Entry]
    }

    private struct Entry: Codable {
        var key: Key
        var sha256: String
    }

    private let url: URL?
    private var hashes: [Key: String] = [:]
    private var running: [Key: Task<String, any Error>] = [:]
    private var dirty = false
    public private(set) var hashedFiles = 0
    private let hasher: @Sendable (URL) throws -> String

    public init(url: URL?, hasher: @escaping @Sendable (URL) throws -> String = { try FileHash.sha256(of: $0) }) {
        self.url = url
        self.hasher = hasher
        if let url, let data = try? Data(contentsOf: url), let file = try? JSONDecoder().decode(File.self, from: data), file.v == 1 {
            for e in file.entries { hashes[e.key] = e.sha256 }
        }
    }

    public static func mtimeNs(_ date: Date?) -> Int64 {
        guard let date else { return 0 }
        return Int64((date.timeIntervalSince1970 * 1_000_000_000).rounded())
    }

    public func cached(_ key: Key) -> String? { hashes[key] }

    public func hash(_ key: Key, file: URL) async throws -> String {
        if let h = hashes[key] { return h }
        if let already = running[key] { return try await already.value }
        let hasher = hasher
        let reading = Task.detached { try hasher(file) }
        running[key] = reading
        defer { running[key] = nil }
        let h = try await reading.value
        hashedFiles += 1
        hashes[key] = h
        dirty = true
        return h
    }

    public func known(_ files: [ProjectFiles.Item]) -> [FileEntry]? {
        var out: [FileEntry] = []
        for f in files {
            guard let sha = hashes[f.key] else { return nil }
            out.append(FileEntry(path: f.entry.path, bytes: f.entry.bytes, sha256: sha))
        }
        return out
    }

    public func hashed(_ files: [ProjectFiles.Item]) async throws -> [FileEntry] {
        var out: [FileEntry] = []
        for f in files {
            let sha: String
            do { sha = try await hash(f.key, file: f.url) } catch { throw ProviderError.io("cannot hash \(f.entry.path)") }
            out.append(FileEntry(path: f.entry.path, bytes: f.entry.bytes, sha256: sha))
        }
        return out
    }

    public func prune(keeping keep: Set<Key>) {
        let before = hashes.count
        hashes = hashes.filter { k, _ in keep.contains(k) }
        if hashes.count != before { dirty = true }
    }

    /// Drops every entry of the project folder `name`, so its files are hashed again (a push
    /// the other device refused with a cached hash, ADR-091).
    public func forget(folder name: String) {
        let before = hashes.count
        hashes = hashes.filter { k, _ in !k.path.hasPrefix(name + "/") }
        if hashes.count != before { dirty = true }
    }

    public nonisolated func pushHashes(folder: URL) -> PushHashes {
        let name = folder.standardizedFileURL.resolvingSymlinksInPath().lastPathComponent
        return PushHashes { [self] file, path, size in
            let modified = try? file.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
            return try await hash(Key(path: "\(name)/\(path)", size: size, mtime_ns: Self.mtimeNs(modified)), file: file)
        }
    }

    public func save() {
        guard dirty, let url else { return }
        let file = File(entries: hashes.map { Entry(key: $0.key, sha256: $0.value) }.sorted { $0.key.path < $1.key.path })
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONEncoder().encode(file).write(to: url, options: [.atomic])
            dirty = false
        } catch {
            // A cache that cannot be written is only slower next launch.
        }
    }
}
