import Foundation
import SCLink
import SCLinkProtocol
import XCTest

@testable import SCCompanion

/// The G.6 command handling, driven through a fake transport: no Bonjour, no sockets.
final class LinkCompanionTests: XCTestCase {
    var dir: URL!
    var transport: FakeTransport!
    var out: Output!

    override func setUp() async throws {
        dir = try T.tempDir()
        transport = FakeTransport()
        out = Output()
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    var stateDir: URL { dir.appendingPathComponent("state") }
    var cacheDir: URL { dir.appendingPathComponent("cache") }

    func companion(endpoint: UInt16? = nil, key: Data? = nil, tweak: (inout LinkCompanion.Configuration) -> Void = { _ in }) async
        -> LinkCompanion
    {
        var config = LinkCompanion.Configuration(
            stateDir: stateDir, cacheDir: cacheDir, endpoint: endpoint.map { .hostPort("127.0.0.1", $0) }, endpointKey: key)
        tweak(&config)
        let c = LinkCompanion(configuration: config, transport: transport, emit: out.emit)
        await c.start()
        return c
    }

    func send(_ c: LinkCompanion, _ v: JSONValue) async {
        await c.handle(line: v.line())
    }

    /// A paired phone, online at 127.0.0.1:`port`.
    func pairedPhone(port: UInt16 = 10) throws -> FakePhone {
        let phone = FakePhone()
        transport.phones.mutate { $0[port] = phone }
        try PeerStore(directory: stateDir).save(
            Peer(deviceID: phone.hello.deviceID, deviceName: phone.hello.deviceName, model: phone.hello.model, key: phone.key))
        return phone
    }

    func announce(_ phone: FakePhone, port: UInt16, pairing: Bool = false, name: String = "Test iPhone") {
        transport.send(
            .services([
                DiscoveredService(
                    name: name, id: String(phone.hello.deviceID.prefix(8)), pairing: pairing, endpoint: .hostPort("127.0.0.1", port))
            ]))
    }

    func assertNoSecrets(_ secrets: [Data], file: StaticString = #filePath, line: UInt = #line) {
        let text = out.lines
        for s in secrets {
            for form in [Hex.encode(s), s.base64EncodedString(), Base64URL.encode(s)] {
                XCTAssertFalse(text.contains(form), "a key appeared in the output", file: file, line: line)
            }
        }
    }

    // MARK: -

    func testReadyComesFirst() async throws {
        _ = await companion()
        XCTAssertEqual(out.all.first, ["ev": "ready", "v": 1])
    }

    /// A phone renamed since pairing (iOS ADR-081) gives its new name in `hello_ok`: the Mac
    /// keeps it and lists the device under it at once, without pairing again.
    func testARenamedPhoneIsListedUnderItsNewName() async throws {
        let phone = try pairedPhone(port: 10)
        let store = PeerStore(directory: stateDir)
        try store.save(Peer(deviceID: phone.hello.deviceID, deviceName: "iPhone", model: "iPhone15,2", key: phone.key))
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        transport.send(.state(.ready))
        announce(phone, port: 10)
        try await out.wait("devices", count: 2)
        await send(c, ["cmd": "list", "device": .string(phone.hello.deviceID)])
        _ = try await out.wait("projects")
        XCTAssertEqual(try store.load().map(\.deviceName), ["Test iPhone"])
        XCTAssertEqual(try store.load().map(\.model), ["iPhone18,1"])
        XCTAssertEqual(try store.load().map(\.key), [phone.key], "only the name and model change")
        let listed = out.named("devices").last
        XCTAssertEqual(listed?["devices"], [
            ["id": .string(phone.hello.deviceID), "name": "Test iPhone", "model": "iPhone18,1", "role": "phone", "online": true, "pair_key": false]
        ])
    }

    func testBrowseReportsStateAndPairedDevicesOnline() async throws {
        let phone = try pairedPhone(port: 10)
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        XCTAssertEqual(transport.browses.get.count, 1)
        transport.send(.state(.ready))
        try await out.wait("state")
        XCTAssertEqual(out.named("state").last, ["ev": "state", "browse": "ready"])

        let listed = try await out.wait("devices")
        XCTAssertEqual(
            listed["devices"], [["id": .string(phone.hello.deviceID), "name": "Test iPhone", "model": "iPhone18,1", "role": "phone", "online": false, "pair_key": false]],
            "paired devices are listed as soon as browsing starts, before any is found (Handoff, ADR-081)")

        announce(phone, port: 10)
        let devices = try await out.wait("devices", count: 2)
        XCTAssertEqual(
            devices,
            [
                "ev": "devices",
                "devices": [["id": .string(phone.hello.deviceID), "name": "Test iPhone", "model": "iPhone18,1", "role": "phone", "online": true, "pair_key": false]],
            ])
        transport.send(.services([]))
        let gone = try await out.wait("devices", count: 3)
        XCTAssertEqual(gone["devices"], [["id": .string(phone.hello.deviceID), "name": "Test iPhone", "model": "iPhone18,1", "role": "phone", "online": false, "pair_key": false]])

        await send(c, ["cmd": "browse_start"])
        XCTAssertEqual(transport.browses.get.count, 1, "a second browse_start reuses the browser")
        await c.shutdown()
        XCTAssertTrue(transport.browses.get[0].stopped.get)
    }

    func testBrowseDeniedAndFailed() async throws {
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        transport.send(.state(.denied))
        try await out.wait("state")
        transport.send(.state(.failed("boom")))
        try await out.wait("state", count: 2)
        XCTAssertEqual(out.named("state"), [["ev": "state", "browse": "denied"], ["ev": "state", "browse": "failed"]])
        try await out.wait("devices", count: 2)
        XCTAssertEqual(out.named("devices").last, ["ev": "devices", "devices": []], "denied still lists paired devices (none here)")
    }

    func testIdentityIsMadeOnceAndNeverCarriesTheKey() throws {
        let line = LocalDevice.identityLine(stateDir: stateDir, name: "Ada’s Mac")
        XCTAssertEqual(line["ok"], true)
        XCTAssertEqual(line["device_name"], "Ada’s Mac")
        let id = try XCTUnwrap(line["device_id"]?.string)
        XCTAssertTrue(Hex.isLowerHex(id, count: 32))
        XCTAssertTrue(id.hasPrefix(try LocalDevice.macID(stateDir: stateDir)))
        XCTAssertEqual(LocalDevice.identityLine(stateDir: stateDir, name: "Ada’s Mac")["device_id"]?.string, id, "made once")
        XCTAssertEqual(try LocalDevice.deviceID(stateDir: stateDir), id, "the id the link uses")
        XCTAssertEqual(line, ["ok": true, "device_id": .string(id), "device_name": "Ada’s Mac"], "nothing else, never the key")
    }

    /// ADR-094: the folder with this Mac's keys is left out of Time Machine and other backups,
    /// whether the link made it, an older build made it, or only `identity` ran.
    func testStateFolderIsLeftOutOfBackups() async throws {
        func excluded(_ dir: URL) throws -> Bool? {
            try URL(fileURLWithPath: dir.path).resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup
        }
        _ = await companion()
        XCTAssertEqual(try excluded(stateDir), true, "made by the link")
        let mode = try FileManager.default.attributesOfItem(atPath: stateDir.path)[.posixPermissions] as? Int
        XCTAssertEqual(mode, 0o700)

        let older = dir.appendingPathComponent("older")
        try FileManager.default.createDirectory(at: older, withIntermediateDirectories: true)
        XCTAssertNotEqual(try excluded(older), true, "an older build's folder starts without the flag")
        _ = LinkCompanion(configuration: .init(stateDir: older, cacheDir: cacheDir), transport: transport, emit: out.emit)
        XCTAssertEqual(try excluded(older), true, "set on next launch")

        let identityOnly = dir.appendingPathComponent("identity")
        XCTAssertEqual(LocalDevice.identityLine(stateDir: identityOnly, name: "Mac")["ok"], true)
        XCTAssertEqual(try excluded(identityOnly), true, "made by `identity`")
    }

    func testEndpointModeNeverBrowses() async throws {
        let phone = FakePhone()
        transport.phones.mutate { $0[20] = phone }
        let c = await companion(endpoint: 20, key: phone.key)
        await send(c, ["cmd": "browse_start"])
        let devices = try await out.wait("devices")
        XCTAssertEqual(transport.browses.get.count, 0)
        XCTAssertEqual(out.named("state"), [["ev": "state", "browse": "ready"]])
        XCTAssertEqual(devices["devices"], [["id": .string(phone.hello.deviceID), "name": "Test iPhone", "model": "iPhone18,1", "role": "phone", "online": true]])
        await send(c, ["cmd": "pair_begin", "mac_name": "Studio"])
        try await out.wait("pair_code")
        await send(c, ["cmd": "pair_cancel"])
        XCTAssertEqual(transport.browses.get.count, 0, "pairing in endpoint mode does not browse either")
    }

    func testListWritesPostersAndPassesProjectsThrough() async throws {
        let phone = try pairedPhone(port: 11)
        let jpeg = Data([0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3])
        phone.projects = [T.summary("p1", poster: jpeg), T.summary("p2")]
        phone.posters = ["p1": jpeg]
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        announce(phone, port: 11)
        try await out.wait("devices")

        await send(c, ["cmd": "list", "device": .string(phone.hello.deviceID)])
        let ev = try await out.wait("projects")
        XCTAssertEqual(ev["device"]?.string, phone.hello.deviceID)
        XCTAssertNil(ev["error"])
        XCTAssertEqual(ev["projects"], try JSONValue.from(phone.projects))
        let posterDir = try XCTUnwrap(ev["poster_dir"]?.string)
        XCTAssertEqual(posterDir, cacheDir.appendingPathComponent("posters/\(phone.hello.deviceID)").path)
        XCTAssertEqual(try Data(contentsOf: URL(fileURLWithPath: posterDir).appendingPathComponent("p1.jpg")), jpeg)
        XCTAssertFalse(FileManager.default.fileExists(atPath: URL(fileURLWithPath: posterDir).appendingPathComponent("p2.jpg").path))
        XCTAssertEqual(phone.closeReasons.get, [.done])
    }

    func testAListIsAskedForAgainUntilEveryProjectIsHashed() async throws {
        let phone = try pairedPhone(port: 10)
        let hashed = T.summary("p1")
        var waiting = hashed
        waiting.rev = nil
        phone.projects = [waiting]
        let c = await companion { $0.relistAfter = [.milliseconds(50), .milliseconds(50), .milliseconds(50), .milliseconds(50)] }
        await send(c, ["cmd": "browse_start"])
        announce(phone, port: 10)
        try await out.wait("devices")
        await send(c, ["cmd": "list", "device": .string(phone.hello.deviceID)])
        _ = try await out.wait("projects")
        while phone.connects.get < 3 { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertEqual(out.named("projects").count, 1, "the same list again is no news")
        phone.projects = [hashed]
        let second = try await out.wait("projects", count: 2)
        XCTAssertEqual(second["projects"], try JSONValue.from([hashed]))
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(out.named("projects").count, 2)

        phone.projects = [waiting]
        await send(c, ["cmd": "list", "device": .string(phone.hello.deviceID)])
        _ = try await out.wait("projects", count: 3)
        transport.phones.mutate { $0 = [:] }
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(out.named("projects").count, 3)
        await c.shutdown()
    }

    func testAClosedCaptureLinkDoesNotSpeakForTheNextOne() async throws {
        let phone = try pairedPhone(port: 10)
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        announce(phone, port: 10)
        try await out.wait("devices")
        let release = Locked(false)
        transport.beforeConnect.mutate {
            $0 = { earlier in
                while earlier == 0, !release.get { try? await Task.sleep(for: .milliseconds(5)) }
            }
        }
        let device = JSONValue.string(phone.hello.deviceID)
        await send(c, ["cmd": "cap_open", "device": device])
        try await Task.sleep(for: .milliseconds(50))
        await send(c, ["cmd": "cap_close", "device": device])
        await send(c, ["cmd": "cap_open", "device": device])
        let deadline = ContinuousClock.now + .seconds(5)
        while out.named("cap_state").last?["connected"] != true, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(5)) }
        release.mutate { $0 = true }
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(out.named("cap_state").last?["connected"], true, out.lines)
        await c.shutdown()
    }

