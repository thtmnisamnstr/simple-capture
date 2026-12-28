import Foundation

/// The host clock both devices time pings with (ADR-086): mach uptime in nanoseconds, the clock
/// of `CMClockGetHostTimeClock` and of the Rust recorder's `mach::now_ns`. It stops while the
/// device sleeps.
public enum HostClock {
    public static func nowNs() -> Int64 {
        Int64(clamping: clock_gettime_nsec_np(CLOCK_UPTIME_RAW))
    }
}

/// One timed ping (feature `clock`), in each device's host clock: the client sent it at `t1`,
/// the server received it at `t2` and answered at `t3`, and the client received the answer at
/// `t4`. The same shape as the Rust `sc_core::clocksync::SyncSample`.
public struct SyncSample: Codable, Equatable, Sendable {
    public var t1: Int64
    public var t2: Int64
    public var t3: Int64
    public var t4: Int64

    public init(t1: Int64, t2: Int64, t3: Int64, t4: Int64) {
        self.t1 = t1
        self.t2 = t2
        self.t3 = t3
        self.t4 = t4
    }

    /// The round trip without the server's own time.
    public var delayNs: Int64 { (t4 - t1) - (t3 - t2) }

    /// Server time minus client time, off by at most half the delay.
    public var offsetNs: Double { (Double(t2 - t1) + Double(t3 - t4)) / 2 }
}
