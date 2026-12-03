import Foundation

/// One JSON message type of the device link (G.5). `t` is its wire name.
public protocol LinkPayload: Codable, Equatable, Sendable {
    static var t: String { get }
}

public struct Hello: LinkPayload {
    public static let t = "hello"
    public var id: Int64
    public var proto: [Int]
    public var role: String
    public var app: String

    public init(id: Int64, proto: [Int] = [LinkConstants.protocolVersion], role: String = LinkConstants.roleMac, app: String) {
        self.id = id
        self.proto = proto
        self.role = role
        self.app = app
    }
}

public struct HelloOK: LinkPayload {
    public static let t = "hello_ok"
    public var re: Int64
    public var proto: Int
    public var deviceID: String
    public var deviceName: String
    public var model: String
    public var app: String
    public var maxChunk: Int
    public var features: [String]

    enum CodingKeys: String, CodingKey {
        case re, proto, model, app, features
        case deviceID = "device_id"
        case deviceName = "device_name"
        case maxChunk = "max_chunk"
    }

    public init(
        re: Int64, proto: Int = LinkConstants.protocolVersion, deviceID: String, deviceName: String,
        model: String, app: String, maxChunk: Int = FrameLimits.defaultMaxChunk, features: [String] = []
    ) {
        self.re = re
        self.proto = proto
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.app = app
        self.maxChunk = maxChunk
        self.features = features
    }
}

public struct ListRequest: LinkPayload {
    public static let t = "list"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

public struct PosterInfo: Codable, Equatable, Sendable {
    public var bytes: Int64
    public var sha256: String
    public init(bytes: Int64, sha256: String) {
        self.bytes = bytes
        self.sha256 = sha256
    }
}

public struct ProjectSummary: Codable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var title: String
    public var createdAt: String
    public var durationNs: Int64
    public var bytes: Int64
    /// Null until the phone has hashed the project.
    public var rev: String?
    public var state: ProjectState
    public var poster: PosterInfo?

    enum CodingKeys: String, CodingKey {
        case id, name, title, bytes, rev, state, poster
        case createdAt = "created_at"
        case durationNs = "duration_ns"
    }

    public init(
        id: String, name: String, title: String, createdAt: String, durationNs: Int64, bytes: Int64,
        rev: String?, state: ProjectState, poster: PosterInfo?
    ) {
        self.id = id
        self.name = name
        self.title = title
        self.createdAt = createdAt
        self.durationNs = durationNs
        self.bytes = bytes
        self.rev = rev
        self.state = state
        self.poster = poster
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(title, forKey: .title)
        try c.encode(createdAt, forKey: .createdAt)
        try c.encode(durationNs, forKey: .durationNs)
        try c.encode(bytes, forKey: .bytes)
        try c.encode(rev, forKey: .rev)
        try c.encode(state, forKey: .state)
        try c.encode(poster, forKey: .poster)
    }
}

public struct ListOK: LinkPayload {
    public static let t = "list_ok"
    public var re: Int64
    public var projects: [ProjectSummary]
    public init(re: Int64, projects: [ProjectSummary]) {
        self.re = re
        self.projects = projects
    }
}

public struct ManifestRequest: LinkPayload {
    public static let t = "manifest"
    public var id: Int64
    public var project: String
    public init(id: Int64, project: String) {
        self.id = id
        self.project = project
    }
}

public struct ManifestOK: LinkPayload {
    public static let t = "manifest_ok"
    public var re: Int64
    public var project: String
    public var rev: String
    public var totalBytes: Int64
    public var files: [FileEntry]

    enum CodingKeys: String, CodingKey {
        case re, project, rev, files
        case totalBytes = "total_bytes"
    }

    public init(re: Int64, project: String, rev: String, totalBytes: Int64, files: [FileEntry]) {
        self.re = re
        self.project = project
        self.rev = rev
        self.totalBytes = totalBytes
        self.files = files
    }
}

public struct GetRequest: LinkPayload {
    public static let t = "get"
    public var id: Int64
    public var project: String
    public var rev: String
    public var path: String
    public var offset: Int64
    public init(id: Int64, project: String, rev: String, path: String, offset: Int64) {
        self.id = id
        self.project = project
        self.rev = rev
        self.path = path
        self.offset = offset
    }
}