    func testListFailures() async throws {
        let phone = try pairedPhone(port: 12)
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        await send(c, ["cmd": "list", "device": .string(phone.hello.deviceID)])
        var ev = try await out.wait("projects")
        XCTAssertEqual(ev["error"]?["code"], "offline")
        XCTAssertEqual(ev["projects"], [])

        await send(c, ["cmd": "list", "device": "ffff0000"])
        ev = try await out.wait("projects", count: 2)
        XCTAssertEqual(ev["error"]?["code"], "unknown_device")
    }

    func testPullReportsThrottledProgressThenDone() async throws {
        let phone = try pairedPhone(port: 13)
        phone.files = ["p1": ["tracks/screen.mp4": Data(repeating: 1, count: 5000), "project.json": Data("{}".utf8)]]
        phone.progressSteps = 60
        phone.stepPause = .milliseconds(10)
        let c = await companion()
        await send(c, ["cmd": "browse_start"])
        announce(phone, port: 13)
        try await out.wait("devices")
        let dest = dir.appendingPathComponent("lib/.sc-incoming/p1.part")
        let started = ContinuousClock.now
        await send(c, ["cmd": "pull", "device": .string(phone.hello.deviceID), "project": "p1", "dest": .string(dest.path)])
        let done = try await out.wait("pull_done", timeout: .seconds(10))
        let elapsed = ContinuousClock.now - started
        XCTAssertEqual(done["project"], "p1")
        XCTAssertEqual(done["dest"]?.string, dest.path)
        XCTAssertEqual(done["rev"]?.string?.count, 64)
        XCTAssertEqual(phone.doneCalls.get, ["p1@\(done["rev"]!.string!)"])
        XCTAssertEqual(phone.closeReasons.get.last, .done)
        XCTAssertEqual(try Data(contentsOf: dest.appendingPathComponent("tracks/screen.mp4")), Data(repeating: 1, count: 5000))

        let progress = out.timed.filter { $0.value["ev"]?.string == "progress" }
        XCTAssertGreaterThanOrEqual(progress.count, 2)
        for (a, b) in zip(progress, progress.dropFirst()) {
            XCTAssertGreaterThanOrEqual(b.at - a.at, .milliseconds(250), "more than four progress events a second")
        }
        let seconds = Double(elapsed.components.seconds) + Double(elapsed.components.attoseconds) / 1e18
        XCTAssertLessThanOrEqual(Double(progress.count), seconds * 4 + 1)
        let first = progress[0].value
        XCTAssertEqual(first["project"], "p1")
        XCTAssertEqual(first["total_bytes"], 5002)
        XCTAssertNotNil(first["bps"]?.int)
        XCTAssertNotNil(first["done_bytes"]?.int)
    }

