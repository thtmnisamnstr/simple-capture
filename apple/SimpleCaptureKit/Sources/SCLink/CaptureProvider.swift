import Foundation
import SCLinkProtocol

/// What `cap_hello` answers: the roles the phone offers now and where it is.
public struct CaptureOffer: Equatable, Sendable {
    public var mic: Bool
    /// Nil: no camera offered.
    public var camera: CaptureLens?
    public var state: CaptureState
    public var session: String?
    public var freeBytes: Int64

    public init(mic: Bool, camera: CaptureLens?, state: CaptureState, session: String? = nil, freeBytes: Int64) {
        self.mic = mic
        self.camera = camera
        self.state = state
        self.session = session
        self.freeBytes = freeBytes
    }
}

/// What `cap_stop` answers once the files are complete.
public struct CaptureStopResult: Equatable, Sendable {
    /// `cap-<session>` (`CaptureSessionID.project`).
    public var project: String
    public var totalBytes: Int64
    /// See `CaptureEnded`.
    public var ended: String

    public init(project: String, totalBytes: Int64, ended: String) {
        self.project = project
        self.totalBytes = totalBytes
        self.ended = ended
    }
}

/// What `cap_status` answers.
public struct CaptureStatusResult: Equatable, Sendable {
    public var state: CaptureState
    public var session: String?
    public var elapsedNs: Int64
    public var freeBytes: Int64
    public var warning: String?
    public var ended: String?

    public init(
        state: CaptureState, session: String? = nil, elapsedNs: Int64 = 0, freeBytes: Int64, warning: String? = nil,
        ended: String? = nil
    ) {
        self.state = state
        self.session = session
        self.elapsedNs = elapsedNs
        self.freeBytes = freeBytes
        self.warning = warning
        self.ended = ended
    }
}

/// Why the phone refused a capture request; it reaches the Mac as `error{code, message}`:
/// `not_ready` (not in "Record for this Mac", or no such session), `busy` (another Mac owns a
/// session), `no_space`, `changed` (the request does not fit the state, such as `cap_start`
/// before `cap_arm`).
public struct CaptureError: Error, Equatable, Sendable {
    public var code: LinkErrorCode
    public var message: String
    public init(_ code: LinkErrorCode, _ message: String) {
        self.code = code
        self.message = message
    }
}

/// The phone's recorder as a `LinkServer` offers it to a Mac (feature `capture`, ADR-086). The
/// iPhone app's `MacCaptureSession` implements it; `DirectoryCaptureProvider` is a canned one
/// for tests and `sc-link-fixture --capture`.
///
/// The server checks that a `session` is a `CaptureSessionID` before calling, and passes the
/// connected Mac (`peer.deviceID` names it; a session belongs to the first device that arms it
/// and the same device on a new connection takes it over). All times are Mac host times in ns.
/// Requests that name a session other than the phone's current one throw `not_ready`, except
/// `cap_stop` and `cap_cancel` of a capture that is already finished or gone, which answer as
/// they did the first time.
public protocol CaptureProvider: Sendable {
    /// `cap_hello`: throws `not_ready` when the phone is not in "Record for this Mac".
    func hello(from peer: ConnectedPeer) async throws -> CaptureOffer
    /// `cap_arm`: prepares the writers and returns the tracks it will record. Arming the session
    /// it is already armed with answers the same again.
    func arm(_ request: CapArmRequest, from peer: ConnectedPeer) async throws -> [CaptureTrackInfo]
    /// `cap_sync`: the Mac's latest clock fit; the phone slews its live mapping to it.
    func sync(_ request: CapSyncRequest, from peer: ConnectedPeer) async throws -> CaptureState
    /// `cap_start`: recording time 0 is Mac time `startMacNs`.
    func start(_ request: CapStartRequest, from peer: ConnectedPeer) async throws -> CaptureState
    /// `cap_pause`, idempotent: samples from `atMacNs` on are dropped until the resume.
    func pause(_ request: CapPauseRequest, from peer: ConnectedPeer) async throws -> CaptureState
    /// `cap_resume`, idempotent.
    func resume(_ request: CapResumeRequest, from peer: ConnectedPeer) async throws -> CaptureState
    /// `cap_stop`: returns once the files and `capture.json` are written.
    func stop(_ request: CapStopRequest, from peer: ConnectedPeer) async throws -> CaptureStopResult
    /// `cap_cancel`: discards the capture.
    func cancel(_ request: CapCancelRequest, from peer: ConnectedPeer) async throws -> CaptureState
    /// `cap_status`.
    func status(from peer: ConnectedPeer) async throws -> CaptureStatusResult
    /// `cap_list`: the captures still on the phone.
    func list(from peer: ConnectedPeer) async throws -> [CaptureSummary]
    /// Whether `cap_preview` is served (feature `capture_preview`, ADR-088); false by default.
    var offersPreview: Bool { get }
    /// `cap_preview` (ADR-088); by default it throws `not_ready`.
    func preview(sinceSeq: Int64?, from peer: ConnectedPeer) async throws -> CapturePreviewFrame
}

/// One preview picture for `cap_preview` (ADR-088): a JPEG at most
/// `CapturePreviewLimits.maxLongSide` on its long side and `CapturePreviewLimits.maxJPEGBytes`
/// long, upright as the recorded file plays.
public struct CapturePreviewFrame: Equatable, Sendable {
    /// Grows with every new picture.
    public var seq: Int64
    public var jpeg: Data
    public var width: Int
    public var height: Int
    /// Flipped left to right compared with the recorded file (a front camera's selfie view).
    public var mirrored: Bool

    public init(seq: Int64, jpeg: Data, width: Int, height: Int, mirrored: Bool = false) {
        self.seq = seq
        self.jpeg = jpeg
        self.width = width
        self.height = height
        self.mirrored = mirrored
    }
}

/// The preview (feature `capture_preview`, ADR-088) is optional: a provider that does not
/// implement it is not asked, because the server lists the feature only when `offersPreview`.
extension CaptureProvider {
    /// The server lists `capture_preview` in `hello_ok` only when this is true.
    public var offersPreview: Bool { false }

    /// `cap_preview`: the newest picture. `sinceSeq` is the one the Mac already has; with no newer
    /// picture yet the provider may wait up to 500 ms for one. Throws `not_ready` while there is
    /// no picture. The Mac asks about every `CapturePreviewLimits.interval` while its preview
    /// shows, on a connection of its own, and never stores the pictures.
    public func preview(sinceSeq: Int64?, from peer: ConnectedPeer) async throws -> CapturePreviewFrame {
        throw CaptureError(.notReady, "this phone sends no preview")
    }
}
