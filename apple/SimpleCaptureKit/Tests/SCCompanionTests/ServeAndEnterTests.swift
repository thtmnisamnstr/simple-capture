import CoreGraphics
import Foundation
import ImageIO
import SCLink
import SCLinkProtocol
import XCTest

@testable import SCCompanion

/// ADR-076 through the companion with the real transport, on 127.0.0.1 only (loopback mode:
/// no Bonjour): the Mac serves its Library and videos and takes pushes, and pairs by a code
/// someone typed so both sides can reach each other.
final class ServeAndEnterTests: XCTestCase {
    static let phone = DeviceInfo(
        deviceID: "0123abcd00000000000000000000beef", deviceName: "Ada’s iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")
    static let phoneKey = Data((0..<32).map { UInt8(($0 * 11 + 3) & 0xff) })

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

    func companion(endpoint: UInt16? = nil, tweak: (inout LinkCompanion.Configuration) -> Void = { _ in }) async -> LinkCompanion {
        var config = LinkCompanion.Configuration(
            stateDir: stateDir, cacheDir: dir.appendingPathComponent("cache"), endpoint: endpoint.map { .hostPort("127.0.0.1", $0) })
        config.loopback = true
        tweak(&config)
        let c = LinkCompanion(configuration: config, transport: SystemLinkTransport(app: "sc-companion tests"), emit: out.emit)
        await c.start()
        return c
    }

    func send(_ c: LinkCompanion, _ v: JSONValue) async {
        await c.handle(line: v.line())
    }

    static func items(_ v: JSONValue?) -> [JSONValue] {
        if case .array(let a)? = v { return a }
        return []
    }

    /// The phone was paired before pair keys (ADR-076): it holds this Mac's link key, which the
    /// Mac then accepts (ADR-091).
    func pairedTheOldWay() throws {
        try PeerStore(directory: stateDir).save(
            Peer(deviceID: Self.phone.deviceID, deviceName: "Ada’s iPhone", model: "iPhone18,1", key: Self.phoneKey, role: "phone"))
    }

