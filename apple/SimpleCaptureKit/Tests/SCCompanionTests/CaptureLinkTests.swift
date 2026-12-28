import Foundation
import SCLink
import SCLinkProtocol
import XCTest

@testable import SCCompanion

/// ADR-086: the helper's capture link to a phone recording for this Mac, against a canned phone
/// (`DirectoryCaptureProvider`) served on 127.0.0.1.
final class CaptureLinkTests: XCTestCase {
    static let phone = DeviceInfo(
        deviceID: "0123abcd00000000000000000000beef", deviceName: "Ada’s iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")
    static let phoneKey = Data((0..<32).map { UInt8(($0 * 13 + 5) & 0xff) })
    static let session = "5f1c2a9e0b7d4c31"
    static let mic = Data((0..<40_000).map { UInt8($0 % 251) })

    var dir: URL!
    var out: Output!

    override func setUp() async throws {
        dir = try T.tempDir()
        out = Output()
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    func template() throws -> URL {
        let t = dir.appendingPathComponent("template")
        try FileManager.default.createDirectory(at: t.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try Self.mic.write(to: t.appendingPathComponent("tracks/mic.m4a"))
        let json = """
            {"v":1,"session":"0","mac_device_id":"","start_mac_ns":0,"pauses_mac":[],"device":{"name":"","model":"","id":""},
             "tracks":[{"kind":"mic","file":"tracks/mic.m4a","codec":"aac","first_sample_rec_ns":3000000,"duration_ns":9000000000,
               "audio":{"sample_rate":48000,"channels":1},"health":{"frames":420,"dropped":0}}],"applied":[],"ended":"stopped"}
            """
        try Data(json.utf8).write(to: t.appendingPathComponent("capture.json"))
        return t
    }

    func phoneServer(_ captures: DirectoryCaptureProvider, port: UInt16 = 0) async throws -> (LinkServer, UInt16) {
        let root = dir.appendingPathComponent("phone")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let server = LinkServer(
            provider: CaptureFolderProjects(base: DirectoryProjectProvider(root: root), captures: captures), capture: captures,
            device: Self.phone,
            configuration: .init(linkKey: Self.phoneKey, port: port, advertise: false, loopbackOnly: true))
        return (server, try await server.start())
    }

    func companion(port: UInt16) -> LinkCompanion {
        var config = LinkCompanion.Configuration(
            stateDir: dir.appendingPathComponent("state"), cacheDir: dir.appendingPathComponent("cache"),
            endpoint: .hostPort("127.0.0.1", port), endpointKey: Self.phoneKey)
        config.capture.poll = .milliseconds(100)
        config.capture.reconnect = .milliseconds(200)
        config.capture.burstPings = 3
        config.capture.burstGap = .milliseconds(5)
        return LinkCompanion(configuration: config, transport: SystemLinkTransport(app: "sc-companion tests"), emit: out.emit)
    }

    func send(_ c: LinkCompanion, _ v: JSONValue) async {
        await c.handle(line: v.line())
    }

    /// The first `cap_state` after `count - 1` others that matches.
    func state(where match: @escaping @Sendable (JSONValue) -> Bool) async throws -> JSONValue {
        let deadline = ContinuousClock.now + .seconds(10)
        while ContinuousClock.now < deadline {
            if let v = out.named("cap_state").last(where: match) { return v }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("no matching cap_state in:\n\(out.lines)")
        throw CancellationError()
    }

    func testArmSyncStartPauseStopAndPullThroughTheHelper() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: nil)
        let (server, port) = try await phoneServer(captures)
        let c = companion(port: port)
        await c.start()
        let device = Self.phone.deviceID
        await send(c, ["cmd": "cap_open", "device": .string(device)])
        let hello = try await state { $0["ready"] == true }
        XCTAssertEqual(hello["connected"], true)
        XCTAssertEqual(hello["mic"], true)
        XCTAssertEqual(hello["camera"], .null)
        XCTAssertEqual(hello["state"], "connected")

        await send(c, ["cmd": "cap_arm", "device": .string(device), "session": .string(Self.session), "mic": true, "camera": .null])
        let armed = try await state { $0["state"] == "armed" }
        XCTAssertEqual(armed["session"]?.string, Self.session)
        let samples = try await out.wait("cap_samples")
        XCTAssertEqual(samples["session"]?.string, Self.session)
        guard case .array(let list)? = samples["samples"] else { return XCTFail("\(samples)") }
        XCTAssertEqual(list.count, 3)
        let t1 = try XCTUnwrap(list[0]["t1"]?.int)
        let t4 = try XCTUnwrap(list[0]["t4"]?.int)
        XCTAssertGreaterThanOrEqual(t4, t1)

        await send(c, [
            "cmd": "cap_sync", "device": .string(device), "session": .string(Self.session), "anchor_mac_ns": 5, "offset_ns": -7,
            "skew_ppm": .double(2.5), "rtt_ns": 1_000_000,
        ])
        await send(c, ["cmd": "cap_start", "device": .string(device), "session": .string(Self.session), "start_mac_ns": 1_000])
        await send(c, ["cmd": "cap_pause", "device": .string(device), "session": .string(Self.session), "at_mac_ns": 2_000])
        _ = try await state { $0["state"] == "paused" }
        await send(c, ["cmd": "cap_resume", "device": .string(device), "session": .string(Self.session), "at_mac_ns": 3_000])
        _ = try await state { $0["state"] == "recording" }
        let fit = await captures.lastSync()
        XCTAssertEqual(fit?.skewPpm, 2.5)
        XCTAssertEqual(fit?.offsetNs, -7)

        await send(c, ["cmd": "cap_stop", "device": .string(device), "session": .string(Self.session), "at_mac_ns": 9_000])
        let stopped = try await out.wait("cap_stopped")
        XCTAssertEqual(stopped["project"]?.string, "cap-\(Self.session)")
        XCTAssertEqual(stopped["ended"], "stopped")
        XCTAssertGreaterThanOrEqual(out.named("cap_samples").count, 2, "a burst before the stop")

        let part = dir.appendingPathComponent("Library/rec.sc/.sync/cap-\(Self.session).part")
        await send(c, ["cmd": "pull", "device": .string(device), "project": stopped["project"]!, "dest": .string(part.path)])
        _ = try await out.wait("pull_done", timeout: .seconds(10))
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/mic.m4a")), Self.mic)
        let manifest = try JSONSerialization.jsonObject(with: Data(contentsOf: part.appendingPathComponent("capture.json"))) as? [String: Any]
        XCTAssertEqual((manifest?["pauses_mac"] as? [[NSNumber]])?.map { $0.map(\.int64Value) }, [[2_000, 3_000]])

        await send(c, ["cmd": "cap_list", "device": .string(device)])
        let listed = try await out.wait("cap_list")
        XCTAssertEqual(listed["captures"], [
            ["session": .string(Self.session), "project": .string("cap-\(Self.session)"), "state": "finished",
             "bytes": stopped["total_bytes"]!, "merged": true],
        ])

        await send(c, ["cmd": "cap_close", "device": .string(device)])
        _ = try await state { $0["connected"] == false }
        await c.shutdown()
        await server.stop()
    }

    func testARefusalIsCapFailedAndAPhoneThatComesBackGetsTheQueuedCommands() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: .front,
            freeBytes: 1_000_000_000)
        let (first, port) = try await phoneServer(captures)
        await first.stop()