    func testPullFailuresMapToCodes() async throws {
        let phone = FakePhone()
        transport.phones.mutate { $0[14] = phone }
        phone.files = ["p1": ["project.json": Data("{}".utf8)]]
        let c = await companion(endpoint: 14, key: phone.key)
        let dest = dir.appendingPathComponent("p1.part").path

        let cases: [(any Error, String, Bool)] = [
            (LinkClientError.peerBye(.background), "background", true),
            (LinkClientError.remote(.notFound, "gone"), "not_found", false),
            (LinkClientError.remote(.notReady, "recording"), "not_ready", true),
            (LinkClientError.transport(.timeout), "io", true),
            (LinkClientError.insufficientSpace(needed: 10, available: 1), "no_space", true),
            (LinkClientError.protocolViolation("bad"), "bad_request", false),
        ]
        for (i, (error, code, resumable)) in cases.enumerated() {
            phone.pullError = error
            await send(c, ["cmd": "pull", "device": .string(phone.hello.deviceID), "project": "p1", "dest": .string(dest)])
            let ev = try await out.wait("pull_failed", count: i + 1)
            XCTAssertEqual(ev["code"]?.string, code, "\(error)")
            XCTAssertEqual(ev["resumable"], .bool(resumable), "\(error)")
            XCTAssertEqual(ev["project"], "p1")
            XCTAssertNotNil(ev["message"]?.string)
        }
        XCTAssertEqual(phone.doneCalls.get, [])

        await send(c, ["cmd": "pull", "device": "x", "project": "p1", "dest": "relative/p1.part"])
        let bad = try await out.wait("pull_failed", count: cases.count + 1)
        XCTAssertEqual(bad["code"], "bad_request")
    }