    static func bytes(_ n: Int, _ seed: UInt8) -> Data { Data((0..<n).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ Int(seed)) }) }

    static func png(width: Int, height: Int) throws -> Data {
        let ctx = try XCTUnwrap(
            CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.setFillColor(red: 0.1, green: 0.6, blue: 0.3, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try XCTUnwrap(ctx.makeImage())
        let data = NSMutableData()
        let dest = try XCTUnwrap(CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(dest, image, nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
        return data as Data
    }

    func macProject(in library: URL) throws -> Data {
        let project = library.appendingPathComponent("2026-12-03 10.00.00 Mac take.sc")
        try FileManager.default.createDirectory(at: project.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: project.appendingPathComponent("thumbs"), withIntermediateDirectories: true)
        let screen = Self.bytes(300_000, 7)
        try screen.write(to: project.appendingPathComponent("tracks/screen-000.mov"))
        try Self.png(width: 1200, height: 750).write(to: project.appendingPathComponent("thumbs/poster-v1.png"))
        try Data(
            """
            {"schema_version":1,"id":"mac1","created_at":"2026-12-03T10:00:00-08:00","app_version":"0.1.0","state":"finalized",\
            "title":"Mac take","recording":{"start_host_ns":1000,"stop_host_ns":3000001000}}
            """.utf8
        ).write(to: project.appendingPathComponent("project.json"))
        return screen
    }

    func testServingTheLibraryAndItsVideosAndTakingPushes() async throws {
        let library = dir.appendingPathComponent("Library")
        let screen = try macProject(in: library)
        let demo = Self.bytes(120_000, 9)
        try demo.write(to: library.appendingPathComponent("Demo.mp4"))
        let staging = library.appendingPathComponent(".sc-incoming/link-staging")
        try pairedTheOldWay()

        let c = await companion()
        await send(c, [
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(staging.path), "device_name": "Ada’s Mac",
        ])
        let serving = try await out.wait("serving", timeout: .seconds(10))
        XCTAssertEqual(serving["on"], true)
        let port = try XCTUnwrap(serving["port"]?.int)
        let macKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        let macID = try String(contentsOf: stateDir.appendingPathComponent("mac_id"), encoding: .utf8)

        let client = try await LinkClient.connect(
            to: .hostPort("127.0.0.1", UInt16(port)), key: macKey,
            options: LinkClient.Options(app: "simple-capture 0.1.0", connectTimeout: .seconds(5), identity: Self.phone))
        let hello = await client.peer
        XCTAssertEqual(hello.role, "mac")
        XCTAssertEqual(hello.deviceName, "Ada’s Mac")
        XCTAssertTrue(hello.deviceID.hasPrefix(macID))
        XCTAssertEqual(Set(hello.features), [LinkFeature.exports, LinkFeature.push, LinkFeature.sendBack])
        let connected = try await out.wait("peer")
        XCTAssertEqual(connected["state"], "connected")
        XCTAssertEqual(connected["name"], "Ada’s iPhone")
        XCTAssertEqual(connected["device"]?.string, Self.phone.deviceID)

        // A Library project, with the Mac's PNG poster sent as a JPEG at most 480 px wide.
        let projects = try await client.list()
        XCTAssertEqual(projects.map(\.id), ["mac1"])
        XCTAssertEqual(projects.first?.title, "Mac take")
        XCTAssertNotNil(projects.first?.poster)
        let posterFile = dir.appendingPathComponent("poster.jpg")
        try await client.get(project: "mac1", rev: "", path: LinkConstants.posterPath, to: posterFile, expectedSHA256: projects.first?.poster?.sha256)
        let poster = try Data(contentsOf: posterFile)
        XCTAssertEqual(Array(poster.prefix(2)), [0xFF, 0xD8])
        let props = try XCTUnwrap(
            CGImageSourceCopyPropertiesAtIndex(try XCTUnwrap(CGImageSourceCreateWithData(poster as CFData, nil)), 0, nil) as? [CFString: Any])
        XCTAssertEqual(props[kCGImagePropertyPixelWidth] as? Int, 480)

        let part = dir.appendingPathComponent("phone/.sc-incoming/mac1.part")
        let m = try await client.pull(project: "mac1", into: part)
        XCTAssertEqual(m.files.last?.path, "project.json")
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/screen-000.mov")), screen)
        XCTAssertFalse(FileManager.default.fileExists(atPath: part.appendingPathComponent("thumbs").path))

        // The videos in the Library folder, where exports land by default.
        let videos = try await client.exports().map(\.id)
        XCTAssertEqual(videos, ["Demo.mp4"])
        let fetched = try await client.pullExport(id: "Demo.mp4", to: dir.appendingPathComponent("phone-videos"))
        XCTAssertEqual(try Data(contentsOf: fetched), demo)

        // ADR-091: this Mac reports the bytes of what other devices copy from it, with their pace.
        let copied = out.named("serve_progress").filter { $0["id"] == "project:mac1" }
        XCTAssertEqual(copied.first?["dir"], "sending")
        XCTAssertEqual(copied.first?["kind"], "project")
        XCTAssertEqual(copied.first?["name"], "mac1")
        XCTAssertEqual(copied.first?["device_name"], "Ada’s iPhone")
        XCTAssertEqual(copied.last?["done_bytes"]?.int, m.totalBytes)
        XCTAssertEqual(copied.last?["total_bytes"]?.int, m.totalBytes)
        XCTAssertNotNil(copied.last?["bps"]?.int)
        let projectEnded = try await out.wait("serve_ended")
        XCTAssertEqual(projectEnded["id"], "project:mac1")
        XCTAssertEqual(projectEnded["completed"], true)
        let videoEnded = try await out.wait("serve_ended", count: 2)
        XCTAssertEqual(videoEnded["id"], "export:Demo.mp4")
        XCTAssertEqual(videoEnded["completed"], true)
        XCTAssertEqual(out.named("serve_progress").filter { $0["id"] == "export:Demo.mp4" }.last?["done_bytes"]?.int, Int64(demo.count))

        // A pushed video goes to the app, which answers received_done.
        let clip = dir.appendingPathComponent("Clip.mov")
        try Self.bytes(90_000, 4).write(to: clip)
        let pushing = Task { try await client.push(kind: .export, source: clip) }
        let received = try await out.wait("received", timeout: .seconds(10))
        XCTAssertEqual(received["kind"], "export")
        XCTAssertEqual(received["name"], "Clip.mov")
        XCTAssertEqual(received["device"]?.string, Self.phone.deviceID)
        XCTAssertEqual(received["device_name"], "Ada’s iPhone")
        let staged = URL(fileURLWithPath: try XCTUnwrap(received["staged"]?.string))
        XCTAssertTrue(staged.path.hasPrefix(staging.path))
        XCTAssertEqual(try Data(contentsOf: staged), try Data(contentsOf: clip))
        await send(c, ["cmd": "received_done", "id": try XCTUnwrap(received["id"]), "name": "Clip 2.mov", "already": false])
        let landed = try await pushing.value
        XCTAssertEqual(landed, LandResult(name: "Clip 2.mov", already: false))
        let receiving = out.named("serve_progress").filter { $0["dir"] == "receiving" }
        XCTAssertEqual(receiving.first?["kind"], "export")
        XCTAssertEqual(receiving.first?["name"], "Clip.mov")
        XCTAssertEqual(receiving.first?["device"]?.string, Self.phone.deviceID)
        XCTAssertEqual(receiving.last?["done_bytes"]?.int, 90_000)
        let pushEnded = try await out.wait("serve_ended", count: 3)
        XCTAssertEqual(pushEnded["id"], receiving.first?["id"])
        XCTAssertEqual(pushEnded["completed"], true)

        // A refusal from the app reaches the sender.
        let mine = dir.appendingPathComponent("Phone take.sc")
        try FileManager.default.createDirectory(at: mine, withIntermediateDirectories: true)
        try Data(#"{"id":"p2","title":"Phone take","state":"finalized"}"#.utf8).write(to: mine.appendingPathComponent("project.json"))
        let refused = Task { try await client.push(kind: .project, source: mine) }
        let second = try await out.wait("received", count: 2, timeout: .seconds(10))
        XCTAssertEqual(second["kind"], "project")
        XCTAssertNil(received["rev"])
        let mineRev = Rev.compute(try ProjectFiles.scan(mine, hashing: true).map(\.entry))
        XCTAssertEqual(second["rev"]?.string, mineRev, "the app need not hash what was just checked")
        await send(c, [
            "cmd": "received_done", "id": try XCTUnwrap(second["id"]), "code": "bad_request", "message": "This recording is missing files",
        ])
        do {
            _ = try await refused.value
            XCTFail("the app refused it")
        } catch LinkClientError.remote(let code, let message) {
            XCTAssertEqual(code, .badRequest)
            XCTAssertTrue(message.contains("missing files"), message)
        }

        // ADR-096: a project sent back names the original, and the app's answer goes to the sender.
        let back = Task { try await client.push(kind: .project, source: mine, replaces: "mac1") }
        let third = try await out.wait("received", count: 3, timeout: .seconds(10))
        XCTAssertNil(second["replaces"])
        XCTAssertEqual(third["replaces"], "mac1")
        XCTAssertEqual(third["rev"]?.string, mineRev)
        await send(c, [
            "cmd": "received_done", "id": try XCTUnwrap(third["id"]), "code": "not_ready", "message": "It is open on this Mac.",
        ])
        do {
            _ = try await back.value
            XCTFail("the original is open")
        } catch let e as LinkClientError {
            XCTAssertEqual(e, .remote(.notReady, "It is open on this Mac."))
        }
        let retry = Task { try await client.push(kind: .project, source: mine, replaces: "mac1") }
        let fourth = try await out.wait("received", count: 4, timeout: .seconds(10))
        await send(c, [
            "cmd": "received_done", "id": try XCTUnwrap(fourth["id"]), "name": "Mac take.sc", "already": false, "replaced": true, "rev": "abc",
        ])
        let replaced = try await retry.value
        XCTAssertEqual(replaced, LandResult(name: "Mac take.sc", already: false, replaced: true, rev: "abc"))
        await client.close()
        let gone = try await out.wait("peer", count: 2)
        XCTAssertEqual(gone["state"], "disconnected")

        await send(c, ["cmd": "serve_stop"])
        let stopped = try await out.wait("serving", count: 2)
        XCTAssertEqual(stopped["on"], false)
        do {
            _ = try await LinkClient.connect(
                to: .hostPort("127.0.0.1", UInt16(port)), key: macKey, options: LinkClient.Options(app: "t", connectTimeout: .seconds(2)))
            XCTFail("nothing serves after serve_stop")
        } catch {}
        let text = out.lines
        for form in [Hex.encode(macKey), macKey.base64EncodedString(), Base64URL.encode(macKey)] {
            XCTAssertFalse(text.contains(form), "the Mac's key reached an event")
        }
    }

    /// A phone shows a code, the Mac's person types it in: one pairing, then the Mac reaches the
    /// phone with the phone's key and the phone reaches the Mac with the Mac's.
    /// ADR-082: two connections from one device at once are both served, the device hears one
    /// `peer connected` and one `peer disconnected`, and the Mac stays awake from the first
    /// connection until the last one closes.
    func testSeveralConnectionsAtOnceKeepTheMacAwakeUntilTheLastCloses() async throws {
        let library = dir.appendingPathComponent("Library")
        _ = try macProject(in: library)
        try pairedTheOldWay()
        let awake = Locked(0)
        let c = await companion { config in
            config.keepAwake = { _ in
                awake.mutate { $0 += 1 }
                return { awake.mutate { $0 -= 1 } }
            }
        }
        await send(c, [
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path), "device_name": "Ada’s Mac",
        ])
        let serving = try await out.wait("serving", timeout: .seconds(10))
        let port = try XCTUnwrap(serving["port"]?.int)
        let macKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        let options = LinkClient.Options(app: "simple-capture 0.1.0", connectTimeout: .seconds(5), identity: Self.phone, busyRetries: [])
        XCTAssertEqual(awake.get, 0)

        let first = try await LinkClient.connect(to: .hostPort("127.0.0.1", UInt16(port)), key: macKey, options: options)
        let second = try await LinkClient.connect(to: .hostPort("127.0.0.1", UInt16(port)), key: macKey, options: options)
        async let listed = first.list()
        async let videos = second.exports()
        let (projects, exports) = try await (listed, videos)
        XCTAssertEqual(projects.map(\.id), ["mac1"])
        XCTAssertEqual(exports.count, 0)
        XCTAssertEqual(awake.get, 1)

        await first.close()
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(out.named("peer").filter { $0["state"] == "disconnected" }.count, 0, "one device is still connected")
        XCTAssertEqual(awake.get, 1)
        await second.close()
        let gone = try await out.wait("peer", count: 3)
        XCTAssertEqual(gone["state"], "disconnected")
        XCTAssertEqual(awake.get, 0)
        XCTAssertEqual(out.named("peer").filter { $0["state"] == "connected" }.count, 2, "each connection says who it is")
        await c.shutdown()
    }

    /// A phone of an earlier build (no pair keys) pairs the ADR-076 way.
    func testEnteringACodePairsBothWaysAndEachSideReachesTheOther() async throws {
        let phoneRoot = dir.appendingPathComponent("phone")
        try FileManager.default.createDirectory(at: phoneRoot, withIntermediateDirectories: true)
        let phoneServer = LinkServer(
            provider: DirectoryProjectProvider(root: phoneRoot), device: Self.phone,
            configuration: .init(mode: .normal, linkKey: Self.phoneKey, port: 0, advertise: false, loopbackOnly: true))
        let phonePort = try await phoneServer.start()
        defer { Task { await phoneServer.stop() } }

        let c = await companion(endpoint: phonePort)
        let shown = try PairingCode.generate(shownBy: Self.phone.serviceID, name: Self.phone.deviceName)
        await send(c, ["cmd": "pair_enter", "code": .string(try XCTUnwrap(shown.typed).lowercased()), "mac_name": "Ada’s Mac"])
        let waiting = try await out.wait("pair_waiting", timeout: .seconds(10))
        XCTAssertEqual(waiting["expires_s"], 120)
        let pairPort = UInt16(try XCTUnwrap(waiting["port"]?.int))

        let options = LinkClient.Options(app: "simple-capture 0.1.0", connectTimeout: .seconds(5), usesPairKeys: false)
        let mac = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", pairPort), code: shown, ownIdentity: Self.phone, ownKey: Self.phoneKey, options: options
        ) { _ in }
        XCTAssertTrue(mac.bothWays)
        XCTAssertEqual(mac.role, "mac")
        XCTAssertEqual(mac.deviceName, "Ada’s Mac")
        XCTAssertEqual(mac.key, try Data(contentsOf: stateDir.appendingPathComponent("link_key")))
        let paired = try await out.wait("paired", timeout: .seconds(10))
        XCTAssertEqual(paired, ["ev": "paired", "device": .string(Self.phone.deviceID), "both_ways": true])
        let saved = try PeerStore(directory: stateDir).load()
        XCTAssertEqual(saved, [Peer(deviceID: Self.phone.deviceID, deviceName: "Ada’s iPhone", model: "iPhone18,1", key: Self.phoneKey, role: "phone")])

        // The Mac reaches the phone with the key it was handed (SC_LINK_ENDPOINT without a key
        // uses the saved one).
        await send(c, ["cmd": "list", "device": .string(Self.phone.deviceID)])
        let listed = try await out.wait("projects", timeout: .seconds(10))
        XCTAssertNil(listed["error"], out.lines)

        // The phone reaches the Mac with the key it was handed.
        let library = dir.appendingPathComponent("Library")
        _ = try macProject(in: library)
        await send(c, [
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path),
        ])
        let serving = try await out.wait("serving", timeout: .seconds(10))
        let toMac = try await LinkClient.connect(
            to: .hostPort("127.0.0.1", UInt16(try XCTUnwrap(serving["port"]?.int))), key: mac.key, options: options)
        let macList = try await toMac.list().map(\.id)
        XCTAssertEqual(macList, ["mac1"])
        await toMac.close()
        await send(c, ["cmd": "serve_stop"])
        await c.shutdown()
        let text = out.lines
        for k in [Self.phoneKey, mac.key] {
            XCTAssertFalse(text.contains(Hex.encode(k)) || text.contains(k.base64EncodedString()), "a key reached an event")
        }
    }

    /// ADR-091: a phone of this build pairs with a key for the pair alone; each side reaches the
    /// other with it and not with a link key, and forgetting the phone on the Mac ends its
    /// connection and refuses the next.
    func testEnteringACodeWithAPhoneOfThisBuildMakesAPairKeyAndForgettingRevokesIt() async throws {
        let phoneRoot = dir.appendingPathComponent("phone")
        try FileManager.default.createDirectory(at: phoneRoot, withIntermediateDirectories: true)
        let phoneServer = LinkServer(
            provider: DirectoryProjectProvider(root: phoneRoot), device: Self.phone,
            configuration: .init(mode: .normal, linkKey: Self.phoneKey, port: 0, advertise: false, loopbackOnly: true))
        let phonePort = try await phoneServer.start()
        defer { Task { await phoneServer.stop() } }

        let c = await companion(endpoint: phonePort)
        let shown = try PairingCode.generate(shownBy: Self.phone.serviceID, name: Self.phone.deviceName)
        await send(c, ["cmd": "pair_enter", "code": .string(try XCTUnwrap(shown.typed)), "mac_name": "Ada’s Mac"])
        let waiting = try await out.wait("pair_waiting", timeout: .seconds(10))
        let pairPort = UInt16(try XCTUnwrap(waiting["port"]?.int))
        let options = LinkClient.Options(
            app: "simple-capture 0.1.0", connectTimeout: .seconds(5), identity: Self.phone, busyRetries: [], usesPairKeys: true)
        let mac = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", pairPort), code: shown, ownIdentity: Self.phone, ownKey: Self.phoneKey, options: options
        ) { _ in }
        let keyID = try XCTUnwrap(mac.keyID)
        let macKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        XCTAssertNotEqual(mac.key, macKey, "the Mac's link key never crossed")
        _ = try await out.wait("paired", timeout: .seconds(10))
        let saved = try PeerStore(directory: stateDir).load()
        XCTAssertEqual(saved.map(\.keyID), [keyID])
        let listedDevices = try await out.wait("devices", timeout: .seconds(10))
        XCTAssertEqual(Self.items(listedDevices["devices"]).last?["pair_key"], true, "the sheet need not warn about this one")
        XCTAssertEqual(saved.first?.key, mac.key)

        // The Mac reaches the phone with the pair key, the phone taking only that.
        let pairKey = LinkPairKey(id: keyID, secret: mac.key, deviceID: mac.deviceID)
        try await phoneServer.setKeys(pairKeys: [pairKey], acceptsLinkKey: false)
        await send(c, ["cmd": "list", "device": .string(Self.phone.deviceID)])
        let listed = try await out.wait("projects", timeout: .seconds(10))
        XCTAssertNil(listed["error"], out.lines)

        // The phone reaches the Mac with it, and not with the Mac's link key.
        let library = dir.appendingPathComponent("Library")
        _ = try macProject(in: library)
        await send(c, [
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path),
        ])
        let serving = try await out.wait("serving", timeout: .seconds(10))
        let macPort = UInt16(try XCTUnwrap(serving["port"]?.int))
        let toMac = try await LinkClient.connect(to: .hostPort("127.0.0.1", macPort), credential: .pairKey(pairKey), options: options)
        let macList = try await toMac.list().map(\.id)
        XCTAssertEqual(macList, ["mac1"])
        do {
            _ = try await LinkClient.connect(to: .hostPort("127.0.0.1", macPort), key: macKey, options: options)
            XCTFail("no device paired the old way, so the Mac takes no link key")
        } catch LinkClientError.transport(.connectFailed) {}

        // Forget: the open connection ends and the next is refused; the link key stays (no device
        // used it).
        await send(c, ["cmd": "forget", "device": .string(Self.phone.deviceID)])
        try await out.wait("devices", count: 2, timeout: .seconds(10))
        do {
            _ = try await toMac.list()
            XCTFail("the forgotten phone's connection is closed")
        } catch {}
        do {
            _ = try await LinkClient.connect(to: .hostPort("127.0.0.1", macPort), credential: .pairKey(pairKey), options: options)
            XCTFail("the forgotten phone cannot connect again")
        } catch LinkClientError.transport(.connectFailed) {}
        XCTAssertEqual(try Data(contentsOf: stateDir.appendingPathComponent("link_key")), macKey)
        await send(c, ["cmd": "serve_stop"])
        await c.shutdown()
        let text = out.lines
        for k in [Self.phoneKey, mac.key, macKey] {
            XCTAssertFalse(text.contains(Hex.encode(k)) || text.contains(k.base64EncodedString()), "a key reached an event")
        }
    }

    /// ADR-091 migration: a device paired the old way keeps the link key; once the last one is
    /// forgotten the Mac stops taking that key and makes a new one, while pair keys go on.
    func testForgettingTheLastOldWayDeviceRetiresTheLinkKey() async throws {
        let library = dir.appendingPathComponent("Library")
        _ = try macProject(in: library)
        try pairedTheOldWay()
        let ipadKey = LinkPairKey(id: "0011223344556677", secret: Data(repeating: 5, count: 32), deviceID: "fedcba9800000000000000000000cafe")
        try PeerStore(directory: stateDir).save(
            Peer(deviceID: ipadKey.deviceID, deviceName: "Ada’s iPad", model: "iPad16,3", key: ipadKey.secret, role: "phone", keyID: ipadKey.id))
        let c = await companion()
        await send(c, [
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path), "device_name": "Ada’s Mac",
        ])
        let serving = try await out.wait("serving", timeout: .seconds(10))
        let port = UInt16(try XCTUnwrap(serving["port"]?.int))
        let macKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        let macID = try String(contentsOf: stateDir.appendingPathComponent("device_id"), encoding: .utf8)
        let options = LinkClient.Options(app: "simple-capture 0.1.0", connectTimeout: .seconds(5), identity: Self.phone, busyRetries: [])
        let ipad = LinkPairKey(id: ipadKey.id, secret: ipadKey.secret, deviceID: macID)

        let old = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: macKey, options: options)
        _ = try await old.list()
        var asIPad = options
        asIPad.identity = DeviceInfo(deviceID: ipadKey.deviceID, deviceName: "Ada’s iPad", model: "iPad16,3", app: "simple-capture 0.1.0")
        let new = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), credential: .pairKey(ipad), options: asIPad)
        _ = try await new.list()

        await send(c, ["cmd": "browse_start"])
        let before = try await out.wait("devices", timeout: .seconds(10))
        let flags = Self.items(before["devices"]).map { $0["pair_key"] }
        XCTAssertEqual(flags, [false, true], "the old-way phone is marked so the sheet can say Forget may not lock it out")
        await send(c, ["cmd": "forget", "device": .string(Self.phone.deviceID)])
        try await out.wait("devices", count: 2, timeout: .seconds(10))
        do {
            _ = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: macKey, options: options)
            XCTFail("the old link key is retired")
        } catch LinkClientError.transport(.connectFailed) {}
        XCTAssertNotEqual(try Data(contentsOf: stateDir.appendingPathComponent("link_key")), macKey, "a new link key for any later old-way pairing")
        let still = try await new.list().map(\.id)
        XCTAssertEqual(still, ["mac1"], "a pair key's connection stays")
        await new.close()
        await old.close()
        await send(c, ["cmd": "serve_stop"])
        await c.shutdown()
    }

    /// A paired device that connects to this Mac under a new name is listed under it; a pair-key
    /// device's name changes only through a connection that proved its key.
    func testADeviceConnectingUnderANewNameIsKeptUnderIt() async throws {
        let library = dir.appendingPathComponent("Library")
        _ = try macProject(in: library)
        let store = PeerStore(directory: stateDir)
        try store.save(Peer(deviceID: Self.phone.deviceID, deviceName: "iPhone", model: "iPhone15,2", key: Self.phoneKey, role: "phone"))
        let ipadID = "fedcba9800000000000000000000cafe"
        try store.save(
            Peer(deviceID: ipadID, deviceName: "iPad", model: "iPad16,3", key: Data(repeating: 5, count: 32), role: "phone", keyID: "0011223344556677"))
        let c = await companion()
        await send(c, [
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path), "device_name": "Ada’s Mac",
        ])
        let serving = try await out.wait("serving", timeout: .seconds(10))
        let port = UInt16(try XCTUnwrap(serving["port"]?.int))
        let macKey = try Data(contentsOf: stateDir.appendingPathComponent("link_key"))
        let options = LinkClient.Options(app: "simple-capture 0.2.0", connectTimeout: .seconds(5), identity: Self.phone, busyRetries: [])
        let client = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: macKey, options: options)
        _ = try await out.wait("devices", timeout: .seconds(10))
        let names = try store.load().map(\.deviceName)
        XCTAssertEqual(names, ["Ada’s iPhone", "iPad"])
        XCTAssertEqual(try store.load().first?.model, "iPhone18,1")
        await client.close()

        // The old-way phone claims to be the iPad, which has a pair key: refused, and the iPad
        // keeps its name.
        var posing = options
        posing.identity = DeviceInfo(deviceID: ipadID, deviceName: "Not an iPad", model: "iPad16,3", app: "x")
        do {
            let liar = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: macKey, options: posing)
            await liar.close()
            XCTFail("welcomed as the iPad")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .badRequest)
        }
        XCTAssertEqual(try store.load().last?.deviceName, "iPad")

        // The iPad itself, proving its key, renames it.
        let macID = try String(contentsOf: stateDir.appendingPathComponent("device_id"), encoding: .utf8)
        var asIPad = options
        asIPad.identity = DeviceInfo(deviceID: ipadID, deviceName: "Ada’s iPad", model: "iPad16,3", app: "x")
        let ipad = try await LinkClient.connect(
            to: .hostPort("127.0.0.1", port),
            credential: .pairKey(LinkPairKey(id: "0011223344556677", secret: Data(repeating: 5, count: 32), deviceID: macID)), options: asIPad)
        _ = try await out.wait("devices", count: 2, timeout: .seconds(10))
        XCTAssertEqual(try store.load().last?.deviceName, "Ada’s iPad")
        await ipad.close()
        await send(c, ["cmd": "serve_stop"])
        await c.shutdown()
    }

    func testEnteringABadCodeOrCancellingSaysSo() async throws {
        let c = await companion()
        await send(c, ["cmd": "pair_enter", "code": "not a code"])
        let bad = try await out.wait("pair_failed")
        XCTAssertEqual(bad, ["ev": "pair_failed", "code": "bad_code"])
        await send(c, ["cmd": "pair_enter", "code": "ABCDE-FGHJK"])
        let waiting = try await out.wait("pair_waiting", timeout: .seconds(10))
        XCTAssertEqual(waiting["name"], "")
        await send(c, ["cmd": "pair_cancel"])
        let canceled = try await out.wait("pair_failed", count: 2)
        XCTAssertEqual(canceled, ["ev": "pair_failed", "code": "canceled"])
        XCTAssertTrue(try PeerStore(directory: stateDir).load().isEmpty)
    }

    func testEnteringACodeExpires() async throws {
        var config = LinkCompanion.Configuration(stateDir: stateDir, cacheDir: dir.appendingPathComponent("cache"))
        config.loopback = true
        config.pairLifetime = .milliseconds(300)
        let c = LinkCompanion(configuration: config, transport: SystemLinkTransport(app: "t"), emit: out.emit)
        await c.start()
        await send(c, ["cmd": "pair_enter", "code": "ABCDEFGHJK"])
        _ = try await out.wait("pair_waiting", timeout: .seconds(10))
        let expired = try await out.wait("pair_failed", timeout: .seconds(5))
        XCTAssertEqual(expired, ["ev": "pair_failed", "code": "expired"])
    }
}