public struct GetOK: LinkPayload {
    public static let t = "get_ok"
    public var re: Int64
    /// The whole file's size; data frames carry `bytes - offset`.
    public var bytes: Int64
    public var offset: Int64
    public init(re: Int64, bytes: Int64, offset: Int64) {
        self.re = re
        self.bytes = bytes
        self.offset = offset
    }
}

public struct GetEnd: LinkPayload {
    public static let t = "get_end"
    public var re: Int64
    /// SHA-256 of the whole file, lowercase hex.
    public var sha256: String
    public init(re: Int64, sha256: String) {
        self.re = re
        self.sha256 = sha256
    }
}

public struct DoneRequest: LinkPayload {
    public static let t = "done"
    public var id: Int64
    public var project: String
    public var rev: String
    public init(id: Int64, project: String, rev: String) {
        self.id = id
        self.project = project
        self.rev = rev
    }
}

public struct DoneOK: LinkPayload {
    public static let t = "done_ok"
    public var re: Int64
    public init(re: Int64) { self.re = re }
}

public struct Ping: LinkPayload {
    public static let t = "ping"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

public struct Pong: LinkPayload {
    public static let t = "pong"
    public var re: Int64
    public init(re: Int64) { self.re = re }
}

public struct PairRequest: LinkPayload {
    public static let t = "pair"
    public var id: Int64
    public var macID: String
    public var macName: String

    enum CodingKeys: String, CodingKey {
        case id
        case macID = "mac_id"
        case macName = "mac_name"
    }

    public init(id: Int64, macID: String, macName: String) {
        self.id = id
        self.macID = macID
        self.macName = macName
    }
}

public struct PairOK: LinkPayload {
    public static let t = "pair_ok"
    public var re: Int64
    public var deviceID: String
    public var deviceName: String
    public var model: String
    /// The phone's 32-byte link key, standard base64 on the wire.
    public var key: Data

    enum CodingKeys: String, CodingKey {
        case re, model, key
        case deviceID = "device_id"
        case deviceName = "device_name"
    }

    public init(re: Int64, deviceID: String, deviceName: String, model: String, key: Data) {
        self.re = re
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.key = key
    }
}

/// Sent by the Mac after it has saved the peer; no reply.
public struct PairDone: LinkPayload {
    public static let t = "pair_done"
    public init() {}
}

public struct Bye: LinkPayload {
    public static let t = "bye"
    public var reason: ByeReason
    public init(reason: ByeReason) { self.reason = reason }
}

public struct ErrorMessage: LinkPayload {
    public static let t = "error"
    public var re: Int64?
    public var code: LinkErrorCode
    public var message: String
    /// Only with `version_unsupported`.
    public var min: Int?
    public var max: Int?

    public init(re: Int64?, code: LinkErrorCode, message: String, min: Int? = nil, max: Int? = nil) {
        self.re = re
        self.code = code
        self.message = message
        self.min = min
        self.max = max
    }
}

// MARK: - Feature "exports" (ADR-074): the phone's exported videos

public struct ExportsRequest: LinkPayload {
    public static let t = "exports"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

public struct ExportSummary: Codable, Equatable, Sendable {
    /// The file name: one NFC path segment that does not start with a dot.
    public var id: String
    public var name: String
    public var bytes: Int64
    /// RFC 3339.
    public var createdAt: String
    public var kind: ExportKind

    enum CodingKeys: String, CodingKey {
        case id, name, bytes, kind
        case createdAt = "created_at"
    }

    public init(id: String, name: String, bytes: Int64, createdAt: String, kind: ExportKind) {
        self.id = id
        self.name = name
        self.bytes = bytes
        self.createdAt = createdAt
        self.kind = kind
    }
}

public struct ExportsOK: LinkPayload {
    public static let t = "exports_ok"
    public var re: Int64
    public var exports: [ExportSummary]
    public init(re: Int64, exports: [ExportSummary]) {
        self.re = re
        self.exports = exports
    }
}

/// Answered like `get`: `get_ok`, data frames, `get_end`.
public struct GetExportRequest: LinkPayload {
    public static let t = "get_export"
    public var id: Int64
    public var export: String
    public var offset: Int64
    public init(id: Int64, export: String, offset: Int64) {
        self.id = id
        self.export = export
        self.offset = offset
    }
}

// MARK: - Feature "push" (ADR-074): the Mac sends a project or an export to the phone

public struct PutBegin: LinkPayload {
    public static let t = "put_begin"
    public var id: Int64
    public var kind: PushKind
    /// The project folder name (`<...>.sc`) or the export's file name.
    public var name: String
    public var totalBytes: Int64
    public var files: [FileEntry]

