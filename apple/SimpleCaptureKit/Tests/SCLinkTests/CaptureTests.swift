import Foundation
import Network
import SCLinkProtocol
import XCTest

@testable import SCLink

/// A template capture folder as a phone would leave it: a camera file, a microphone file and
/// `capture.json` (ADR-086).
enum CaptureTemplate {
    static let camera = Fixture.bytes(300_000, seed: 21)
    static let mic = Fixture.bytes(40_000, seed: 22)

    static func make() throws -> URL {
        let dir = try Fixture.tempDir("sclink-capture-template")
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try camera.write(to: dir.appendingPathComponent("tracks/camera.mov"))
        try mic.write(to: dir.appendingPathComponent("tracks/mic.m4a"))
        let json = """
            {"v":1,"session":"0000000000000000","mac_device_id":"","start_mac_ns":0,"pauses_mac":[],
             "device":{"name":"","model":"","id":""},
             "tracks":[
              {"kind":"camera","file":"tracks/camera.mov","codec":"hevc","first_sample_rec_ns":12000000,"duration_ns":9000000000,
               "video":{"width":1920,"height":1080,"fps":30},"health":{"frames":270,"dropped":0}},
              {"kind":"mic","file":"tracks/mic.m4a","codec":"aac","first_sample_rec_ns":3000000,"duration_ns":9000000000,
               "audio":{"sample_rate":48000,"channels":1},"health":{"frames":420,"dropped":0}}],
             "applied":[{"at_phone_ns":7000000000000,"at_mac_ns":1000000000000,"slope":1.0}],
             "ended":"stopped"}
            """
        try Data(json.utf8).write(to: dir.appendingPathComponent("capture.json"))
        return dir
    }
}

final class CaptureTests: XCTestCase {
    static let macID = "8d0f6c1e00000000000000000000aaaa"
    static let otherMacID = "77aa77aa00000000000000000000bbbb"
    static let session = "5f1c2a9e0b7d4c31"
    var root: URL!
    var template: URL!

