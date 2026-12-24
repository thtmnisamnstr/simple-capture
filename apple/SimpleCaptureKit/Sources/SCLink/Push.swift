import Foundation
import SCLinkProtocol

/// Where a push gets each file's SHA-256 (ADR-091) instead of reading the file: `hash(file, path,
/// size)` with `file` on disk, `path` as the push names it (relative to the project folder, or the
/// export's name) and its size, answering lowercase hex. A sender with a hash cache (the iPhone
/// app's `LinkHashCache`) answers from it. A stale answer is caught by the receiver (`put_end`
/// answers `error io`, the file is sent once more and then the push fails), so a cache must key
/// on size and modification time.
public struct PushHashes: Sendable {
    public let hash: @Sendable (_ file: URL, _ path: String, _ size: Int64) async throws -> String

    public init(_ hash: @escaping @Sendable (_ file: URL, _ path: String, _ size: Int64) async throws -> String) {
        self.hash = hash
    }
}

extension LinkClient {
    /// Pushes a project folder or an export file to the phone (feature `push`, ADR-074) and returns
    /// what the phone called it. A project sends the files a pull would (no `.lock`, `thumbs/**`
    /// or dot segments; tracks first, `project.json` last). Files the phone already has are
    /// skipped, a partial one resumes at the phone's length, and a file the phone finds damaged is
    /// sent again once from the start. `progress` counts bytes the phone has out of the total.
    /// `hashes` supplies each file's SHA-256 (for example from a cache); nil reads every file.
    /// `replaces` sends a project back to take the place of the one it was copied from (ADR-096);
    /// a device without feature `send_back` is not asked and lands a copy.
    public func push(
        kind: PushKind, source: URL, hashes: PushHashes? = nil, replaces: String? = nil, progress: (@Sendable (PullProgress) -> Void)? = nil
    ) async throws -> LandResult {
        let (name, items) = try await Task.detached { try await Self.pushItems(kind: kind, source: source, hashes: hashes) }.value
        let files = items.map(\.entry)
        let total = files.reduce(Int64(0)) { $0 + $1.bytes }
        let begin = try await putBegin(
            kind: kind, name: name, files: files, replaces: peer.features.contains(LinkFeature.sendBack) ? replaces : nil)
        var have: [String: Int64] = [:]
        for h in begin.have { have[h.path] = h.bytes }
        var done = files.reduce(Int64(0)) { $0 + (have[$1.path] == $1.bytes ? $1.bytes : 0) }
        progress?(PullProgress(doneBytes: done, totalBytes: total))
        for item in items {
            let f = item.entry
            let h = have[f.path] ?? 0
            if h == f.bytes { continue }
            let base = done
            let report: (Int64) -> Void = { n in progress?(PullProgress(doneBytes: base + n, totalBytes: total)) }
            do {
                try await putFile(token: begin.token, entry: f, source: item.url, offset: h > 0 && h < f.bytes ? h : 0, progress: report)
            } catch LinkClientError.remote(.io, _) {
                try await putFile(token: begin.token, entry: f, source: item.url, offset: 0, progress: report)
            }
            done += f.bytes
        }
        let ok = try await putCommit(token: begin.token)
        return LandResult(name: ok.name, already: ok.already, replaced: ok.replaced ?? false, rev: ok.rev, kept: ok.kept)
    }

    /// `pushItems(kind:source:)` with each file's hash from `hashes` (nil: read and hash it).
    nonisolated static func pushItems(kind: PushKind, source: URL, hashes: PushHashes?) async throws -> (
        name: String, items: [ProjectFiles.Item]
    ) {
        guard let hashes else { return try pushItems(kind: kind, source: source) }
        let (name, listed) = try pushItems(kind: kind, source: source, hashing: false)
        var items: [ProjectFiles.Item] = []
        for var item in listed {
            let sha: String
            do { sha = try await hashes.hash(item.url, item.entry.path, item.entry.bytes) } catch {
                throw LinkClientError.io("cannot hash \(item.entry.path)")
            }
            guard Hex.isLowerHex(sha, count: 64) else { throw LinkClientError.io("bad hash for \(item.entry.path)") }
            item.entry.sha256 = sha
            items.append(item)
        }
        return (name, items)
    }

    /// The name and files `put_begin` announces for `source`, in transfer order, hashed (or with
    /// empty hashes when `hashing` is off).
    nonisolated static func pushItems(kind: PushKind, source: URL, hashing: Bool = true) throws -> (
        name: String, items: [ProjectFiles.Item]
    ) {
        let name = source.standardizedFileURL.lastPathComponent.precomposedStringWithCanonicalMapping
        let attrs = try? FileManager.default.attributesOfItem(atPath: source.path)
        let type = attrs?[.type] as? FileAttributeType
        switch kind {
        case .export:
            guard type == .typeRegular, let size = (attrs?[.size] as? NSNumber)?.int64Value else {
                throw LinkClientError.io("\(name) is not a file")
            }
            var sha = ""
            if hashing {
                do { sha = try FileHash.sha256(of: source) } catch { throw LinkClientError.io("cannot read \(name)") }
            }
            return (name, [ProjectFiles.Item(entry: FileEntry(path: name, bytes: size, sha256: sha), url: source)])
        case .project:
            guard type == .typeDirectory else { throw LinkClientError.io("\(name) is not a folder") }
            let items: [ProjectFiles.Item]
            do { items = try ProjectFiles.scan(source, hashing: hashing) } catch { throw LinkClientError.io("cannot read \(name)") }
            let order = LinkPath.transferOrder(items.map(\.entry)).map(\.path)
            let byPath = Dictionary(uniqueKeysWithValues: items.map { ($0.entry.path, $0) })
            return (name, order.compactMap { byPath[$0] })
        default:
            throw LinkClientError.protocolViolation("unknown kind \(kind)")
        }
    }
}
