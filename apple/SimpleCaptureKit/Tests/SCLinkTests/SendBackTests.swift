import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

/// ADR-096 over loopback: a project copied from a device, edited, and sent back to take the
/// original's place, with peers of this build and of the build before it.
final class SendBackTests: XCTestCase {
    var dir: URL!
    var library: URL { dir.appendingPathComponent("mac/library") }
    var staging: URL { dir.appendingPathComponent("mac/.staging") }
    let screen = Fixture.bytes(900_000, seed: 1)

    override func setUp() async throws {
        dir = try Fixture.tempDir("sclink-back")
        try write(library.appendingPathComponent("Take.sc"), ["tracks/screen.mp4": screen, "project.json": json("p1", "Take")])
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    private func json(_ id: String, _ title: String) -> Data {
        Data(#"{"schema_version":1,"id":"\#(id)","title":"\#(title)","created_at":"2026-12-23T10:00:00Z","state":"finalized"}"#.utf8)
    }

    private func write(_ folder: URL, _ files: [String: Data]) throws {
        for (path, data) in files {
            let url = folder.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
    }

    /// The phone's edited copy: the same screen track, a new camera take and a new title.
    private func edited() throws -> URL {
        let folder = dir.appendingPathComponent("phone/Take.sc")
        try write(folder, [
            "tracks/screen.mp4": screen, "tracks/take.mov": Fixture.bytes(50_000, seed: 9), "project.json": json("p1", "Edited"),
        ])
        return folder
    }

    /// Records how each project was landed and answers with `answer`.
    private final class Receiver: LinkReceiver {
        let replacesOriginals: Bool
        let calls = Box<[String]>([])
        let answer: @Sendable (_ attempt: Int) throws -> LandResult

        init(replaces: Bool = true, _ answer: @escaping @Sendable (Int) throws -> LandResult) {
            replacesOriginals = replaces
            self.answer = answer
        }

        private func landed(_ how: String, _ staged: URL) throws -> LandResult {
            let files = try DirectoryLinkReceiver.contents(of: staged).keys.sorted().joined(separator: ",")
            calls.set(calls.get + ["\(how) \(files)"])
            return try answer(calls.get.count)
        }

        func land(kind: PushKind, name: String, staged: URL) async throws -> LandResult { try landed("copy", staged) }

        func land(back staged: URL, name: String, replaces: String, from sender: ConnectedPeer?) async throws -> LandResult {
            try landed("back:\(replaces)", staged)
        }

        func freeBytes() -> Int64? { nil }
    }

    private func serve(_ receiver: Receiver) async throws -> (LinkServer, UInt16) {
        let (server, port, _) = try await Fixture.server(
            DirectoryProjectProvider(root: library), exports: DirectoryExportProvider(folder: dir), receiver: receiver, stagingRoot: staging)
        return (server, port)
    }

    private let all = "project.json,tracks/screen.mp4,tracks/take.mov"

    func testSendingBackSendsOnlyWhatChangedAndSaysItReplaced() async throws {
        let rev = String(repeating: "a", count: 64)
        let receiver = Receiver { _ in LandResult(name: "Take.sc", already: false, replaced: true, rev: rev) }
        let (server, port) = try await serve(receiver)
        let client = try await Fixture.connect(port)
        let features = await client.peer.features
        XCTAssertTrue(features.contains(LinkFeature.sendBack))
        let seen = Box<[PullProgress]>([])
        let result = try await client.push(kind: .project, source: try edited(), replaces: "p1") { p in seen.set(seen.get + [p]) }
        XCTAssertEqual(result, LandResult(name: "Take.sc", already: false, replaced: true, rev: rev))
        XCTAssertEqual(seen.get.first?.doneBytes, Int64(screen.count), "the screen track is already on the Mac")
        XCTAssertEqual(receiver.calls.get, ["back:p1 \(all)"])
        XCTAssertEqual(try Data(contentsOf: library.appendingPathComponent("Take.sc/tracks/screen.mp4")), screen, "the original is only read")
        await client.close()
        await server.stop()
    }

    func testAnOriginalInUseKeepsWhatWasSentForTheNextTry() async throws {
        let receiver = Receiver { attempt in
            guard attempt > 1 else { throw ReceiverError.inUse("Take is open") }
            return LandResult(name: "Take 2.sc", already: false, kept: "changed")
        }
        let (server, port) = try await serve(receiver)
        let client = try await Fixture.connect(port)
        let source = try edited()
        do {
            _ = try await client.push(kind: .project, source: source, replaces: "p1")
            XCTFail("in use")
        } catch let e as LinkClientError {
            XCTAssertEqual(e, .remote(.notReady, "Take is open"))
        }
        let seen = Box<[PullProgress]>([])
        let result = try await client.push(kind: .project, source: source, replaces: "p1") { p in seen.set(seen.get + [p]) }
        XCTAssertEqual(result, LandResult(name: "Take 2.sc", already: false, kept: "changed"))
        XCTAssertEqual(seen.get.first?.doneBytes, seen.get.first?.totalBytes, "nothing is sent twice")
        await client.close()
        await server.stop()
    }

    func testANewClientSendsAnOlderDeviceACopy() async throws {
        let receiver = Receiver(replaces: false) { _ in LandResult(name: "Take 2.sc", already: false) }
        let (server, port) = try await serve(receiver)
        let client = try await Fixture.connect(port)
        let features = await client.peer.features
        XCTAssertFalse(features.contains(LinkFeature.sendBack))
        let result = try await client.push(kind: .project, source: try edited(), replaces: "p1")
        XCTAssertEqual(result, LandResult(name: "Take 2.sc", already: false))
        XCTAssertEqual(receiver.calls.get, ["copy \(all)"])
        await client.close()
        await server.stop()
    }

    func testAnOlderClientStillSendsACopyToANewDevice() async throws {
        let receiver = Receiver { _ in LandResult(name: "Take 2.sc", already: false) }
        let (server, port) = try await serve(receiver)
        let client = try await Fixture.connect(port)
        let result = try await client.push(kind: .project, source: try edited())
        XCTAssertEqual(result, LandResult(name: "Take 2.sc", already: false))
        XCTAssertEqual(receiver.calls.get, ["copy \(all)"])
        await client.close()
        await server.stop()
    }
}
