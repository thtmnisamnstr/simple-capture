import CoreMedia
import Foundation
import SCLinkProtocol
import XCTest

final class HostClockTests: XCTestCase {
    /// The clock the phone stamps samples with (`CMClockGetHostTimeClock`) and the one pings are
    /// timed with are the same, to within a microsecond.
    func testHostClockIsTheCoreMediaHostClock() {
        for _ in 0..<100 {
            let before = HostClock.nowNs()
            let cm = CMClockGetTime(CMClockGetHostTimeClock())
            let after = HostClock.nowNs()
            let ns = CMTimeConvertScale(cm, timescale: 1_000_000_000, method: .roundHalfAwayFromZero).value
            XCTAssertGreaterThanOrEqual(ns, before - 1_000)
            XCTAssertLessThanOrEqual(ns, after + 1_000)
        }
    }

    func testHostClockMovesForward() {
        let a = HostClock.nowNs()
        let b = HostClock.nowNs()
        XCTAssertGreaterThan(a, 0)
        XCTAssertGreaterThanOrEqual(b, a)
    }
}