    func testWrongKeyAndUnknownDevice() async throws {
        let phone = FakePhone()
        transport.phones.mutate { $0[15] = phone }
        let c = await companion(endpoint: 15, key: Data(repeating: 9, count: 32))
        await send(c, ["cmd": "pull", "device": .string(phone.hello.deviceID), "project": "p1", "dest": .string(dir.path + "/p1.part")])
        let ev = try await out.wait("pull_failed")
        XCTAssertEqual(ev["code"], "offline")

        let bonjour = await companion()
        await send(bonjour, ["cmd": "pull", "device": "0000aaaa", "project": "p1", "dest": .string(dir.path + "/p1.part")])
        let unknown = try await out.wait("pull_failed", count: 2)
        XCTAssertEqual(unknown["code"], "unknown_device")
        XCTAssertEqual(unknown["resumable"], false)
    }

    func testCancelStopsTheRunningPullAndASecondPullIsBusy() async throws {
        let phone = FakePhone()
        phone.files = ["p1": ["project.json": Data("{}".utf8)]]
        phone.holdPull = true
        transport.phones.mutate { $0[16] = phone }
        let c = await companion(endpoint: 16, key: phone.key)
        let dest = dir.appendingPathComponent("p1.part").path
        await send(c, ["cmd": "pull", "device": .string(phone.hello.deviceID), "project": "p1", "dest": .string(dest)])
        try await out.wait("progress")
        await send(c, ["cmd": "pull", "device": .string(phone.hello.deviceID), "project": "p2", "dest": .string(dest)])
        let busy = try await out.wait("pull_failed")
        XCTAssertEqual(busy["code"], "busy")
        XCTAssertEqual(busy["project"], "p2")

        await send(c, ["cmd": "cancel"])
        let canceled = try await out.wait("pull_failed", count: 2)
        XCTAssertEqual(canceled["code"], "canceled")
        XCTAssertEqual(canceled["project"], "p1")
        XCTAssertEqual(canceled["resumable"], true)
        XCTAssertEqual(phone.closeReasons.get.first, .user)

        phone.holdPull = false
        await send(c, ["cmd": "pull", "device": .string(phone.hello.deviceID), "project": "p1", "dest": .string(dest)])
        try await out.wait("pull_done")
    }

