import Foundation
import SCLinkProtocol

/// An item moving through a `LinkServer` (ADR-091): a push it receives, or a project or video a
/// connected device copies from it. The serving side has no request of its own to follow, so
/// these events are how its screen shows a percentage.
public struct ServedTransfer: Equatable, Sendable {
    public enum Direction: String, Sendable {
        /// Another device pushes to this one (`put_begin` … `put_commit`).
        case receiving
        /// Another device copies from this one (`get` of a project's files, `get_export`).
        case sending
    }

    /// `push:<token>`, `project:<id>` or `export:<id>`: the key ADR-082's one-transfer-per-item
    /// rule uses, stable while the item moves (a resumed push keeps its token).
    public var id: String
    public var direction: Direction
    /// `project` or `export`.
    public var kind: PushKind
    /// The pushed folder or file name, the project id being copied, or the video's name.
    public var name: String
    /// The other device, from its `hello`.
    public var peer: ConnectedPeer?
    /// Bytes the receiving side has: files it already had count as done (a resumed transfer
    /// starts above 0).
    public var doneBytes: Int64
    public var totalBytes: Int64

    public init(
        id: String, direction: Direction, kind: PushKind, name: String, peer: ConnectedPeer?, doneBytes: Int64, totalBytes: Int64
    ) {
        self.id = id
        self.direction = direction
        self.kind = kind
        self.name = name
        self.peer = peer
        self.doneBytes = doneBytes
        self.totalBytes = totalBytes
    }

    /// `doneBytes` out of `totalBytes`, 0…1 (1 for an empty item).
    public var fraction: Double {
        totalBytes > 0 ? min(1, max(0, Double(doneBytes) / Double(totalBytes))) : 1
    }
}

/// Bytes per second of one transfer since it started (or resumed), and the time left at that
/// pace (ADR-091). Bytes already there when it started do not count toward the speed.
public struct TransferRate: Sendable {
    private var start: ContinuousClock.Instant?
    private var startBytes: Int64 = 0
    private var lastBytes: Int64 = 0
    private var lastAt: ContinuousClock.Instant?

    public init() {}

    /// Records `doneBytes` seen at `now`.
    public mutating func add(doneBytes: Int64, at now: ContinuousClock.Instant = .now) {
        if start == nil {
            start = now
            startBytes = doneBytes
        }
        lastBytes = doneBytes
        lastAt = now
    }

    /// Average bytes per second since the first `add`; 0 until some time has passed.
    public var bytesPerSecond: Int64 {
        guard let start, let lastAt else { return 0 }
        let d = lastAt - start
        let seconds = Double(d.components.seconds) + Double(d.components.attoseconds) / 1e18
        guard seconds > 0 else { return 0 }
        return Int64(Double(max(0, lastBytes - startBytes)) / seconds)
    }

    /// Seconds left for `totalBytes` at the current pace; nil while the pace is unknown.
    public func secondsLeft(totalBytes: Int64) -> Double? {
        let bps = bytesPerSecond
        guard bps > 0 else { return nil }
        return Double(max(0, totalBytes - lastBytes)) / Double(bps)
    }
}
