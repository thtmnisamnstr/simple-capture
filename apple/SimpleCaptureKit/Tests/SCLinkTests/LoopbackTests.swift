import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

final class LoopbackTests: XCTestCase {
    var root: URL!
    var screen: Data!
    var mic: Data!

    override func setUp() async throws {
        root = try Fixture.tempDir("sclink-root")
        screen = Fixture.bytes(300_000, seed: 1)
        mic = Fixture.bytes(70_001, seed: 2)
        try Fixture.project(
            in: root, folder: "2026-12-01 10.00.00.sc", id: "p1",
            files: [
                "tracks/screen.mp4": screen, "tracks/mic.m4a": mic, "thumbs/poster.jpg": Data("JPEG".utf8),
                "thumbs/strip.png": Data([1]), ".DS_Store": Data([2]), "tracks/.hidden": Data([3]),
            ])
        try Fixture.project(in: root, folder: "2026-12-01 11.00.00.sc", id: "p2", state: "recording", files: ["tracks/screen.mp4": Data([9])])
        try Fixture.project(in: root, folder: "busy.sc", id: "p3", files: [".lock": Data(), "tracks/screen.mp4": Data([8])])
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: root)
    }

    func testARecordingWithImpossibleTimesIsListed() async throws {
        let root = try Fixture.tempDir("times")
        defer { try? FileManager.default.removeItem(at: root) }
        let folder = root.appendingPathComponent("Odd.sc")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data(
            #"{"id":"odd","state":"finalized","recording":{"start_host_ns":-9000000000000000000,"stop_host_ns":9000000000000000000}}"#.utf8
        ).write(to: folder.appendingPathComponent("project.json"))
        let listed = try await DirectoryProjectProvider(root: root).projects()
        XCTAssertEqual(listed.map(\.durationNs), [0])
        XCTAssertEqual(LinkClient.withMargin(.max), .max)
        XCTAssertEqual(LinkClient.withMargin(100), 110)
    }

    func testListManifestGet() async throws {
        let provider = DirectoryProjectProvider(root: root)
        let (server, port, log) = try await Fixture.server(provider)
        let client = try await Fixture.connect(port)
        let peer = await client.peer
        XCTAssertEqual(peer.deviceID, Fixture.device.deviceID)
        XCTAssertEqual(peer.maxChunk, FrameLimits.defaultMaxChunk)
        try await log.wait { $0 == .connected }

        let projects = try await client.list()
        XCTAssertEqual(projects.map(\.id).sorted(), ["p1", "p2", "p3"])
        let p1 = try XCTUnwrap(projects.first { $0.id == "p1" })
        XCTAssertEqual(p1.state, .ready)
        XCTAssertEqual(p1.title, "Take p1")
        XCTAssertEqual(p1.durationNs, 2_000_000_000)
        XCTAssertEqual(p1.poster, PosterInfo(bytes: 4, sha256: FileHash.sha256(of: Data("JPEG".utf8))))
        XCTAssertEqual(projects.first { $0.id == "p2" }?.state, .recording)
        XCTAssertNil(projects.first { $0.id == "p2" }?.rev)
        XCTAssertEqual(projects.first { $0.id == "p3" }?.state, .busy)

        let m = try await client.manifest(project: "p1")
        XCTAssertEqual(m.files.map(\.path), ["tracks/mic.m4a", "tracks/screen.mp4", "project.json"])
        XCTAssertEqual(m.rev, Rev.compute(m.files))
        XCTAssertEqual(m.rev, p1.rev)
        XCTAssertEqual(m.totalBytes, m.files.reduce(0) { $0 + $1.bytes })
        XCTAssertEqual(p1.bytes, m.totalBytes)

        do {
            _ = try await client.manifest(project: "p2")
            XCTFail("a recording project has no manifest")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .notReady)
        }
        do {
            _ = try await client.manifest(project: "nope")
            XCTFail()
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .notFound)
        }

        let out = try Fixture.tempDir("sclink-out")
        defer { try? FileManager.default.removeItem(at: out) }
        let dest = out.appendingPathComponent("screen.mp4")
        let from = try await client.get(project: "p1", rev: m.rev, path: "tracks/screen.mp4", to: dest)
        XCTAssertEqual(from, 0)
        XCTAssertEqual(try Data(contentsOf: dest), screen)

        let poster = out.appendingPathComponent("poster.jpg")
        try await client.get(project: "p1", rev: m.rev, path: LinkConstants.posterPath, to: poster, expectedSHA256: p1.poster?.sha256)
        XCTAssertEqual(try Data(contentsOf: poster), Data("JPEG".utf8))

        let part = out.appendingPathComponent("p1.part")
        let seen = Box<[PullProgress]>([])
        let pulled = try await client.pull(project: "p1", into: part) { p in seen.set(seen.get + [p]) }
        XCTAssertEqual(pulled.rev, m.rev)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/screen.mp4")), screen)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/mic.m4a")), mic)
        XCTAssertEqual(
            try Data(contentsOf: part.appendingPathComponent("project.json")),
            try Data(contentsOf: root.appendingPathComponent("2026-12-01 10.00.00.sc/project.json")))
        XCTAssertFalse(FileManager.default.fileExists(atPath: part.appendingPathComponent("thumbs").path))
        XCTAssertEqual(seen.get.last, PullProgress(doneBytes: m.totalBytes, totalBytes: m.totalBytes))
        let state = try JSONDecoder().decode(PartState.self, from: Data(contentsOf: part.appendingPathComponent(".manifest.json")))
        XCTAssertEqual(state.rev, m.rev)
        XCTAssertEqual(Set(state.verified), Set(m.files.map(\.path)))

        try await client.done(project: "p1", rev: m.rev)
        let doneRevs = await provider.done()
        XCTAssertEqual(doneRevs, ["p1": m.rev])
        try await log.wait { $0 == .markedDone(project: "p1", rev: m.rev) }

        try await client.ping()
        await client.close()
        try await log.wait { $0 == .disconnected }
        await server.stop()
    }

    func testResumeFromOffset() async throws {
        let provider = TestProvider(root: root)
        let (server, port, _) = try await Fixture.server(provider, maxChunk: 8192)
        let client = try await Fixture.connect(port)
        let m = try await client.manifest(project: "p1")
        let out = try Fixture.tempDir("sclink-out")
        defer { try? FileManager.default.removeItem(at: out) }
        let dest = out.appendingPathComponent("screen.mp4")
        try screen.prefix(123_457).write(to: dest)

        let from = try await client.get(project: "p1", rev: m.rev, path: "tracks/screen.mp4", to: dest)
        XCTAssertEqual(from, 123_457)
        XCTAssertEqual(try Data(contentsOf: dest), screen)
        let opens = await provider.opens.values
        XCTAssertEqual(opens, [123_457])

        // A complete file resumes at its end: no data frames, only the hash check.
        let again = try await client.get(project: "p1", rev: m.rev, path: "tracks/screen.mp4", to: dest)
        XCTAssertEqual(again, Int64(screen.count))
        XCTAssertEqual(try Data(contentsOf: dest), screen)

        // A pull into a .part folder with one verified file and one partial file fetches only the rest.
        let part = out.appendingPathComponent("p1.part")
        try FileManager.default.createDirectory(at: part.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try mic.write(to: part.appendingPathComponent("tracks/mic.m4a"))
        try screen.prefix(50_000).write(to: part.appendingPathComponent("tracks/screen.mp4"))
        try JSONEncoder().encode(PartState(rev: m.rev, verified: ["tracks/mic.m4a"]))
            .write(to: part.appendingPathComponent(".manifest.json"))
        _ = try await client.pull(project: "p1", into: part)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/screen.mp4")), screen)
        let all = await provider.opens.values
        XCTAssertEqual(all, [123_457, Int64(screen.count), 50_000, 0], "mic skipped, screen resumed, project.json fetched")
        await client.close()
        await server.stop()
    }

    func testChanged() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let client = try await Fixture.connect(port)
        let m = try await client.manifest(project: "p1")
        let out = try Fixture.tempDir("sclink-out")
        defer { try? FileManager.default.removeItem(at: out) }

        do {
            try await client.get(project: "p1", rev: String(repeating: "f", count: 64), path: "tracks/mic.m4a", to: out.appendingPathComponent("x"))
            XCTFail("a stale rev must fail")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .changed)
        }
        do {
            try await client.done(project: "p1", rev: "stale")
            XCTFail()
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .changed)
        }

        // A .part folder from another rev is cleared before the pull.
        let part = out.appendingPathComponent("p1.part")
        try FileManager.default.createDirectory(at: part, withIntermediateDirectories: true)
        try Data("old".utf8).write(to: part.appendingPathComponent("leftover"))
        try JSONEncoder().encode(PartState(rev: "old", verified: ["leftover"])).write(to: part.appendingPathComponent(".manifest.json"))
        _ = try await client.pull(project: "p1", into: part)
        XCTAssertFalse(FileManager.default.fileExists(atPath: part.appendingPathComponent("leftover").path))

        // The project changes mid-pull: the get answers `changed`, the pull starts again once and
        // ends with the new files.
        let part2 = out.appendingPathComponent("p1b.part")
        let micURL = root.appendingPathComponent("2026-12-01 10.00.00.sc/tracks/mic.m4a")
        let newMic = Fixture.bytes(5000, seed: 3)
        let changed = Box(false)
        let pulled = try await client.pull(project: "p1", into: part2) { p in
            if !changed.get, p.doneBytes > 0 {
                changed.set(true)
                try? newMic.write(to: micURL)
            }
        }
        XCTAssertTrue(changed.get)
        XCTAssertNotEqual(pulled.rev, m.rev)
        XCTAssertEqual(try Data(contentsOf: part2.appendingPathComponent("tracks/mic.m4a")), newMic)
        await client.close()
        await server.stop()
    }

    func testShaMismatch() async throws {
        var provider = TestProvider(root: root)
        provider.lieAbout = "tracks/mic.m4a"
        let (server, port, _) = try await Fixture.server(provider)
        let client = try await Fixture.connect(port)
        let m = try await client.manifest(project: "p1")
        let out = try Fixture.tempDir("sclink-out")
        defer { try? FileManager.default.removeItem(at: out) }

        let dest = out.appendingPathComponent("mic.m4a")
        do {
            try await client.get(project: "p1", rev: m.rev, path: "tracks/mic.m4a", to: dest)
            XCTFail("the hash cannot match")
        } catch LinkClientError.shaMismatch(let path, let expected, let actual) {
            XCTAssertEqual(path, "tracks/mic.m4a")
            XCTAssertEqual(expected, String(repeating: "0", count: 64))
            XCTAssertEqual(actual, FileHash.sha256(of: mic))
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: dest.path), "a damaged file is deleted")

        let part = out.appendingPathComponent("p1.part")
        do {
            _ = try await client.pull(project: "p1", into: part)
            XCTFail()
        } catch let e as LinkClientError {
            guard case .io = e else { return XCTFail("\(e)") }
            XCTAssertEqual(e.code, .io)
        }
        let opens = await provider.opens.values
        XCTAssertEqual(opens, [0, 0, 0], "one get, then the pull's attempt and its single retry")
        XCTAssertFalse(FileManager.default.fileExists(atPath: part.appendingPathComponent("tracks/mic.m4a").path))
        await client.close()
        await server.stop()
    }

    func testWrongKeyFailsHandshake() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        var wrong = Fixture.linkKey
        wrong[0] ^= 1
        do {
            _ = try await Fixture.connect(port, key: wrong)
            XCTFail("a wrong key must not connect")
        } catch LinkClientError.transport(.connectFailed(let why)) {
            XCTAssertFalse(why.isEmpty)
        }
        // The pairing identity with the link key fails too.
        do {
            _ = try await LinkClient.pair(
                at: .hostPort("127.0.0.1", port), code: PairingCode(secret: Fixture.linkKey, macID: "89abcdef", macName: "Mac"),
                options: Fixture.options, persist: { _ in XCTFail("nothing to save") })
            XCTFail("the pairing identity must not connect to a normal server")
        } catch LinkClientError.transport(.connectFailed) {}

        let client = try await Fixture.connect(port)
        let got = try await client.list().count
        XCTAssertEqual(got, 3)
        await client.close()
        await server.stop()
    }

    func testByeBackgroundMidFileThenResume() async throws {
        var provider = TestProvider(root: root)
        let gate = Gate()
        provider.pause = (path: "tracks/screen.mp4", after: 100_000, gate: gate)
        let (server, port, log) = try await Fixture.server(provider, maxChunk: 4096)
        let client = try await Fixture.connect(port)
        let out = try Fixture.tempDir("sclink-out")
        defer { try? FileManager.default.removeItem(at: out) }
        let part = out.appendingPathComponent("p1.part")
        let m = try await client.manifest(project: "p1")
        let micBytes = Int64(mic.count)

        let reached = Box(false)
        let pull = Task {
            try await client.pull(project: "p1", into: part) { p in
                if p.doneBytes >= micBytes + 100_000 { reached.set(true) }
            }
        }
        let deadline = ContinuousClock.now + .seconds(5)
        while !reached.get, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(reached.get)
        await server.disconnect(reason: .background)
        do {
            _ = try await pull.value
            XCTFail("the pull must stop when the phone leaves the screen")
        } catch LinkClientError.peerBye(let reason) {
            XCTAssertEqual(reason, .background)
        }
        let partialSize = try FileManager.default.attributesOfItem(atPath: part.appendingPathComponent("tracks/screen.mp4").path)[.size]
        XCTAssertEqual((partialSize as? NSNumber)?.int64Value, 100_000)
        await gate.open()
        try await log.wait { $0 == .disconnected }

        let again = try await Fixture.connect(port)
        let pulled = try await again.pull(project: "p1", into: part)
        XCTAssertEqual(pulled.rev, m.rev)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/screen.mp4")), screen)
        let opens = await provider.opens.values
        XCTAssertEqual(opens, [0, 0, 100_000, 0], "mic, screen, screen resumed at 100000, project.json")
        await again.close()
        await server.stop()
    }

    func testPairingEndToEnd() async throws {
        let secret = Data(repeating: 0x5a, count: 32)
        let pairing = try await Fixture.server(DirectoryProjectProvider(root: root), mode: .pairing(secret: secret))
        let code = try PairingCode(secret: secret, macID: "89abcdef", macName: "Ada’s Mac mini")
        let scanned = try PairingCode.parse(code.text)

        var wrongSecret = secret
        wrongSecret[31] ^= 0xff
        do {
            _ = try await LinkClient.pair(
                at: .hostPort("127.0.0.1", pairing.1), code: PairingCode(secret: wrongSecret, macID: "89abcdef", macName: "x"),
                options: Fixture.options, persist: { _ in XCTFail("nothing to save") })
            XCTFail("only the phone that scanned the code can complete the handshake")
        } catch LinkClientError.transport(.connectFailed) {}

        let stateDir = try Fixture.tempDir("sclink-state")
        defer { try? FileManager.default.removeItem(at: stateDir) }
        let store = PeerStore(directory: stateDir.appendingPathComponent("link"))
        let log = pairing.2
        let peer = try await LinkClient.pair(at: .hostPort("127.0.0.1", pairing.1), code: scanned, options: Fixture.options) { p in
            let early = await log.count { if case .paired = $0 { return true } else { return false } }
            XCTAssertEqual(early, 0, "the Mac saves the peer before it sends pair_done")
            try store.save(Peer(p))
        }
        XCTAssertEqual(peer.key, Fixture.linkKey)
        XCTAssertEqual(peer.deviceID, Fixture.device.deviceID)
        XCTAssertEqual(peer.deviceName, "Test iPhone")
        XCTAssertEqual(peer.model, "iPhone18,1")
        try await pairing.2.wait { $0 == .paired(macID: "89abcdef", macName: "Ada’s Mac mini") }
        try await pairing.2.wait { $0 == .disconnected }

        do {
            _ = try await LinkClient.pair(at: .hostPort("127.0.0.1", pairing.1), code: scanned, options: Fixture.options) { _ in
                XCTFail("a used code yields no key")
            }
            XCTFail("a pairing code works once")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .badRequest)
        }
        await pairing.0.stop()

        let saved = try XCTUnwrap(try store.peer(serviceID: Fixture.device.serviceID))

        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let client = try await Fixture.connect(port, key: saved.key)
        let got = try await client.list().count
        XCTAssertEqual(got, 3)
        await client.close()
        await server.stop()
    }

    func testPairingSendsNoPairDoneWhenSavingFails() async throws {
        let secret = Data(repeating: 0x33, count: 32)
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root), mode: .pairing(secret: secret))
        let code = try PairingCode(secret: secret, macID: "89abcdef", macName: "Mac")

        let stateDir = try Fixture.tempDir("sclink-state")
        defer { try? FileManager.default.removeItem(at: stateDir) }
        let store = PeerStore(directory: stateDir)
        try Data("{corrupt".utf8).write(to: store.fileURL)
        do {
            try await LinkClient.pair(at: .hostPort("127.0.0.1", port), code: code, options: Fixture.options) { p in
                try store.save(Peer(p))
            }
            XCTFail("a corrupt peers.json fails the save")
        } catch is DecodingError {}
        do {
            try await LinkClient.pair(at: .hostPort("127.0.0.1", port), code: code, options: Fixture.options) { _ in }
            XCTFail("the code was used up by the first pair request")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .badRequest)
        }
        try await log.wait { $0 == .disconnected }
        let paired = await log.count { if case .paired = $0 { return true } else { return false } }
        XCTAssertEqual(paired, 0, "without a saved peer the phone never hears pair_done")
        await server.stop()
    }

    /// ADR-082: up to `maxSessions` connections are served at once; one more is answered `busy`.
    /// `connected` comes with the first and `disconnected` after the last.
    func testSeveralConnectionsAtOnceAndOneTooManyIsBusy() async throws {
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root), maxSessions: 4)
        var once = Fixture.options
        once.busyRetries = []
        var clients: [LinkClient] = []
        for _ in 0..<4 { clients.append(try await Fixture.connect(port, options: once)) }
        do {
            _ = try await Fixture.connect(port, options: once)
            XCTFail("a fifth connection is one too many")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .busy)
        }
        try await withThrowingTaskGroup(of: Int.self) { group in
            for c in clients { group.addTask { try await c.list().count } }
            for try await n in group { XCTAssertEqual(n, 3) }
        }
        for c in clients.dropLast() { await c.close() }
        try await Task.sleep(for: .milliseconds(200))
        var drops = await log.count { $0 == .disconnected }
        XCTAssertEqual(drops, 0, "one connection is still open")
        await clients.last?.close()
        try await log.wait { $0 == .disconnected }
        drops = await log.count { $0 == .disconnected }
        let connects = await log.count { $0 == .connected }
        XCTAssertEqual([connects, drops], [1, 1])
        await server.stop()
    }

    /// ADR-082: a `busy` answer is tried again after short pauses, so a connection that frees up
    /// meanwhile is taken; without retries left the caller hears `busy`.
    func testConnectTriesABusyDeviceAgain() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), maxSessions: 1)
        let first = try await Fixture.connect(port)
        var quick = Fixture.options
        quick.busyRetries = [.milliseconds(100), .milliseconds(200), .milliseconds(400)]
        let retrying = quick
        let waiting = Task { try await Fixture.connect(port, options: retrying) }
        try await Task.sleep(for: .milliseconds(150))
        await first.close()
        let second = try await waiting.value
        let got = try await second.list().count
        XCTAssertEqual(got, 3)

        quick.busyRetries = [.milliseconds(50), .milliseconds(50)]
        let started = ContinuousClock.now
        do {
            _ = try await Fixture.connect(port, options: quick)
            XCTFail("still busy after every retry")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .busy)
        }
        XCTAssertGreaterThanOrEqual(ContinuousClock.now - started, .milliseconds(100))
        await second.close()
        await server.stop()
    }

    /// ADR-082: one transfer per project. Another device asking for the same project's files is
    /// told `busy` until the first says `done`; the same device on a new connection takes over
    /// (its old connection is dead) and the old connection is closed.
    func testOneTransferPerProject() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        func device(_ id: String) -> LinkClient.Options {
            var o = Fixture.options
            o.identity = DeviceInfo(deviceID: id, deviceName: "Mac \(id.prefix(4))", model: "Mac15,3", app: "tests", role: LinkConstants.roleMac)
            return o
        }
        let adaID = "aaaa0000000000000000000000000001"
        let ada = try await Fixture.connect(port, options: device(adaID))
        let bob = try await Fixture.connect(port, options: device("bbbb0000000000000000000000000002"))
        let out = try Fixture.tempDir("sclink-out")
        defer { try? FileManager.default.removeItem(at: out) }
        let m = try await ada.manifest(project: "p1")
        try await ada.get(project: "p1", rev: m.rev, path: "tracks/mic.m4a", to: out.appendingPathComponent("a-mic"))

        do {
            try await bob.get(project: "p1", rev: m.rev, path: "tracks/mic.m4a", to: out.appendingPathComponent("b-mic"))
            XCTFail("another device is copying p1")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .busy)
        }
        let poster = try await bob.list().first { $0.id == "p1" }?.poster
        try await bob.get(
            project: "p1", rev: m.rev, path: LinkConstants.posterPath, to: out.appendingPathComponent("b-poster"),
            expectedSHA256: poster?.sha256)

        let adaAgain = try await Fixture.connect(port, options: device(adaID))
        try await adaAgain.get(project: "p1", rev: m.rev, path: "tracks/mic.m4a", to: out.appendingPathComponent("a2-mic"))
        do {
            try await ada.ping()
            XCTFail("the connection Ada replaced is closed")
        } catch {}
        do {
            try await bob.get(project: "p1", rev: m.rev, path: "tracks/mic.m4a", to: out.appendingPathComponent("b-mic"))
            XCTFail("Ada is still copying p1")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .busy)
        }

        try await adaAgain.done(project: "p1", rev: m.rev)
        try await bob.get(project: "p1", rev: m.rev, path: "tracks/mic.m4a", to: out.appendingPathComponent("b-mic"))
        XCTAssertEqual(try Data(contentsOf: out.appendingPathComponent("b-mic")), mic)
        await adaAgain.close()
        await bob.close()
        await server.stop()
    }

    func testIdleClientPingsKeepTheSessionAlive() async throws {
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root), idleTimeout: .seconds(1))
        var options = Fixture.options
        options.pingInterval = .milliseconds(200)
        let pinging = try await Fixture.connect(port, options: options)
        try await Task.sleep(for: .milliseconds(2500))
        let got = try await pinging.list().count
        XCTAssertEqual(got, 3)
        let drops = await log.count { $0 == .disconnected }
        XCTAssertEqual(drops, 0)
        await pinging.close()
        try await log.wait { $0 == .disconnected }

        options.pingInterval = .seconds(60)
        let silent = try await Fixture.connect(port, options: options)
        try await Task.sleep(for: .milliseconds(2000))
        do {
            _ = try await silent.list()
            XCTFail("the server drops a silent session")
        } catch LinkClientError.transport {}
        await server.stop()
    }

    func testPeerByeEndsAPendingRequestLater() async throws {
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let client = try await Fixture.connect(port)
        await server.disconnect(reason: .user)
        try await log.wait { $0 == .disconnected }
        do {
            _ = try await client.list()
            XCTFail()
        } catch LinkClientError.peerBye(let r) {
            XCTAssertEqual(r, .user)
        } catch LinkClientError.transport {}
        await server.stop()
    }
}