    func testExportsPullExportAndPushThroughTheTransport() async throws {
        let phone = FakePhone()
        transport.phones.mutate { $0[18] = phone }
        phone.exports = [ExportSummary(id: "Demo.mp4", name: "Demo.mp4", bytes: 3, createdAt: "2026-12-03T09:00:00Z", kind: .video)]
        phone.exportFiles = ["Demo.mp4": Data([1, 2, 3])]
        let c = await companion(endpoint: 18, key: phone.key)
        let device = JSONValue.string(phone.hello.deviceID)

        await send(c, ["cmd": "exports", "device": device])
        let listed = try await out.wait("exports")
        XCTAssertEqual(listed, ["ev": "exports", "device": device, "exports": try JSONValue.from(phone.exports)])

        let folder = dir.appendingPathComponent("Exports")
        await send(c, ["cmd": "pull_export", "device": device, "export": "Demo.mp4", "dest": .string(folder.path)])
        let done = try await out.wait("pull_done")
        XCTAssertEqual(
            done, ["ev": "pull_done", "export": "Demo.mp4", "dest": .string(folder.path), "path": .string(folder.appendingPathComponent("Demo.mp4").path)])
        XCTAssertEqual(out.named("progress").first?["export"], "Demo.mp4")

        await send(c, ["cmd": "push", "device": device, "path": "/tmp/x/Take.sc", "kind": "project"])
        let pushed = try await out.wait("push_done")
        XCTAssertEqual(pushed, ["ev": "push_done", "device": device, "path": "/tmp/x/Take.sc", "name": "Take.sc", "already": false])
        XCTAssertEqual(phone.pushes.get, ["project:/tmp/x/Take.sc"])
        XCTAssertEqual(out.named("progress").last?["push"], "/tmp/x/Take.sc")
        XCTAssertEqual(phone.closeReasons.get, [.done, .done, .done])
    }

