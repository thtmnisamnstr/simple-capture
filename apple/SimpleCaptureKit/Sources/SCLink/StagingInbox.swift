import CryptoKit
import Foundation
import SCLinkProtocol

/// The phone's staging area for pushes (feature `push`, ADR-074). Each push gets
/// `<root>/<token>/`, holding `state.json` (what `put_begin` announced and which files are
/// verified) and `data/` (the project's files at their paths, or the one export file). It lives
/// on disk, so a push resumes on a new connection and after the app restarts.
public actor StagingInbox {
    public let root: URL
    /// SHA-256 worked out while each file's last `put` wrote it (ADR-091), by `<token>/<path>`, so
    /// `put_end` need not read the file again.
    private var streamedHashes: [String: (size: Int64, sha256: String)] = [:]
    /// Bytes read back from disk to hash them (tests show what streaming saves).
    private(set) var bytesHashedFromDisk: Int64 = 0
    private let resumeHashLimit: Int64

    struct State: Codable, Equatable {
        var v = 1
        var kind: PushKind
        var name: String
        var files: [FileEntry]
        var verified: [String]
        var replaces: String?
    }

    /// Resuming a file with more than `resumeHashLimit` bytes staged leaves hashing it to
    /// `finish`: the sender waits 30 s for `put_ok`, but 300 s for `put_end`.
    public init(root: URL, resumeHashLimit: Int64 = 2 << 30) {
        self.root = root.standardizedFileURL
        self.resumeHashLimit = resumeHashLimit
    }

    /// The same for the same (kind, name, files), whatever order the files come in: 32 lowercase
    /// hex digits.
    public static func token(kind: PushKind, name: String, files: [FileEntry]) -> String {
        let text = "sc-put-1\0\(kind.rawValue)\0\(name)\0\(Rev.compute(files))"
        return String(Hex.encode(SHA256.hash(data: Data(text.utf8))).prefix(32))
    }

    /// Checks a `put_begin` against the G.5 path rules and ADR-074: a known kind; an export is one
    /// video or GIF file whose path is its name; a project is a `.sc` folder name with
    /// `project.json` and only paths the link sends; no duplicate paths; sizes add up.
    public static func validate(kind: PushKind, name: String, totalBytes: Int64, files: [FileEntry]) throws(ReceiverError) {
        func bad(_ why: String) -> ReceiverError { .badRequest(why) }
        guard LinkPath.isValidName(name) else { throw bad("bad name") }
        guard !files.isEmpty else { throw bad("no files") }
        for f in files {
            guard LinkPath.isValid(f.path), LinkPath.isSent(f.path) else { throw bad("bad path \(f.path)") }
            guard f.bytes >= 0, Hex.isLowerHex(f.sha256, count: 64) else { throw bad("bad entry \(f.path)") }
        }
        guard Set(files.map(\.path)).count == files.count else { throw bad("duplicate paths") }
        let (sum, overflow) = files.reduce((Int64(0), false)) { acc, f in
            let r = acc.0.addingReportingOverflow(f.bytes)
            return (r.partialValue, acc.1 || r.overflow)
        }
        guard !overflow, sum == totalBytes else { throw bad("total_bytes does not match the files") }
        switch kind {
        case .export:
            guard files.count == 1, files[0].path == name else { throw bad("an export is one file named like the export") }
            guard ExportKind.of(fileName: name) != nil else { throw bad("an export is an mp4, mov, m4v or gif file") }
        case .project:
            guard name.hasSuffix(".sc"), name.count > 3 else { throw bad("a project folder name ends in .sc") }
            guard files.contains(where: { $0.path == LinkPath.projectFile }) else { throw bad("no project.json") }
        default:
            throw bad("unknown kind \(kind)")
        }
    }

    /// Starts or resumes a push. Returns its token and, for every file, the bytes already staged:
    /// a verified file reports its full size, a partial file its length. A file found complete
    /// but not yet verified (the connection dropped before `put_end`) is hashed now.
    ///
    /// `replaces` is the project this one is sent back to replace (ADR-096), and `local` the files
    /// this device already has: one with the same path, size and SHA-256 is cloned instead of sent.
    public func begin(
        kind: PushKind, name: String, totalBytes: Int64, files: [FileEntry], replaces: String? = nil, local: [FileEntry: URL] = [:]
    ) throws -> (token: String, have: [PutHave]) {
        try Self.validate(kind: kind, name: name, totalBytes: totalBytes, files: files)
        let token = Self.token(kind: kind, name: name, files: files)
        let dir = root.appendingPathComponent(token)
        let fm = FileManager.default
        var state = State(kind: kind, name: name, files: files, verified: [], replaces: replaces)
        if let old = try? JSONDecoder().decode(State.self, from: Data(contentsOf: dir.appendingPathComponent("state.json"))),
            old.kind == kind, old.name == name, Set(old.files.map(\.path)) == Set(files.map(\.path)),
            Rev.compute(old.files) == Rev.compute(files)
        {
            state.verified = old.verified
        } else {
            try? fm.removeItem(at: dir)
        }
        do {
            try fm.createDirectory(at: dir.appendingPathComponent("data"), withIntermediateDirectories: true)
        } catch {
            throw ReceiverError.io("cannot create the staging folder")
        }
        var have: [PutHave] = []
        var verified: [String] = []
        for f in files {
            let url = dataURL(token: token, path: f.path)
            var size = Self.size(url)
            if let s = size, s > f.bytes {
                try? fm.removeItem(at: url)
                size = nil
            }
            if (size ?? 0) < f.bytes, let source = local[f] {
                try? fm.removeItem(at: url)
                try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                try? fm.copyItem(at: source, to: url)
                size = Self.size(url)
            }
            if size == nil, f.bytes == 0 {
                try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                fm.createFile(atPath: url.path, contents: nil)
                size = 0
            }
            if size == f.bytes {
                if !state.verified.contains(f.path) { bytesHashedFromDisk += f.bytes }
                if state.verified.contains(f.path) || (try? FileHash.sha256(of: url)) == f.sha256 {
                    verified.append(f.path)
                } else {
                    try? fm.removeItem(at: url)
                    size = nil
                }
            }
            have.append(PutHave(path: f.path, bytes: size ?? 0))
        }
        state.verified = verified
        try write(state, token: token)
        return (token, have)
    }

    /// What a push still needs room for: not what an earlier try staged, nor what `begin` clones.
    public func missingBytes(kind: PushKind, name: String, files: [FileEntry], local: [FileEntry: URL] = [:]) -> Int64 {
        let token = Self.token(kind: kind, name: name, files: files)
        return files.reduce(0) { sum, f in
            let have = local[f] != nil ? f.bytes : min(Self.size(dataURL(token: token, path: f.path)) ?? 0, f.bytes)
            return sum + f.bytes - have
        }
    }

    /// Opens a staged file for writing at `offset` (cutting anything after it) and returns it with
    /// the file's full size from `put_begin`. The writer hashes what it writes; when resuming, the
    /// bytes already staged are hashed once first (ADR-091).
    public func openForWrite(token: String, path: String, offset: Int64) throws -> (writer: StagedFileWriter, bytes: Int64) {
        var state = try load(token)
        guard let entry = state.files.first(where: { $0.path == path }) else { throw ProviderError.notFound }
        let url = dataURL(token: token, path: path)
        let have = Self.size(url) ?? 0
        guard offset >= 0, offset <= have, offset <= entry.bytes else { throw ReceiverError.badRequest("bad offset") }
        if state.verified.contains(path) {
            state.verified.removeAll { $0 == path }
            try write(state, token: token)
        }
        streamedHashes[token + "/" + path] = nil
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            if !FileManager.default.fileExists(atPath: url.path) { FileManager.default.createFile(atPath: url.path, contents: nil) }
            let handle = try FileHandle(forWritingTo: url)
            try handle.truncate(atOffset: UInt64(offset))
            try handle.seek(toOffset: UInt64(offset))
            guard offset <= resumeHashLimit else { return (StagedFileWriter(handle, hash: nil), entry.bytes) }
            var hash = SHA256()
            if offset > 0 {
                try FileHash.update(&hash, with: url, upTo: offset)
                bytesHashedFromDisk += offset
            }
            return (StagedFileWriter(handle, hash: hash), entry.bytes)
        } catch {
            throw ReceiverError.io("cannot write \(path)")
        }
    }

    /// A `put` wrote the last byte of `path`: `sha256` is the whole file's, hashed as it was
    /// written, and `put_end` checks it instead of reading the file again. Nil when it isn't known.
    public func streamed(token: String, path: String, size: Int64, sha256: String?) {
        streamedHashes[token + "/" + path] = sha256.map { (size, $0) }
    }

    /// Checks the complete staged file against `put_begin`'s hash: the hash its last `put`
    /// worked out while writing, or (after a restart, or without a `put` on this run) the file
    /// read again. True and marked verified when it matches; otherwise the file is deleted and
    /// the answer is false.
    public func finish(token: String, path: String) throws -> Bool {
        var state = try load(token)
        guard let entry = state.files.first(where: { $0.path == path }) else { throw ProviderError.notFound }
        let url = dataURL(token: token, path: path)
        let streamed = streamedHashes.removeValue(forKey: token + "/" + path)
        let size = Self.size(url)
        let sha: String?
        if let streamed, streamed.size == entry.bytes, size == entry.bytes {
            sha = streamed.sha256
        } else if size == entry.bytes {
            sha = try? FileHash.sha256(of: url)
            bytesHashedFromDisk += entry.bytes
        } else {
            sha = nil
        }
        guard size == entry.bytes, sha == entry.sha256 else {
            try? FileManager.default.removeItem(at: url)
            return false
        }
        if !state.verified.contains(path) {
            state.verified.append(path)
            try write(state, token: token)
        }
        return true
    }

    /// What to land once every file is verified; throws `notReady` otherwise. `staged` is the
    /// project folder or the export file, `rev` that of the verified files.
    public func ready(token: String) throws -> (kind: PushKind, name: String, staged: URL, replaces: String?, rev: String) {
        let state = try load(token)
        for f in state.files {
            guard state.verified.contains(f.path), Self.size(dataURL(token: token, path: f.path)) == f.bytes else {
                throw ProviderError.notReady
            }
        }
        let data = root.appendingPathComponent(token).appendingPathComponent("data")
        let staged = state.kind == .export ? data.appendingPathComponent(state.name) : data
        return (state.kind, state.name, staged, state.replaces, Rev.compute(state.files))
    }

    /// Deletes a push's staging folder; an unknown token is not an error.
    public func remove(token: String) throws {
        guard Hex.isLowerHex(token, count: 32) else { throw ReceiverError.badRequest("bad token") }
        streamedHashes = streamedHashes.filter { !$0.key.hasPrefix(token + "/") }
        try? FileManager.default.removeItem(at: root.appendingPathComponent(token))
    }

    // MARK: - Internals

    private func dataURL(token: String, path: String) -> URL {
        root.appendingPathComponent(token).appendingPathComponent("data").appendingPathComponent(path)
    }

    private func load(_ token: String) throws -> State {
        guard Hex.isLowerHex(token, count: 32) else { throw ReceiverError.badRequest("bad token") }
        let url = root.appendingPathComponent(token).appendingPathComponent("state.json")
        guard let data = try? Data(contentsOf: url) else { throw ProviderError.notFound }
        guard let state = try? JSONDecoder().decode(State.self, from: data) else { throw ReceiverError.io("damaged staging state") }
        return state
    }

    private func write(_ state: State, token: String) throws {
        do {
            try JSONEncoder().encode(state).write(to: root.appendingPathComponent(token).appendingPathComponent("state.json"), options: .atomic)
        } catch {
            throw ReceiverError.io("cannot write the staging state")
        }
    }

    private static func size(_ url: URL) -> Int64? {
        guard let a = try? FileManager.default.attributesOfItem(atPath: url.path), a[.type] as? FileAttributeType == .typeRegular
        else { return nil }
        return (a[.size] as? NSNumber)?.int64Value
    }
}

/// Appends to one staged file, hashing the file as it goes (the bytes before the first write
/// were hashed when it was opened).
public final class StagedFileWriter: @unchecked Sendable {
    private let handle: FileHandle
    private var hash: SHA256?
    private let lock = NSLock()

    init(_ handle: FileHandle, hash: SHA256?) {
        self.handle = handle
        self.hash = hash
    }

    public func write(_ data: Data) throws {
        try lock.withLock {
            try handle.write(contentsOf: data)
            hash?.update(data: data)
        }
    }

    /// Lowercase hex SHA-256 of the whole file as written so far, nil when it resumed a file
    /// without hashing what was there.
    public func digest() -> String? {
        lock.withLock { hash.map { Hex.encode($0.finalize()) } }
    }

    public func close() {
        lock.withLock {
            try? handle.synchronize()
            try? handle.close()
        }
    }
}