    enum CodingKeys: String, CodingKey {
        case id, kind, name, files
        case totalBytes = "total_bytes"
    }

    public init(id: Int64, kind: PushKind, name: String, totalBytes: Int64, files: [FileEntry]) {
        self.id = id
        self.kind = kind
        self.name = name
        self.totalBytes = totalBytes
        self.files = files
    }
}

/// Bytes of one file already in the phone's staging area; a verified file reports its full size.
public struct PutHave: Codable, Equatable, Sendable {
    public var path: String
    public var bytes: Int64
    public init(path: String, bytes: Int64) {
        self.path = path
        self.bytes = bytes
    }
}

public struct PutBeginOK: LinkPayload {
    public static let t = "put_begin_ok"
    public var re: Int64
    /// The same for the same (kind, name, files), so a retry resumes.
    public var token: String
    public var have: [PutHave]
    public init(re: Int64, token: String, have: [PutHave]) {
        self.re = re
        self.token = token
        self.have = have
    }
}

/// After `put_ok` the Mac sends data frames totalling the file's `bytes − offset`.
public struct PutRequest: LinkPayload {
    public static let t = "put"
    public var id: Int64
    public var token: String
    public var path: String
    public var offset: Int64
    public init(id: Int64, token: String, path: String, offset: Int64) {
        self.id = id
        self.token = token
        self.path = path
        self.offset = offset
    }
}

public struct PutOK: LinkPayload {
    public static let t = "put_ok"
    public var re: Int64
    public init(re: Int64) { self.re = re }
}

public struct PutEnd: LinkPayload {
    public static let t = "put_end"
    public var id: Int64
    public var token: String
    public var path: String
    public init(id: Int64, token: String, path: String) {
        self.id = id
        self.token = token
        self.path = path
    }
}

public struct PutEndOK: LinkPayload {
    public static let t = "put_end_ok"
    public var re: Int64
    public init(re: Int64) { self.re = re }
}

public struct PutCommit: LinkPayload {
    public static let t = "put_commit"
    public var id: Int64
    public var token: String
    public init(id: Int64, token: String) {
        self.id = id
        self.token = token
    }
}

public struct PutCommitOK: LinkPayload {
    public static let t = "put_commit_ok"
    public var re: Int64
    /// What the item is called on the phone.
    public var name: String
    /// The phone already had identical content.
    public var already: Bool
    public init(re: Int64, name: String, already: Bool) {
        self.re = re
        self.name = name
        self.already = already
    }
}

public struct PutCancel: LinkPayload {
    public static let t = "put_cancel"
    public var id: Int64
    public var token: String
    public init(id: Int64, token: String) {
        self.id = id
        self.token = token
    }
}

public struct PutCancelOK: LinkPayload {
    public static let t = "put_cancel_ok"
    public var re: Int64
    public init(re: Int64) { self.re = re }
}

/// Every message of protocol version 1 (the G.5 table and the ADR-074 features), plus `unknown`
/// for a `t` this side does not know (the receiver answers it with `error unknown_type` and keeps
/// the connection).
public enum Message: Equatable, Sendable {
    case hello(Hello)
    case helloOK(HelloOK)
    case list(ListRequest)
    case listOK(ListOK)
    case manifest(ManifestRequest)
    case manifestOK(ManifestOK)
    case get(GetRequest)
    case getOK(GetOK)
    case getEnd(GetEnd)
    case done(DoneRequest)
    case doneOK(DoneOK)
    case ping(Ping)
    case pong(Pong)
    case pair(PairRequest)
    case pairOK(PairOK)
    case pairDone(PairDone)
    case bye(Bye)
    case error(ErrorMessage)
    case exports(ExportsRequest)
    case exportsOK(ExportsOK)
    case getExport(GetExportRequest)
    case putBegin(PutBegin)
    case putBeginOK(PutBeginOK)
    case put(PutRequest)
    case putOK(PutOK)
    case putEnd(PutEnd)
    case putEndOK(PutEndOK)
    case putCommit(PutCommit)
    case putCommitOK(PutCommitOK)
    case putCancel(PutCancel)
    case putCancelOK(PutCancelOK)
    case unknown(t: String, id: Int64?)

