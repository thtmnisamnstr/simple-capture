import CryptoKit
import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

/// ADR-091 over loopback: the serving side reports bytes of what moves through it, and received
/// files are hashed while they are written.
final class ServedProgressTests: XCTestCase {
    static let mac = DeviceInfo(
        deviceID: "89abcdef00112233445566778899aabb", deviceName: "Ada’s Mac", model: "Mac14,2", app: "sc-companion 1",
        role: LinkConstants.roleMac)

    var dir: URL!
    var projects: URL { dir.appendingPathComponent("phone/projects") }
    var exports: URL { dir.appendingPathComponent("phone/exports") }
    var staging: URL { dir.appendingPathComponent("phone/.staging") }

    override func setUp() async throws {
        dir = try Fixture.tempDir("sclink-progress")
        for d in [projects, exports] { try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true) }
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    func server() async throws -> (LinkServer, UInt16, EventLog) {
        try await Fixture.server(
            DirectoryProjectProvider(root: projects), maxChunk: 8192, exports: DirectoryExportProvider(folder: exports),
            receiver: DirectoryLinkReceiver(projects: projects, exports: exports), stagingRoot: staging, progressInterval: .zero)
    }

    func connect(_ port: UInt16) async throws -> LinkClient {
        var o = Fixture.options
        o.identity = Self.mac
        return try await Fixture.connect(port, options: o)
    }

    static func progress(_ log: EventLog, _ id: String) async -> [ServedTransfer] {
        await log.events.compactMap {
            if case .transferProgress(let t) = $0, t.id == id { return t }
            return nil
        }
    }

    static func ended(_ log: EventLog, _ id: String) async -> [Bool] {
        await log.events.compactMap {
            if case .transferEnded(let t, let completed) = $0, t.id == id { return completed }
            return nil
        }
    }

    static func isEnd(_ e: LinkServerEvent) -> Bool {
        if case .transferEnded = e { return true }
        return false
    }

