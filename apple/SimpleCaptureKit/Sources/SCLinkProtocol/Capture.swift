import Foundation

// MARK: - Feature "capture" (ADR-086): a phone records sound or picture for a Mac recording

/// Where a capture is: the phone's `cap_hello_ok.state`, `cap_ok.state`, `cap_status_ok.state`
/// and `cap_list_ok.captures[].state`.
public struct CaptureState: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    /// Not in "Record for this Mac".
    public static let idle = Self(rawValue: "idle")
    /// In the mode, no Mac has armed it.
    public static let waiting = Self(rawValue: "waiting")
    /// A Mac has said `cap_hello`.
    public static let connected = Self(rawValue: "connected")
    /// `cap_arm` succeeded; recording starts at `cap_start`.
    public static let armed = Self(rawValue: "armed")
    public static let recording = Self(rawValue: "recording")
    public static let paused = Self(rawValue: "paused")
    /// Stopped; the writers are finishing the files.
    public static let finishing = Self(rawValue: "finishing")
    /// The capture folder is complete and can be pulled as `cap-<session>`.
    public static let finished = Self(rawValue: "finished")
    public static let failed = Self(rawValue: "failed")
}

/// Which camera the phone records with.
public struct CaptureLens: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let front = Self(rawValue: "front")
    public static let back = Self(rawValue: "back")
}

/// `cap_stop_ok.ended`, `cap_status_ok.ended` and `capture.json` `ended`: `stopped`,
/// `interrupted:<reason>` (`interrupted:call`, `interrupted:locked`, …), `no_space`, `mac_lost`
/// or `user`.
public enum CaptureEnded {
    public static let stopped = "stopped"
    public static let noSpace = "no_space"
    public static let macLost = "mac_lost"
    public static let user = "user"
    public static func interrupted(_ reason: String) -> String { "interrupted:\(reason)" }
}

/// The roles a phone in "Record for this Mac" offers, as its Bonjour TXT `cap` says them:
/// `m` (microphone), `c` (camera) or `mc`.
public struct CaptureRoles: Hashable, Sendable {
    public var mic: Bool
    public var camera: Bool

    public init(mic: Bool, camera: Bool) {
        self.mic = mic
        self.camera = camera
    }

    /// The TXT value; nil when the phone offers nothing.
    public var txt: String? {
        let s = (mic ? "m" : "") + (camera ? "c" : "")
        return s.isEmpty ? nil : s
    }

    /// Reads a TXT value; letters other than `m` and `c` are ignored. Nil when neither is there.
    public init?(txt: String?) {
        guard let txt else { return nil }
        let mic = txt.contains("m")
        let camera = txt.contains("c")
        guard mic || camera else { return nil }
        self.init(mic: mic, camera: camera)
    }

    /// The Bonjour TXT key.
    public static let txtKey = "cap"
}

/// A capture session id: chosen by the Mac in `cap_arm`, 8 to 64 lowercase hex digits (the Mac
/// uses 16). The phone names its capture folder after it and serves it as project `cap-<session>`.
public enum CaptureSessionID {
    public static func isValid(_ s: String) -> Bool {
        (8...64).contains(s.utf8.count) && Hex.isLowerHex(s, count: s.utf8.count)
    }

    /// The project id the Mac pulls the finished capture as.
    public static func project(_ session: String) -> String { projectPrefix + session }

    /// The session of a `cap-<session>` project id, or nil.
    public static func session(ofProject project: String) -> String? {
        guard project.hasPrefix(projectPrefix) else { return nil }
        let s = String(project.dropFirst(projectPrefix.count))
        return isValid(s) ? s : nil
    }

    public static let projectPrefix = "cap-"
}

/// `cap_hello{}`: is the phone in "Record for this Mac", and with which roles.
public struct CapHelloRequest: LinkPayload {
    public static let t = "cap_hello"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

public struct CapHelloOK: LinkPayload {
    public static let t = "cap_hello_ok"
    public var re: Int64
    /// The phone offers its microphone.
    public var mic: Bool
    /// The camera it offers, or nil (`null` on the wire) for none.
    public var camera: CaptureLens?
    public var state: CaptureState
    /// The session it is in, once armed.
    public var session: String?
    public var freeBytes: Int64