        let c = companion(port: port)
        await c.start()
        let device = Self.phone.deviceID
        await send(c, ["cmd": "cap_open", "device": .string(device)])
        _ = try await state { $0["connected"] == false }
        await send(c, ["cmd": "cap_arm", "device": .string(device), "session": .string(Self.session), "mic": true, "camera": "front"])
        await send(c, ["cmd": "cap_arm", "device": .string(device), "session": .string(Self.session), "mic": true, "camera": .null])

        let (server, _) = try await phoneServer(captures, port: port)
        let refused = try await out.wait("cap_failed", timeout: .seconds(10))
        XCTAssertEqual(refused["op"], "cap_arm")
        XCTAssertEqual(refused["code"], "no_space")
        XCTAssertEqual(refused["session"]?.string, Self.session)
        let armed = try await state { $0["state"] == "armed" }
        XCTAssertEqual(armed["connected"], true)
        XCTAssertEqual(armed["free_bytes"], 1_000_000_000)

        await send(c, ["cmd": "cap_close", "device": .string(device)])
        await c.shutdown()
        await server.stop()
    }

    func testACancelReachesAPhoneThatWasAwayWhenItsLinkWasClosed() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: nil,
            freeBytes: 100_000_000_000)
        let (first, port) = try await phoneServer(captures)
        let c = companion(port: port)
        await c.start()
        let device = JSONValue.string(Self.phone.deviceID)
        await send(c, ["cmd": "cap_arm", "device": device, "session": .string(Self.session), "mic": true, "camera": .null])
        _ = try await state { $0["state"] == "armed" }
        await first.stop()
        _ = try await state { $0["connected"] == false }

        await send(c, ["cmd": "cap_cancel", "device": device, "session": .string(Self.session)])
        await send(c, ["cmd": "cap_close", "device": device])
        let peer = ConnectedPeer(role: "mac", app: "test")
        let before = try await captures.status(from: peer).state
        XCTAssertEqual(before, CaptureState.armed)
        let (server, _) = try await phoneServer(captures, port: port)
        for _ in 0..<100 where try await captures.status(from: peer).state == .armed { try await Task.sleep(for: .milliseconds(100)) }
        let after = try await captures.status(from: peer).state
        XCTAssertNotEqual(after, CaptureState.armed, "the phone stopped waiting for this Mac")
        await c.shutdown()
        await server.stop()
    }

    // MARK: - The camera preview (ADR-088)

    func testACancelGoesOutBeforeTheHelperEnds() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: nil)
        let (server, port) = try await phoneServer(captures)
        let c = companion(port: port)
        await c.start()
        let device = JSONValue.string(Self.phone.deviceID)
        await send(c, ["cmd": "cap_arm", "device": device, "session": .string(Self.session), "mic": true, "camera": .null])
        _ = try await state { $0["state"] == "armed" }
        await send(c, ["cmd": "cap_cancel", "device": device, "session": .string(Self.session)])
        await send(c, ["cmd": "cap_close", "device": device])
        await c.shutdown()
        let log = await captures.log
        XCTAssertTrue(log.contains { $0.hasPrefix("cap_cancel") }, "\(log)")
        await server.stop()
    }

    func testPreviewFramesReachTheAppAndStopWhenAsked() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: .front)
        let (server, port) = try await phoneServer(captures)
        let c = companion(port: port)
        await c.start()
        let device = Self.phone.deviceID
        await send(c, ["cmd": "cap_preview", "device": .string(device), "on": true])
        let third = try await out.wait("cap_preview", count: 3)
        let frames = out.named("cap_preview")
        let seqs = frames.compactMap { $0["seq"]?.int }
        XCTAssertEqual(seqs, seqs.sorted())
        XCTAssertEqual(Set(seqs).count, seqs.count, "each event is a new frame")
        XCTAssertEqual(third["device"]?.string, device)
        XCTAssertEqual(third["width"], 320)
        XCTAssertEqual(third["height"], 180)
        XCTAssertEqual(third["mirrored"], true)
        let jpeg = try XCTUnwrap(third["jpeg"]?.string.flatMap { Data(base64Encoded: $0) })
        XCTAssertEqual(Array(jpeg.prefix(2)), [0xFF, 0xD8])

        await send(c, ["cmd": "cap_preview", "device": .string(device), "on": false])
        try await Task.sleep(for: .milliseconds(100))
        let before = await captures.log
        try await Task.sleep(for: .milliseconds(800))
        let after = await captures.log
        let asked = before.filter { $0 == "cap_preview" }.count
        let later = after.filter { $0 == "cap_preview" }.count
        XCTAssertGreaterThanOrEqual(asked, 3)
        XCTAssertEqual(later, asked, "no more requests once the preview is off")
        await c.shutdown()
        await server.stop()
    }

    func testAnOlderPhoneIsNeverAskedForAPreview() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: .front,
            preview: false)
        let (server, port) = try await phoneServer(captures)
        let c = companion(port: port)
        await c.start()
        let device = Self.phone.deviceID
        await send(c, ["cmd": "cap_preview", "device": .string(device), "on": true])
        let none = try await out.wait("cap_preview_none")
        XCTAssertEqual(none["reason"], "unsupported")
        let log = await captures.log
        XCTAssertFalse(log.contains("cap_preview"), "\(log)")
        XCTAssertTrue(out.named("cap_preview").isEmpty)
        await send(c, ["cmd": "cap_preview", "device": .string(device), "on": false])
        await c.shutdown()
        await server.stop()
    }

    func testAPreviewThatLosesThePhoneSaysOffline() async throws {
        let captures = DirectoryCaptureProvider(
            template: try template(), root: dir.appendingPathComponent("phone/.sc-captures"), device: Self.phone, camera: .back)
        let (server, port) = try await phoneServer(captures)
        let c = companion(port: port)
        await c.start()
        let device = Self.phone.deviceID
        await send(c, ["cmd": "cap_preview", "device": .string(device), "on": true])
        let first = try await out.wait("cap_preview")
        XCTAssertEqual(first["mirrored"], false, "the back camera")
        await server.stop()
        let none = try await out.wait("cap_preview_none", timeout: .seconds(10))
        XCTAssertEqual(none["reason"], "offline")
        await c.shutdown()
    }
}