    func testExportAndPushFailures() async throws {
        let phone = FakePhone()
        transport.phones.mutate { $0[19] = phone }
        let c = await companion(endpoint: 19, key: phone.key)
        let device = JSONValue.string(phone.hello.deviceID)

        await send(c, ["cmd": "pull_export", "device": device, "export": "Nope.mp4", "dest": .string(dir.path)])
        let missing = try await out.wait("pull_failed")
        XCTAssertEqual(missing["export"], "Nope.mp4")
        XCTAssertEqual(missing["code"], "not_found")
        XCTAssertEqual(missing["resumable"], false)
        XCTAssertNil(missing["project"])

        await send(c, ["cmd": "pull_export", "device": device, "export": "a.mp4", "dest": "relative"])
        let relative = try await out.wait("pull_failed", count: 2)
        XCTAssertEqual(relative["code"], "bad_request")

        await send(c, ["cmd": "push", "device": device, "path": "/tmp/a.mp4", "kind": "album"])
        let badKind = try await out.wait("push_failed")
        XCTAssertEqual(badKind["code"], "bad_request")
        XCTAssertEqual(badKind["path"], "/tmp/a.mp4")

        phone.pushError = LinkClientError.remote(.tooLarge, "full")
        await send(c, ["cmd": "push", "device": device, "path": "/tmp/a.mp4", "kind": "export"])
        let full = try await out.wait("push_failed", count: 2)
        XCTAssertEqual(full["code"], "too_large")
        XCTAssertEqual(full["device"], device)
        XCTAssertEqual(full["message"], "full")

        phone.pushError = LinkClientError.peerBye(.background)
        await send(c, ["cmd": "push", "device": device, "path": "/tmp/a.mp4", "kind": "export"])
        let background = try await out.wait("push_failed", count: 3)
        XCTAssertEqual(background["code"], "background")
        XCTAssertEqual(background["resumable"], true)

        let bonjour = await companion()
        await send(bonjour, ["cmd": "exports", "device": "ffff0000"])
        let ev = try await out.wait("exports")
        XCTAssertEqual(ev["exports"], [])
        XCTAssertEqual(ev["error"]?["code"], "unknown_device")
    }

    func testOneTransferAtATimeAcrossPullsExportsAndPushes() async throws {
        let phone = FakePhone()
        phone.files = ["p1": ["project.json": Data("{}".utf8)]]
        phone.holdPull = true
        transport.phones.mutate { $0[21] = phone }
        let c = await companion(endpoint: 21, key: phone.key)
        let device = JSONValue.string(phone.hello.deviceID)
        await send(c, ["cmd": "pull", "device": device, "project": "p1", "dest": .string(dir.appendingPathComponent("p1.part").path)])
        try await out.wait("progress")
        await send(c, ["cmd": "push", "device": device, "path": "/tmp/Take.sc", "kind": "project"])
        let busyPush = try await out.wait("push_failed")
        XCTAssertEqual(busyPush["code"], "busy")
        await send(c, ["cmd": "pull_export", "device": device, "export": "Demo.mp4", "dest": .string(dir.path)])
        let busyExport = try await out.wait("pull_failed")
        XCTAssertEqual(busyExport["code"], "busy")
        XCTAssertEqual(busyExport["export"], "Demo.mp4")
        await send(c, ["cmd": "cancel"])
        let canceled = try await out.wait("pull_failed", count: 2)
        XCTAssertEqual(canceled["project"], "p1")
        XCTAssertEqual(phone.pushes.get, [])
    }

    /// ADR-082: listing a device's projects and videos and copying from it at the same moment
    /// take one connection at a time, so a phone that serves one connection never says `busy`.
    func testListingsOfOneDeviceTakeTurnsAndACopyWaitsForThem() async throws {
        let phone = FakePhone()
        phone.projects = [T.summary("p1")]
        phone.exports = [ExportSummary(id: "Demo.mp4", name: "Demo.mp4", bytes: 3, createdAt: "2026-12-03T09:00:00Z", kind: .video)]
        phone.files = ["p1": ["project.json": Data("{}".utf8)]]
        phone.listPause = .milliseconds(150)
        transport.phones.mutate { $0[22] = phone }
        let c = await companion(endpoint: 22, key: phone.key)
        let device = JSONValue.string(phone.hello.deviceID)

        await send(c, ["cmd": "list", "device": device])
        await send(c, ["cmd": "exports", "device": device])
        try await Task.sleep(for: .milliseconds(50))
        await send(c, ["cmd": "pull", "device": device, "project": "p1", "dest": .string(dir.appendingPathComponent("p1.part").path)])
        let projects = try await out.wait("projects")
        let exports = try await out.wait("exports")
        XCTAssertNil(projects["error"])
        XCTAssertNil(exports["error"])
        try await out.wait("pull_done")
        XCTAssertEqual(phone.mostOpen.get, 1, "one connection at a time")
        XCTAssertEqual(phone.connects.get, 3)
    }