    override func setUp() async throws {
        root = try Fixture.tempDir("sclink-capture")
        template = try CaptureTemplate.make()
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: root)
        try? FileManager.default.removeItem(at: template)
    }

    private func mac(_ id: String = macID) -> LinkClient.Options {
        var o = Fixture.options
        o.identity = DeviceInfo(deviceID: id, deviceName: "Ada’s Mac", model: "Mac16,1", app: "simple-capture 0.9.0", role: "mac")
        return o
    }

    private func phone(free: Int64 = 64_000_000_000, camera: CaptureLens? = .front, preview: Bool = true) -> DirectoryCaptureProvider {
        DirectoryCaptureProvider(
            template: template, root: root.appendingPathComponent(".sc-captures"), device: Fixture.device, camera: camera, freeBytes: free,
            preview: preview)
    }

    private func serve(_ captures: DirectoryCaptureProvider, clock: @escaping @Sendable () -> Int64 = HostClock.nowNs) async throws
        -> (LinkServer, UInt16)
    {
        let projects = CaptureFolderProjects(base: DirectoryProjectProvider(root: root), captures: captures)
        let (server, port, _) = try await Fixture.server(projects, capture: captures, clock: clock)
        return (server, port)
    }

    private func code(_ error: any Error) -> LinkErrorCode? {
        if case LinkClientError.remote(let c, _) = error { return c }
        return nil
    }

    func testSyncPingMeasuresAnOffsetClock() async throws {
        let ahead: Int64 = 5_000_000_000
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), clock: { HostClock.nowNs() + ahead })
        let client = try await Fixture.connect(port)
        for _ in 0..<8 {
            let s = try await client.syncPing()
            XCTAssertGreaterThanOrEqual(s.t4, s.t1)
            XCTAssertGreaterThanOrEqual(s.t3, s.t2)
            XCTAssertGreaterThanOrEqual(s.delayNs, 0)
            XCTAssertLessThan(s.delayNs, 200_000_000)
            XCTAssertLessThanOrEqual(abs(s.offsetNs - Double(ahead)), Double(s.delayNs) / 2 + 1)
        }
        await client.close()
        await server.stop()
    }

    func testAnUntimedPingGetsTheG5Pong() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Fixture.linkKey))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.ping(Ping(id: 1)))
        let f = try await conn.receiveFrame(maxChunk: FrameLimits.defaultMaxChunk, timeout: .seconds(5))
        guard case .json(let json) = f else { return XCTFail("data frame") }
        XCTAssertEqual(String(decoding: json, as: UTF8.self), #"{"re":1,"t":"pong"}"#)
        try await conn.send(.ping(Ping(id: 2, t1: 42)))
        let g = try await conn.receiveFrame(maxChunk: FrameLimits.defaultMaxChunk, timeout: .seconds(5))
        guard case .json(let json2) = g, case .pong(let p) = try Message.decode(json2) else { return XCTFail("no pong") }
        XCTAssertEqual(p.t1, 42)
        XCTAssertNotNil(p.t2)
        XCTAssertNotNil(p.t3)
        conn.cancel()
        await server.stop()
    }

    func testFeaturesAndUnknownTypeWithoutAProvider() async throws {
        let captures = phone()
        let (server, port) = try await serve(captures)
        let client = try await Fixture.connect(port, options: mac())
        let features = await client.peer.features
        XCTAssertEqual(features, [LinkFeature.capture, LinkFeature.clock, LinkFeature.capturePreview])
        await client.close()
        await server.stop()

        let (plain, plainPort, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let c2 = try await Fixture.connect(plainPort, options: mac())
        let plainFeatures = await c2.peer.features
        XCTAssertEqual(plainFeatures, [])
        do {
            _ = try await c2.capHello()
            XCTFail("no capture here")
        } catch {
            XCTAssertEqual(code(error), .unknownType)
        }
        await c2.close()
        await plain.stop()
    }

    func testArmStartPauseStopPullAndDone() async throws {
        let captures = phone()
        let (server, port) = try await serve(captures)
        let client = try await Fixture.connect(port, options: mac())

        let hello = try await client.capHello()
        XCTAssertTrue(hello.mic)
        XCTAssertEqual(hello.camera, .front)
        XCTAssertEqual(hello.state, .connected)
        XCTAssertNil(hello.session)

        let tracks = try await client.capArm(session: Self.session, mic: false, camera: .front, title: "Walkthrough", macProjectID: "p-42")
        XCTAssertEqual(tracks.map(\.kind), ["camera", "mic"])
        XCTAssertEqual(tracks[0].width, 1920)
        XCTAssertEqual(tracks[1].sampleRate, 48000)
        let synced = try await client.capSync(
            session: Self.session, anchorMacNs: 1_000_000_000_000, offsetNs: 6_000_000_000_000, skewPpm: 3.5, rttNs: 2_000_000)
        XCTAssertEqual(synced, .armed)
        let last = await captures.lastSync()
        XCTAssertEqual(last?.skewPpm, 3.5)

        let started = try await client.capStart(session: Self.session, startMacNs: 1_000_000_000_000)
        XCTAssertEqual(started, .recording)
        let paused = try await client.capPause(session: Self.session, atMacNs: 1_020_000_000_000)
        XCTAssertEqual(paused, .paused)
        let resumed = try await client.capResume(session: Self.session, atMacNs: 1_025_000_000_000)
        XCTAssertEqual(resumed, .recording)
        // A replay after a reconnect changes nothing.
        _ = try await client.capStart(session: Self.session, startMacNs: 1_000_000_000_000)
        _ = try await client.capPause(session: Self.session, atMacNs: 1_020_000_000_000)
        let replayed = try await client.capResume(session: Self.session, atMacNs: 1_025_000_000_000)
        XCTAssertEqual(replayed, .recording)
        let status = try await client.capStatus()
        XCTAssertEqual(status.state, .recording)
        XCTAssertEqual(status.session, Self.session)

        let stopped = try await client.capStop(session: Self.session, atMacNs: 1_009_000_000_000 + 30_000_000_000)
        XCTAssertEqual(stopped.project, "cap-\(Self.session)")
        XCTAssertEqual(stopped.ended, "stopped")
        let again = try await client.capStop(session: Self.session, atMacNs: 1_009_000_000_000 + 30_000_000_000)
        XCTAssertEqual(again.project, stopped.project)
        XCTAssertEqual(again.totalBytes, stopped.totalBytes)

        let listed = try await client.list()
        XCTAssertEqual(listed, [], "a capture is never listed")
        let part = root.appendingPathComponent(".sc-incoming/cap.part")
        let manifest = try await client.pull(project: stopped.project, into: part)
        XCTAssertEqual(manifest.files.map(\.path), ["tracks/camera.mov", "tracks/mic.m4a", "capture.json"])
        XCTAssertEqual(manifest.totalBytes, stopped.totalBytes)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/camera.mov")), CaptureTemplate.camera)
        let data = try Data(contentsOf: part.appendingPathComponent("capture.json"))
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(json["session"] as? String, Self.session)
        XCTAssertEqual(json["mac_device_id"] as? String, Self.macID)
        XCTAssertEqual((json["start_mac_ns"] as? NSNumber)?.int64Value, 1_000_000_000_000)
        XCTAssertEqual((json["stop_mac_ns"] as? NSNumber)?.int64Value, 1_039_000_000_000)
        let pauses = try XCTUnwrap(json["pauses_mac"] as? [[NSNumber]])
        XCTAssertEqual(pauses.map { $0.map(\.int64Value) }, [[1_020_000_000_000, 1_025_000_000_000]])
        let device = try XCTUnwrap(json["device"] as? [String: String])
        XCTAssertEqual(device["id"], Fixture.device.deviceID)

        try await client.done(project: stopped.project, rev: manifest.rev)
        let captured = try await client.capList()
        XCTAssertEqual(captured.count, 1)
        XCTAssertEqual(captured.first?.macProjectID, "p-42")
        XCTAssertEqual(captured.first?.merged, true)
        XCTAssertEqual(captured.first?.state, .finished)
        await client.close()
        await server.stop()
    }

    func testAMicOnlyArmSendsNoCamera() async throws {
        let captures = phone(camera: nil)
        let (server, port) = try await serve(captures)
        let client = try await Fixture.connect(port, options: mac())
        let hello = try await client.capHello()
        XCTAssertNil(hello.camera)
        do {
            _ = try await client.capArm(session: Self.session, mic: true, camera: .back)
            XCTFail("no camera offered")
        } catch {
            XCTAssertEqual(code(error), .notReady)
        }
        let tracks = try await client.capArm(session: Self.session, mic: true, camera: nil)
        XCTAssertEqual(tracks.map(\.kind), ["mic"])
        _ = try await client.capStart(session: Self.session, startMacNs: 5)
        let stopped = try await client.capStop(session: Self.session, atMacNs: 10)
        let manifest = try await client.manifest(project: stopped.project)
        XCTAssertEqual(manifest.files.map(\.path), ["tracks/mic.m4a", "capture.json"])
        await client.close()
        await server.stop()
    }

    func testAnotherMacIsBusyAndTheSameMacTakesItsSessionOver() async throws {
        let captures = phone()
        let (server, port) = try await serve(captures)
        let first = try await Fixture.connect(port, options: mac())
        _ = try await first.capArm(session: Self.session, mic: true, camera: .front)

        let other = try await Fixture.connect(port, options: mac(Self.otherMacID))
        do {
            _ = try await other.capArm(session: "0123456789abcdef", mic: true, camera: nil)
            XCTFail("another Mac owns the phone")
        } catch {
            XCTAssertEqual(code(error), .busy)
        }
        do {
            _ = try await other.capStart(session: Self.session, startMacNs: 1)
            XCTFail("another Mac's session")
        } catch {
            XCTAssertEqual(code(error), .busy)
        }
        await other.close()

        // The same Mac on a new connection: its old one is closed, the session carries on.
        let second = try await Fixture.connect(port, options: mac())
        let state = try await second.capStart(session: Self.session, startMacNs: 1_000)
        XCTAssertEqual(state, .recording)
        try await Task.sleep(for: .milliseconds(200))
        do {
            _ = try await first.capStatus()
            XCTFail("the old connection was replaced")
        } catch {
            XCTAssertNil(code(error), "\(error)")
        }
        await first.close()
        await second.close()
        await server.stop()
    }

    func testNoSpaceUnknownSessionBadSessionAndCancel() async throws {
        let captures = phone(free: 1_000_000_000)
        let (server, port) = try await serve(captures)
        let client = try await Fixture.connect(port, options: mac())
        do {
            _ = try await client.capArm(session: Self.session, mic: true, camera: .front)
            XCTFail("2 GB needed for a camera")
        } catch {
            XCTAssertEqual(code(error), .noSpace)
        }
        _ = try await client.capArm(session: Self.session, mic: true, camera: nil)
        do {
            _ = try await client.capStart(session: "0123456789abcdef", startMacNs: 1)
            XCTFail("no such session")
        } catch {
            XCTAssertEqual(code(error), .notReady)
        }
        do {
            _ = try await client.capStart(session: "../evil", startMacNs: 1)
            XCTFail("bad session")
        } catch {
            XCTAssertEqual(code(error), .badRequest)
        }
        let cancelled = try await client.capCancel(session: Self.session)
        XCTAssertEqual(cancelled, .connected)
        let status = try await client.capStatus()
        XCTAssertNil(status.session)
        await captures.setReady(false)
        do {
            _ = try await client.capHello()
            XCTFail("not in the mode")
        } catch {
            XCTAssertEqual(code(error), .notReady)
        }
        await client.close()
        await server.stop()
    }

    func testSetTXTKeepsTheServersOwnKeys() async throws {
        let (server, _, _) = try await Fixture.server(DirectoryProjectProvider(root: root), txt: ["cap": "m", "v": "9"])
        let first = await server.advertisedTXT()
        XCTAssertEqual(first, ["v": "1", "id": Fixture.device.serviceID, "cap": "m"])
        await server.setTXT(["cap": "mc", "id": "ffffffff", "pair": "1"])
        let second = await server.advertisedTXT()
        XCTAssertEqual(second, ["v": "1", "id": Fixture.device.serviceID, "cap": "mc"])
        await server.setTXT([:])
        let third = await server.advertisedTXT()
        XCTAssertEqual(third, ["v": "1", "id": Fixture.device.serviceID])
        await server.stop()
    }

    // MARK: - Feature "capture_preview" (ADR-088)

    func testPreviewFramesComeWithAGrowingSeqBesideACapture() async throws {
        let captures = phone()
        let (server, port) = try await serve(captures)
        let control = try await Fixture.connect(port, options: mac())
        let viewer = try await Fixture.connect(port, options: mac())
        _ = try await control.capArm(session: Self.session, mic: true, camera: .front)
        var seqs: [Int64] = []
        var since: Int64?
        for _ in 0..<4 {
            let f = try await viewer.capPreview(sinceSeq: since)
            XCTAssertEqual(Array(f.jpeg.prefix(2)), [0xFF, 0xD8], "a JPEG")
            XCTAssertLessThanOrEqual(f.jpeg.count, CapturePreviewLimits.maxJPEGBytes)
            XCTAssertLessThanOrEqual(max(f.width, f.height), CapturePreviewLimits.maxLongSide)
            XCTAssertEqual(f.mirrored, true, "the front camera")
            seqs.append(f.seq)
            since = f.seq
        }
        XCTAssertEqual(seqs, seqs.sorted())
        XCTAssertEqual(Set(seqs).count, 4)
        let state = try await control.capStart(session: Self.session, startMacNs: 1_000)
        XCTAssertEqual(state, .recording)
        let during = try await viewer.capPreview(sinceSeq: since)
        XCTAssertGreaterThan(during.seq, since ?? 0)
        await viewer.close()
        await control.close()
        await server.stop()
    }

    func testPreviewIsNotReadyWithoutACameraOrOutsideTheMode() async throws {
        let captures = phone(camera: nil)
        let (server, port) = try await serve(captures)
        let client = try await Fixture.connect(port, options: mac())
        do {
            _ = try await client.capPreview()
            XCTFail("no camera offered")
        } catch {
            XCTAssertEqual(code(error), .notReady)
        }
        await client.close()
        await server.stop()

        let front = phone()
        await front.setReady(false)
        let (s2, p2) = try await serve(front)
        let c2 = try await Fixture.connect(p2, options: mac())
        do {
            _ = try await c2.capPreview()
            XCTFail("not in Record for this Mac")
        } catch {
            XCTAssertEqual(code(error), .notReady)
        }
        await c2.close()
        await s2.stop()
    }

    /// A provider that implements nothing of the preview: the server does not list the feature,
    /// answers a `cap_preview` sent anyway with `unknown_type`, and the default answers `not_ready`.
    func testAProviderWithoutPreviewIsNotAskedAndItsDefaultIsNotReady() async throws {
        let plain = NoPreviewProvider()
        XCTAssertFalse(plain.offersPreview)
        do {
            _ = try await plain.preview(sinceSeq: nil, from: ConnectedPeer(role: "mac", app: "t"))
            XCTFail("the default has no picture")
        } catch let e as CaptureError {
            XCTAssertEqual(e.code, .notReady)
        }

        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), capture: plain)
        let client = try await Fixture.connect(port, options: mac())
        let features = await client.peer.features
        XCTAssertEqual(features, [LinkFeature.capture, LinkFeature.clock])
        await client.close()

        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Fixture.linkKey))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, app: "raw")))
        _ = try await RawPhone.message(conn)
        try await conn.send(.capPreview(CapPreviewRequest(id: 2)))
        guard case .error(let e) = try await RawPhone.message(conn) else { return XCTFail("an error") }
        XCTAssertEqual(e.re, 2)
        XCTAssertEqual(e.code, .unknownType)
        conn.cancel()
        await server.stop()
    }

    func testTheClientNeverAsksAPhoneWithoutTheFeature() async throws {
        let captures = phone(preview: false)
        let (server, port) = try await serve(captures)
        let client = try await Fixture.connect(port, options: mac())
        let features = await client.peer.features
        XCTAssertFalse(features.contains(LinkFeature.capturePreview))
        do {
            _ = try await client.capPreview()
            XCTFail("an older phone is not asked")
        } catch {
            XCTAssertEqual(code(error), .unknownType)
        }
        _ = try await client.capHello()
        let log = await captures.log
        XCTAssertEqual(log, ["cap_hello"], "the request never reached the phone")
        await client.close()
        await server.stop()

        let raw = try await RawPhone()
        async let accepted = raw.accept(features: [LinkFeature.capture, LinkFeature.clock])
        let c2 = try await Fixture.connect(raw.port)
        let conn = try await accepted
        do {
            _ = try await c2.capPreview(sinceSeq: 3)
            XCTFail("not listed")
        } catch {
            XCTAssertEqual(code(error), .unknownType)
        }
        async let listed = c2.list()
        guard case .list(let req) = try await RawPhone.message(conn) else { return XCTFail("the next request is the list, not a cap_preview") }
        try await conn.send(.listOK(ListOK(re: req.id, projects: [])))
        _ = try await listed
        await c2.close()
        conn.cancel()
        raw.stop()
    }
}

