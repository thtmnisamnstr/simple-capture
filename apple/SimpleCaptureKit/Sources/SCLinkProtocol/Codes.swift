import Foundation

/// String values carried on the wire. Unknown values from a newer peer decode as-is.
public protocol WireString: RawRepresentable, Codable, Hashable, Sendable, CustomStringConvertible
where RawValue == String {
    init(rawValue: String)
}

extension WireString {
    public init(from decoder: any Decoder) throws {
        self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(rawValue)
    }

    public var description: String { rawValue }
}

/// `error{code}` values (G.5).
public struct LinkErrorCode: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let versionUnsupported = Self(rawValue: "version_unsupported")
    public static let badRequest = Self(rawValue: "bad_request")
    public static let unknownType = Self(rawValue: "unknown_type")
    public static let notFound = Self(rawValue: "not_found")
    public static let notReady = Self(rawValue: "not_ready")
    public static let changed = Self(rawValue: "changed")
    public static let busy = Self(rawValue: "busy")
    public static let io = Self(rawValue: "io")
    public static let tooLarge = Self(rawValue: "too_large")
    public static let canceled = Self(rawValue: "canceled")
    public static let `internal` = Self(rawValue: "internal")
    /// ADR-085: remote control is off on this Mac, or the device is not paired with it.
    public static let forbidden = Self(rawValue: "forbidden")
    /// ADR-085/086: not enough free space for what was asked.
    public static let noSpace = Self(rawValue: "no_space")

    public static let all: [LinkErrorCode] = [
        .versionUnsupported, .badRequest, .unknownType, .notFound, .notReady, .changed, .busy, .io,
        .tooLarge, .canceled, .internal, .forbidden, .noSpace,
    ]
}

/// `bye{reason}` values.
public struct ByeReason: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let done = Self(rawValue: "done")
    public static let background = Self(rawValue: "background")
    public static let user = Self(rawValue: "user")
}

/// `list_ok.projects[].state` values.
public struct ProjectState: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let ready = Self(rawValue: "ready")
    public static let recording = Self(rawValue: "recording")
    public static let busy = Self(rawValue: "busy")
}

/// `exports_ok.exports[].kind` values.
public struct ExportKind: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let video = Self(rawValue: "video")
    public static let gif = Self(rawValue: "gif")

    /// The kind a file extension means: mp4, mov and m4v are `video`, gif is `gif`; nil otherwise.
    public static func of(fileName: String) -> ExportKind? {
        guard let dot = fileName.lastIndex(of: "."), dot != fileName.startIndex else { return nil }
        switch fileName[fileName.index(after: dot)...].lowercased() {
        case "mp4", "mov", "m4v": return .video
        case "gif": return .gif
        default: return nil
        }
    }
}

/// `put_begin.kind` values: what the Mac is pushing to the phone.
public struct PushKind: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let project = Self(rawValue: "project")
    public static let export = Self(rawValue: "export")
}

/// `hello_ok.features` values (ADR-074): requests beyond the G.5 table that this phone serves.
public enum LinkFeature {
    /// `exports` and `get_export`: the phone lists and sends its exported videos.
    public static let exports = "exports"
    /// `put_begin`, `put`, `put_end`, `put_commit`, `put_cancel`: the Mac pushes projects and
    /// exports to the phone.
    public static let push = "push"
    /// `remote_state`, `remote_action`, `remote_sources` (ADR-085): a paired device drives this
    /// Mac's recorder. Listed only while remote control is on.
    public static let remote = "remote"
    /// `cap_hello`, `cap_arm`, `cap_sync`, `cap_start`, `cap_pause`, `cap_resume`, `cap_stop`,
    /// `cap_cancel`, `cap_status`, `cap_list` (ADR-086): the phone records sound or picture for
    /// a Mac recording. Listed by a phone that can; `cap_hello` says whether it is ready now.
    public static let capture = "capture"
    /// Timed pings (ADR-086): `pong` echoes `ping.t1` and adds `t2` and `t3`. Listed with
    /// `capture`; every server of this build times pings that carry `t1`.
    public static let clock = "clock"
    /// `cap_preview` (ADR-088): a small live picture of the phone's camera for the Mac's preview
    /// bubble. Listed by a phone whose `CaptureProvider` offers it; the Mac asks no other phone.
    public static let capturePreview = "capture_preview"
    /// ADR-091: pairing makes a key for this pair alone (`pair.features`, `pair_ok.key_id`,
    /// `pair_done.confirm`), and connections may use it (`sc-link-2.<key id>`, `hello.key_id`).
    /// Listed by a listener that is pairing; a client asks for it in `pair.features`.
    public static let pairKeys = "pair_keys"
    /// ADR-096: `put_begin.replaces`: a project copied from this device and edited can take the
    /// original's place. `put_commit_ok` then carries `replaced`, `rev` or `kept`.
    public static let sendBack = "send_back"
}

/// The fixed strings of protocol version 1.
public enum LinkConstants {
    public static let protocolVersion = 1
    public static let serviceType = "_simplecapture._tcp"
    public static let serviceDomain = "local."
    public static let linkIdentity = "sc-link-1"
    public static let pairIdentity = "sc-pair-1"
    /// The PSK identity of a session paired with an `SCPAIR2` code (ADR-076).
    public static let pairIdentity2 = "sc-pair-2"
    /// ADR-091: a connection with a pair's own key uses identity `sc-link-2.<key id>`.
    public static let pairKeyIdentityPrefix = "sc-link-2."
    public static let keyLength = 32
    /// `hello.role` values (ADR-076): the Mac app's helper, the iPhone and iPad app, or any other
    /// simple-capture client.
    public static let roleMac = "mac"
    public static let rolePhone = "phone"
    public static let rolePeer = "peer"
    public static let posterPath = "@poster"
    public static let manifestTimeout: Duration = .seconds(300)
    public static let requestTimeout: Duration = .seconds(30)
    public static let pingInterval: Duration = .seconds(10)
    public static let pairSecretLifetime: Duration = .seconds(120)
}

/// Errors raised while decoding or validating protocol values.
public enum LinkProtocolError: Error, Equatable, Sendable {
    case badJSON(String)
    case badMessage(t: String, detail: String)
    case badValue(String)
    case badPath(String, reason: String)
    case badPairingCode(String)

    public var code: LinkErrorCode { .badRequest }
}
