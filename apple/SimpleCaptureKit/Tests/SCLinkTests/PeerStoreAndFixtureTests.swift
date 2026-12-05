import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

final class PeerStoreTests: XCTestCase {
    func testSaveLoadRemoveAndMode() throws {
        let dir = try Fixture.tempDir("sclink-peers")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = PeerStore(directory: dir.appendingPathComponent("link"))
        XCTAssertEqual(try store.load(), [])

        let a = Peer(deviceID: "aaaa1111bbbb", deviceName: "Phone A", model: "iPhone18,1", key: Data(repeating: 1, count: 32))
        let b = Peer(deviceID: "cccc2222dddd", deviceName: "Pad B", model: "iPad16,3", key: Data(repeating: 2, count: 32))
        try store.save(a)
        try store.save(b)
        var a2 = a
        a2.deviceName = "Phone A renamed"
        try store.save(a2)
        XCTAssertEqual(try store.load(), [a2, b])
        XCTAssertEqual(try store.peer(serviceID: "AAAA1111"), a2)
        XCTAssertNil(try store.peer(serviceID: "eeee3333"))

        let attrs = try FileManager.default.attributesOfItem(atPath: store.fileURL.path)
        XCTAssertEqual((attrs[.posixPermissions] as? NSNumber)?.intValue, 0o600)
        let dirAttrs = try FileManager.default.attributesOfItem(atPath: store.directory.path)
        XCTAssertEqual((dirAttrs[.posixPermissions] as? NSNumber)?.intValue, 0o700)

        let text = try String(contentsOf: store.fileURL, encoding: .utf8)
        XCTAssertTrue(text.contains("\"device_id\""))
        XCTAssertTrue(text.contains(Data(repeating: 1, count: 32).base64EncodedString()))

        XCTAssertTrue(try store.remove(deviceID: a.deviceID))
        XCTAssertFalse(try store.remove(deviceID: a.deviceID))
        XCTAssertEqual(try store.load(), [b])
        let leftovers = try FileManager.default.contentsOfDirectory(atPath: store.directory.path)
        XCTAssertEqual(leftovers, ["peers.json"])
    }

