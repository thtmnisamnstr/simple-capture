import Foundation
import SCLinkProtocol

/// Lists the files the link sends from a project folder: regular files only (no symbolic links),
/// paths in NFC, without `.lock`, `thumbs/**` and dot segments (G.5).
public enum ProjectFiles {
    public struct Item: Equatable, Sendable {
        public var entry: FileEntry
        public var url: URL
        public var key: LinkHashCache.Key
    }

    public static func scan(_ folder: URL, hashing: Bool = false) throws -> [Item] {
        let base = folder.standardizedFileURL.resolvingSymlinksInPath()
        let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey, .contentModificationDateKey]
        guard let walker = FileManager.default.enumerator(at: URL(fileURLWithPath: base.path), includingPropertiesForKeys: keys) else {
            throw ProviderError.io("cannot read \(base.lastPathComponent)")
        }
        var out: [String: Item] = [:]
        for case let url as URL in walker {
            let values = try url.resourceValues(forKeys: Set(keys))
            guard values.isRegularFile == true, values.isSymbolicLink != true else { continue }
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(base.path + "/") else { continue }
            let rel = String(full.dropFirst(base.path.count + 1)).precomposedStringWithCanonicalMapping
            guard LinkPath.isSent(rel), LinkPath.isValid(rel) else { continue }
            var sha = ""
            if hashing {
                do { sha = try FileHash.sha256(of: url) } catch { throw ProviderError.io("cannot hash \(rel)") }
            }
            let size = Int64(values.fileSize ?? 0)
            out[rel] = Item(
                entry: FileEntry(path: rel, bytes: size, sha256: sha), url: url,
                key: .init(
                    path: "\(base.lastPathComponent)/\(rel)", size: size, mtime_ns: LinkHashCache.mtimeNs(values.contentModificationDate)))
        }
        return LinkPath.transferOrder(out.values.map(\.entry)).compactMap { out[$0.path] }
    }
}

public enum DiskSpace {
    public static func free(at url: URL) -> Int64? {
        var url = url
        while !FileManager.default.fileExists(atPath: url.path), url.pathComponents.count > 1 { url.deleteLastPathComponent() }
        let v = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey])
        if let n = v?.volumeAvailableCapacityForImportantUsage, n > 0 { return n }
        return v?.volumeAvailableCapacity.map(Int64.init)
    }
}