    public static let allTypes: [String] = [
        Hello.t, HelloOK.t, ListRequest.t, ListOK.t, ManifestRequest.t, ManifestOK.t, GetRequest.t,
        GetOK.t, GetEnd.t, DoneRequest.t, DoneOK.t, Ping.t, Pong.t, PairRequest.t, PairOK.t,
        PairDone.t, Bye.t, ErrorMessage.t, ExportsRequest.t, ExportsOK.t, GetExportRequest.t, PutBegin.t, PutBeginOK.t,
        PutRequest.t, PutOK.t, PutEnd.t, PutEndOK.t, PutCommit.t, PutCommitOK.t, PutCancel.t, PutCancelOK.t,
    ]

    public var t: String {
        switch self {
        case .hello: Hello.t
        case .helloOK: HelloOK.t
        case .list: ListRequest.t
        case .listOK: ListOK.t
        case .manifest: ManifestRequest.t
        case .manifestOK: ManifestOK.t
        case .get: GetRequest.t
        case .getOK: GetOK.t
        case .getEnd: GetEnd.t
        case .done: DoneRequest.t
        case .doneOK: DoneOK.t
        case .ping: Ping.t
        case .pong: Pong.t
        case .pair: PairRequest.t
        case .pairOK: PairOK.t
        case .pairDone: PairDone.t
        case .bye: Bye.t
        case .error: ErrorMessage.t
        case .exports: ExportsRequest.t
        case .exportsOK: ExportsOK.t
        case .getExport: GetExportRequest.t
        case .putBegin: PutBegin.t
        case .putBeginOK: PutBeginOK.t
        case .put: PutRequest.t
        case .putOK: PutOK.t
        case .putEnd: PutEnd.t
        case .putEndOK: PutEndOK.t
        case .putCommit: PutCommit.t
        case .putCommitOK: PutCommitOK.t
        case .putCancel: PutCancel.t
        case .putCancelOK: PutCancelOK.t
        case .unknown(let t, _): t
        }
    }

    /// The request id, for requests.
    public var id: Int64? {
        switch self {
        case .hello(let m): m.id
        case .list(let m): m.id
        case .manifest(let m): m.id
        case .get(let m): m.id
        case .done(let m): m.id
        case .ping(let m): m.id
        case .pair(let m): m.id
        case .exports(let m): m.id
        case .getExport(let m): m.id
        case .putBegin(let m): m.id
        case .put(let m): m.id
        case .putEnd(let m): m.id
        case .putCommit(let m): m.id
        case .putCancel(let m): m.id
        case .unknown(_, let id): id
        default: nil
        }
    }

    /// The request id this message answers, for replies.
    public var re: Int64? {
        switch self {
        case .helloOK(let m): m.re
        case .listOK(let m): m.re
        case .manifestOK(let m): m.re
        case .getOK(let m): m.re
        case .getEnd(let m): m.re
        case .doneOK(let m): m.re
        case .pong(let m): m.re
        case .pairOK(let m): m.re
        case .error(let m): m.re
        case .exportsOK(let m): m.re
        case .putBeginOK(let m): m.re
        case .putOK(let m): m.re
        case .putEndOK(let m): m.re
        case .putCommitOK(let m): m.re
        case .putCancelOK(let m): m.re
        default: nil
        }
    }

    /// One JSON object with sorted keys and unescaped slashes, so equal messages give equal bytes.
    public func encoded() throws -> Data {
        switch self {
        case .hello(let m): try Self.encode(m)
        case .helloOK(let m): try Self.encode(m)
        case .list(let m): try Self.encode(m)
        case .listOK(let m): try Self.encode(m)
        case .manifest(let m): try Self.encode(m)
        case .manifestOK(let m): try Self.encode(m)
        case .get(let m): try Self.encode(m)
        case .getOK(let m): try Self.encode(m)
        case .getEnd(let m): try Self.encode(m)
        case .done(let m): try Self.encode(m)
        case .doneOK(let m): try Self.encode(m)
        case .ping(let m): try Self.encode(m)
        case .pong(let m): try Self.encode(m)
        case .pair(let m): try Self.encode(m)
        case .pairOK(let m): try Self.encode(m)
        case .pairDone(let m): try Self.encode(m)
        case .bye(let m): try Self.encode(m)
        case .error(let m): try Self.encode(m)
        case .exports(let m): try Self.encode(m)
        case .exportsOK(let m): try Self.encode(m)
        case .getExport(let m): try Self.encode(m)
        case .putBegin(let m): try Self.encode(m)
        case .putBeginOK(let m): try Self.encode(m)
        case .put(let m): try Self.encode(m)
        case .putOK(let m): try Self.encode(m)
        case .putEnd(let m): try Self.encode(m)
        case .putEndOK(let m): try Self.encode(m)
        case .putCommit(let m): try Self.encode(m)
        case .putCommitOK(let m): try Self.encode(m)
        case .putCancel(let m): try Self.encode(m)
        case .putCancelOK(let m): try Self.encode(m)
        case .unknown(let t, let id): try Self.encode(Unknown(t: t, id: id))
        }
    }

