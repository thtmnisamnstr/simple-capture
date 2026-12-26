import Foundation
import SCLink
import SCLinkProtocol
import XCTest

@testable import SCCompanion

/// The real transport against an in-process link server on 127.0.0.1, in `SC_LINK_ENDPOINT` mode:
/// TLS-PSK over loopback, never Bonjour.
final class LoopbackCompanionTests: XCTestCase {
    func testListAndPullOverLoopback() async throws {
        let dir = try T.tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let root = dir.appendingPathComponent("phone")
        let project = root.appendingPathComponent("one.sc")
        let screen = Data((0..<700_000).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ 7) })
        let poster = Data([0xFF, 0xD8, 0xFF, 0xE0] + (0..<300).map { UInt8($0 & 0xff) })
        try FileManager.default.createDirectory(at: project.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: project.appendingPathComponent("thumbs"), withIntermediateDirectories: true)
        try screen.write(to: project.appendingPathComponent("tracks/screen.mp4"))
        try poster.write(to: project.appendingPathComponent("thumbs/poster.jpg"))
        try Data(
            """
            {"schema_version":1,"id":"loop1","created_at":"2026-12-01T10:00:00Z","app_version":"0.1.0","state":"finalized",\
            "title":"Loop","recording":{"start_host_ns":1000,"stop_host_ns":2000001000}}
            """.utf8
        ).write(to: project.appendingPathComponent("project.json"))

        let key = Data((0..<32).map { UInt8(($0 * 13 + 5) & 0xff) })
        let device = DeviceInfo(deviceID: "0b0b0b0b00000000000000000000cafe", deviceName: "Loop Phone", model: "iPhone18,1", app: "tests")
        let server = LinkServer(
            provider: DirectoryProjectProvider(root: root), device: device,
            configuration: .init(mode: .normal, linkKey: key, port: 0, advertise: false, loopbackOnly: true, maxChunk: 65536))
        let port = try await server.start()
        defer { Task { await server.stop() } }

        let out = Output()
        let companion = LinkCompanion(
            configuration: .init(
                stateDir: dir.appendingPathComponent("state"), cacheDir: dir.appendingPathComponent("cache"),
                endpoint: .hostPort("127.0.0.1", port), endpointKey: key),
            transport: SystemLinkTransport(app: "sc-companion tests"), emit: out.emit)
        await companion.start()
        await companion.handle(line: (["cmd": "browse_start"] as JSONValue).line())
        let devices = try await out.wait("devices", timeout: .seconds(10))
        XCTAssertEqual(devices["devices"], [["id": .string(device.deviceID), "name": "Loop Phone", "model": "iPhone18,1", "role": "phone", "online": true]])

        await companion.handle(line: (["cmd": "list", "device": .string(device.deviceID)] as JSONValue).line())
        let projects = try await out.wait("projects", timeout: .seconds(10))
        XCTAssertNil(projects["error"], out.lines)
        guard case .array(let list)? = projects["projects"] else { return XCTFail(out.lines) }
        XCTAssertEqual(list.compactMap { $0["id"]?.string }, ["loop1"])
        let posterDir = URL(fileURLWithPath: try XCTUnwrap(projects["poster_dir"]?.string))
        XCTAssertEqual(try Data(contentsOf: posterDir.appendingPathComponent("loop1.jpg")), poster)

        let part = dir.appendingPathComponent("library/.sc-incoming/loop1.part")
        await companion.handle(
            line: (["cmd": "pull", "device": .string(device.deviceID), "project": "loop1", "dest": .string(part.path)] as JSONValue).line())
        let done = try await out.wait("pull_done", timeout: .seconds(20))
        XCTAssertEqual(done["dest"]?.string, part.path)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/screen.mp4")), screen)
        XCTAssertEqual(
            try Data(contentsOf: part.appendingPathComponent("project.json")), try Data(contentsOf: project.appendingPathComponent("project.json")))
        XCTAssertFalse(FileManager.default.fileExists(atPath: part.appendingPathComponent("thumbs").path))
        XCTAssertFalse(out.lines.contains(Hex.encode(key)))
        XCTAssertFalse(out.lines.contains(key.base64EncodedString()))
        await companion.shutdown()
    }

    func testExportsPullExportAndPushOverLoopback() async throws {
        let dir = try T.tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let projects = dir.appendingPathComponent("phone/projects")
        let exports = dir.appendingPathComponent("phone/exports")
        try FileManager.default.createDirectory(at: projects, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: exports, withIntermediateDirectories: true)
        let demo = Data((0..<500_000).map { UInt8(truncatingIfNeeded: $0 &* 17 &+ 3) })
        try demo.write(to: exports.appendingPathComponent("Demo.mp4"))

        let key = Data((0..<32).map { UInt8(($0 * 11 + 1) & 0xff) })
        let device = DeviceInfo(deviceID: "0c0c0c0c00000000000000000000cafe", deviceName: "Loop Phone", model: "iPhone18,1", app: "tests")
        let server = LinkServer(
            provider: DirectoryProjectProvider(root: projects), exports: DirectoryExportProvider(folder: exports),
            receiver: DirectoryLinkReceiver(projects: projects, exports: exports), stagingRoot: dir.appendingPathComponent("phone/.staging"),
            device: device,
            configuration: .init(mode: .normal, linkKey: key, port: 0, advertise: false, loopbackOnly: true, maxChunk: 65536))
        let port = try await server.start()
        defer { Task { await server.stop() } }

        let out = Output()
        let companion = LinkCompanion(
            configuration: .init(
                stateDir: dir.appendingPathComponent("state"), cacheDir: dir.appendingPathComponent("cache"),
                endpoint: .hostPort("127.0.0.1", port), endpointKey: key),
            transport: SystemLinkTransport(app: "sc-companion tests"), emit: out.emit)
        await companion.start()
        let id = JSONValue.string(device.deviceID)

        await companion.handle(line: (["cmd": "exports", "device": id] as JSONValue).line())
        let listed = try await out.wait("exports", timeout: .seconds(10))
        XCTAssertNil(listed["error"], out.lines)
        XCTAssertEqual(listed["device"], id)
        guard case .array(let items)? = listed["exports"] else { return XCTFail(out.lines) }
        XCTAssertEqual(items.count, 1)
        XCTAssertEqual(items.first?["id"], "Demo.mp4")
        XCTAssertEqual(items.first?["kind"], "video")
        XCTAssertEqual(items.first?["bytes"], 500_000)

        let macExports = dir.appendingPathComponent("mac/Exports")
        await companion.handle(
            line: (["cmd": "pull_export", "device": id, "export": "Demo.mp4", "dest": .string(macExports.path)] as JSONValue).line())
        let pulled = try await out.wait("pull_done", timeout: .seconds(20))
        XCTAssertEqual(pulled["export"], "Demo.mp4")
        XCTAssertEqual(pulled["dest"]?.string, macExports.path)
        let file = try XCTUnwrap(pulled["path"]?.string)
        XCTAssertEqual(file, macExports.appendingPathComponent("Demo.mp4").path)
        XCTAssertEqual(try Data(contentsOf: URL(fileURLWithPath: file)), demo)
        XCTAssertTrue(out.named("progress").allSatisfy { $0["export"] == "Demo.mp4" })

        let clip = Data((0..<300_000).map { UInt8(truncatingIfNeeded: $0 &* 7) })
        let clipURL = dir.appendingPathComponent("mac/Clip.mov")
        try clip.write(to: clipURL)
        await companion.handle(line: (["cmd": "push", "device": id, "path": .string(clipURL.path), "kind": "export"] as JSONValue).line())
        let pushed = try await out.wait("push_done", timeout: .seconds(20))
        XCTAssertEqual(pushed["name"], "Clip.mov")
        XCTAssertEqual(pushed["already"], false)
        XCTAssertEqual(pushed["device"], id)
        XCTAssertEqual(try Data(contentsOf: exports.appendingPathComponent("Clip.mov")), clip)

        let take = dir.appendingPathComponent("mac/Take.sc")
        try FileManager.default.createDirectory(at: take.appendingPathComponent("tracks"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: take.appendingPathComponent("thumbs"), withIntermediateDirectories: true)
        try clip.write(to: take.appendingPathComponent("tracks/screen.mp4"))
        try Data([1]).write(to: take.appendingPathComponent("thumbs/poster.jpg"))
        try Data().write(to: take.appendingPathComponent(".lock"))
        try Data(
            """
            {"schema_version":1,"id":"pushed1","created_at":"2026-12-03T10:00:00Z","app_version":"0.1.0","state":"finalized","title":"Pushed"}
            """.utf8
        ).write(to: take.appendingPathComponent("project.json"))
        await companion.handle(line: (["cmd": "push", "device": id, "path": .string(take.path), "kind": "project"] as JSONValue).line())
        let pushedProject = try await out.wait("push_done", count: 2, timeout: .seconds(20))
        XCTAssertEqual(pushedProject["name"], "Take.sc")
        XCTAssertEqual(pushedProject["path"]?.string, take.path)
        XCTAssertEqual(
            try FileManager.default.contentsOfDirectory(atPath: projects.appendingPathComponent("Take.sc").path).sorted(),
            ["project.json", "tracks"])
        XCTAssertEqual(try Data(contentsOf: projects.appendingPathComponent("Take.sc/tracks/screen.mp4")), clip)
        XCTAssertTrue(out.named("progress").contains { $0["push"]?.string == take.path })

        await companion.handle(line: (["cmd": "push", "device": id, "path": .string(take.path), "kind": "project"] as JSONValue).line())
        let again = try await out.wait("push_done", count: 3, timeout: .seconds(20))
        XCTAssertEqual(again["already"], true)
        XCTAssertEqual(out.named("push_failed"), [], out.lines)
        XCTAssertFalse(out.lines.contains(Hex.encode(key)))
        await companion.shutdown()
    }

    /// ADR-085 with the built `sc-companion` binary serving on 127.0.0.1, its stdin scripted as
    /// the app would, and a `LinkClient` as the phone.
    func testTheHelperBinaryBridgesAPhoneRemoteToItsStdio() async throws {
        let products = Bundle(for: Self.self).bundleURL.deletingLastPathComponent()
        let binary = products.appendingPathComponent("sc-companion")
        XCTAssertTrue(FileManager.default.isExecutableFile(atPath: binary.path), "build the package first: \(binary.path)")
        let dir = try T.tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let state = dir.appendingPathComponent("state")
        let library = dir.appendingPathComponent("Library")
        try FileManager.default.createDirectory(at: library, withIntermediateDirectories: true)
        let phone = DeviceInfo(deviceID: "0123abcd00000000000000000000beef", deviceName: "Ada’s iPhone", model: "iPhone18,1", app: "tests")
        try PeerStore(directory: state).save(
            Peer(deviceID: phone.deviceID, deviceName: phone.deviceName, model: phone.model, key: Data(repeating: 7, count: 32), role: "phone"))

        let process = Process()
        process.executableURL = binary
        process.arguments = ["link", "--state-dir", state.path, "--cache-dir", dir.appendingPathComponent("cache").path]
        process.environment = ["SC_LINK_LOOPBACK": "1"]
        let stdin = Pipe()
        let stdout = Pipe()
        process.standardInput = stdin
        process.standardOutput = stdout
        process.standardError = FileHandle.nullDevice
        try process.run()
        defer { if process.isRunning { process.terminate() } }
        let lines = HelperLines(stdout.fileHandleForReading)
        func send(_ v: JSONValue) throws {
            try stdin.fileHandleForWriting.write(contentsOf: v.line() + Data("\n".utf8))
        }

        let recording = RemoteState(
            phase: .recording, elapsedNs: 3_000_000_000, sourceName: "Built-in Display", camera: RemoteCamera(present: false, visible: true),
            can: RemoteCan(record: true, pause: true, switch: true, camera: false, mark: true))
        try send([
            "cmd": "serve_start", "library_root": .string(library.path), "exports_dir": .string(library.path),
            "staging_dir": .string(library.appendingPathComponent(".sc-incoming/link-staging").path),
        ])
        try send(["cmd": "remote_enable", "on": true])
        try send(["cmd": "remote_state", "seq": 1, "state": try JSONValue.from(recording)])
        let serving = try await lines.wait("serving")
        let port = UInt16(try XCTUnwrap(serving["port"]?.int))
        let macKey = try Data(contentsOf: state.appendingPathComponent("link_key"))

        let client = try await LinkClient.connect(
            to: .hostPort("127.0.0.1", port), key: macKey, options: LinkClient.Options(app: "tests", connectTimeout: .seconds(5), identity: phone))
        let features = await client.peer.features
        XCTAssertTrue(features.contains(LinkFeature.remote), "\(features)")
        let first = try await client.remoteState(since: 0, waitMs: 1000)
        XCTAssertEqual(first.seq, 1)
        XCTAssertEqual(first.state, recording)
        let peer = try await lines.wait("remote_peer")
        XCTAssertEqual(peer["connected"], true)

        let marking = Task { try await client.remoteAction(.mark, expect: .recording, label: "Intro done") }
        let ev = try await lines.wait("remote")
        XCTAssertEqual(ev["action"], "mark")
        XCTAssertEqual(ev["label"], "Intro done")
        XCTAssertEqual(ev["device"]?.string, phone.deviceID)
        var marked = recording
        marked.markers = 1
        try send(["cmd": "remote_state", "seq": 2, "state": try JSONValue.from(marked)])
        try send(["cmd": "remote_done", "id": try XCTUnwrap(ev["id"]), "ok": true, "pending": false])
        let ok = try await marking.value
        XCTAssertEqual(ok.seq, 2)
        XCTAssertEqual(ok.state.markers, 1)
        XCTAssertFalse(ok.pending)

        await client.close()
        try stdin.fileHandleForWriting.close()
        let exited = try await lines.waitForExit(process)
        XCTAssertTrue(exited, "the helper exits once stdin closes")
        XCTAssertFalse(lines.text.contains(Hex.encode(macKey)))
    }
}