    /// ADR-091: a pair key's id is kept per peer; files from before it read as link-key peers.
    func testPairKeysAreKeptPerPeerAndOldFilesStillRead() throws {
        let dir = try Fixture.tempDir("sclink-peers")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = PeerStore(directory: dir)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let old = #"{"v":1,"peers":[{"device_id":"aaaa1111bbbbcccc","device_name":"Phone A","model":"iPhone18,1","key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="}]}"#
        try Data(old.utf8).write(to: store.fileURL)
        let read = try store.load()
        XCTAssertEqual(read.map(\.keyID), [nil])
        XCTAssertEqual(read.first?.credential, .linkKey(Data(repeating: 1, count: 32)))
        var keys = try store.serverKeys()
        XCTAssertEqual(keys.pairKeys, [])
        XCTAssertTrue(keys.acceptsLinkKey)

        let paired = Peer(deviceID: "cccc2222dddd", deviceName: "Pad B", model: "iPad16,3", key: Data(repeating: 2, count: 32), keyID: "00112233aabbccdd")
        try store.save(paired)
        let text = try String(contentsOf: store.fileURL, encoding: .utf8)
        XCTAssertTrue(text.contains(#""key_id" : "00112233aabbccdd""#), text)
        let pairKey = LinkPairKey(id: "00112233aabbccdd", secret: Data(repeating: 2, count: 32), deviceID: "cccc2222dddd")
        XCTAssertEqual(try store.load().last?.credential, .pairKey(pairKey))
        keys = try store.serverKeys()
        XCTAssertEqual(keys.pairKeys, [pairKey])
        XCTAssertTrue(keys.acceptsLinkKey, "Phone A was paired the old way")
        try store.remove(deviceID: "aaaa1111bbbbcccc")
        keys = try store.serverKeys()
        XCTAssertFalse(keys.acceptsLinkKey, "no device uses the link key any more")
        XCTAssertEqual(keys.pairKeys, [pairKey])
    }

    func testANewNameOrModelIsKeptAndAnEmptyOneIsNot() throws {
        let dir = try Fixture.tempDir("sclink-peers")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = PeerStore(directory: dir)
        let a = Peer(deviceID: "aaaa1111bbbb", deviceName: "iPhone", model: "iPhone15,2", key: Data(repeating: 1, count: 32), keyID: "0011223344556677")
        try store.save(a)
        XCTAssertFalse(try store.update(deviceID: a.deviceID, name: nil, model: ""), "an older device sends no name")
        XCTAssertFalse(try store.update(deviceID: a.deviceID, name: "iPhone", model: "iPhone15,2"))
        XCTAssertTrue(try store.update(deviceID: a.deviceID, name: " Ada’s iPhone ", model: nil))
        var b = a
        b.deviceName = "Ada’s iPhone"
        XCTAssertEqual(try store.load(), [b], "key, key id and model stay")
        XCTAssertFalse(try store.update(deviceID: "cccc2222dddd", name: "Stranger", model: "Mac14,2"))
        XCTAssertEqual(try store.load(), [b], "an unknown device is not added")
    }

    func testEndpointParse() {
        XCTAssertEqual(LinkEndpoint.parse("127.0.0.1:5000"), .hostPort("127.0.0.1", 5000))
        XCTAssertEqual(LinkEndpoint.parse("[::1]:80"), .hostPort("::1", 80))
        XCTAssertNil(LinkEndpoint.parse("127.0.0.1"))
        XCTAssertNil(LinkEndpoint.parse("127.0.0.1:0"))
        XCTAssertNil(LinkEndpoint.parse(":80"))
        XCTAssertNil(LinkEndpoint.parse("host:99999"))
    }
}

/// Runs the built `sc-link-fixture` the way the D4.3 Rust test will.
final class FixtureBinaryTests: XCTestCase {
    func testFixtureServesAFolder() async throws {
        let products = Bundle(for: Self.self).bundleURL.deletingLastPathComponent()
        let binary = products.appendingPathComponent("sc-link-fixture")
        XCTAssertTrue(FileManager.default.isExecutableFile(atPath: binary.path), "build the package first: \(binary.path)")

        let root = try Fixture.tempDir("sclink-fixture")
        defer { try? FileManager.default.removeItem(at: root) }
        let screen = Fixture.bytes(600_000, seed: 9)
        try Fixture.project(in: root, folder: "one.sc", id: "f1", files: ["tracks/screen.mp4": screen])

        let process = Process()
        process.executableURL = binary
        process.arguments = ["--serve", root.path, "--port", "0", "--key", Hex.encode(Fixture.linkKey), "--max-chunk", "65536"]
        let out = Pipe()
        process.standardOutput = out
        process.standardError = FileHandle.nullDevice
        try process.run()
        defer { process.terminate() }

        let line = try await Task.detached {
            var bytes = Data()
            while let b = try out.fileHandleForReading.read(upToCount: 1), !b.isEmpty, b != Data("\n".utf8) {
                bytes.append(b)
            }
            return String(decoding: bytes, as: UTF8.self)
        }.value
        XCTAssertTrue(line.hasPrefix("port="), line)
        let port = try XCTUnwrap(UInt16(line.dropFirst(5)))

        let client = try await Fixture.connect(port)
        let peer = await client.peer
        XCTAssertEqual(peer.maxChunk, 65536)
        let got = try await client.list().map(\.id)
        XCTAssertEqual(got, ["f1"])
        let part = root.appendingPathComponent(".sc-incoming/f1.part")
        _ = try await client.pull(project: "f1", into: part)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/screen.mp4")), screen)
        XCTAssertEqual(
            try Data(contentsOf: part.appendingPathComponent("project.json")),
            try Data(contentsOf: root.appendingPathComponent("one.sc/project.json")))
        await client.close()
    }

    /// `--capture`: a canned phone in "Record for this Mac" (ADR-086), as the D8 Rust test uses it.
    func testFixtureServesACannedCapture() async throws {
        let products = Bundle(for: Self.self).bundleURL.deletingLastPathComponent()
        let binary = products.appendingPathComponent("sc-link-fixture")
        let root = try Fixture.tempDir("sclink-fixture-capture")
        let template = try CaptureTemplate.make()
        defer {
            try? FileManager.default.removeItem(at: root)
            try? FileManager.default.removeItem(at: template)
        }
        let process = Process()
        process.executableURL = binary
        process.arguments = [
            "--serve", root.path, "--port", "0", "--key", Hex.encode(Fixture.linkKey), "--capture", template.path, "--capture-roles", "m",
        ]
        let out = Pipe()
        process.standardOutput = out
        process.standardError = FileHandle.nullDevice
        try process.run()
        defer { process.terminate() }
        let line = try await Task.detached {
            var bytes = Data()
            while let b = try out.fileHandleForReading.read(upToCount: 1), !b.isEmpty, b != Data("\n".utf8) {
                bytes.append(b)
            }
            return String(decoding: bytes, as: UTF8.self)
        }.value
        let port = try XCTUnwrap(UInt16(line.dropFirst(5)), line)

        var options = Fixture.options
        options.identity = DeviceInfo(deviceID: "8d0f6c1e00000000000000000000aaaa", deviceName: "Mac", model: "Mac", app: "t", role: "mac")
        let client = try await Fixture.connect(port, options: options)
        let features = await client.peer.features
        XCTAssertEqual(features, [LinkFeature.capture, LinkFeature.clock, LinkFeature.capturePreview])
        let hello = try await client.capHello()
        XCTAssertTrue(hello.mic)
        XCTAssertNil(hello.camera)
        let sample = try await client.syncPing()
        XCTAssertGreaterThanOrEqual(sample.delayNs, 0)
        _ = try await client.capArm(session: "00000000000000aa", mic: true, camera: nil)
        _ = try await client.capStart(session: "00000000000000aa", startMacNs: 100)
        let stopped = try await client.capStop(session: "00000000000000aa", atMacNs: 200)
        let part = root.appendingPathComponent(".sc-incoming/cap.part")
        _ = try await client.pull(project: stopped.project, into: part)
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("tracks/mic.m4a")), CaptureTemplate.mic)
        XCTAssertTrue(FileManager.default.fileExists(atPath: part.appendingPathComponent("capture.json").path))
        await client.close()
    }
}
