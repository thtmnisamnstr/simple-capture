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
        XCTAssertEqual(devices["devices"], [["id": .string(device.deviceID), "name": "Loop Phone", "model": "iPhone18,1", "online": true]])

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
}