/// Reads a helper's stdout as JSON lines on a background thread.
final class HelperLines: @unchecked Sendable {
    private let lock = NSLock()
    private var events: [JSONValue] = []
    private var raw = ""

    init(_ handle: FileHandle) {
        let t = Thread { [weak self] in
            var buffer = Data()
            while case let chunk = handle.availableData, !chunk.isEmpty {
                buffer.append(chunk)
                while let nl = buffer.firstIndex(of: 0x0A) {
                    let line = buffer[buffer.startIndex..<nl]
                    buffer.removeSubrange(buffer.startIndex...nl)
                    self?.add(Data(line))
                }
            }
        }
        t.start()
    }

    private func add(_ line: Data) {
        lock.withLock {
            raw += String(decoding: line, as: UTF8.self) + "\n"
            if let v = JSONValue.parse(line) { events.append(v) }
        }
    }

    var text: String { lock.withLock { raw } }

    func wait(_ ev: String, timeout: Duration = .seconds(10)) async throws -> JSONValue {
        let deadline = ContinuousClock.now + timeout
        while ContinuousClock.now < deadline {
            if let v = lock.withLock({ events.first { $0["ev"]?.string == ev } }) { return v }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("no \(ev) in:\n\(text)")
        throw CancellationError()
    }

    func waitForExit(_ p: Process, timeout: Duration = .seconds(5)) async throws -> Bool {
        let deadline = ContinuousClock.now + timeout
        while p.isRunning, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(20)) }
        return !p.isRunning
    }
}
