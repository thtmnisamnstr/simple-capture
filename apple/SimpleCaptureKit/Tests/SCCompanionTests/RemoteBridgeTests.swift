import Foundation
import SCLink
import SCLinkProtocol
import XCTest

@testable import SCCompanion

/// ADR-085: the helper's side of the remote. A phone's request becomes a `remote` event for the
/// app; the app's `remote_done` answers the phone; long polls follow `remote_state`.
final class RemoteBridgeTests: XCTestCase {
    static let phone = DeviceInfo(
        deviceID: "0123abcd00000000000000000000beef", deviceName: "Ada’s iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")
    static let phoneKey = Data((0..<32).map { UInt8(($0 * 11 + 3) & 0xff) })
    static let recording = RemoteState(
        phase: .recording, elapsedNs: 5_000_000_000, sourceName: "Built-in Display", camera: RemoteCamera(present: true, visible: true),
        can: RemoteCan(record: true, pause: true, switch: true, camera: true, mark: true), markers: 1)

    var dir: URL!
    var out: Output!

    override func setUp() async throws {
        dir = try T.tempDir()
        out = Output()
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    var stateDir: URL { dir.appendingPathComponent("state") }

    func pairPhone() throws {
        try PeerStore(directory: stateDir).save(
            Peer(deviceID: Self.phone.deviceID, deviceName: Self.phone.deviceName, model: Self.phone.model, key: Self.phoneKey, role: "phone"))
    }

    func remote(timeout: Duration = .seconds(5)) -> CompanionRemote {
        CompanionRemote(emit: out.emit, peers: PeerStore(directory: stateDir), timeout: timeout, goneAfter: .milliseconds(100))
    }

    static let peer = ConnectedPeer(role: "phone", app: "simple-capture 0.1.0", deviceID: phone.deviceID, deviceName: phone.deviceName)

    /// The phone's action, running while the test plays the app.
    static func act(_ r: CompanionRemote, _ request: RemoteActionRequest) -> Task<RemoteActionResult, any Error> {
        let peer = peer
        return Task { try await r.action(request, from: peer) }
    }

    func testAnActionBecomesARemoteEventAndItsDoneAnswersThePhone() async throws {
        let r = remote()
        await r.setEnabled(true)
        await r.publish(seq: 4, state: Self.recording)
        let asking = Self.act(r, RemoteActionRequest(id: 1, action: .mark, expect: .recording, label: "Intro done"))
        let ev = try await out.wait("remote")
        XCTAssertEqual(ev["action"], "mark")
        XCTAssertEqual(ev["expect"], "recording")
        XCTAssertEqual(ev["label"], "Intro done")
        XCTAssertEqual(ev["device"]?.string, Self.phone.deviceID)
        XCTAssertEqual(ev["device_name"], "Ada’s iPhone")
        XCTAssertNil(ev["source"])
        var marked = Self.recording
        marked.markers = 2
        await r.publish(seq: 5, state: marked)
        await r.done(id: try XCTUnwrap(ev["id"]?.string), ["cmd": "remote_done", "ok": true, "pending": false])
        let result = try await asking.value
        XCTAssertEqual(result, RemoteActionResult(seq: 5, state: marked, pending: false), "the state the app pushed before its answer")

        let stopping = Self.act(r, RemoteActionRequest(id: 2, action: .stop))
        let stop = try await out.wait("remote", count: 2)
        XCTAssertNil(stop["expect"])
        await r.done(id: try XCTUnwrap(stop["id"]?.string), ["ok": true, "pending": true])
        let s = try await stopping.value
        XCTAssertTrue(s.pending)
    }

    func testARefusalCarriesItsCodeAndNoAnswerIsInternal() async throws {
        let r = remote(timeout: .milliseconds(300))
        await r.setEnabled(true)
        let refused = Self.act(r, RemoteActionRequest(id: 1, action: .pause, expect: .recording))
        let ev = try await out.wait("remote")
        await r.done(id: try XCTUnwrap(ev["id"]?.string), ["ok": false, "code": "changed", "message": "the recorder is paused now"])
        do {
            _ = try await refused.value
            XCTFail("refused")
        } catch let e as RemoteControlError {
            XCTAssertEqual(e, RemoteControlError(.changed, "the recorder is paused now"))
        }

        let started = ContinuousClock.now
        do {
            _ = try await r.action(RemoteActionRequest(id: 2, action: .record), from: Self.peer)
            XCTFail("nobody answered")
        } catch let e as RemoteControlError {
            XCTAssertEqual(e, RemoteControlError(.internal, "the Mac app did not answer"))
        }
        XCTAssertGreaterThanOrEqual(ContinuousClock.now - started, .milliseconds(290))
        let late = try await out.wait("remote", count: 2)
        await r.done(id: try XCTUnwrap(late["id"]?.string), ["ok": true])  // too late: ignored
    }

    func testSourcesComeFromTheApp() async throws {
        let r = remote()
        let asking = Task { try await r.sources() }
        let ev = try await out.wait("remote")
        XCTAssertEqual(ev["action"], "sources")
        await r.done(id: try XCTUnwrap(ev["id"]?.string), [
            "ok": true, "pick_on_mac": true,
            "sources": [["kind": "display", "id": "1", "name": "Built-in Display", "current": true], ["id": "2", "name": "LG"]],
        ])
        let got = try await asking.value
        XCTAssertEqual(got.sources, [RemoteSource(id: "1", name: "Built-in Display", current: true), RemoteSource(id: "2", name: "LG", current: false)])
        XCTAssertTrue(got.pickOnMac)
    }

    func testLongPollsFollowTheAppsStateAndThePhoneCountsAsConnectedWhilePolling() async throws {
        let r = remote()
        await r.setEnabled(true)
        await r.publish(seq: 3, state: RemoteState(phase: .idle))
        let now = await r.state(since: 0, waitMs: 20_000)
        XCTAssertEqual(now.seq, 3)
        let connected = try await out.wait("remote_peer")
        XCTAssertEqual(connected["connected"], true)

        let waiting = Task { await r.state(since: 3, waitMs: 20_000) }
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(out.named("remote_peer").count, 1, "still polling: no disconnect")
        await r.publish(seq: 2, state: RemoteState(phase: .failed))
        await r.publish(seq: 4, state: Self.recording)
        let next = await waiting.value
        XCTAssertEqual(next.seq, 4)
        XCTAssertEqual(next.state, Self.recording, "an older seq is ignored")

        let quiet = await r.state(since: 4, waitMs: 50)
        XCTAssertEqual(quiet.seq, 4)
        let gone = try await out.wait("remote_peer", count: 2)
        XCTAssertEqual(gone["connected"], false)
    }

    func testOnlyPairedDevicesAreAllowed() async throws {
        let r = remote()
        let before = await r.allows(deviceID: Self.phone.deviceID)
        XCTAssertFalse(before)
        try pairPhone()
        let after = await r.allows(deviceID: Self.phone.deviceID)
        XCTAssertTrue(after)
        let other = await r.allows(deviceID: "ffff0000000000000000000000000000")
        XCTAssertFalse(other)
    }

    /// The whole bridge through `serve_start` on 127.0.0.1: `remote` is listed only once the app
    /// turns it on, a paired phone's action reaches the app and its answer comes back.
    func testServingAPairedPhoneThroughTheCompanion() async throws {
        try pairPhone()
        let library = dir.appendingPathComponent("Library")
        try FileManager.default.createDirectory(at: library, withIntermediateDirectories: true)
        var config = LinkCompanion.Configuration(stateDir: stateDir, cacheDir: dir.appendingPathComponent("cache"))
        config.loopback = true
        let c = LinkCompanion(configuration: config, transport: SystemLinkTransport(app: "sc-companion tests"), emit: out.emit)
        await c.start()
        await c.handle(line: (["cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path)] as JSONValue).line())
        let serving = try await out.wait("serving", timeout: .seconds(10))
        let port = UInt16(try XCTUnwrap(serving["port"]?.int))
        let macKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        let options = LinkClient.Options(app: "simple-capture 0.1.0", connectTimeout: .seconds(5), identity: Self.phone)

        let off = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: macKey, options: options)
        let offFeatures = await off.peer.features
        XCTAssertFalse(offFeatures.contains(LinkFeature.remote), "off until the app turns it on")
        await off.close()

        await c.handle(line: (["cmd": "remote_enable", "on": true] as JSONValue).line())
        await c.handle(line: (["cmd": "remote_state", "seq": 1, "state": try JSONValue.from(Self.recording)] as JSONValue).line())
        let phone = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: macKey, options: options)
        let features = await phone.peer.features
        XCTAssertTrue(features.contains(LinkFeature.remote), "\(features)")
        let first = try await phone.remoteState(since: 0, waitMs: 1000)
        XCTAssertEqual(first.seq, 1)
        XCTAssertEqual(first.state, Self.recording)

        let pausing = Task { try await phone.remoteAction(.pause, expect: .recording) }
        let ev = try await out.wait("remote", timeout: .seconds(5))
        XCTAssertEqual(ev["action"], "pause")
        var paused = Self.recording
        paused.phase = .paused
        await c.handle(line: (["cmd": "remote_state", "seq": 2, "state": try JSONValue.from(paused)] as JSONValue).line())
        await c.handle(line: (["cmd": "remote_done", "id": try XCTUnwrap(ev["id"]), "ok": true, "pending": false] as JSONValue).line())
        let ok = try await pausing.value
        XCTAssertEqual(ok.seq, 2)
        XCTAssertEqual(ok.state.phase, .paused)

        let refusing = Task { try await phone.remoteAction(.record, expect: .idle) }
        let second = try await out.wait("remote", count: 2)
        await c.handle(line: (["cmd": "remote_done", "id": try XCTUnwrap(second["id"]), "ok": false, "code": "changed",
            "message": "the recorder is paused now"] as JSONValue).line())
        do {
            _ = try await refusing.value
            XCTFail("changed")
        } catch LinkClientError.remote(let code, let message) {
            XCTAssertEqual(code, .changed)
            XCTAssertEqual(message, "the recorder is paused now")
        }

        await c.handle(line: (["cmd": "remote_enable", "on": false] as JSONValue).line())
        do {
            _ = try await phone.remoteState(since: 2, waitMs: 0)
            XCTFail("turned off")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .forbidden)
        }
        await phone.close()
        await c.shutdown()
    }
}
