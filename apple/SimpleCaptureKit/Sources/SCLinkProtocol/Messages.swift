import Foundation

/// One JSON message type of the device link (G.5). `t` is its wire name.
public protocol LinkPayload: Codable, Equatable, Sendable {
    static var t: String { get }
}

public struct Hello: LinkPayload {
    public static let t = "hello"
    public var id: Int64
    public var proto: [Int]
    /// `mac`, `phone` or `peer` (ADR-076); G.5 clients always send `mac`.
    public var role: String
    public var app: String
    /// Who the client is (ADR-076); absent from G.5 clients.
    public var deviceID: String?
    public var deviceName: String?
    public var model: String?
    /// ADR-091: the pair key this connection was made with, and proof of it bound to this TLS
    /// session; absent from connections made with the server's link key.
    public var keyID: String?
    public var keyProof: Data?

    enum CodingKeys: String, CodingKey {
        case id, proto, role, app, model
        case deviceID = "device_id"
        case deviceName = "device_name"
        case keyID = "key_id"
        case keyProof = "key_proof"
    }

    public init(
        id: Int64, proto: [Int] = [LinkConstants.protocolVersion], role: String = LinkConstants.roleMac, app: String,
        deviceID: String? = nil, deviceName: String? = nil, model: String? = nil, keyID: String? = nil, keyProof: Data? = nil
    ) {
        self.id = id
        self.proto = proto
        self.role = role
        self.app = app
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.keyID = keyID
        self.keyProof = keyProof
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
    /// `mac`, `phone` or `peer` (ADR-076); absent from G.5 servers, which are phones.
    public var role: String?

    enum CodingKeys: String, CodingKey {
        case re, proto, model, app, features, role
        case deviceID = "device_id"
        case deviceName = "device_name"
        case maxChunk = "max_chunk"
    }

    public init(
        re: Int64, proto: Int = LinkConstants.protocolVersion, deviceID: String, deviceName: String,
        model: String, app: String, maxChunk: Int = FrameLimits.defaultMaxChunk, features: [String] = [], role: String? = nil
    ) {
        self.re = re
        self.proto = proto
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.app = app
        self.maxChunk = maxChunk
        self.features = features
        self.role = role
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

/// When a project was last changed (Rust `sc_core::edited::Edit`, ADR-114).
public struct ProjectEdit: Codable, Equatable, Sendable {
    /// Unix milliseconds.
    public var at: Int64
    /// `at` of the copy this one was made from.
    public var base: Int64?

    public init(at: Int64, base: Int64? = nil) {
        self.at = at
        self.base = base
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
    /// Absent when a version that doesn't know it saved the project last, or sent this.
    public var edited: ProjectEdit?

    enum CodingKeys: String, CodingKey {
        case id, name, title, bytes, rev, state, poster, edited
        case createdAt = "created_at"
        case durationNs = "duration_ns"
    }

    public init(
        id: String, name: String, title: String, createdAt: String, durationNs: Int64, bytes: Int64,
        rev: String?, state: ProjectState, poster: PosterInfo?, edited: ProjectEdit? = nil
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
        self.edited = edited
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
        try c.encodeIfPresent(edited, forKey: .edited)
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

/// `ping{t1?}`. With `t1` (feature `clock`, ADR-086) it is a timed ping: the client's host time
/// (`HostClock`) as it sent it.
public struct Ping: LinkPayload {
    public static let t = "ping"
    public var id: Int64
    public var t1: Int64?
    public init(id: Int64, t1: Int64? = nil) {
        self.id = id
        self.t1 = t1
    }
}

/// `pong{t1?, t2?, t3?}`. A server of this build answers a ping with `t1` by echoing it, with
/// `t2` its host time right after the ping arrived and `t3` right before the answer went; an
/// older one leaves all three out.
public struct Pong: LinkPayload {
    public static let t = "pong"
    public var re: Int64
    public var t1: Int64?
    public var t2: Int64?
    public var t3: Int64?
    public init(re: Int64, t1: Int64? = nil, t2: Int64? = nil, t3: Int64? = nil) {
        self.re = re
        self.t1 = t1
        self.t2 = t2
        self.t3 = t3
    }
}

/// G.5 `pair{mac_id,mac_name}`. ADR-076 adds who the client is and `epk`, its ephemeral X25519
/// public key; with `epk` the server answers with its link key sealed, never in the clear.
public struct PairRequest: LinkPayload {
    public static let t = "pair"
    public var id: Int64
    /// The first eight hex digits of the client's device id.
    public var macID: String
    public var macName: String
    public var deviceID: String?
    public var deviceName: String?
    public var model: String?
    public var role: String?
    /// 32 bytes, standard base64 on the wire.
    public var epk: Data?
    /// ADR-091: what the client can do in this pairing; `pair_keys` asks for a key for this pair
    /// alone instead of exchanging link keys.
    public var features: [String]?

    enum CodingKeys: String, CodingKey {
        case id, model, role, epk, features
        case macID = "mac_id"
        case macName = "mac_name"
        case deviceID = "device_id"
        case deviceName = "device_name"
    }

    public init(
        id: Int64, macID: String, macName: String, deviceID: String? = nil, deviceName: String? = nil, model: String? = nil,
        role: String? = nil, epk: Data? = nil, features: [String]? = nil
    ) {
        self.id = id
        self.macID = macID
        self.macName = macName
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.role = role
        self.epk = epk
        self.features = features
    }
}

/// G.5 sends `key` in the clear (protected by the 32-byte QR secret). When `pair` carried `epk`
/// (ADR-076) the server sends `epk` (its ephemeral X25519 public key), `sealed` (its link key,
/// AES-GCM under the derived key) and `confirm` (an HMAC proving it derived the same key), and
/// no `key`.
public struct PairOK: LinkPayload {
    public static let t = "pair_ok"
    public var re: Int64
    public var deviceID: String
    public var deviceName: String
    public var model: String
    /// The server's 32-byte link key, standard base64 on the wire (G.5 only).
    public var key: Data?
    public var role: String?
    public var epk: Data?
    /// AES-GCM combined form: 12-byte nonce, ciphertext, 16-byte tag.
    public var sealed: Data?
    public var confirm: Data?
    /// ADR-091: the id of the key both sides derived for this pair (16 lowercase hex digits);
    /// with it, `sealed` and `key` are absent: no link key crosses.
    public var keyID: String?

    enum CodingKeys: String, CodingKey {
        case re, model, key, role, epk, sealed, confirm
        case deviceID = "device_id"
        case deviceName = "device_name"
        case keyID = "key_id"
    }

    public init(
        re: Int64, deviceID: String, deviceName: String, model: String, key: Data?, role: String? = nil, epk: Data? = nil,
        sealed: Data? = nil, confirm: Data? = nil, keyID: String? = nil
    ) {
        self.re = re
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.key = key
        self.role = role
        self.epk = epk
        self.sealed = sealed
        self.confirm = confirm
        self.keyID = keyID
    }
}

/// ADR-076: the client's link key, sealed like `pair_ok.sealed`, with its own confirmation, so
/// the server can connect back to the client later. Sent after a sealed `pair_ok`.
public struct PairKey: LinkPayload {
    public static let t = "pair_key"
    public var id: Int64
    public var sealed: Data
    public var confirm: Data

    public init(id: Int64, sealed: Data, confirm: Data) {
        self.id = id
        self.sealed = sealed
        self.confirm = confirm
    }
}

public struct PairKeyOK: LinkPayload {
    public static let t = "pair_key_ok"
    public var re: Int64
    public init(re: Int64) { self.re = re }
}

/// Sent by the Mac after it has saved the peer; no reply. After a `pair_ok` with `key_id`
/// (ADR-091) it carries the client's confirmation; the server records the client only when it
/// checks out.
public struct PairDone: LinkPayload {
    public static let t = "pair_done"
    public var confirm: Data?
    public init(confirm: Data? = nil) { self.confirm = confirm }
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
    /// Feature `send_back` (ADR-096): the id of the receiver's project this one was copied from
    /// and should take the place of.
    public var replaces: String?

    enum CodingKeys: String, CodingKey {
        case id, kind, name, files, replaces
        case totalBytes = "total_bytes"
    }

    public init(id: Int64, kind: PushKind, name: String, totalBytes: Int64, files: [FileEntry], replaces: String? = nil) {
        self.id = id
        self.kind = kind
        self.name = name
        self.totalBytes = totalBytes
        self.files = files
        self.replaces = replaces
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
    /// Feature `send_back` (ADR-096): the project took the original's place.
    public var replaced: Bool?
    /// With `replaced`: the project's `rev` now, for the sender's copy to be based on.
    public var rev: String?
    /// Why the original was kept and the project landed as a copy: `changed` or `gone`.
    public var kept: String?
    public init(re: Int64, name: String, already: Bool, replaced: Bool? = nil, rev: String? = nil, kept: String? = nil) {
        self.re = re
        self.name = name
        self.already = already
        self.replaced = replaced
        self.rev = rev
        self.kept = kept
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

/// Every message of protocol version 1 (the G.5 table, the ADR-074 features, ADR-076 pairing, the ADR-085 remote, the ADR-086 capture and the ADR-088 preview), plus `unknown`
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
    case pairKey(PairKey)
    case pairKeyOK(PairKeyOK)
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
    case remoteState(RemoteStateRequest)
    case remoteStateOK(RemoteStateOK)
    case remoteAction(RemoteActionRequest)
    case remoteActionOK(RemoteActionOK)
    case remoteSources(RemoteSourcesRequest)
    case remoteSourcesOK(RemoteSourcesOK)
    case capHello(CapHelloRequest)
    case capHelloOK(CapHelloOK)
    case capArm(CapArmRequest)
    case capArmOK(CapArmOK)
    case capSync(CapSyncRequest)
    case capOK(CapOK)
    case capStart(CapStartRequest)
    case capPause(CapPauseRequest)
    case capResume(CapResumeRequest)
    case capStop(CapStopRequest)
    case capStopOK(CapStopOK)
    case capCancel(CapCancelRequest)
    case capStatus(CapStatusRequest)
    case capStatusOK(CapStatusOK)
    case capList(CapListRequest)
    case capListOK(CapListOK)
    case capPreview(CapPreviewRequest)
    case capPreviewOK(CapPreviewOK)
    case unknown(t: String, id: Int64?)

    public static let allTypes: [String] = [
        Hello.t, HelloOK.t, ListRequest.t, ListOK.t, ManifestRequest.t, ManifestOK.t, GetRequest.t,
        GetOK.t, GetEnd.t, DoneRequest.t, DoneOK.t, Ping.t, Pong.t, PairRequest.t, PairOK.t,
        PairDone.t, Bye.t, ErrorMessage.t, ExportsRequest.t, ExportsOK.t, GetExportRequest.t, PutBegin.t, PutBeginOK.t,
        PutRequest.t, PutOK.t, PutEnd.t, PutEndOK.t, PutCommit.t, PutCommitOK.t, PutCancel.t, PutCancelOK.t, PairKey.t, PairKeyOK.t,
        RemoteStateRequest.t, RemoteStateOK.t, RemoteActionRequest.t, RemoteActionOK.t, RemoteSourcesRequest.t, RemoteSourcesOK.t,
        CapHelloRequest.t, CapHelloOK.t, CapArmRequest.t, CapArmOK.t, CapSyncRequest.t, CapOK.t, CapStartRequest.t, CapPauseRequest.t,
        CapResumeRequest.t, CapStopRequest.t, CapStopOK.t, CapCancelRequest.t, CapStatusRequest.t, CapStatusOK.t, CapListRequest.t, CapListOK.t,
        CapPreviewRequest.t, CapPreviewOK.t,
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
        case .pairKey: PairKey.t
        case .pairKeyOK: PairKeyOK.t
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
        case .remoteState: RemoteStateRequest.t
        case .remoteStateOK: RemoteStateOK.t
        case .remoteAction: RemoteActionRequest.t
        case .remoteActionOK: RemoteActionOK.t
        case .remoteSources: RemoteSourcesRequest.t
        case .remoteSourcesOK: RemoteSourcesOK.t
        case .capHello: CapHelloRequest.t
        case .capHelloOK: CapHelloOK.t
        case .capArm: CapArmRequest.t
        case .capArmOK: CapArmOK.t
        case .capSync: CapSyncRequest.t
        case .capOK: CapOK.t
        case .capStart: CapStartRequest.t
        case .capPause: CapPauseRequest.t
        case .capResume: CapResumeRequest.t
        case .capStop: CapStopRequest.t
        case .capStopOK: CapStopOK.t
        case .capCancel: CapCancelRequest.t
        case .capStatus: CapStatusRequest.t
        case .capStatusOK: CapStatusOK.t
        case .capList: CapListRequest.t
        case .capListOK: CapListOK.t
        case .capPreview: CapPreviewRequest.t
        case .capPreviewOK: CapPreviewOK.t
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
        case .pairKey(let m): m.id
        case .exports(let m): m.id
        case .getExport(let m): m.id
        case .putBegin(let m): m.id
        case .put(let m): m.id
        case .putEnd(let m): m.id
        case .putCommit(let m): m.id
        case .putCancel(let m): m.id
        case .remoteState(let m): m.id
        case .remoteAction(let m): m.id
        case .remoteSources(let m): m.id
        case .capHello(let m): m.id
        case .capArm(let m): m.id
        case .capSync(let m): m.id
        case .capStart(let m): m.id
        case .capPause(let m): m.id
        case .capResume(let m): m.id
        case .capStop(let m): m.id
        case .capCancel(let m): m.id
        case .capStatus(let m): m.id
        case .capList(let m): m.id
        case .capPreview(let m): m.id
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
        case .pairKeyOK(let m): m.re
        case .error(let m): m.re
        case .exportsOK(let m): m.re
        case .putBeginOK(let m): m.re
        case .putOK(let m): m.re
        case .putEndOK(let m): m.re
        case .putCommitOK(let m): m.re
        case .putCancelOK(let m): m.re
        case .remoteStateOK(let m): m.re
        case .remoteActionOK(let m): m.re
        case .remoteSourcesOK(let m): m.re
        case .capHelloOK(let m): m.re
        case .capArmOK(let m): m.re
        case .capOK(let m): m.re
        case .capStopOK(let m): m.re
        case .capStatusOK(let m): m.re
        case .capListOK(let m): m.re
        case .capPreviewOK(let m): m.re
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
        case .pairKey(let m): try Self.encode(m)
        case .pairKeyOK(let m): try Self.encode(m)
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
        case .remoteState(let m): try Self.encode(m)
        case .remoteStateOK(let m): try Self.encode(m)
        case .remoteAction(let m): try Self.encode(m)
        case .remoteActionOK(let m): try Self.encode(m)
        case .remoteSources(let m): try Self.encode(m)
        case .remoteSourcesOK(let m): try Self.encode(m)
        case .capHello(let m): try Self.encode(m)
        case .capHelloOK(let m): try Self.encode(m)
        case .capArm(let m): try Self.encode(m)
        case .capArmOK(let m): try Self.encode(m)
        case .capSync(let m): try Self.encode(m)
        case .capOK(let m): try Self.encode(m)
        case .capStart(let m): try Self.encode(m)
        case .capPause(let m): try Self.encode(m)
        case .capResume(let m): try Self.encode(m)
        case .capStop(let m): try Self.encode(m)
        case .capStopOK(let m): try Self.encode(m)
        case .capCancel(let m): try Self.encode(m)
        case .capStatus(let m): try Self.encode(m)
        case .capStatusOK(let m): try Self.encode(m)
        case .capList(let m): try Self.encode(m)
        case .capListOK(let m): try Self.encode(m)
        case .capPreview(let m): try Self.encode(m)
        case .capPreviewOK(let m): try Self.encode(m)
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
            case PairKey.t: return .pairKey(try payload(data))
            case PairKeyOK.t: return .pairKeyOK(try payload(data))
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
            case RemoteStateRequest.t: return .remoteState(try payload(data))
            case RemoteStateOK.t: return .remoteStateOK(try payload(data))
            case RemoteActionRequest.t: return .remoteAction(try payload(data))
            case RemoteActionOK.t: return .remoteActionOK(try payload(data))
            case RemoteSourcesRequest.t: return .remoteSources(try payload(data))
            case RemoteSourcesOK.t: return .remoteSourcesOK(try payload(data))
            case CapHelloRequest.t: return .capHello(try payload(data))
            case CapHelloOK.t: return .capHelloOK(try payload(data))
            case CapArmRequest.t: return .capArm(try payload(data))
            case CapArmOK.t: return .capArmOK(try payload(data))
            case CapSyncRequest.t: return .capSync(try payload(data))
            case CapOK.t: return .capOK(try payload(data))
            case CapStartRequest.t: return .capStart(try payload(data))
            case CapPauseRequest.t: return .capPause(try payload(data))
            case CapResumeRequest.t: return .capResume(try payload(data))
            case CapStopRequest.t: return .capStop(try payload(data))
            case CapStopOK.t: return .capStopOK(try payload(data))
            case CapCancelRequest.t: return .capCancel(try payload(data))
            case CapStatusRequest.t: return .capStatus(try payload(data))
            case CapStatusOK.t: return .capStatusOK(try payload(data))
            case CapListRequest.t: return .capList(try payload(data))
            case CapListOK.t: return .capListOK(try payload(data))
            case CapPreviewRequest.t: return .capPreview(try payload(data))
            case CapPreviewOK.t: return .capPreviewOK(try payload(data))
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
