import Foundation
import SCLinkProtocol
import XCTest

final class FrameTests: XCTestCase {
    func testHeaderGoldenBytes() {
        XCTAssertEqual(Array(FrameHeader(type: 1, length: 0x0102_0304).encoded()), [1, 1, 2, 3, 4])
        XCTAssertEqual(Array(Frame.data(Data([9, 8])).encoded()), [2, 0, 0, 0, 2, 9, 8])
        XCTAssertEqual(
            Array(try Frame.message(.ping(Ping(id: 1))).encoded()),
            [1, 0, 0, 0, 19] + Array(#"{"id":1,"t":"ping"}"#.utf8))
        XCTAssertEqual(Array(Frame.json(Data()).encoded()), [1, 0, 0, 0, 0])
    }

    func testHeaderParse() throws {
        XCTAssertEqual(try FrameHeader.parse([2, 0xff, 0, 0, 1]), FrameHeader(type: 2, length: 0xff00_0001))
        XCTAssertThrowsError(try FrameHeader.parse([1, 0, 0, 0])) { XCTAssertEqual($0 as? FrameError, .shortHeader(4)) }
    }

    func testLimits() throws {
        XCTAssertEqual(try FrameHeader(type: 1, length: 1 << 20).check(maxChunk: 10), .json)
        XCTAssertThrowsError(try FrameHeader(type: 1, length: (1 << 20) + 1).check(maxChunk: 10)) {
            XCTAssertEqual(($0 as? FrameError)?.code, .tooLarge)
        }
        XCTAssertEqual(try FrameHeader(type: 2, length: 262_144).check(maxChunk: 262_144), .data)
        XCTAssertThrowsError(try FrameHeader(type: 2, length: 262_145).check(maxChunk: 262_144))
        XCTAssertThrowsError(try FrameHeader(type: 3, length: 0).check(maxChunk: 1)) {
            XCTAssertEqual($0 as? FrameError, .unknownType(3))
            XCTAssertEqual(($0 as? FrameError)?.code, .unknownType)
        }
        XCTAssertThrowsError(try FrameHeader(type: 0, length: 0).check(maxChunk: 1))
    }

    func testDecoderByteAtATime() throws {
        let frames: [Frame] = [
            try .message(.hello(Hello(id: 1, app: "a"))), .data(Data(repeating: 7, count: 300)), .data(Data()), .json(Data("{}".utf8)),
        ]
        var stream = Data()
        for f in frames { stream.append(f.encoded()) }
        var d = FrameDecoder(maxChunk: 1000)
        var out = [Frame]()
        for byte in stream {
            d.append([byte])
            while let f = try d.next() { out.append(f) }
        }
        XCTAssertEqual(out, frames)
        XCTAssertEqual(d.bufferedByteCount, 0)
    }

    func testDecoderAllAtOnce() throws {
        var d = FrameDecoder()
        d.append(Frame.data(Data([1])).encoded() + Frame.data(Data([2, 3])).encoded() + [2, 0, 0])
        XCTAssertEqual(try d.next(), .data(Data([1])))
        XCTAssertEqual(try d.next(), .data(Data([2, 3])))
        XCTAssertNil(try d.next())
        XCTAssertEqual(d.bufferedByteCount, 3)
    }

    func testDecoderRejectsBeforePayloadArrives() {
        var d = FrameDecoder(maxChunk: 4)
        d.append([2, 0, 0, 0, 5])
        XCTAssertThrowsError(try d.next()) { XCTAssertEqual($0 as? FrameError, .tooLarge(type: 2, length: 5)) }
        var u = FrameDecoder()
        u.append([0x7f, 0, 0, 0, 0])
        XCTAssertThrowsError(try u.next()) { XCTAssertEqual($0 as? FrameError, .unknownType(0x7f)) }
    }

    func testOversizedJSONIsRejectedOnHeaderAlone() {
        var d = FrameDecoder()
        d.append(FrameHeader(type: 1, length: UInt32(FrameLimits.maxJSON + 1)).encoded())
        XCTAssertThrowsError(try d.next())
    }
}
