import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

/// ADR-091 and the owner's cross-version rule: a peer without this build's features and a
/// server without them both keep working, over loopback, with nothing new on the wire unless
/// both sides advertise it.
final class CompatibilityTests: XCTestCase {
    static let phone = MutualPairingTests.phone
    static let mac = MutualPairingTests.mac
    static let macKey = MutualPairingTests.macKey

    var dir: URL!
    var projects: URL { dir.appendingPathComponent("projects") }
    var exports: URL { dir.appendingPathComponent("exports") }

    override func setUp() async throws {
        dir = try Fixture.tempDir("compat")
        for d in [projects, exports] { try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true) }
        try Fixture.project(in: projects, folder: "Take.sc", id: "p1", files: ["tracks/screen.mp4": Fixture.bytes(90_000, seed: 1)])
        try Fixture.bytes(40_000, seed: 2).write(to: exports.appendingPathComponent("Demo.mp4"))
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    func server(offersPairKeys: Bool, pairKeys: [LinkPairKey] = [], mode: LinkServer.Mode = .normal) async throws -> (LinkServer, UInt16, EventLog) {
        let server = LinkServer(
            provider: DirectoryProjectProvider(root: projects), exports: DirectoryExportProvider(folder: exports),
            receiver: DirectoryLinkReceiver(projects: projects, exports: exports), stagingRoot: dir.appendingPathComponent(".staging"),
            device: Self.phone,
            configuration: .init(
                mode: mode, linkKey: Fixture.linkKey, port: 0, advertise: false, loopbackOnly: true, pairKeys: pairKeys,
                acceptsLinkKey: true, offersPairKeys: offersPairKeys))
        let log = EventLog(server.events)
        return (server, try await server.start(), log)
    }

    func clip() throws -> URL {
        let url = dir.appendingPathComponent("Clip.mov")
        try Fixture.bytes(30_000, seed: 3).write(to: url)
        return url
    }

    /// A Mac of an earlier build (a G.5 `hello` with no ids, the link key, no hashes given)
    /// against a server of this build that holds pair keys and reports progress: the same
    /// features as before, and list, pull, export and push all work.
    func testAnOlderClientAgainstAServerOfThisBuild() async throws {
        let other = LinkPairKey(id: "0011223344556677", secret: Data(repeating: 4, count: 32), deviceID: "fedcba9800000000000000000000cafe")
        let (server, port, log) = try await server(offersPairKeys: true, pairKeys: [other])
        let old = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: Fixture.linkKey, options: Fixture.options)
        let hello = await old.peer
        XCTAssertEqual(hello.features, [LinkFeature.exports, LinkFeature.push], "nothing new listed outside pairing")
        let listed = try await old.list().map(\.id)
        XCTAssertEqual(listed, ["p1"])
        let m = try await old.pull(project: "p1", into: dir.appendingPathComponent("mac/p1.part"))
        try await old.done(project: "p1", rev: m.rev)
        _ = try await old.pullExport(id: "Demo.mp4", to: dir.appendingPathComponent("mac/videos"))
        let landed = try await old.push(kind: .export, source: try clip())
        XCTAssertEqual(landed.name, "Clip.mov")
        try await log.wait {
            if case .identified(let p) = $0 { return p.deviceID == nil }
            return false
        }
        await old.close()
        await server.stop()
    }

    /// A Mac of this build (pair keys asked for, hashes given) against a phone of an earlier
    /// build: it pairs the old way, connects with the link key it was handed, and copies both
    /// ways as before.
    func testAClientOfThisBuildAgainstAnOlderServer() async throws {
        let shown = try PairingCode.generate(shownBy: Self.mac.serviceID, name: Self.mac.deviceName)
        let (pairing, pairPort, pairLog) = try await server(offersPairKeys: false, mode: .pairing(code: try PairingCode.parse(try XCTUnwrap(shown.typed))))
        let options = LinkClient.Options(app: "sc-companion 1", connectTimeout: .seconds(5), identity: Self.mac, usesPairKeys: true)
        let got = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", pairPort), code: shown, ownIdentity: Self.mac, ownKey: Self.macKey, options: options
        ) { _ in }
        XCTAssertNil(got.keyID, "the older phone made no pair key")
        XCTAssertEqual(got.key, Fixture.linkKey)
        XCTAssertEqual(Peer(got).credential, .linkKey(Fixture.linkKey))
        try await pairLog.wait {
            $0 == .pairedBothWays(Peer(deviceID: Self.mac.deviceID, deviceName: "Ada’s Mac", model: "Mac14,2", key: Self.macKey, role: "mac"))
        }
        await pairing.stop()

        let (server, port, _) = try await server(offersPairKeys: false)
        let client = try await LinkClient.connect(to: .hostPort("127.0.0.1", port), credential: Peer(got).credential, options: options)
        let listed = try await client.list().map(\.id)
        XCTAssertEqual(listed, ["p1"])
        _ = try await client.pull(project: "p1", into: dir.appendingPathComponent("mac/p1.part"))
        let hashes = PushHashes { url, _, _ in try FileHash.sha256(of: url) }
        let landed = try await client.push(kind: .export, source: try clip(), hashes: hashes)
        XCTAssertEqual(landed.name, "Clip.mov")
        await client.close()
        await server.stop()
    }
}
