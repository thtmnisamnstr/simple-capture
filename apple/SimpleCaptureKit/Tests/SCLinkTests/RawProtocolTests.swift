import Foundation
import Network
import SCLinkProtocol
import Security
import XCTest

@testable import SCLink

/// Speaks raw frames to a server to check the parts of G.5 the client never exercises.
final class RawProtocolTests: XCTestCase {
    var root: URL!

    override func setUp() async throws {
        root = try Fixture.tempDir("sclink-raw")
        try Fixture.project(in: root, folder: "a.sc", id: "p1", files: ["tracks/screen.mp4": Data([1, 2, 3])])
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func raw(_ port: UInt16) async throws -> FramedConnection {
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Fixture.linkKey))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        return conn
    }

    private func reply(_ conn: FramedConnection) async throws -> Message {
        let f = try await conn.receiveFrame(maxChunk: FrameLimits.defaultMaxChunk, timeout: .seconds(5))
        guard case .json(let json) = f else { throw LinkTransportError.closed }
        return try Message.decode(json)
    }

    func testHelloFirstUnknownTypeAndVersion() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let conn = try await raw(port)

        try await conn.send(.list(ListRequest(id: 1)))
        guard case .error(let e1) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e1.code, .badRequest)
        XCTAssertEqual(e1.re, 1)

        try await conn.send(.hello(Hello(id: 2, app: "raw")))
        guard case .helloOK(let ok) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(ok.re, 2)
        XCTAssertEqual(ok.proto, 1)
        XCTAssertEqual(ok.features, [])

        try await conn.send(.unknown(t: "teleport", id: 3))
        guard case .error(let e3) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e3.code, .unknownType)
        XCTAssertEqual(e3.re, 3)

        try await conn.send(.json(Data("{nope".utf8)))
        guard case .error(let e4) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e4.code, .badRequest)

        try await conn.send(.ping(Ping(id: 4)))
        let got = try await reply(conn)
        XCTAssertEqual(got, .pong(Pong(re: 4)), "the connection stays open after an unknown t")

        try await conn.send(Data([0x07, 0, 0, 0, 1, 0xff]))
        guard case .error(let e5) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e5.code, .unknownType)
        do {
            _ = try await conn.receiveFrame(maxChunk: 1 << 20, timeout: .seconds(5))
            XCTFail("an unknown frame type closes the connection")
        } catch {}
        conn.cancel()
        await server.stop()
    }

    func testNegotiatesTLS12PSKWithAES128GCM() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let conn = try await raw(port)
        let md = try XCTUnwrap(conn.connection.metadata(definition: NWProtocolTLS.definition) as? NWProtocolTLS.Metadata)
        let suite = sec_protocol_metadata_get_negotiated_tls_ciphersuite(md.securityProtocolMetadata)
        XCTAssertEqual(suite.rawValue, UInt16(TLS_PSK_WITH_AES_128_GCM_SHA256))
        let version = sec_protocol_metadata_get_negotiated_tls_protocol_version(md.securityProtocolMetadata)
        XCTAssertEqual(version, .TLSv12)
        conn.cancel()
        await server.stop()
    }

    func testVersionUnsupportedCloses() async throws {
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let conn = try await raw(port)
        try await conn.send(.hello(Hello(id: 1, proto: [2, 3], app: "future")))
        guard case .error(let e) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e.code, .versionUnsupported)
        XCTAssertEqual(e.min, 1)
        XCTAssertEqual(e.max, 1)
        try await log.wait { $0 == .disconnected }
        conn.cancel()
        await server.stop()
    }

    func testOversizedFrameCloses() async throws {
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let conn = try await raw(port)
        try await conn.send(FrameHeader(type: 1, length: UInt32(FrameLimits.maxJSON + 1)).encoded())
        guard case .error(let e) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e.code, .tooLarge)
        try await log.wait { $0 == .disconnected }
        conn.cancel()
        await server.stop()
    }

    func testPairingServerRefusesProjectRequests() async throws {
        let secret = Data(repeating: 1, count: 32)
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), mode: .pairing(secret: secret))
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: LinkConstants.pairIdentity, key: secret))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, app: "raw")))
        guard case .helloOK = try await reply(conn) else { return XCTFail() }
        try await conn.send(.list(ListRequest(id: 2)))
        guard case .error(let e) = try await reply(conn) else { return XCTFail() }
        XCTAssertEqual(e.code, .badRequest)
        conn.cancel()
        await server.stop()
    }
}

extension RawProtocolTests {
    func testPairingCodeIsUsedUpByTheFirstPairRequest() async throws {
        let secret = Data(repeating: 2, count: 32)
        let (server, port, log) = try await Fixture.server(DirectoryProjectProvider(root: root), mode: .pairing(secret: secret))
        func open() async throws -> FramedConnection {
            let nw = NWConnection(
                to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
                using: LinkTLS.parameters(identity: LinkConstants.pairIdentity, key: secret))
            let conn = FramedConnection(nw)
            try await conn.start(timeout: .seconds(5))
            try await conn.send(.hello(Hello(id: 1, app: "raw")))
            guard case .helloOK = try await reply(conn) else { throw LinkTransportError.closed }
            return conn
        }
        let first = try await open()
        try await first.send(.pair(PairRequest(id: 2, macID: "89abcdef", macName: "A")))
        guard case .pairOK(let ok) = try await reply(first) else { return XCTFail() }
        XCTAssertEqual(ok.key, Fixture.linkKey)
        first.cancel()
        try await log.wait { $0 == .disconnected }

        let second = try await open()
        try await second.send(.pair(PairRequest(id: 2, macID: "89abcdef", macName: "B")))
        guard case .error(let e) = try await reply(second) else { return XCTFail("the key is handed out once") }
        XCTAssertEqual(e.code, .badRequest)
        second.cancel()
        let paired = await log.count { if case .paired = $0 { return true } else { return false } }
        XCTAssertEqual(paired, 0, "no pair_done, so nothing was paired")
        await server.stop()
    }
}

extension FramedConnection {
    /// Sends raw bytes, for malformed-frame tests.
    func send(_ bytes: Data) async throws {
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, any Error>) in
            connection.send(content: bytes, completion: .contentProcessed { e in e == nil ? c.resume() : c.resume(throwing: e!) })
        }
    }
}
