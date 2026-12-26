import Foundation
import Network
import SCLinkProtocol
import XCTest

@testable import SCLink

/// ADR-074 over loopback: the phone's exports to the Mac, and pushes from the Mac to the phone.
final class PushTests: XCTestCase {
    var dir: URL!
    var phoneProjects: URL { dir.appendingPathComponent("phone/projects") }
    var phoneExports: URL { dir.appendingPathComponent("phone/exports") }
    var staging: URL { dir.appendingPathComponent("phone/.staging") }
    var mac: URL { dir.appendingPathComponent("mac") }

    override func setUp() async throws {
        dir = try Fixture.tempDir("sclink-push")
        for d in [phoneProjects, phoneExports, mac] { try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true) }
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    func server(maxChunk: Int = FrameLimits.defaultMaxChunk, receiver: (any LinkReceiver)? = nil) async throws -> (LinkServer, UInt16, EventLog) {
        try await Fixture.server(
            DirectoryProjectProvider(root: phoneProjects), maxChunk: maxChunk, exports: DirectoryExportProvider(folder: phoneExports),
            receiver: receiver ?? DirectoryLinkReceiver(projects: phoneProjects, exports: phoneExports), stagingRoot: staging)
    }

    /// A project folder on the Mac with files the link must not send.
    func macProject(_ name: String = "Take.sc", screen: Data) throws -> URL {
        let folder = mac.appendingPathComponent(name)
        let files: [String: Data] = [
            "tracks/screen.mp4": screen, "tracks/mic.m4a": Fixture.bytes(70_001, seed: 2), ".lock": Data(), "thumbs/poster.jpg": Data([1]),
            ".DS_Store": Data([2]), "tracks/.hidden": Data([3]),
            "project.json": Data(#"{"schema_version":1,"id":"m1","created_at":"2026-12-03T10:00:00Z","state":"finalized"}"#.utf8),
        ]
        for (path, data) in files {
            let url = folder.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
        return folder
    }

    func files(under root: URL) throws -> [String] {
        let walker = try XCTUnwrap(FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey]))
        var out: [String] = []
        let base = root.resolvingSymlinksInPath().path
        for case let url as URL in walker where (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true {
            out.append(String(url.resolvingSymlinksInPath().path.dropFirst(base.count + 1)))
        }
        return out.sorted()
    }

    // MARK: - Exports

    func testListAndPullAnExport() async throws {
        let demo = Fixture.bytes(300_001, seed: 5)
        try demo.write(to: phoneExports.appendingPathComponent("Demo.mp4"))
        try Data("GIF89a".utf8).write(to: phoneExports.appendingPathComponent("Loop.gif"))
        try Data([1]).write(to: phoneExports.appendingPathComponent(".hidden.mp4"))
        try Data([1]).write(to: phoneExports.appendingPathComponent("notes.txt"))
        try FileManager.default.createDirectory(at: phoneExports.appendingPathComponent("folder.mp4"), withIntermediateDirectories: true)

        let (server, port, _) = try await server(maxChunk: 8192)
        let client = try await Fixture.connect(port)
        let peer = await client.peer
        XCTAssertEqual(peer.features, [LinkFeature.exports, LinkFeature.push])
        let list = try await client.exports()
        XCTAssertEqual(Set(list.map(\.id)), ["Demo.mp4", "Loop.gif"])
        let d = try XCTUnwrap(list.first { $0.id == "Demo.mp4" })
        XCTAssertEqual(d.name, "Demo.mp4")
        XCTAssertEqual(d.bytes, 300_001)
        XCTAssertEqual(d.kind, .video)
        XCTAssertNotNil(ISO8601DateFormatter().date(from: d.createdAt), d.createdAt)
        XCTAssertEqual(list.first { $0.id == "Loop.gif" }?.kind, .gif)

        let out = mac.appendingPathComponent("Exports")
        let seen = Box<[PullProgress]>([])
        let file = try await client.pullExport(id: "Demo.mp4", to: out) { p in seen.set(seen.get + [p]) }
        XCTAssertEqual(file.lastPathComponent, "Demo.mp4")
        XCTAssertEqual(try Data(contentsOf: file), demo)
        XCTAssertEqual(seen.get.last, PullProgress(doneBytes: 300_001, totalBytes: 300_001))
        let again = try await client.pullExport(id: "Demo.mp4", to: out)
        XCTAssertEqual(again.lastPathComponent, "Demo 2.mp4", "an existing file is never overwritten")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: out.path).sorted(), ["Demo 2.mp4", "Demo.mp4"])

