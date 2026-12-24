import Foundation
import SCLinkProtocol

/// Where a pushed item ended up on the phone.
public struct LandResult: Equatable, Sendable {
    /// What it is called on the phone: the project folder name or the export's file name.
    public var name: String
    /// The phone already had identical content; nothing new was added.
    public var already: Bool
    /// ADR-096: it took the place of the project it was copied from, whose `rev` is now `rev`.
    public var replaced: Bool
    public var rev: String?
    /// ADR-096: why it landed as a copy although it was sent back: `changed` or `gone`.
    public var kept: String?

    public init(name: String, already: Bool, replaced: Bool = false, rev: String? = nil, kept: String? = nil) {
        self.name = name
        self.already = already
        self.replaced = replaced
        self.rev = rev
        self.kept = kept
    }
}

/// What a receiver or the staging area throws; the server answers with the matching code.
public enum ReceiverError: Error, Equatable, Sendable, CustomStringConvertible {
    case badRequest(String)
    case io(String)
    /// ADR-096: the project to replace is open or being recorded; what was sent stays staged.
    case inUse(String)

    var code: LinkErrorCode {
        switch self {
        case .badRequest: .badRequest
        case .inUse: .notReady
        case .io: .io
        }
    }

    /// The words the sender shows.
    public var description: String {
        switch self {
        case .badRequest(let why), .io(let why), .inUse(let why): why
        }
    }
}

/// Lands items the Mac pushed (feature `push`, ADR-074) once every file is staged and verified.
public protocol LinkReceiver: Sendable {
    /// Moves or copies the staged item into place. `staged` is the project folder (its files at
    /// their relative paths) for `project`, or the single file for `export`. Whatever is left at
    /// `staged` afterwards is deleted. Throw `ReceiverError` to refuse.
    func land(kind: PushKind, name: String, staged: URL) async throws -> LandResult
    /// The same, told who sent it (from its `hello`, ADR-076). The server calls this one; by
    /// default it calls `land(kind:name:staged:)`.
    func land(kind: PushKind, name: String, staged: URL, from sender: ConnectedPeer?) async throws -> LandResult
    /// ADR-096: this receiver can put a project in the place of the one it was copied from
    /// (feature `send_back`). False unless a receiver says otherwise.
    var replacesOriginals: Bool { get }
    /// Lands a project sent back to replace the project with id `replaces`.
    func land(back staged: URL, name: String, replaces: String, from sender: ConnectedPeer?) async throws -> LandResult
    /// Free space where pushed items land, or nil when unknown; `put_begin` refuses with
    /// `too_large` when `total_bytes × 1.1` does not fit.
    func freeBytes() -> Int64?
}

extension LinkReceiver {
    public func land(kind: PushKind, name: String, staged: URL, from sender: ConnectedPeer?) async throws -> LandResult {
        try await land(kind: kind, name: name, staged: staged)
    }

    public var replacesOriginals: Bool { false }

    public func land(back staged: URL, name: String, replaces: String, from sender: ConnectedPeer?) async throws -> LandResult {
        try await land(kind: .project, name: name, staged: staged, from: sender)
    }
}

/// Lands exports in `exports` and projects in `projects`, never overwriting: an item identical
/// to one already there (same name or a deduplicated " 2", " 3" … name) reports `already`;
/// otherwise the name is deduplicated. Projects keep their `project.json` as sent. The fixture's
/// receiver, and a reference for the phone app's own (which also gives a copy a fresh id).
public struct DirectoryLinkReceiver: LinkReceiver {
    public let projects: URL
    public let exports: URL

    public init(projects: URL, exports: URL) {
        self.projects = projects.standardizedFileURL
        self.exports = exports.standardizedFileURL
    }