    /// ADR-082: the Mac does not fall asleep in the middle of a copy.
    func testTheMacStaysAwakeWhileACopyRuns() async throws {
        let phone = FakePhone()
        phone.files = ["p1": ["project.json": Data("{}".utf8)]]
        phone.holdPull = true
        transport.phones.mutate { $0[23] = phone }
        let awake = Locked(0)
        let reasons = Locked<[String]>([])
        let c = await companion(endpoint: 23, key: phone.key) { config in
            config.keepAwake = { reason in
                reasons.mutate { $0.append(reason) }
                awake.mutate { $0 += 1 }
                return { awake.mutate { $0 -= 1 } }
            }
        }
        let device = JSONValue.string(phone.hello.deviceID)
        func settled(_ want: Int) async throws {
            let deadline = ContinuousClock.now + .seconds(2)
            while awake.get != want, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(5)) }
            XCTAssertEqual(awake.get, want)
        }

        await send(c, ["cmd": "pull", "device": device, "project": "p1", "dest": .string(dir.appendingPathComponent("p1.part").path)])
        try await out.wait("progress")
        XCTAssertEqual(awake.get, 1, "held while the pull runs")
        await send(c, ["cmd": "cancel"])
        try await out.wait("pull_failed")
        try await settled(0)

        await send(c, ["cmd": "push", "device": device, "path": "/tmp/x/Take.sc", "kind": "project"])
        try await out.wait("push_done")
        try await settled(0)
        XCTAssertEqual(reasons.get.count, 2, "one hold per copy")
    }

    func testForgetRemovesThePeer() async throws {
        let phone = try pairedPhone(port: 17)
        let c = await companion()
        await send(c, ["cmd": "forget", "device": .string(phone.hello.deviceID)])
        let ev = try await out.wait("devices")
        XCTAssertEqual(ev["devices"], [])
        XCTAssertEqual(try PeerStore(directory: stateDir).load(), [])
    }

    func testPairingShowsATypedCodeAndSavesThePhone() async throws {
        let phone = FakePhone(deviceID: "5eed5eed00000000000000000000abcd", name: "New iPhone", key: Data((0..<32).map { UInt8($0) }))
        let shown = Locked<PairingCode?>(nil)
        let c = await companion { $0.pairRetry = .milliseconds(20) }
        await send(c, ["cmd": "pair_begin", "mac_name": "Gavin's MacBook"])
        let qr = try await out.wait("pair_code")
        XCTAssertEqual(qr["expires_s"], 120)
        XCTAssertNil(qr["rows"], "no QR code (owner, 2026-12-03)")
        XCTAssertEqual(transport.browses.get.count, 1, "pairing browses for pair=1 services")

        let text = try XCTUnwrap(qr["code"]?.string)
        XCTAssertNotNil(text.wholeMatch(of: /[0-9A-HJKMNP-TV-Z]{5}-[0-9A-HJKMNP-TV-Z]{5}/))
        let code = try PairingCode.parse(text)
        let file = try PairingCode.parse(try XCTUnwrap(qr["text"]?.string))
        XCTAssertEqual(file.secret, code.secret, "a .scpair file holds the same code")
        XCTAssertEqual(file.macName, "Gavin's MacBook")
        XCTAssertEqual(qr["name"], "Gavin's MacBook")
        let macID = try String(contentsOf: stateDir.appendingPathComponent("mac_id"), encoding: .utf8)

        // Another phone in pairing mode that did not scan this code is refused once and not retried.
        let stranger = FakePhone(deviceID: "dddd0000000000000000000000000000")
        let nobody: @Sendable () -> PairingCode? = { nil }
        transport.pairing.mutate { $0[31] = (stranger, nobody) }
        transport.send(
            .services([DiscoveredService(name: "Stranger", id: "dddd0000", pairing: true, endpoint: .hostPort("127.0.0.1", 31))]))
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(transport.pairAttempts.get, [31])

        shown.mutate { $0 = code }
        let scanned: @Sendable () -> PairingCode? = { shown.get }
        transport.pairing.mutate { $0[30] = (phone, scanned) }
        transport.send(
            .services([
                DiscoveredService(name: "Stranger", id: "dddd0000", pairing: true, endpoint: .hostPort("127.0.0.1", 31)),
                DiscoveredService(name: "New iPhone", id: "5eed5eed", pairing: true, endpoint: .hostPort("127.0.0.1", 30)),
            ]))
        let paired = try await out.wait("paired")
        XCTAssertEqual(paired, ["ev": "paired", "device": "5eed5eed00000000000000000000abcd", "both_ways": true])
        XCTAssertEqual(try PeerStore(directory: stateDir).load().map(\.key), [phone.key])
        var afterPairing: JSONValue?
        for _ in 0..<200 where afterPairing == nil {
            afterPairing = out.all.drop { $0["ev"]?.string != "paired" }.first { $0["ev"]?.string == "devices" }
            if afterPairing == nil { try await Task.sleep(for: .milliseconds(5)) }
        }
        XCTAssertEqual(
            afterPairing?["devices"], [["id": "5eed5eed00000000000000000000abcd", "name": "New iPhone", "model": "iPhone18,1", "role": "phone", "online": false, "pair_key": false]])
        XCTAssertEqual(out.named("pair_failed"), [])
        assertNoSecrets([phone.key, code.secret])

        // ADR-076: the QR carries the typed code shown beside it, and the Mac hands over its own
        // key so the phone can connect back; neither the key nor peers.json reaches an event.
        XCTAssertEqual(code.form, .typed)
        let ownKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        XCTAssertEqual(ownKey.count, 32)
        let offer = try XCTUnwrap(transport.pairOffers.get.last)
        XCTAssertEqual(offer.key, ownKey)
        XCTAssertEqual(offer.identity?.role, "mac")
        XCTAssertEqual(offer.identity?.deviceName, "Gavin's MacBook")
        XCTAssertEqual(offer.identity.map { String($0.deviceID.prefix(8)) }, macID)
        assertNoSecrets([ownKey])

        // A new code next time.
        await send(c, ["cmd": "pair_begin", "mac_name": "Gavin's MacBook"])
        let again = try await out.wait("pair_code", count: 2)
        let code2 = try PairingCode.parse(try XCTUnwrap(again["code"]?.string))
        XCTAssertNotEqual(code2.secret, code.secret, "every pairing gets a new code")
        await send(c, ["cmd": "pair_cancel"])
        let canceled = try await out.wait("pair_failed")
        XCTAssertEqual(canceled, ["ev": "pair_failed", "code": "canceled"])
    }

    func testPairingExpires() async throws {
        let c = await companion {
            $0.pairLifetime = .milliseconds(200)
            $0.pairRetry = .milliseconds(20)
        }
        await send(c, ["cmd": "pair_begin", "mac_name": "Mac"])
        let qr = try await out.wait("pair_code")
        XCTAssertEqual(qr["expires_s"], 0)
        let failed = try await out.wait("pair_failed", timeout: .seconds(3))
        XCTAssertEqual(failed, ["ev": "pair_failed", "code": "expired"])
        await send(c, ["cmd": "pair_cancel"])
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(out.named("pair_failed").count, 1, "nothing to cancel once expired")
    }

    func testBadLinesAreSkipped() async throws {
        let c = await companion()
        await c.handle(line: Data("not json".utf8))
        await c.handle(line: Data("[1,2]".utf8))
        await send(c, ["cmd": "no_such_command"])
        await send(c, ["cmd": "list"])
        await send(c, ["nocmd": 1])
        await send(c, ["cmd": "forget", "device": "nobody"])
        let ev = try await out.wait("devices")
        XCTAssertEqual(ev["devices"], [])
        XCTAssertEqual(out.all.count, 2, "only ready and devices:\n\(out.lines)")
    }

    func testSafeNames() {
        XCTAssertEqual(LinkCompanion.safeName("a1b2-c3_d4"), "a1b2-c3_d4")
        XCTAssertNil(LinkCompanion.safeName("../x"))
        XCTAssertNil(LinkCompanion.safeName("a/b"))
        XCTAssertNil(LinkCompanion.safeName(""))
        XCTAssertNil(LinkCompanion.safeName("é"))
    }
}
