import Foundation

// MARK: - Feature "remote" (ADR-085): a paired phone drives the Mac's recorder

/// `remote_state_ok.state.phase` values.
public struct RemotePhase: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let idle = Self(rawValue: "idle")
    public static let countdown = Self(rawValue: "countdown")
    public static let recording = Self(rawValue: "recording")
    public static let paused = Self(rawValue: "paused")
    public static let stopping = Self(rawValue: "stopping")
    public static let failed = Self(rawValue: "failed")
}

/// `remote_action.action` values.
public struct RemoteActionKind: WireString {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let record = Self(rawValue: "record")
    public static let stop = Self(rawValue: "stop")
    public static let pause = Self(rawValue: "pause")
    public static let resume = Self(rawValue: "resume")
    public static let camera = Self(rawValue: "camera")
    public static let mark = Self(rawValue: "mark")
    public static let `switch` = Self(rawValue: "switch")
}

public struct RemoteCamera: Codable, Equatable, Sendable {
    /// The recording (or, when idle, the next one) has a camera.
    public var present: Bool
    public var visible: Bool
    public init(present: Bool, visible: Bool) {
        self.present = present
        self.visible = visible
    }
}

/// Which actions the Mac would take now.
public struct RemoteCan: Codable, Equatable, Sendable {
    public var record: Bool
    public var pause: Bool
    public var `switch`: Bool
    public var camera: Bool
    public var mark: Bool
    public init(record: Bool, pause: Bool, switch: Bool, camera: Bool, mark: Bool) {
        self.record = record
        self.pause = pause
        self.switch = `switch`
        self.camera = camera
        self.mark = mark
    }
}

/// What the Mac's recorder is doing, as its own window shows it.
public struct RemoteState: Codable, Equatable, Sendable {
    public var phase: RemotePhase
    /// Seconds left, while `phase` is `countdown`.
    public var countdownLeft: Int?
    /// Recorded time so far with paused time left out; the phone keeps it ticking between
    /// updates while recording.
    public var elapsedNs: Int64
    public var sourceName: String?
    public var camera: RemoteCamera
    public var can: RemoteCan
    /// Markers placed in this recording so far.
    public var markers: Int
    /// Why the last start or stop failed, with `phase` `failed`.
    public var error: String?

    enum CodingKeys: String, CodingKey {
        case phase, camera, can, markers, error
        case countdownLeft = "countdown_left"
        case elapsedNs = "elapsed_ns"
        case sourceName = "source_name"
    }

    public init(
        phase: RemotePhase, countdownLeft: Int? = nil, elapsedNs: Int64 = 0, sourceName: String? = nil,
        camera: RemoteCamera = RemoteCamera(present: false, visible: false),
        can: RemoteCan = RemoteCan(record: false, pause: false, switch: false, camera: false, mark: false), markers: Int = 0,
        error: String? = nil
    ) {
        self.phase = phase
        self.countdownLeft = countdownLeft
        self.elapsedNs = elapsedNs
        self.sourceName = sourceName
        self.camera = camera
        self.can = can
        self.markers = markers
        self.error = error
    }
}

/// `remote_state{since, wait_ms}`: answered at once when the Mac's `seq` is past `since`,
/// otherwise held until it changes or `min(wait_ms, 20000)` ms pass.
public struct RemoteStateRequest: LinkPayload {
    public static let t = "remote_state"
    public var id: Int64
    public var since: Int64
    public var waitMs: Int

    enum CodingKeys: String, CodingKey {
        case id, since
        case waitMs = "wait_ms"
    }

    public init(id: Int64, since: Int64, waitMs: Int) {
        self.id = id
        self.since = since
        self.waitMs = waitMs
    }
}

public struct RemoteStateOK: LinkPayload {
    public static let t = "remote_state_ok"
    public var re: Int64
    /// Goes up every time the state changes.
    public var seq: Int64
    public var state: RemoteState
    public init(re: Int64, seq: Int64, state: RemoteState) {
        self.re = re
        self.seq = seq
        self.state = state
    }
}

/// `remote_action{action, expect?, label?, source?}`. `expect` is the phase the phone believes
/// the Mac is in; when it is not, the Mac answers `error changed` and does nothing. `label`
/// goes with `mark`; `source` (a `remote_sources_ok` id) with `switch`, which without it opens
/// the picker on the Mac.
public struct RemoteActionRequest: LinkPayload {
    public static let t = "remote_action"
    public var id: Int64
    public var action: RemoteActionKind
    public var expect: RemotePhase?
    public var label: String?
    public var source: String?

    public init(id: Int64, action: RemoteActionKind, expect: RemotePhase? = nil, label: String? = nil, source: String? = nil) {
        self.id = id
        self.action = action
        self.expect = expect
        self.label = label
        self.source = source
    }
}

public struct RemoteActionOK: LinkPayload {
    public static let t = "remote_action_ok"
    public var re: Int64
    public var seq: Int64
    public var state: RemoteState
    /// The action is still running on the Mac (a stop saving, a countdown): follow
    /// `remote_state` for the outcome.
    public var pending: Bool
    public init(re: Int64, seq: Int64, state: RemoteState, pending: Bool) {
        self.re = re
        self.seq = seq
        self.state = state
        self.pending = pending
    }
}

public struct RemoteSourcesRequest: LinkPayload {
    public static let t = "remote_sources"
    public var id: Int64
    public init(id: Int64) { self.id = id }
}

public struct RemoteSource: Codable, Equatable, Sendable {
    /// `display` (the only kind in v1).
    public var kind: String
    public var id: String
    public var name: String
    /// What the recorder records now (or will record next).
    public var current: Bool
    public init(kind: String = "display", id: String, name: String, current: Bool) {
        self.kind = kind
        self.id = id
        self.name = name
        self.current = current
    }
}

public struct RemoteSourcesOK: LinkPayload {
    public static let t = "remote_sources_ok"
    public var re: Int64
    public var sources: [RemoteSource]
    /// `switch` without a source opens the picker on the Mac.
    public var pickOnMac: Bool

    enum CodingKeys: String, CodingKey {
        case re, sources
        case pickOnMac = "pick_on_mac"
    }

    public init(re: Int64, sources: [RemoteSource], pickOnMac: Bool) {
        self.re = re
        self.sources = sources
        self.pickOnMac = pickOnMac
    }
}