    public func land(kind: PushKind, name: String, staged: URL) async throws -> LandResult {
        let folder: URL
        switch kind {
        case .project: folder = projects
        case .export: folder = exports
        default: throw ReceiverError.badRequest("unknown kind \(kind)")
        }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        } catch {
            throw ReceiverError.io("cannot create \(folder.lastPathComponent)")
        }
        let incoming = kind == .project ? try Self.contents(of: staged) : nil
        for n in 1...9999 {
            let candidate = Self.candidate(name, n)
            let dest = folder.appendingPathComponent(candidate)
            if !FileManager.default.fileExists(atPath: dest.path) {
                do {
                    try FileManager.default.moveItem(at: staged, to: dest)
                } catch {
                    throw ReceiverError.io("cannot move \(candidate) into place")
                }
                return LandResult(name: candidate, already: false)
            }
            if let incoming {
                if (try? Self.contents(of: dest)) == incoming { return LandResult(name: candidate, already: true) }
            } else if Self.sameFile(staged, dest) {
                return LandResult(name: candidate, already: true)
            }
        }
        throw ReceiverError.io("no free name for \(name)")
    }

    public func freeBytes() -> Int64? {
        var url = projects
        while !FileManager.default.fileExists(atPath: url.path), url.pathComponents.count > 1 { url.deleteLastPathComponent() }
        let v = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey])
        if let n = v?.volumeAvailableCapacityForImportantUsage, n > 0 { return n }
        return v?.volumeAvailableCapacity.map(Int64.init)
    }

    /// `name` for 1, then `stem 2.ext`, `stem 3.ext` and so on.
    static func candidate(_ name: String, _ n: Int) -> String {
        guard n > 1 else { return name }
        let dot = name.lastIndex(of: ".").flatMap { $0 == name.startIndex ? nil : $0 }
        let stem = dot.map { String(name[..<$0]) } ?? name
        let ext = dot.map { String(name[$0...]) } ?? ""
        return "\(stem) \(n)\(ext)"
    }

    static func sameFile(_ a: URL, _ b: URL) -> Bool {
        func size(_ u: URL) -> Int? {
            let v = try? u.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
            return v?.isRegularFile == true ? v?.fileSize : nil
        }
        guard let sa = size(a), sa == size(b) else { return false }
        return (try? FileHash.sha256(of: a)) == (try? FileHash.sha256(of: b))
    }

    /// The files the link would send from a project folder, with their hashes.
    static func contents(of folder: URL) throws -> [String: FileEntry] {
        Dictionary(uniqueKeysWithValues: try ProjectFiles.scan(folder).map { ($0.entry.path, $0.entry) })
    }
}

/// Lists the files the link sends from a project folder: regular files only (no symbolic links),
/// paths in NFC, without `.lock`, `thumbs/**` and dot segments (G.5).
enum ProjectFiles {
    struct Item {
        var entry: FileEntry
        var url: URL
    }

    /// The files the link sends from `folder`, hashed unless `hashing` is off (then `sha256` is
    /// empty, for a caller that hashes them its own way).
    static func scan(_ folder: URL, hashing: Bool = true) throws -> [Item] {
        let base = folder.standardizedFileURL.resolvingSymlinksInPath().path
        let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey]
        guard let walker = FileManager.default.enumerator(at: URL(fileURLWithPath: base), includingPropertiesForKeys: keys) else {
            throw ReceiverError.io("cannot read \(folder.lastPathComponent)")
        }
        var out: [Item] = []
        for case let url as URL in walker {
            let values = try url.resourceValues(forKeys: Set(keys))
            guard values.isRegularFile == true, values.isSymbolicLink != true else { continue }
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(base + "/") else { continue }
            let rel = String(full.dropFirst(base.count + 1)).precomposedStringWithCanonicalMapping
            guard LinkPath.isSent(rel), LinkPath.isValid(rel) else { continue }
            var sha = ""
            if hashing {
                do { sha = try FileHash.sha256(of: url) } catch { throw ReceiverError.io("cannot hash \(rel)") }
            }
            out.append(Item(entry: FileEntry(path: rel, bytes: Int64(values.fileSize ?? 0), sha256: sha), url: url))
        }
        return out
    }
}