    public static func decode(_ data: Data) throws(LinkProtocolError) -> Message {
        let head: Head
        do {
            head = try JSONDecoder().decode(Head.self, from: data)
        } catch {
            throw .badJSON(Self.describe(error))
        }
        do {
            switch head.t {
            case Hello.t: return .hello(try payload(data))
            case HelloOK.t: return .helloOK(try payload(data))
            case ListRequest.t: return .list(try payload(data))
            case ListOK.t: return .listOK(try payload(data))
            case ManifestRequest.t: return .manifest(try payload(data))
            case ManifestOK.t: return .manifestOK(try payload(data))
            case GetRequest.t: return .get(try payload(data))
            case GetOK.t: return .getOK(try payload(data))
            case GetEnd.t: return .getEnd(try payload(data))
            case DoneRequest.t: return .done(try payload(data))
            case DoneOK.t: return .doneOK(try payload(data))
            case Ping.t: return .ping(try payload(data))
            case Pong.t: return .pong(try payload(data))
            case PairRequest.t: return .pair(try payload(data))
            case PairOK.t: return .pairOK(try payload(data))
            case PairDone.t: return .pairDone(try payload(data))
            case Bye.t: return .bye(try payload(data))
            case ErrorMessage.t: return .error(try payload(data))
            case ExportsRequest.t: return .exports(try payload(data))
            case ExportsOK.t: return .exportsOK(try payload(data))
            case GetExportRequest.t: return .getExport(try payload(data))
            case PutBegin.t: return .putBegin(try payload(data))
            case PutBeginOK.t: return .putBeginOK(try payload(data))
            case PutRequest.t: return .put(try payload(data))
            case PutOK.t: return .putOK(try payload(data))
            case PutEnd.t: return .putEnd(try payload(data))
            case PutEndOK.t: return .putEndOK(try payload(data))
            case PutCommit.t: return .putCommit(try payload(data))
            case PutCommitOK.t: return .putCommitOK(try payload(data))
            case PutCancel.t: return .putCancel(try payload(data))
            case PutCancelOK.t: return .putCancelOK(try payload(data))
            default: return .unknown(t: head.t, id: head.id)
            }
        } catch {
            throw .badMessage(t: head.t, detail: Self.describe(error))
        }
    }

    private struct Head: Decodable {
        var t: String
        var id: Int64?
    }

    private struct Unknown: Encodable {
        var t: String
        var id: Int64?
    }

    private struct Tagged<P: LinkPayload>: Encodable {
        var payload: P

        enum Key: String, CodingKey { case t }

        func encode(to encoder: any Encoder) throws {
            try payload.encode(to: encoder)
            var c = encoder.container(keyedBy: Key.self)
            try c.encode(P.t, forKey: .t)
        }
    }

    private static func encode<P: LinkPayload>(_ p: P) throws -> Data {
        try encode(Tagged(payload: p))
    }

    private static func encode<E: Encodable>(_ value: E) throws -> Data {
        let e = JSONEncoder()
        e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return try e.encode(value)
    }

    private static func payload<P: LinkPayload>(_ data: Data) throws -> P {
        try JSONDecoder().decode(P.self, from: data)
    }

    private static func describe(_ error: any Error) -> String {
        switch error {
        case DecodingError.keyNotFound(let key, _): "missing \(key.stringValue)"
        case DecodingError.typeMismatch(_, let ctx), DecodingError.valueNotFound(_, let ctx):
            "bad \(ctx.codingPath.map(\.stringValue).joined(separator: "."))"
        case DecodingError.dataCorrupted(let ctx):
            "bad \(ctx.codingPath.map(\.stringValue).joined(separator: ".")): \(ctx.debugDescription)"
        default: "\(error)"
        }
    }
}
