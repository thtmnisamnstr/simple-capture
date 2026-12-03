import SCSpeech
import XCTest

final class SCSpeechTests: XCTestCase {
    func testTranscriptVersion() {
        XCTAssertEqual(SCSpeech.transcriptVersion, 1)
    }
}
