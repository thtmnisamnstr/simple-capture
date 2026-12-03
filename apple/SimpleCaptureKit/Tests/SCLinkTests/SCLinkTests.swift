import SCLink
import XCTest

final class SCLinkTests: XCTestCase {
    func testProtocolVersion() {
        XCTAssertEqual(SCLink.protocolVersion, 1)
    }
}