    enum CodingKeys: String, CodingKey {
        case re, mic, camera, state, session
        case freeBytes = "free_bytes"
    }

    public init(re: Int64, mic: Bool, camera: CaptureLens?, state: CaptureState, session: String? = nil, freeBytes: Int64) {
        self.re = re
        self.mic = mic
        self.camera = camera
        self.state = state
        self.session = session
        self.freeBytes = freeBytes
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(re, forKey: .re)
        try c.encode(mic, forKey: .mic)
        try c.encode(camera, forKey: .camera)
        try c.encode(state, forKey: .state)
        try c.encodeIfPresent(session, forKey: .session)
        try c.encode(freeBytes, forKey: .freeBytes)
    }
}

/// `cap_arm{session, mic, camera, title?, mac_project_id?}`: get ready to record. `mic` asks for
/// the phone as the recording's microphone; `camera` for its camera (`null` for none). With a
/// camera the phone records its microphone too when it was switched on there, as a backup the Mac
/// keeps muted. Answered
/// `error busy` while another Mac owns a session, `error no_space` without room for it.
public struct CapArmRequest: LinkPayload {
    public static let t = "cap_arm"
    public var id: Int64
    public var session: String
    public var mic: Bool
    public var camera: CaptureLens?
    /// The Mac recording's title, for the phone's list of captures.
    public var title: String?
    /// The Mac project the capture belongs to; `cap_list` reports it back.
    public var macProjectID: String?

    enum CodingKeys: String, CodingKey {
        case id, session, mic, camera, title
        case macProjectID = "mac_project_id"
    }

    public init(
        id: Int64, session: String, mic: Bool, camera: CaptureLens?, title: String? = nil, macProjectID: String? = nil
    ) {
        self.id = id
        self.session = session
        self.mic = mic
        self.camera = camera
        self.title = title
        self.macProjectID = macProjectID
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(session, forKey: .session)
        try c.encode(mic, forKey: .mic)
        try c.encode(camera, forKey: .camera)
        try c.encodeIfPresent(title, forKey: .title)
        try c.encodeIfPresent(macProjectID, forKey: .macProjectID)
    }
}

/// One file the phone will write.
public struct CaptureTrackInfo: Codable, Equatable, Sendable {
    /// `camera` or `mic`.
    public var kind: String
    /// `hevc`, `h264`, `aac`, …
    public var codec: String
    public var sampleRate: Int?
    public var width: Int?
    public var height: Int?
    public var fps: Int?

    enum CodingKeys: String, CodingKey {
        case kind, codec, width, height, fps
        case sampleRate = "sample_rate"
    }

    public init(kind: String, codec: String, sampleRate: Int? = nil, width: Int? = nil, height: Int? = nil, fps: Int? = nil) {
        self.kind = kind
        self.codec = codec
        self.sampleRate = sampleRate
        self.width = width
        self.height = height
        self.fps = fps
    }
}

public struct CapArmOK: LinkPayload {
    public static let t = "cap_arm_ok"
    public var re: Int64
    public var tracks: [CaptureTrackInfo]
    public init(re: Int64, tracks: [CaptureTrackInfo]) {
        self.re = re
        self.tracks = tracks
    }
}

/// `cap_sync{session, anchor_mac_ns, offset_ns, skew_ppm, rtt_ns}`: the Mac's latest clock fit,
/// phone time `P = M + offset_ns + skew_ppm·1e-6·(M − anchor_mac_ns)` for Mac time `M`.
public struct CapSyncRequest: LinkPayload {
    public static let t = "cap_sync"
    public var id: Int64
    public var session: String
    public var anchorMacNs: Int64
    public var offsetNs: Int64
    public var skewPpm: Double
    public var rttNs: Int64

    enum CodingKeys: String, CodingKey {
        case id, session
        case anchorMacNs = "anchor_mac_ns"
        case offsetNs = "offset_ns"
        case skewPpm = "skew_ppm"
        case rttNs = "rtt_ns"
    }