    func macProject(screen: Data) throws -> URL {
        let folder = dir.appendingPathComponent("mac/Take.sc")
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try screen.write(to: folder.appendingPathComponent("tracks/screen.mp4"))
        try Fixture.bytes(30_001, seed: 2).write(to: folder.appendingPathComponent("tracks/mic.m4a"))
        try Data(#"{"schema_version":1,"id":"m1","state":"finalized"}"#.utf8).write(to: folder.appendingPathComponent("project.json"))
        return folder
    }

    func assertClimbs(_ seen: [ServedTransfer], to total: Int64, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertGreaterThan(seen.count, 2, "several reports", file: file, line: line)
        XCTAssertEqual(zip(seen, seen.dropFirst()).filter { $0.doneBytes > $1.doneBytes }.count, 0, "never goes back", file: file, line: line)
        XCTAssertEqual(seen.last?.doneBytes, total, file: file, line: line)
        XCTAssertEqual(Set(seen.map(\.totalBytes)), [total], file: file, line: line)
    }

    func testAPushReportsProgressWhereItIsReceived() async throws {
        let source = try macProject(screen: Fixture.bytes(200_000, seed: 1))
        let (server, port, log) = try await server()
        let client = try await connect(port)
        let landed = try await client.push(kind: .project, source: source)
        XCTAssertEqual(landed.name, "Take.sc")
        try await log.wait { if case .received = $0 { return true } else { return false } }

        let total = try LinkClient.pushItems(kind: .project, source: source).items.reduce(Int64(0)) { $0 + $1.entry.bytes }
        let ids = await log.events.compactMap { e -> String? in
            if case .transferProgress(let t) = e { return t.id }
            return nil
        }
        let id = try XCTUnwrap(ids.first)
        XCTAssertTrue(id.hasPrefix("push:"))
        let seen = await Self.progress(log, id)
        assertClimbs(seen, to: total)
        XCTAssertEqual(seen.first?.doneBytes, 0)
        XCTAssertEqual(seen.first?.direction, .receiving)
        XCTAssertEqual(seen.first?.kind, .project)
        XCTAssertEqual(seen.first?.name, "Take.sc")
        XCTAssertEqual(seen.first?.peer?.deviceName, "Ada’s Mac")
        let ended = await Self.ended(log, id)
        XCTAssertEqual(ended, [true])
        // The end comes before `received`, which says what the item is called here.
        let order = await log.events.compactMap { e -> String? in
            switch e {
            case .transferEnded: "ended"
            case .received: "received"
            default: nil
            }
        }
        XCTAssertEqual(order, ["ended", "received"])
        await client.close()
        await server.stop()
    }

    func testAPullAndAVideoReportProgressWhereTheyAreSent() async throws {
        let screen = Fixture.bytes(120_000, seed: 3)
        try Fixture.project(in: projects, folder: "2026-12-01 10.00.00.sc", id: "p1", files: ["tracks/screen.mp4": screen])
        let demo = Fixture.bytes(50_000, seed: 4)
        try demo.write(to: exports.appendingPathComponent("Demo.mp4"))
        let (server, port, log) = try await server()
        let client = try await connect(port)

        let part = dir.appendingPathComponent("mac/p1.part")
        let m = try await client.pull(project: "p1", into: part)
        let seen = await Self.progress(log, "project:p1")
        assertClimbs(seen, to: m.totalBytes)
        XCTAssertEqual(seen.first?.direction, .sending)
        XCTAssertEqual(seen.first?.name, "p1")
        let before = await Self.ended(log, "project:p1")
        XCTAssertEqual(before, [], "still the copy in hand until it is marked done")
        try await client.done(project: "p1", rev: m.rev)
        try await log.wait { $0 == .markedDone(project: "p1", rev: m.rev) }
        let ended = await Self.ended(log, "project:p1")
        XCTAssertEqual(ended, [true])

        _ = try await client.pullExport(id: "Demo.mp4", to: dir.appendingPathComponent("mac/videos"))
        try await log.wait { e in
            if case .transferEnded(let t, true) = e { return t.id == "export:Demo.mp4" }
            return false
        }
        let video = await Self.progress(log, "export:Demo.mp4")
        assertClimbs(video, to: Int64(demo.count))
        XCTAssertEqual(video.first?.kind, .export)

        // Posters are not copies anyone waits for.
        _ = try? await client.get(project: "p1", rev: "", path: LinkConstants.posterPath, to: dir.appendingPathComponent("poster.jpg"))
        let all = await log.events.filter {
            if case .transferProgress(let t) = $0 { return !["project:p1", "export:Demo.mp4"].contains(t.id) }
            return false
        }
        XCTAssertEqual(all, [])
        await client.close()
        await server.stop()
    }

    /// A push cut off midway ends on this side without being completed; the next connection
    /// resumes it under the same id, starting from what is staged.
    func testAPushCutOffEndsUncompletedAndResumesAboveZero() async throws {
        let source = try macProject(screen: Fixture.bytes(400_000, seed: 5))
        let (server, port, log) = try await server()
        let client = try await connect(port)
        let dropped = Box(false)
        do {
            _ = try await client.push(kind: .project, source: source) { p in
                guard !dropped.get, p.doneBytes > 100_000 else { return }
                dropped.set(true)
                let sem = DispatchSemaphore(value: 0)
                Task.detached {
                    await server.disconnect(reason: .user)
                    sem.signal()
                }
                _ = sem.wait(timeout: .now() + 5)
            }
            XCTFail("the push must fail when the connection drops")
        } catch {}
        try await log.wait(Self.isEnd)
        let first = await log.events.compactMap { e -> (ServedTransfer, Bool)? in
            if case .transferEnded(let t, let c) = e { return (t, c) }
            return nil
        }
        let (cut, completed) = try XCTUnwrap(first.first)
        XCTAssertFalse(completed)
        XCTAssertGreaterThan(cut.doneBytes, 0)
        XCTAssertLessThan(cut.doneBytes, cut.totalBytes)

        let again = try await connect(port)
        _ = try await again.push(kind: .project, source: source)
        let events = await log.events
        let cutAt = try XCTUnwrap(events.firstIndex(where: Self.isEnd))
        var resumed: ServedTransfer?
        for e in events[(cutAt + 1)...] {
            if case .transferProgress(let t) = e, resumed == nil { resumed = t }
        }
        XCTAssertEqual(resumed?.id, cut.id)
        XCTAssertGreaterThan(try XCTUnwrap(resumed).doneBytes, 0, "the second connection starts from what was staged")
        let ended = await Self.ended(log, cut.id)
        XCTAssertEqual(ended, [false, true])
        await again.close()
        await server.stop()
    }

    // MARK: - Hashing while writing

    func testADownloadIsHashedWhileItIsWrittenAndAResumeHashesOnlyWhatWasThere() async throws {
        let screen = Fixture.bytes(300_000, seed: 6)
        try Fixture.project(in: projects, folder: "2026-12-01 10.00.00.sc", id: "p1", files: ["tracks/screen.mp4": screen])
        let (server, port, _) = try await server()
        let client = try await connect(port)
        let m = try await client.manifest(project: "p1")
        let out = dir.appendingPathComponent("out")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

        let fresh = out.appendingPathComponent("fresh.mp4")
        try await client.get(project: "p1", rev: m.rev, path: "tracks/screen.mp4", to: fresh)
        XCTAssertEqual(try Data(contentsOf: fresh), screen)
        let afterFresh = await client.bytesHashedFromDisk
        XCTAssertEqual(afterFresh, 0, "nothing read back after writing")

        let resumed = out.appendingPathComponent("resumed.mp4")
        try screen.prefix(123_457).write(to: resumed)
        let from = try await client.get(project: "p1", rev: m.rev, path: "tracks/screen.mp4", to: resumed)
        XCTAssertEqual(from, 123_457)
        XCTAssertEqual(try Data(contentsOf: resumed), screen)
        XCTAssertEqual(try FileHash.sha256(of: resumed), m.files.first { $0.path == "tracks/screen.mp4" }?.sha256)
        let afterResume = await client.bytesHashedFromDisk
        XCTAssertEqual(afterResume, 123_457, "the existing part read once")

        // A damaged part already on disk is caught exactly as hashing the finished file would.
        let damaged = out.appendingPathComponent("damaged.mp4")
        var bad = screen.prefix(50_000)
        bad[bad.startIndex + 10] ^= 0xFF
        try bad.write(to: damaged)
        do {
            try await client.get(project: "p1", rev: m.rev, path: "tracks/screen.mp4", to: damaged)
            XCTFail("a damaged prefix must not pass")
        } catch LinkClientError.shaMismatch(let path, let expected, let actual) {
            XCTAssertEqual(path, "tracks/screen.mp4")
            XCTAssertNotEqual(expected, actual)
            XCTAssertEqual(actual, FileHash.sha256(of: Data(bad) + screen.dropFirst(50_000)))
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: damaged.path), "deleted, as before")
        await client.close()
        await server.stop()
    }

