import Foundation
import SCLinkProtocol
import XCTest

final class MessageTests: XCTestCase {
    static let key = Data(0..<32)
    static let sha = String(repeating: "a", count: 64)

    /// Every G.5 message with the exact bytes it encodes to.
    static let golden: [(Message, String)] = [
        (
            .hello(Hello(id: 1, app: "simple-capture 0.9.0")),
            #"{"app":"simple-capture 0.9.0","id":1,"proto":[1],"role":"mac","t":"hello"}"#
        ),
        (
            .helloOK(HelloOK(re: 1, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")),
            #"{"app":"simple-capture 0.1.0","device_id":"0123abcd","device_name":"Test iPhone","features":[],"max_chunk":262144,"model":"iPhone18,1","proto":1,"re":1,"t":"hello_ok"}"#
        ),
        (.list(ListRequest(id: 2)), #"{"id":2,"t":"list"}"#),
        (
            .listOK(ListOK(re: 2, projects: [
                ProjectSummary(
                    id: "p1", name: "2026-12-01 10.00.00.sc", title: "Walkthrough", createdAt: "2026-12-01T10:00:00Z",
                    durationNs: 2_000_000_000, bytes: 4096, rev: sha, state: .ready, poster: PosterInfo(bytes: 900, sha256: sha)),
                ProjectSummary(
                    id: "p2", name: "b.sc", title: "", createdAt: "2026-12-01T11:00:00Z", durationNs: 0, bytes: 0, rev: nil,
                    state: .recording, poster: nil),
            ])),
            #"{"projects":[{"bytes":4096,"created_at":"2026-12-01T10:00:00Z","duration_ns":2000000000,"id":"p1","name":"2026-12-01 10.00.00.sc","poster":{"bytes":900,"sha256":"\#(sha)"},"rev":"\#(sha)","state":"ready","title":"Walkthrough"},{"bytes":0,"created_at":"2026-12-01T11:00:00Z","duration_ns":0,"id":"p2","name":"b.sc","poster":null,"rev":null,"state":"recording","title":""}],"re":2,"t":"list_ok"}"#
        ),
        (.manifest(ManifestRequest(id: 3, project: "p1")), #"{"id":3,"project":"p1","t":"manifest"}"#),
        (
            .manifestOK(ManifestOK(re: 3, project: "p1", rev: sha, totalBytes: 30, files: [
                FileEntry(path: "tracks/screen.mp4", bytes: 20, sha256: sha),
                FileEntry(path: "project.json", bytes: 10, sha256: sha),
            ])),
            #"{"files":[{"bytes":20,"path":"tracks/screen.mp4","sha256":"\#(sha)"},{"bytes":10,"path":"project.json","sha256":"\#(sha)"}],"project":"p1","re":3,"rev":"\#(sha)","t":"manifest_ok","total_bytes":30}"#
        ),
        (
            .get(GetRequest(id: 4, project: "p1", rev: sha, path: "tracks/screen.mp4", offset: 8)),
            #"{"id":4,"offset":8,"path":"tracks/screen.mp4","project":"p1","rev":"\#(sha)","t":"get"}"#
        ),
        (.getOK(GetOK(re: 4, bytes: 20, offset: 8)), #"{"bytes":20,"offset":8,"re":4,"t":"get_ok"}"#),
        (.getEnd(GetEnd(re: 4, sha256: sha)), #"{"re":4,"sha256":"\#(sha)","t":"get_end"}"#),
        (.done(DoneRequest(id: 5, project: "p1", rev: sha)), #"{"id":5,"project":"p1","rev":"\#(sha)","t":"done"}"#),
        (.doneOK(DoneOK(re: 5)), #"{"re":5,"t":"done_ok"}"#),
        (.ping(Ping(id: 6)), #"{"id":6,"t":"ping"}"#),
        (.pong(Pong(re: 6)), #"{"re":6,"t":"pong"}"#),
        (
            .pair(PairRequest(id: 7, macID: "89abcdef", macName: "Ada’s Mac mini")),
            #"{"id":7,"mac_id":"89abcdef","mac_name":"Ada’s Mac mini","t":"pair"}"#
        ),
        (
            .pairOK(PairOK(re: 7, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", key: key)),
            #"{"device_id":"0123abcd","device_name":"Test iPhone","key":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","model":"iPhone18,1","re":7,"t":"pair_ok"}"#
        ),
        (.pairDone(PairDone()), #"{"t":"pair_done"}"#),
        (.bye(Bye(reason: .background)), #"{"reason":"background","t":"bye"}"#),
        (.bye(Bye(reason: .done)), #"{"reason":"done","t":"bye"}"#),
        (.bye(Bye(reason: .user)), #"{"reason":"user","t":"bye"}"#),
        (
            .error(ErrorMessage(re: 4, code: .changed, message: "the project changed")),
            #"{"code":"changed","message":"the project changed","re":4,"t":"error"}"#
        ),
        (
            .error(ErrorMessage(re: 1, code: .versionUnsupported, message: "proto", min: 1, max: 1)),
            #"{"code":"version_unsupported","max":1,"message":"proto","min":1,"re":1,"t":"error"}"#
        ),
        (.error(ErrorMessage(re: nil, code: .busy, message: "busy")), #"{"code":"busy","message":"busy","t":"error"}"#),
    ]

    func testGoldenBytes() throws {
        for (message, json) in Self.golden {
            let bytes = try message.encoded()
            XCTAssertEqual(String(decoding: bytes, as: UTF8.self), json, message.t)
        }
    }

    func testRoundTrip() throws {
        for (message, json) in Self.golden {
            XCTAssertEqual(try Message.decode(Data(json.utf8)), message, message.t)
            XCTAssertEqual(try Message.decode(try message.encoded()), message, message.t)
        }
    }

    func testEveryTypeIsCovered() {
        let covered = Set(Self.golden.map { $0.0.t })
        XCTAssertEqual(covered, Set(Message.allTypes))
        XCTAssertEqual(Message.allTypes.count, 18)
    }

    func testEveryErrorCodeRoundTrips() throws {
        let names = [
            "version_unsupported", "bad_request", "unknown_type", "not_found", "not_ready", "changed", "busy", "io",
            "too_large", "canceled", "internal",
        ]
        XCTAssertEqual(LinkErrorCode.all.map(\.rawValue), names)
        for code in LinkErrorCode.all {
            let m = Message.error(ErrorMessage(re: 9, code: code, message: "m"))
            XCTAssertEqual(try Message.decode(try m.encoded()), m)
        }
    }

    func testIdAndRe() {
        let requests = Self.golden.filter { $0.0.id != nil }.map(\.0.t)
        XCTAssertEqual(Set(requests), ["hello", "list", "manifest", "get", "done", "ping", "pair"])
        let replies = Self.golden.filter { $0.0.re != nil }.map(\.0.t)
        XCTAssertEqual(Set(replies), ["hello_ok", "list_ok", "manifest_ok", "get_ok", "get_end", "done_ok", "pong", "pair_ok", "error"])
    }

    func testUnknownKeysAreIgnored() throws {
        let m = try Message.decode(Data(#"{"t":"ping","id":3,"future":{"x":[1,2]}}"#.utf8))
        XCTAssertEqual(m, .ping(Ping(id: 3)))
    }

    func testKeyOrderDoesNotMatter() throws {
        let m = try Message.decode(Data(#"{"offset":0,"t":"get","rev":"r","id":1,"path":"a","project":"p"}"#.utf8))
        XCTAssertEqual(m, .get(GetRequest(id: 1, project: "p", rev: "r", path: "a", offset: 0)))
    }

    func testUnknownTypeKeepsId() throws {
        XCTAssertEqual(try Message.decode(Data(#"{"t":"teleport","id":12}"#.utf8)), .unknown(t: "teleport", id: 12))
        XCTAssertEqual(try Message.decode(Data(#"{"t":"teleport"}"#.utf8)), .unknown(t: "teleport", id: nil))
    }

    func testUnknownCodesAndStatesSurvive() throws {
        let m = try Message.decode(Data(#"{"t":"error","code":"from_the_future","message":""}"#.utf8))
        guard case .error(let e) = m else { return XCTFail("\(m)") }
        XCTAssertEqual(e.code.rawValue, "from_the_future")
        XCTAssertNil(e.re)
    }

    func testMalformedInput() {
        XCTAssertThrowsError(try Message.decode(Data("not json".utf8))) {
            guard case LinkProtocolError.badJSON = $0 else { return XCTFail("\($0)") }
        }
        XCTAssertThrowsError(try Message.decode(Data(#"{"id":1}"#.utf8))) {
            guard case LinkProtocolError.badJSON = $0 else { return XCTFail("\($0)") }
        }
        XCTAssertThrowsError(try Message.decode(Data("[1]".utf8)))
        XCTAssertThrowsError(try Message.decode(Data(#"{"t":"get","id":1,"project":"p"}"#.utf8))) {
            XCTAssertEqual($0 as? LinkProtocolError, .badMessage(t: "get", detail: "missing rev"))
        }
        XCTAssertThrowsError(try Message.decode(Data(#"{"t":"ping","id":"one"}"#.utf8)))
        XCTAssertThrowsError(try Message.decode(Data(#"{"t":"pair_ok","re":1,"device_id":"d","device_name":"n","model":"m","key":"%%"}"#.utf8)))
    }

    func testListNullsAreExplicit() throws {
        let p = ProjectSummary(
            id: "p", name: "n", title: "t", createdAt: "c", durationNs: 1, bytes: 2, rev: nil, state: .busy, poster: nil)
        let text = String(decoding: try Message.listOK(ListOK(re: 1, projects: [p])).encoded(), as: UTF8.self)
        XCTAssertTrue(text.contains(#""rev":null"#))
        XCTAssertTrue(text.contains(#""poster":null"#))
    }
}