    public init(id: Int64, session: String, anchorMacNs: Int64, offsetNs: Int64, skewPpm: Double, rttNs: Int64) {
        self.id = id
        self.session = session
        self.anchorMacNs = anchorMacNs
        self.offsetNs = offsetNs
        self.skewPpm = skewPpm
        self.rttNs = rttNs
    }
}

/// The reply to `cap_sync`, `cap_start`, `cap_pause`, `cap_resume` and `cap_cancel`.
public struct CapOK: LinkPayload {
    public static let t = "cap_ok"
    public var re: Int64
    public var state: CaptureState
    public init(re: Int64, state: CaptureState) {
        self.re = re
        self.state = state
    }
}

/// `cap_start{session, start_mac_ns}`: recording time 0 is Mac host time `start_mac_ns` (the
/// recording's `start_host_ns`).
public struct CapStartRequest: LinkPayload {
    public static let t = "cap_start"
    public var id: Int64
    public var session: String
    public var startMacNs: Int64

    enum CodingKeys: String, CodingKey {
        case id, session
        case startMacNs = "start_mac_ns"
    }

    public init(id: Int64, session: String, startMacNs: Int64) {
        self.id = id
        self.session = session
        self.startMacNs = startMacNs
    }
}

/// `cap_pause{session, at_mac_ns}`: the Mac paused at that host time. Idempotent: the same
/// pause sent again (a replay after a reconnect) changes nothing.
public struct CapPauseRequest: LinkPayload {
    public static let t = "cap_pause"
    public var id: Int64
    public var session: String
    public var atMacNs: Int64

    enum CodingKeys: String, CodingKey {
        case id, session
        case atMacNs = "at_mac_ns"
    }

    public init(id: Int64, session: String, atMacNs: Int64) {
        self.id = id
        self.session = session
        self.atMacNs = atMacNs
    }
}

/// `cap_resume{session, at_mac_ns}`: the Mac resumed at that host time. Idempotent.
public struct CapResumeRequest: LinkPayload {
    public static let t = "cap_resume"
    public var id: Int64
    public var session: String
    public var atMacNs: Int64

    enum CodingKeys: String, CodingKey {
        case id, session
        case atMacNs = "at_mac_ns"
    }

    public init(id: Int64, session: String, atMacNs: Int64) {
        self.id = id
        self.session = session
        self.atMacNs = atMacNs
    }
}

/// `cap_stop{session, at_mac_ns}`: the Mac stopped at that host time. Answered once the files
/// are complete. Idempotent: a stop of a finished capture answers the same again.
public struct CapStopRequest: LinkPayload {
    public static let t = "cap_stop"
    public var id: Int64
    public var session: String
    public var atMacNs: Int64

    enum CodingKeys: String, CodingKey {
        case id, session
        case atMacNs = "at_mac_ns"
    }

    public init(id: Int64, session: String, atMacNs: Int64) {
        self.id = id
        self.session = session
        self.atMacNs = atMacNs
    }
}

public struct CapStopOK: LinkPayload {
    public static let t = "cap_stop_ok"
    public var re: Int64
    /// `cap-<session>`: pull it with `manifest`, `get` and `done`.
    public var project: String
    public var totalBytes: Int64
    /// See `CaptureEnded`.
    public var ended: String

    enum CodingKeys: String, CodingKey {
        case re, project, ended
        case totalBytes = "total_bytes"
    }

    public init(re: Int64, project: String, totalBytes: Int64, ended: String) {
        self.re = re
        self.project = project
        self.totalBytes = totalBytes
        self.ended = ended
    }
}

/// `cap_cancel{session}`: the Mac recording was cancelled; the phone discards the files.
public struct CapCancelRequest: LinkPayload {
    public static let t = "cap_cancel"
    public var id: Int64
    public var session: String
    public init(id: Int64, session: String) {
        self.id = id
        self.session = session
    }
}

public struct CapStatusRequest: LinkPayload {
    public static let t = "cap_status"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

public struct CapStatusOK: LinkPayload {
    public static let t = "cap_status_ok"
    public var re: Int64
    public var state: CaptureState
    public var session: String?
    /// Recording time the phone has reached, pauses included as on the Mac.
    public var elapsedNs: Int64
    public var freeBytes: Int64
    /// Something the Mac should show, for example "Storage almost full".
    public var warning: String?
    /// Why the take ended, once it has (see `CaptureEnded`).
    public var ended: String?