    func testTheStagingChecksTheHashWorkedOutWhileWriting() async throws {
        let inbox = StagingInbox(root: staging)
        let data = Fixture.bytes(100_000, seed: 7)
        let file = FileEntry(path: "Clip.mp4", bytes: Int64(data.count), sha256: FileHash.sha256(of: data))
        let (token, have) = try await inbox.begin(kind: .export, name: "Clip.mp4", totalBytes: file.bytes, files: [file])
        XCTAssertEqual(have, [PutHave(path: "Clip.mp4", bytes: 0)])

        // Written in two runs: the second resumes and hashes the 40 000 bytes already there once.
        var (writer, _) = try await inbox.openForWrite(token: token, path: "Clip.mp4", offset: 0)
        try writer.write(data.prefix(40_000))
        writer.close()
        (writer, _) = try await inbox.openForWrite(token: token, path: "Clip.mp4", offset: 40_000)
        try writer.write(data.dropFirst(40_000))
        await inbox.streamed(token: token, path: "Clip.mp4", size: file.bytes, sha256: writer.digest())
        writer.close()
        XCTAssertEqual(writer.digest(), file.sha256)
        let ok = try await inbox.finish(token: token, path: "Clip.mp4")
        XCTAssertTrue(ok)
        let read = await inbox.bytesHashedFromDisk
        XCTAssertEqual(read, 40_000, "put_end read nothing back")

        // Without a streamed hash (a restart between put and put_end) the file is read, as before.
        let again = try await inbox.finish(token: token, path: "Clip.mp4")
        XCTAssertTrue(again)
        let reread = await inbox.bytesHashedFromDisk
        XCTAssertEqual(reread, 40_000 + file.bytes)

        // Damaged bytes fail and are deleted, as before.
        (writer, _) = try await inbox.openForWrite(token: token, path: "Clip.mp4", offset: 0)
        var bad = data
        bad[5] ^= 1
        try writer.write(bad)
        await inbox.streamed(token: token, path: "Clip.mp4", size: file.bytes, sha256: writer.digest())
        writer.close()
        let failed = try await inbox.finish(token: token, path: "Clip.mp4")
        XCTAssertFalse(failed)
        XCTAssertFalse(FileManager.default.fileExists(atPath: staging.appendingPathComponent("\(token)/data/Clip.mp4").path))
    }

    /// A sender with its own hashes (the phone's cache) reads no file to hash it; a wrong hash
    /// is caught by the receiver.
    func testAPushTakesHashesItIsGiven() async throws {
        let source = try macProject(screen: Fixture.bytes(150_000, seed: 8))
        let (server, port, _) = try await server()
        let client = try await connect(port)
        let asked = Box<[String]>([])
        let counting = PushHashes { url, path, size in
            asked.set(asked.get + [path])
            XCTAssertEqual(url.lastPathComponent, (path as NSString).lastPathComponent)
            XCTAssertEqual(size, Int64(try Data(contentsOf: url).count))
            return try FileHash.sha256(of: url)
        }
        let landed = try await client.push(kind: .project, source: source, hashes: counting)
        XCTAssertEqual(landed.name, "Take.sc")
        XCTAssertEqual(Set(asked.get), ["tracks/screen.mp4", "tracks/mic.m4a", "project.json"])
        XCTAssertEqual(try Data(contentsOf: projects.appendingPathComponent("Take.sc/tracks/screen.mp4")), try Data(contentsOf: source.appendingPathComponent("tracks/screen.mp4")))

        let wrong = String(repeating: "0", count: 64)
        let other = try macProject(screen: Fixture.bytes(10_000, seed: 9))
        try FileManager.default.moveItem(at: other, to: dir.appendingPathComponent("mac/Other.sc"))
        do {
            let stale = PushHashes { url, path, _ in
                path == "project.json" ? wrong : try FileHash.sha256(of: url)
            }
            _ = try await client.push(kind: .project, source: dir.appendingPathComponent("mac/Other.sc"), hashes: stale)
            XCTFail("a stale hash must not land")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .io)
        }
        await client.close()
        await server.stop()
    }
}
