import Foundation
import SCLinkProtocol

extension LinkClient {
    /// Pushes a project folder or an export file to the phone (feature `push`, ADR-074) and returns
    /// what the phone called it. A project sends the files a pull would (no `.lock`, `thumbs/**`
    /// or dot segments; tracks first, `project.json` last). Files the phone already has are
    /// skipped, a partial one resumes at the phone's length, and a file the phone finds damaged is
    /// sent again once from the start. `progress` counts bytes the phone has out of the total.
    public func push(kind: PushKind, source: URL, progress: (@Sendable (PullProgress) -> Void)? = nil) async throws -> LandResult {
        let (name, items) = try await Task.detached { try Self.pushItems(kind: kind, source: source) }.value
        let files = items.map(\.entry)
        let total = files.reduce(Int64(0)) { $0 + $1.bytes }
        let begin = try await putBegin(kind: kind, name: name, files: files)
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
        return LandResult(name: ok.name, already: ok.already)
    }

    /// The name and files `put_begin` announces for `source`, in transfer order, hashed.
    nonisolated static func pushItems(kind: PushKind, source: URL) throws -> (name: String, items: [ProjectFiles.Item]) {
        let name = source.standardizedFileURL.lastPathComponent.precomposedStringWithCanonicalMapping
        let attrs = try? FileManager.default.attributesOfItem(atPath: source.path)
        let type = attrs?[.type] as? FileAttributeType
        switch kind {
        case .export:
            guard type == .typeRegular, let size = (attrs?[.size] as? NSNumber)?.int64Value else {
                throw LinkClientError.io("\(name) is not a file")
            }
            let sha: String
            do { sha = try FileHash.sha256(of: source) } catch { throw LinkClientError.io("cannot read \(name)") }
            return (name, [ProjectFiles.Item(entry: FileEntry(path: name, bytes: size, sha256: sha), url: source)])
        case .project:
            guard type == .typeDirectory else { throw LinkClientError.io("\(name) is not a folder") }
            let items: [ProjectFiles.Item]
            do { items = try ProjectFiles.scan(source) } catch { throw LinkClientError.io("cannot read \(name)") }
            let order = LinkPath.transferOrder(items.map(\.entry)).map(\.path)
            let byPath = Dictionary(uniqueKeysWithValues: items.map { ($0.entry.path, $0) })
            return (name, order.compactMap { byPath[$0] })
        default:
            throw LinkClientError.protocolViolation("unknown kind \(kind)")
        }
    }
}