        do {
            _ = try await client.pullExport(id: "notes.txt", to: out)
            XCTFail("only listed exports can be pulled")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .notFound)
        }
        await client.close()
        await server.stop()
    }

    func testGetExportFromAnOffsetHashesTheWholeFile() async throws {
        let demo = Fixture.bytes(50_000, seed: 6)
        try demo.write(to: phoneExports.appendingPathComponent("Demo.mov"))
        let (server, port, _) = try await server(maxChunk: 4096)
        let conn = try await raw(port)
        try await conn.send(.getExport(GetExportRequest(id: 2, export: "Demo.mov", offset: 10_000)))
        guard case .getOK(let ok) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(ok, GetOK(re: 2, bytes: 50_000, offset: 10_000))
        var got = Data()
        while got.count < 40_000 {
            let f = try await conn.receiveFrame(maxChunk: 4096, timeout: .seconds(5))
            guard case .data(let d) = f else { return XCTFail("expected data") }
            XCTAssertLessThanOrEqual(d.count, 4096)
            got.append(d)
        }
        XCTAssertEqual(got, demo.suffix(40_000))
        guard case .getEnd(let end) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(end.sha256, FileHash.sha256(of: demo))

        try await conn.send(.getExport(GetExportRequest(id: 3, export: "Demo.mov", offset: 50_001)))
        guard case .error(let e) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e.code, .badRequest)
        try await conn.send(.getExport(GetExportRequest(id: 4, export: "../Demo.mov", offset: 0)))
        guard case .error(let e2) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e2.code, .notFound)
        conn.cancel()
        await server.stop()
    }

    // MARK: - Push

    func testPushAnExport() async throws {
        let clip = Fixture.bytes(200_000, seed: 7)
        let source = mac.appendingPathComponent("Clip.mp4")
        try clip.write(to: source)
        let (server, port, log) = try await server(maxChunk: 16384)
        let client = try await Fixture.connect(port)

        let seen = Box<[PullProgress]>([])
        let first = try await client.push(kind: .export, source: source) { p in seen.set(seen.get + [p]) }
        XCTAssertEqual(first, LandResult(name: "Clip.mp4", already: false))
        XCTAssertEqual(try Data(contentsOf: phoneExports.appendingPathComponent("Clip.mp4")), clip)
        XCTAssertEqual(seen.get.first, PullProgress(doneBytes: 0, totalBytes: 200_000))
        XCTAssertEqual(seen.get.last, PullProgress(doneBytes: 200_000, totalBytes: 200_000))
        try await log.wait { $0 == .received(kind: .export, name: "Clip.mp4", already: false) }

        let second = try await client.push(kind: .export, source: source)
        XCTAssertEqual(second, LandResult(name: "Clip.mp4", already: true))

        let other = Fixture.bytes(1000, seed: 8)
        try other.write(to: source)
        let third = try await client.push(kind: .export, source: source)
        XCTAssertEqual(third, LandResult(name: "Clip 2.mp4", already: false))
        XCTAssertEqual(try Data(contentsOf: phoneExports.appendingPathComponent("Clip 2.mp4")), other)
        XCTAssertEqual(try Data(contentsOf: phoneExports.appendingPathComponent("Clip.mp4")), clip)
        XCTAssertEqual(try files(under: staging), [], "staging is cleared after each commit")

        let listed = try await client.exports().map(\.id)
        XCTAssertEqual(Set(listed), ["Clip.mp4", "Clip 2.mp4"])
        await client.close()
        await server.stop()
    }

    func testPushAProject() async throws {
        let screen = Fixture.bytes(300_000, seed: 1)
        let source = try macProject(screen: screen)
        let (server, port, log) = try await server(maxChunk: 65536)
        let client = try await Fixture.connect(port)

        let landed = try await client.push(kind: .project, source: source)
        XCTAssertEqual(landed, LandResult(name: "Take.sc", already: false))
        let dest = phoneProjects.appendingPathComponent("Take.sc")
        XCTAssertEqual(try files(under: dest), ["project.json", "tracks/mic.m4a", "tracks/screen.mp4"], ".lock, thumbs and dot files stay on the Mac")
        for path in ["project.json", "tracks/mic.m4a", "tracks/screen.mp4"] {
            XCTAssertEqual(try Data(contentsOf: dest.appendingPathComponent(path)), try Data(contentsOf: source.appendingPathComponent(path)), path)
        }
        try await log.wait { $0 == .received(kind: .project, name: "Take.sc", already: false) }
        let projects = try await client.list().map(\.id)
        XCTAssertEqual(projects, ["m1"], "the pushed project is in the phone's Library")

        let again = try await client.push(kind: .project, source: source)
        XCTAssertEqual(again, LandResult(name: "Take.sc", already: true))

        try Fixture.bytes(10, seed: 3).write(to: source.appendingPathComponent("tracks/mic.m4a"))
        let changed = try await client.push(kind: .project, source: source)
        XCTAssertEqual(changed, LandResult(name: "Take 2.sc", already: false), "never overwrite, never merge")
        XCTAssertEqual(try files(under: staging), [])
        await client.close()
        await server.stop()
    }

    func testPushSendsProjectJSONLastInChunksOfMaxChunk() async throws {
        let source = try macProject(screen: Fixture.bytes(20_000, seed: 1))
        let items = try LinkClient.pushItems(kind: .project, source: source)
        XCTAssertEqual(items.name, "Take.sc")
        XCTAssertEqual(items.items.map(\.entry.path), ["tracks/mic.m4a", "tracks/screen.mp4", "project.json"])

        let phone = try await RawPhone()
        async let accepted = phone.accept(maxChunk: 4096, features: [LinkFeature.push])
        let client = try await Fixture.connect(phone.port)
        let conn = try await accepted
        let pushed = Task { try await client.push(kind: .project, source: source) }

        guard case .putBegin(let begin) = try await RawPhone.message(conn) else { return XCTFail() }
        XCTAssertEqual(begin.kind, .project)
        XCTAssertEqual(begin.name, "Take.sc")
        XCTAssertEqual(begin.totalBytes, begin.files.reduce(0) { $0 + $1.bytes })
        let token = StagingInbox.token(kind: begin.kind, name: begin.name, files: begin.files)
        try await conn.send(.putBeginOK(PutBeginOK(re: begin.id, token: token, have: [PutHave(path: "tracks/mic.m4a", bytes: 70_001)])))
        var order: [String] = []
        while true {
            let m = try await RawPhone.message(conn)
            if case .putCommit(let c) = m {
                XCTAssertEqual(c.token, token)
                try await conn.send(.putCommitOK(PutCommitOK(re: c.id, name: "Take.sc", already: false)))
                break
            }
            guard case .put(let put) = m else { return XCTFail("\(m)") }
            XCTAssertEqual(put.offset, 0)
            order.append(put.path)
            try await conn.send(.putOK(PutOK(re: put.id)))
            let entry = try XCTUnwrap(begin.files.first { $0.path == put.path })
            var got = Data()
            while got.count < entry.bytes {
                guard case .data(let d) = try await conn.receiveFrame(maxChunk: 1 << 20, timeout: .seconds(5)) else { return XCTFail() }
                XCTAssertLessThanOrEqual(d.count, 4096, "data frames respect max_chunk")
                got.append(d)
            }
            XCTAssertEqual(FileHash.sha256(of: got), entry.sha256)
            guard case .putEnd(let end) = try await RawPhone.message(conn) else { return XCTFail() }
            XCTAssertEqual(end.path, put.path)
            try await conn.send(.putEndOK(PutEndOK(re: end.id)))
        }
        XCTAssertEqual(order, ["tracks/screen.mp4", "project.json"], "mic was on the phone already; project.json goes last")
        let result = try await pushed.value
        XCTAssertEqual(result, LandResult(name: "Take.sc", already: false))
        await client.close()
        conn.cancel()
        phone.stop()
    }

    func testPushResumesAfterTheConnectionDrops() async throws {
        let screen = Fixture.bytes(2_000_000, seed: 4)
        let source = try macProject(screen: screen)
        let (server, port, log) = try await server(maxChunk: 4096)
        let micBytes: Int64 = 70_001
        let client = try await Fixture.connect(port)

        let dropped = Box(false)
        do {
            _ = try await client.push(kind: .project, source: source) { p in
                guard !dropped.get, p.doneBytes > micBytes + 100_000 else { return }
                dropped.set(true)
                let sem = DispatchSemaphore(value: 0)
                Task.detached {
                    await server.disconnect(reason: .user)
                    sem.signal()
                }
                _ = sem.wait(timeout: .now() + 5)
            }
            XCTFail("the push must fail when the connection drops")
        } catch let e as LinkClientError {
            switch e {
            case .peerBye, .transport: break
            default: XCTFail("\(e)")
            }
        }
        XCTAssertTrue(dropped.get)
        try await log.wait { $0 == .disconnected }

        let again = try await Fixture.connect(port)
        let items = try LinkClient.pushItems(kind: .project, source: source).items.map(\.entry)
        let begin = try await again.putBegin(kind: .project, name: "Take.sc", files: items)
        let have = Dictionary(uniqueKeysWithValues: begin.have.map { ($0.path, $0.bytes) })
        XCTAssertEqual(have["tracks/mic.m4a"], micBytes, "a verified file reports its full size")
        let partial = try XCTUnwrap(have["tracks/screen.mp4"])
        XCTAssertGreaterThan(partial, 0)
        XCTAssertLessThan(partial, Int64(screen.count))
        XCTAssertEqual(have["project.json"], 0)

        let seen = Box<[PullProgress]>([])
        let landed = try await again.push(kind: .project, source: source) { p in seen.set(seen.get + [p]) }
        XCTAssertEqual(landed, LandResult(name: "Take.sc", already: false))
        XCTAssertEqual(seen.get.first?.doneBytes, micBytes)
        XCTAssertGreaterThan(try XCTUnwrap(seen.get.dropFirst().first).doneBytes, micBytes + partial, "the screen track resumed, not restarted")
        XCTAssertEqual(try Data(contentsOf: phoneProjects.appendingPathComponent("Take.sc/tracks/screen.mp4")), screen)
        await again.close()
        await server.stop()
    }

    func testCorruptedPutIsAnIOErrorAndIsDeleted() async throws {
        let (server, port, _) = try await server()
        let conn = try await raw(port)
        let good = Data("the right bytes".utf8)
        let entry = FileEntry(path: "Clip.mp4", bytes: Int64(good.count), sha256: FileHash.sha256(of: good))
        try await conn.send(.putBegin(PutBegin(id: 2, kind: .export, name: "Clip.mp4", totalBytes: entry.bytes, files: [entry])))
        guard case .putBeginOK(let ok) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(ok.have, [PutHave(path: "Clip.mp4", bytes: 0)])
        try await conn.send(.put(PutRequest(id: 3, token: ok.token, path: "Clip.mp4", offset: 0)))
        guard case .putOK = try await reply(conn) else { return XCTFail() }
        try await conn.send(.data(Data("the wrong bytes".utf8)))
        try await conn.send(.putEnd(PutEnd(id: 4, token: ok.token, path: "Clip.mp4")))
        guard case .error(let e) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e.code, .io)
        XCTAssertEqual(e.re, 4)

        try await conn.send(.putCommit(PutCommit(id: 5, token: ok.token)))
        guard case .error(let notReady) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(notReady.code, .notReady)
        try await conn.send(.putBegin(PutBegin(id: 6, kind: .export, name: "Clip.mp4", totalBytes: entry.bytes, files: [entry])))
        guard case .putBeginOK(let ok2) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(ok2.token, ok.token, "the token is the same for the same push")
        XCTAssertEqual(ok2.have, [PutHave(path: "Clip.mp4", bytes: 0)], "the damaged file was deleted")

        try await conn.send(.put(PutRequest(id: 7, token: ok.token, path: "Clip.mp4", offset: 0)))
        guard case .putOK = try await reply(conn) else { return XCTFail() }
        try await conn.send(.data(good.prefix(5)))
        try await conn.send(.data(good.dropFirst(5)))
        try await conn.send(.putEnd(PutEnd(id: 8, token: ok.token, path: "Clip.mp4")))
        guard case .putEndOK = try await reply(conn) else { return XCTFail() }
        try await conn.send(.putCommit(PutCommit(id: 9, token: ok.token)))
        guard case .putCommitOK(let done) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(done, PutCommitOK(re: 9, name: "Clip.mp4", already: false))
        XCTAssertEqual(try Data(contentsOf: phoneExports.appendingPathComponent("Clip.mp4")), good)
        conn.cancel()
        await server.stop()
    }

    func testCancelDeletesTheStaging() async throws {
        let (server, port, _) = try await server()
        let conn = try await raw(port)
        let data = Fixture.bytes(1000, seed: 9)
        let entry = FileEntry(path: "A.gif", bytes: 1000, sha256: FileHash.sha256(of: data))
        let begin = Message.putBegin(PutBegin(id: 2, kind: .export, name: "A.gif", totalBytes: 1000, files: [entry]))
        try await conn.send(begin)
        guard case .putBeginOK(let ok) = try await reply(conn) else { return XCTFail() }
        try await conn.send(.put(PutRequest(id: 3, token: ok.token, path: "A.gif", offset: 0)))
        guard case .putOK = try await reply(conn) else { return XCTFail() }
        try await conn.send(.data(data))
        try await conn.send(.putEnd(PutEnd(id: 4, token: ok.token, path: "A.gif")))
        guard case .putEndOK = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(try files(under: staging.appendingPathComponent(ok.token)).contains("data/A.gif"), true)

        try await conn.send(.putCancel(PutCancel(id: 5, token: ok.token)))
        guard case .putCancelOK = try await reply(conn) else { return XCTFail() }
        XCTAssertFalse(FileManager.default.fileExists(atPath: staging.appendingPathComponent(ok.token).path))
        try await conn.send(begin)
        guard case .putBeginOK(let ok2) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(ok2.have, [PutHave(path: "A.gif", bytes: 0)])
        conn.cancel()
        await server.stop()
    }

    func testTooLarge() async throws {
        let (server, port, _) = try await server(receiver: TinyReceiver(inner: DirectoryLinkReceiver(projects: phoneProjects, exports: phoneExports)))
        let client = try await Fixture.connect(port)
        let source = mac.appendingPathComponent("Big.mp4")
        try Fixture.bytes(1000, seed: 1).write(to: source)
        do {
            _ = try await client.push(kind: .export, source: source)
            XCTFail("1000 bytes do not fit in 1000 free bytes with the 10% margin")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .tooLarge)
        }
        try Fixture.bytes(900, seed: 1).write(to: source)
        let ok = try await client.push(kind: .export, source: source)
        XCTAssertEqual(ok.name, "Big.mp4")
        await client.close()
        await server.stop()
    }

    func testAPushThatStoppedNeedsRoomOnlyForTheRest() async throws {
        let (server, port, _) = try await server(receiver: TinyReceiver(inner: DirectoryLinkReceiver(projects: phoneProjects, exports: phoneExports)))
        let data = try Fixture.bytes(1500, seed: 1)
        let files = [FileEntry(path: "Big.mp4", bytes: 1500, sha256: FileHash.sha256(of: data))]
        let token = StagingInbox.token(kind: .export, name: "Big.mp4", files: files)
        let staged = staging.appendingPathComponent(token).appendingPathComponent("data")
        let conn = try await raw(port)
        let begin = Message.putBegin(PutBegin(id: 2, kind: .export, name: "Big.mp4", totalBytes: 1500, files: files))
        try await conn.send(begin)
        guard case .error(let e) = try await reply(conn) else { return XCTFail("no room for all of it") }
        XCTAssertEqual(e.code, .tooLarge)

        let inbox = StagingInbox(root: staging)
        _ = try await inbox.begin(kind: .export, name: "Big.mp4", totalBytes: 1500, files: files)
        try data.prefix(1000).write(to: staged.appendingPathComponent("Big.mp4"))
        try await conn.send(begin)
        guard case .putBeginOK(let ok) = try await reply(conn) else { return XCTFail("550 bytes fit in 1000") }
        XCTAssertEqual(ok.have, [PutHave(path: "Big.mp4", bytes: 1000)])
        conn.cancel()
        await server.stop()
    }

    func testADeviceThatStopsReadingEndsTheSend() async throws {
        let listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { $0.start(queue: .global()) }
        listener.start(queue: .global())
        defer { listener.cancel() }
        while listener.port == nil || listener.port == .any { try await Task.sleep(for: .milliseconds(10)) }
        let conn = FramedConnection(NWConnection(host: "127.0.0.1", port: listener.port!, using: .tcp), sendTimeout: .milliseconds(300))
        try await conn.start(timeout: .seconds(5))
        let chunk = Data(count: 1 << 20)
        do {
            for _ in 0..<200 { try await conn.send(.data(chunk)) }
            XCTFail("nothing reads 200 MB")
        } catch {}
    }

    func testBadPushesAreRejected() async throws {
        let (server, port, _) = try await server()
        let conn = try await raw(port)
        let sha = FileHash.sha256(of: Data())
        func entry(_ path: String) -> FileEntry { FileEntry(path: path, bytes: 0, sha256: sha) }
        let cases: [(PushKind, String, [FileEntry])] = [
            (.project, "Take.sc", [entry("../x"), entry("project.json")]),
            (.project, "Take.sc", [entry("thumbs/a.jpg"), entry("project.json")]),
            (.project, "Take.sc", [entry(".lock"), entry("project.json")]),
            (.project, "Take.sc", [entry("tracks/a//b"), entry("project.json")]),
            (.project, "Take.sc", [entry("/abs"), entry("project.json")]),
            (.project, "Take.sc", [entry("tracks/Cafe\u{301}.mp4"), entry("project.json")]),
            (.project, "Take.sc", [entry("tracks/screen.mp4")]),
            (.project, "Take", [entry("project.json")]),
            (.project, "../Take.sc", [entry("project.json")]),
            (.project, "Take.sc", [entry("project.json"), entry("project.json")]),
            (.export, "Clip.mp4", [entry("Other.mp4")]),
            (.export, "Clip.mp4", [entry("Clip.mp4"), entry("project.json")]),
            (.export, "notes.txt", [entry("notes.txt")]),
            (.export, ".Clip.mp4", [entry(".Clip.mp4")]),
            (PushKind(rawValue: "album"), "Clip.mp4", [entry("Clip.mp4")]),
        ]
        for (i, (kind, name, files)) in cases.enumerated() {
            let id = Int64(10 + i)
            try await conn.send(.putBegin(PutBegin(id: id, kind: kind, name: name, totalBytes: 0, files: files)))
            guard case .error(let e) = try await reply(conn) else { return XCTFail("case \(i) accepted") }
            XCTAssertEqual(e.code, .badRequest, "case \(i): \(e.message)")
            XCTAssertEqual(e.re, id)
        }
        let one = FileEntry(path: "Clip.mp4", bytes: 5, sha256: sha)
        try await conn.send(.putBegin(PutBegin(id: 40, kind: .export, name: "Clip.mp4", totalBytes: 6, files: [one])))
        guard case .error(let sum) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(sum.code, .badRequest, "total_bytes must add up")
        try await conn.send(.put(PutRequest(id: 41, token: "../../etc", path: "x", offset: 0)))
        guard case .error(let token) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(token.code, .badRequest)
        try await conn.send(.putCommit(PutCommit(id: 42, token: String(repeating: "0", count: 32))))
        guard case .error(let unknown) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(unknown.code, .notFound)
        try await conn.send(.ping(Ping(id: 43)))
        let pong = try await reply(conn)
        XCTAssertEqual(pong, .pong(Pong(re: 43)))
        XCTAssertEqual(try files(under: phoneProjects) + files(under: phoneExports), [])
        conn.cancel()
        await server.stop()
    }

    func testWithoutTheFeaturesTheRequestsAreUnknown() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: phoneProjects))
        let conn = try await raw(port)
        let token = String(repeating: "a", count: 32)
        let requests: [Message] = [
            .exports(ExportsRequest(id: 2)),
            .getExport(GetExportRequest(id: 3, export: "a.mp4", offset: 0)),
            .putBegin(PutBegin(id: 4, kind: .export, name: "a.mp4", totalBytes: 0, files: [])),
            .put(PutRequest(id: 5, token: token, path: "a.mp4", offset: 0)),
            .putEnd(PutEnd(id: 6, token: token, path: "a.mp4")),
            .putCommit(PutCommit(id: 7, token: token)),
            .putCancel(PutCancel(id: 8, token: token)),
        ]
        for r in requests {
            try await conn.send(r)
            guard case .error(let e) = try await reply(conn) else { return XCTFail(r.t) }
            XCTAssertEqual(e.code, .unknownType, r.t)
            XCTAssertEqual(e.re, r.id, r.t)
        }
        try await conn.send(.ping(Ping(id: 9)))
        let pong = try await reply(conn)
        XCTAssertEqual(pong, .pong(Pong(re: 9)), "the connection stays open")
        conn.cancel()
        await server.stop()

        let (plain, plainPort, _) = try await Fixture.server(DirectoryProjectProvider(root: phoneProjects))
        let client = try await Fixture.connect(plainPort)
        do {
            _ = try await client.exports()
            XCTFail()
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .unknownType)
        }
        await client.close()
        await plain.stop()
    }

    func testDirectoryReceiverDeduplicatesNames() {
        XCTAssertEqual(DirectoryLinkReceiver.candidate("Clip.mp4", 1), "Clip.mp4")
        XCTAssertEqual(DirectoryLinkReceiver.candidate("Clip.mp4", 2), "Clip 2.mp4")
        XCTAssertEqual(DirectoryLinkReceiver.candidate("Take.sc", 3), "Take 3.sc")
        XCTAssertEqual(DirectoryLinkReceiver.candidate("README", 2), "README 2")
        XCTAssertEqual(DirectoryLinkReceiver.candidate("a.b.gif", 2), "a.b 2.gif")
    }

    func testTokenIgnoresFileOrder() {
        let a = FileEntry(path: "project.json", bytes: 1, sha256: String(repeating: "1", count: 64))
        let b = FileEntry(path: "tracks/screen.mp4", bytes: 2, sha256: String(repeating: "2", count: 64))
        let t = StagingInbox.token(kind: .project, name: "Take.sc", files: [a, b])
        XCTAssertEqual(t, StagingInbox.token(kind: .project, name: "Take.sc", files: [b, a]))
        XCTAssertTrue(Hex.isLowerHex(t, count: 32))
        XCTAssertNotEqual(t, StagingInbox.token(kind: .project, name: "Take 2.sc", files: [a, b]))
        XCTAssertNotEqual(t, StagingInbox.token(kind: .export, name: "Take.sc", files: [a, b]))
    }

    // MARK: - Raw helpers

    private func raw(_ port: UInt16) async throws -> FramedConnection {
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Fixture.linkKey))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, app: "raw")))
        guard case .helloOK = try await reply(conn) else { throw LinkTransportError.closed }
        return conn
    }

    private func reply(_ conn: FramedConnection) async throws -> Message {
        let f = try await conn.receiveFrame(maxChunk: 1 << 20, timeout: .seconds(10))
        guard case .json(let json) = f else { throw LinkTransportError.closed }
        return try Message.decode(json)
    }
}

/// A receiver whose volume has 1000 bytes free.
struct TinyReceiver: LinkReceiver {
    let inner: DirectoryLinkReceiver
    func land(kind: PushKind, name: String, staged: URL) async throws -> LandResult {
        try await inner.land(kind: kind, name: name, staged: staged)
    }
    func freeBytes() -> Int64? { 1000 }
}
