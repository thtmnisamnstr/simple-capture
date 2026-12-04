import Foundation
import SCLinkProtocol

/// What `remote_action` did: the state right after it, and whether it is still running.
public struct RemoteActionResult: Equatable, Sendable {
    public var seq: Int64
    public var state: RemoteState
    public var pending: Bool
    public init(seq: Int64, state: RemoteState, pending: Bool) {
        self.seq = seq
        self.state = state
        self.pending = pending
    }
}

/// Why the recorder refused a remote request; it reaches the phone as `error{code, message}`.
public struct RemoteControlError: Error, Equatable, Sendable {
    public var code: LinkErrorCode
    public var message: String
    public init(_ code: LinkErrorCode, _ message: String) {
        self.code = code
        self.message = message
    }
}

/// The recorder a `LinkServer` lets paired devices drive (feature `remote`, ADR-085). On the Mac
/// it is the helper's bridge to the app; tests use fakes.
public protocol RemoteControlProvider: Sendable {
    /// Remote control is switched on; `hello_ok` lists `remote` only then.
    func isEnabled() async -> Bool
    /// The device may drive the recorder: it is paired with this one.
    func allows(deviceID: String) async -> Bool
    /// The state as soon as its `seq` is past `since`, or the current one once `waitMs` ms
    /// have passed.
    func state(since: Int64, waitMs: Int) async -> (seq: Int64, state: RemoteState)
    /// Runs the action; throws `RemoteControlError` (for example `changed` when `expect` is not
    /// the recorder's phase).
    func action(_ request: RemoteActionRequest, from peer: ConnectedPeer) async throws -> RemoteActionResult
    /// The sources the phone may switch to.
    func sources() async throws -> (sources: [RemoteSource], pickOnMac: Bool)
}

/// Longest `remote_state` hold: under the 30 s request timeout and the 45 s idle timeout.
public let remoteStateMaxWaitMs = 20_000
