import Foundation
import SCLinkProtocol

/// Progress of a pull: bytes on disk out of the manifest's `total_bytes`.
public struct PullProgress: Equatable, Sendable {
    public var doneBytes: Int64
    public var totalBytes: Int64
}

/// `.part/.manifest.json` (G.5 landing step 2): the `rev` being pulled and the files already
/// verified.
struct PartState: Codable, Equatable {
    var v = 1
    var rev: String
    var verified: [String]

    static let fileName = ".manifest.json"
}

extension LinkClient {
    /// Pulls a whole project into `partDir` (`<Library>/.sc-incoming/<id>.part/`), following G.5
    /// landing steps 1 to 4: checks free space, skips verified files, resumes a partial file at
    /// its length, retries a file whose hash does not match once from offset 0, and on a
    /// different `rev` or a `changed` error clears the folder and starts again once. Returns the
    /// manifest the folder now matches. Landing it into the Library is the caller's job.
    public func pull(
        project: String, into partDir: URL, progress: (@Sendable (PullProgress) -> Void)? = nil
    ) async throws -> ManifestOK {
        var restarted = false
        while true {
            do {
                return try await pullOnce(project: project, into: partDir, progress: progress)
            } catch LinkClientError.remote(.changed, let message) {
                if restarted { throw LinkClientError.remote(.changed, message) }
                restarted = true
                try? FileManager.default.removeItem(at: partDir)
            }
        }
    }

    private func pullOnce(project: String, into partDir: URL, progress: (@Sendable (PullProgress) -> Void)?) async throws
        -> ManifestOK
    {
        let fm = FileManager.default
        let m = try await manifest(project: project)
        guard m.project == project else { throw LinkClientError.protocolViolation("manifest for \(m.project)") }
        for f in m.files {
            do { try LinkPath.validate(f.path) } catch { throw LinkClientError.badPath(f.path) }
            guard f.bytes >= 0, Hex.isLowerHex(f.sha256, count: 64) else {
                throw LinkClientError.protocolViolation("bad manifest entry \(f.path)")
            }
        }
        var sum: Int64 = 0
        for f in m.files {
            let (next, overflow) = sum.addingReportingOverflow(f.bytes)
            guard !overflow else { throw LinkClientError.protocolViolation("the sizes in the manifest are out of range") }
            sum = next
        }
        let total = sum
        guard Set(m.files.map(\.path)).count == m.files.count else { throw LinkClientError.protocolViolation("duplicate paths") }
        guard Rev.compute(m.files) == m.rev else { throw LinkClientError.protocolViolation("rev does not match the files") }

        let stateURL = partDir.appendingPathComponent(PartState.fileName)
        var state = (try? JSONDecoder().decode(PartState.self, from: Data(contentsOf: stateURL)))
        if state?.rev != m.rev {
            try? fm.removeItem(at: partDir)
            state = nil
        }
        do {
            try fm.createDirectory(at: partDir, withIntermediateDirectories: true)
        } catch {
            throw LinkClientError.io("cannot create \(partDir.lastPathComponent)")
        }
        var st = state ?? PartState(rev: m.rev, verified: [])
        try Self.write(st, to: stateURL)

        let verified = Set(st.verified)
        var done: Int64 = 0
        for f in m.files where verified.contains(f.path) {
            done += Self.size(partDir.appendingPathComponent(f.path)) == f.bytes ? f.bytes : 0
        }
        let partial = m.files.filter { !verified.contains($0.path) }.reduce(Int64(0)) {
            $0 + min(Self.size(partDir.appendingPathComponent($1.path)) ?? 0, $1.bytes)
        }
        let needed = Self.withMargin(total - done - partial)
        if let free = Self.freeSpace(partDir), free < needed {
            throw LinkClientError.insufficientSpace(needed: needed, available: free)
        }

        progress?(PullProgress(doneBytes: done, totalBytes: total))
        for f in m.files {
            let dest = partDir.appendingPathComponent(f.path)
            if st.verified.contains(f.path), Self.size(dest) == f.bytes { continue }
            st.verified.removeAll { $0 == f.path }
            do {
                try fm.createDirectory(at: dest.deletingLastPathComponent(), withIntermediateDirectories: true)
            } catch {
                throw LinkClientError.io("cannot create the folder for \(f.path)")
            }
            if let have = Self.size(dest), have > f.bytes { try? fm.removeItem(at: dest) }
            let base = done
            let report: @Sendable (Int64) -> Void = { n in progress?(PullProgress(doneBytes: base + n, totalBytes: total)) }
            do {
                try await get(project: project, rev: m.rev, path: f.path, to: dest, expectedSHA256: f.sha256, progress: report)
            } catch LinkClientError.shaMismatch {
                do {
                    try await get(project: project, rev: m.rev, path: f.path, to: dest, expectedSHA256: f.sha256, progress: report)
                } catch LinkClientError.shaMismatch(let path, let expected, let actual) {
                    throw LinkClientError.io("\(path) arrived damaged twice (expected \(expected), got \(actual))")
                }
            }
            done += f.bytes
            st.verified.append(f.path)
            try Self.write(st, to: stateURL)
        }
        return m
    }

    private static func write(_ state: PartState, to url: URL) throws {
        do {
            try JSONEncoder().encode(state).write(to: url, options: .atomic)
        } catch {
            throw LinkClientError.io("cannot write \(PartState.fileName)")
        }
    }

    private static func size(_ url: URL) -> Int64? {
        guard let n = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.size] as? NSNumber else { return nil }
        return n.int64Value
    }

    private static func freeSpace(_ url: URL) -> Int64? {
        let v = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey])
        if let n = v?.volumeAvailableCapacityForImportantUsage, n > 0 { return n }
        return v?.volumeAvailableCapacity.map(Int64.init)
    }
}