/// A capture provider written before ADR-088: it implements none of the preview.
private struct NoPreviewProvider: CaptureProvider {
    private func no() -> CaptureError { CaptureError(.notReady, "not in Record for this Mac") }
    func hello(from peer: ConnectedPeer) async throws -> CaptureOffer { throw no() }
    func arm(_ request: CapArmRequest, from peer: ConnectedPeer) async throws -> [CaptureTrackInfo] { throw no() }
    func sync(_ request: CapSyncRequest, from peer: ConnectedPeer) async throws -> CaptureState { throw no() }
    func start(_ request: CapStartRequest, from peer: ConnectedPeer) async throws -> CaptureState { throw no() }
    func pause(_ request: CapPauseRequest, from peer: ConnectedPeer) async throws -> CaptureState { throw no() }
    func resume(_ request: CapResumeRequest, from peer: ConnectedPeer) async throws -> CaptureState { throw no() }
    func stop(_ request: CapStopRequest, from peer: ConnectedPeer) async throws -> CaptureStopResult { throw no() }
    func cancel(_ request: CapCancelRequest, from peer: ConnectedPeer) async throws -> CaptureState { throw no() }
    func status(from peer: ConnectedPeer) async throws -> CaptureStatusResult { throw no() }
    func list(from peer: ConnectedPeer) async throws -> [CaptureSummary] { throw no() }
}
