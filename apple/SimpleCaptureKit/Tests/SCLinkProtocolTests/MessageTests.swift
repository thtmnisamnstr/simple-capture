import Foundation
import SCLinkProtocol
import XCTest

final class MessageTests: XCTestCase {
    static let key = Data(0..<32)
    static let sha = String(repeating: "a", count: 64)
    static let token = "0123456789abcdef0123456789abcdef"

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
        (.exports(ExportsRequest(id: 8)), #"{"id":8,"t":"exports"}"#),
        (
            .exportsOK(ExportsOK(re: 8, exports: [
                ExportSummary(id: "Demo.mp4", name: "Demo.mp4", bytes: 1234, createdAt: "2026-12-03T09:00:00Z", kind: .video),
                ExportSummary(id: "Loop.gif", name: "Loop.gif", bytes: 99, createdAt: "2026-12-02T09:00:00Z", kind: .gif),
            ])),
            #"{"exports":[{"bytes":1234,"created_at":"2026-12-03T09:00:00Z","id":"Demo.mp4","kind":"video","name":"Demo.mp4"},{"bytes":99,"created_at":"2026-12-02T09:00:00Z","id":"Loop.gif","kind":"gif","name":"Loop.gif"}],"re":8,"t":"exports_ok"}"#
        ),
        (.getExport(GetExportRequest(id: 9, export: "Demo.mp4", offset: 0)), #"{"export":"Demo.mp4","id":9,"offset":0,"t":"get_export"}"#),
        (
            .putBegin(PutBegin(id: 10, kind: .project, name: "Take.sc", totalBytes: 30, files: [
                FileEntry(path: "tracks/screen.mp4", bytes: 20, sha256: sha), FileEntry(path: "project.json", bytes: 10, sha256: sha),
            ])),
            #"{"files":[{"bytes":20,"path":"tracks/screen.mp4","sha256":"\#(sha)"},{"bytes":10,"path":"project.json","sha256":"\#(sha)"}],"id":10,"kind":"project","name":"Take.sc","t":"put_begin","total_bytes":30}"#
        ),
        (
            .putBeginOK(PutBeginOK(re: 10, token: token, have: [PutHave(path: "tracks/screen.mp4", bytes: 8), PutHave(path: "project.json", bytes: 0)])),
            #"{"have":[{"bytes":8,"path":"tracks/screen.mp4"},{"bytes":0,"path":"project.json"}],"re":10,"t":"put_begin_ok","token":"\#(token)"}"#
        ),
        (
            .put(PutRequest(id: 11, token: token, path: "tracks/screen.mp4", offset: 8)),
            #"{"id":11,"offset":8,"path":"tracks/screen.mp4","t":"put","token":"\#(token)"}"#
        ),
        (.putOK(PutOK(re: 11)), #"{"re":11,"t":"put_ok"}"#),
        (.putEnd(PutEnd(id: 12, token: token, path: "tracks/screen.mp4")), #"{"id":12,"path":"tracks/screen.mp4","t":"put_end","token":"\#(token)"}"#),
        (.putEndOK(PutEndOK(re: 12)), #"{"re":12,"t":"put_end_ok"}"#),
        (.putCommit(PutCommit(id: 13, token: token)), #"{"id":13,"t":"put_commit","token":"\#(token)"}"#),
        (.putCommitOK(PutCommitOK(re: 13, name: "Take 2.sc", already: false)), #"{"already":false,"name":"Take 2.sc","re":13,"t":"put_commit_ok"}"#),
        (.putCancel(PutCancel(id: 14, token: token)), #"{"id":14,"t":"put_cancel","token":"\#(token)"}"#),
        (.putCancelOK(PutCancelOK(re: 14)), #"{"re":14,"t":"put_cancel_ok"}"#),
        (
            .putBegin(PutBegin(id: 15, kind: .export, name: "Demo.mp4", totalBytes: 20, files: [FileEntry(path: "Demo.mp4", bytes: 20, sha256: sha)])),
            #"{"files":[{"bytes":20,"path":"Demo.mp4","sha256":"\#(sha)"}],"id":15,"kind":"export","name":"Demo.mp4","t":"put_begin","total_bytes":20}"#
        ),
        // ADR-076: who the client is, roles, sealed pairing both ways.
        (
            .hello(Hello(id: 1, role: "mac", app: "sc-companion 1", deviceID: "89abcdef0011223344556677", deviceName: "Ada’s Mac", model: "Mac14,2")),
            #"{"app":"sc-companion 1","device_id":"89abcdef0011223344556677","device_name":"Ada’s Mac","id":1,"model":"Mac14,2","proto":[1],"role":"mac","t":"hello"}"#
        ),
        (
            .helloOK(HelloOK(re: 1, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0", role: "phone")),
            #"{"app":"simple-capture 0.1.0","device_id":"0123abcd","device_name":"Test iPhone","features":[],"max_chunk":262144,"model":"iPhone18,1","proto":1,"re":1,"role":"phone","t":"hello_ok"}"#
        ),
        (
            .pair(PairRequest(
                id: 7, macID: "89abcdef", macName: "Ada’s Mac", deviceID: "89abcdef0011223344556677", deviceName: "Ada’s Mac", model: "Mac14,2",
                role: "mac", epk: key)),
            #"{"device_id":"89abcdef0011223344556677","device_name":"Ada’s Mac","epk":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","id":7,"mac_id":"89abcdef","mac_name":"Ada’s Mac","model":"Mac14,2","role":"mac","t":"pair"}"#
        ),
        (
            .pairOK(PairOK(
                re: 7, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", key: nil, role: "phone", epk: key,
                sealed: Data([1, 2, 3]), confirm: Data([4, 5]))),
            #"{"confirm":"BAU=","device_id":"0123abcd","device_name":"Test iPhone","epk":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","model":"iPhone18,1","re":7,"role":"phone","sealed":"AQID","t":"pair_ok"}"#
        ),
        (.pairKey(PairKey(id: 8, sealed: Data([1, 2, 3]), confirm: Data([4, 5]))), #"{"confirm":"BAU=","id":8,"sealed":"AQID","t":"pair_key"}"#),
        (.pairKeyOK(PairKeyOK(re: 8)), #"{"re":8,"t":"pair_key_ok"}"#),
        // ADR-085: feature "remote".
        (.remoteState(RemoteStateRequest(id: 20, since: 0, waitMs: 20000)), #"{"id":20,"since":0,"t":"remote_state","wait_ms":20000}"#),
        (
            .remoteStateOK(RemoteStateOK(re: 20, seq: 7, state: RemoteState(
                phase: .recording, elapsedNs: 42_000_000_000, sourceName: "Built-in Display",
                camera: RemoteCamera(present: true, visible: false),
                can: RemoteCan(record: true, pause: true, switch: true, camera: true, mark: true), markers: 2))),
            #"{"re":20,"seq":7,"state":{"camera":{"present":true,"visible":false},"can":{"camera":true,"mark":true,"pause":true,"record":true,"switch":true},"elapsed_ns":42000000000,"markers":2,"phase":"recording","source_name":"Built-in Display"},"t":"remote_state_ok"}"#
        ),
        (
            .remoteStateOK(RemoteStateOK(re: 21, seq: 8, state: RemoteState(phase: .countdown, countdownLeft: 3))),
            #"{"re":21,"seq":8,"state":{"camera":{"present":false,"visible":false},"can":{"camera":false,"mark":false,"pause":false,"record":false,"switch":false},"countdown_left":3,"elapsed_ns":0,"markers":0,"phase":"countdown"},"t":"remote_state_ok"}"#
        ),
        (
            .remoteStateOK(RemoteStateOK(re: 22, seq: 9, state: RemoteState(phase: .failed, error: "No screen recording permission"))),
            #"{"re":22,"seq":9,"state":{"camera":{"present":false,"visible":false},"can":{"camera":false,"mark":false,"pause":false,"record":false,"switch":false},"elapsed_ns":0,"error":"No screen recording permission","markers":0,"phase":"failed"},"t":"remote_state_ok"}"#
        ),
        (.remoteAction(RemoteActionRequest(id: 23, action: .stop)), #"{"action":"stop","id":23,"t":"remote_action"}"#),
        (
            .remoteAction(RemoteActionRequest(id: 24, action: .mark, expect: .recording, label: "Intro done")),
            #"{"action":"mark","expect":"recording","id":24,"label":"Intro done","t":"remote_action"}"#
        ),
        (
            .remoteAction(RemoteActionRequest(id: 25, action: .switch, expect: .paused, source: "69733382")),
            #"{"action":"switch","expect":"paused","id":25,"source":"69733382","t":"remote_action"}"#
        ),
        (
            .remoteActionOK(RemoteActionOK(re: 23, seq: 10, state: RemoteState(phase: .stopping), pending: true)),
            #"{"pending":true,"re":23,"seq":10,"state":{"camera":{"present":false,"visible":false},"can":{"camera":false,"mark":false,"pause":false,"record":false,"switch":false},"elapsed_ns":0,"markers":0,"phase":"stopping"},"t":"remote_action_ok"}"#
        ),
        (.remoteSources(RemoteSourcesRequest(id: 26)), #"{"id":26,"t":"remote_sources"}"#),
        (
            .remoteSourcesOK(RemoteSourcesOK(re: 26, sources: [
                RemoteSource(id: "69733382", name: "Built-in Retina Display", current: true),
                RemoteSource(id: "2", name: "LG UltraFine", current: false),
            ], pickOnMac: true)),
            #"{"pick_on_mac":true,"re":26,"sources":[{"current":true,"id":"69733382","kind":"display","name":"Built-in Retina Display"},{"current":false,"id":"2","kind":"display","name":"LG UltraFine"}],"t":"remote_sources_ok"}"#
        ),
        (
            .error(ErrorMessage(re: 23, code: .forbidden, message: "remote control is off on this Mac")),
            #"{"code":"forbidden","message":"remote control is off on this Mac","re":23,"t":"error"}"#
        ),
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
        XCTAssertEqual(Message.allTypes.count, 39)
    }

    func testEveryErrorCodeRoundTrips() throws {
        let names = [
            "version_unsupported", "bad_request", "unknown_type", "not_found", "not_ready", "changed", "busy", "io",
            "too_large", "canceled", "internal", "forbidden", "no_space",
        ]
        XCTAssertEqual(LinkErrorCode.all.map(\.rawValue), names)
        for code in LinkErrorCode.all {
            let m = Message.error(ErrorMessage(re: 9, code: code, message: "m"))
            XCTAssertEqual(try Message.decode(try m.encoded()), m)
        }
    }

    func testIdAndRe() {
        let requests = Self.golden.filter { $0.0.id != nil }.map(\.0.t)
        XCTAssertEqual(
            Set(requests),
            ["hello", "list", "manifest", "get", "done", "ping", "pair", "exports", "get_export", "put_begin", "put", "put_end", "put_commit",
             "put_cancel", "pair_key", "remote_state", "remote_action", "remote_sources"])
        let replies = Self.golden.filter { $0.0.re != nil }.map(\.0.t)
        XCTAssertEqual(
            Set(replies),
            ["hello_ok", "list_ok", "manifest_ok", "get_ok", "get_end", "done_ok", "pong", "pair_ok", "error", "exports_ok", "put_begin_ok",
             "put_ok", "put_end_ok", "put_commit_ok", "put_cancel_ok", "pair_key_ok", "remote_state_ok", "remote_action_ok",
             "remote_sources_ok"])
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

    func testUnknownRemoteValuesSurviveAndStateKeysAreOptional() throws {
        let m = try Message.decode(Data(
            #"{"t":"remote_state_ok","re":1,"seq":2,"state":{"phase":"rehearsing","elapsed_ns":5,"camera":{"present":false,"visible":false},"can":{"record":false,"pause":false,"switch":false,"camera":false,"mark":false,"zoom":true},"markers":0,"future":1}}"#
                .utf8))
        guard case .remoteStateOK(let ok) = m else { return XCTFail("\(m)") }
        XCTAssertEqual(ok.state.phase.rawValue, "rehearsing")
        XCTAssertNil(ok.state.countdownLeft)
        XCTAssertNil(ok.state.sourceName)
        let a = try Message.decode(Data(#"{"t":"remote_action","id":3,"action":"zoom"}"#.utf8))
        XCTAssertEqual(a, .remoteAction(RemoteActionRequest(id: 3, action: RemoteActionKind(rawValue: "zoom"))))
        let e = try Message.decode(Data(#"{"t":"error","re":3,"code":"no_space","message":"full"}"#.utf8))
        XCTAssertEqual(e, .error(ErrorMessage(re: 3, code: .noSpace, message: "full")))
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

final class PushVocabularyTests: XCTestCase {
    func testExportKindFromExtension() {
        XCTAssertEqual(ExportKind.of(fileName: "a.mp4"), .video)
        XCTAssertEqual(ExportKind.of(fileName: "a.MOV"), .video)
        XCTAssertEqual(ExportKind.of(fileName: "a b.m4v"), .video)
        XCTAssertEqual(ExportKind.of(fileName: "loop.gif"), .gif)
        XCTAssertNil(ExportKind.of(fileName: "notes.txt"))
        XCTAssertNil(ExportKind.of(fileName: "mp4"))
        XCTAssertNil(ExportKind.of(fileName: ".mp4"))
    }

    func testNames() {
        XCTAssertTrue(LinkPath.isValidName("Take 1.sc"))
        XCTAssertTrue(LinkPath.isValidName("Café.mp4"))
        XCTAssertFalse(LinkPath.isValidName("a/b.mp4"))
        XCTAssertFalse(LinkPath.isValidName(".hidden.mp4"))
        XCTAssertFalse(LinkPath.isValidName(".."))
        XCTAssertFalse(LinkPath.isValidName(""))
        XCTAssertFalse(LinkPath.isValidName("Cafe\u{301}.mp4"), "not NFC")
    }

    func testUnknownPushKindSurvives() throws {
        let m = try Message.decode(Data(#"{"t":"put_begin","id":1,"kind":"album","name":"x","total_bytes":0,"files":[]}"#.utf8))
        guard case .putBegin(let p) = m else { return XCTFail("\(m)") }
        XCTAssertEqual(p.kind.rawValue, "album")
    }
}