    enum CodingKeys: String, CodingKey {
        case re, state, session, warning, ended
        case elapsedNs = "elapsed_ns"
        case freeBytes = "free_bytes"
    }

    public init(
        re: Int64, state: CaptureState, session: String? = nil, elapsedNs: Int64, freeBytes: Int64, warning: String? = nil,
        ended: String? = nil
    ) {
        self.re = re
        self.state = state
        self.session = session
        self.elapsedNs = elapsedNs
        self.freeBytes = freeBytes
        self.warning = warning
        self.ended = ended
    }
}

public struct CapListRequest: LinkPayload {
    public static let t = "cap_list"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

/// A capture still on the phone.
public struct CaptureSummary: Codable, Equatable, Sendable {
    public var session: String
    /// `cap-<session>`.
    public var project: String
    public var macProjectID: String?
    public var state: CaptureState
    public var bytes: Int64
    /// The Mac said `done` for it.
    public var merged: Bool

    enum CodingKeys: String, CodingKey {
        case session, project, state, bytes, merged
        case macProjectID = "mac_project_id"
    }

    public init(session: String, project: String, macProjectID: String? = nil, state: CaptureState, bytes: Int64, merged: Bool) {
        self.session = session
        self.project = project
        self.macProjectID = macProjectID
        self.state = state
        self.bytes = bytes
        self.merged = merged
    }
}

public struct CapListOK: LinkPayload {
    public static let t = "cap_list_ok"
    public var re: Int64
    public var captures: [CaptureSummary]
    public init(re: Int64, captures: [CaptureSummary]) {
        self.re = re
        self.captures = captures
    }
}

// MARK: - Feature "capture_preview" (ADR-088): a small live picture for the Mac's camera bubble

/// What a phone's preview frames should be (ADR-088). Not a quality stream: the recording is
/// still the phone's own file; this only lets the Mac draw and place the camera bubble.
public enum CapturePreviewLimits {
    /// The longest side of a frame, in pixels.
    public static let maxLongSide = 320
    /// The Mac asks about this often (about 4 frames a second) while its preview shows.
    public static let interval: Duration = .milliseconds(250)
    /// The largest JPEG a phone may send; larger frames are refused (`internal`).
    public static let maxJPEGBytes = 256 * 1024
}

/// `cap_preview{since_seq?}`: the phone's newest camera picture. `since_seq` is the `seq` the Mac
/// already has; a phone without a newer frame may wait up to 500 ms for one, then answers with
/// what it has. Answered `error not_ready` while the phone has no picture (not in "Record for
/// this Mac", the camera not offered or not running yet).
public struct CapPreviewRequest: LinkPayload {
    public static let t = "cap_preview"
    public var id: Int64
    public var sinceSeq: Int64?

    enum CodingKeys: String, CodingKey {
        case id
        case sinceSeq = "since_seq"
    }

    public init(id: Int64, sinceSeq: Int64? = nil) {
        self.id = id
        self.sinceSeq = sinceSeq
    }
}

/// `cap_preview_ok{re, seq, jpeg, width, height, mirrored?}`: one JPEG (base64 in the JSON, as
/// `JSONEncoder` writes `Data`), at most `CapturePreviewLimits.maxLongSide` on its long side,
/// upright as the recorded file plays. `seq` grows with every new frame. `mirrored` is true when
/// the picture is flipped left to right compared with the recorded file (a front camera's
/// selfie view); the Mac flips it back and applies its own mirror setting, as for its cameras.
public struct CapPreviewOK: LinkPayload {
    public static let t = "cap_preview_ok"
    public var re: Int64
    public var seq: Int64
    public var jpeg: Data
    public var width: Int
    public var height: Int
    public var mirrored: Bool?

    public init(re: Int64, seq: Int64, jpeg: Data, width: Int, height: Int, mirrored: Bool? = nil) {
        self.re = re
        self.seq = seq
        self.jpeg = jpeg
        self.width = width
        self.height = height
        self.mirrored = mirrored
    }
}
