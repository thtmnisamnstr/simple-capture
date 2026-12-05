import Foundation
import Network
import SCLinkProtocol
import XCTest

@testable import SCLink

/// ADR-076 over 127.0.0.1 (never Bonjour): one pairing lets both devices connect to each other,
/// typed codes, sealed keys, and the G.5 forms still working.
final class MutualPairingTests: XCTestCase {
    static let phone = DeviceInfo(
        deviceID: "0123abcd00000000000000000000beef", deviceName: "Ada’s iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")
    static let phoneKey = Fixture.linkKey
    static let mac = DeviceInfo(
        deviceID: "89abcdef00112233445566778899aabb", deviceName: "Ada’s Mac", model: "Mac14,2", app: "sc-companion 1",
        role: LinkConstants.roleMac)
    static let macKey = Data((0..<32).map { UInt8(255 - $0) })

    var dir: URL!

    override func setUp() async throws {
        dir = try Fixture.tempDir("mutual")
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    /// A device as ADR-076 built it, before pair keys (ADR-091), which still pairs this way with
    /// any client: `PairKeyTests` covers two devices that both use pair keys.
    func server(
        _ device: DeviceInfo, key: Data, mode: LinkServer.Mode, root: URL? = nil, maxFailed: Int = 3
    ) async throws -> (LinkServer, UInt16, EventLog) {
        let server = LinkServer(
            provider: DirectoryProjectProvider(root: root ?? dir), device: device,
            configuration: .init(
                mode: mode, linkKey: key, port: 0, advertise: false, loopbackOnly: true, maxFailedPairingHandshakes: maxFailed,
                offersPairKeys: false))
        let log = EventLog(server.events)
        return (server, try await server.start(), log)
    }

    static func isPaired(_ e: LinkServerEvent) -> Bool {
        switch e {
        case .paired, .pairedBothWays: true
        default: false
        }
    }

    /// The Mac shows a typed code, the phone types it and listens; one pairing, then each
    /// connects to the other with the key it was handed.
    func testTypedCodePairsBothWaysAndEachSideConnectsToTheOther() async throws {
        let shown = try PairingCode.generate(shownBy: Self.mac.serviceID, name: Self.mac.deviceName)
        let typed = try PairingCode.parse(try XCTUnwrap(shown.typed).lowercased())
        let (phoneServer, port, phoneLog) = try await server(Self.phone, key: Self.phoneKey, mode: .pairing(code: typed))
        let store = PeerStore(directory: dir.appendingPathComponent("mac-state"))
        let options = LinkClient.Options(app: "sc-companion 1", connectTimeout: .seconds(5))
        let got = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", port), code: shown, ownIdentity: Self.mac, ownKey: Self.macKey, options: options
        ) { p in
            let early = await phoneLog.count(Self.isPaired)
            XCTAssertEqual(early, 0, "the Mac saves the phone before pair_done")
            try store.save(Peer(p))
        }
        XCTAssertEqual(got.key, Self.phoneKey)
        XCTAssertEqual(got.deviceID, Self.phone.deviceID)
        XCTAssertEqual(got.role, "phone")
        XCTAssertTrue(got.bothWays)
        try await phoneLog.wait {
            $0 == .pairedBothWays(Peer(deviceID: Self.mac.deviceID, deviceName: "Ada’s Mac", model: "Mac14,2", key: Self.macKey, role: "mac"))
        }
        try await phoneLog.wait {
            $0 == .identified(ConnectedPeer(role: "mac", app: "sc-companion 1", deviceID: Self.mac.deviceID, deviceName: "Ada’s Mac", model: "Mac14,2"))
        }
        await phoneServer.stop()

        // Mac to phone, with the key the Mac saved.
        try Fixture.project(in: dir, folder: "Phone.sc", id: "phone-1", files: ["tracks/a.bin": Data([1, 2, 3])])
        let (phoneNormal, phonePort, phoneEvents) = try await server(Self.phone, key: Self.phoneKey, mode: .normal)
        let saved = try XCTUnwrap(try store.peer(serviceID: Self.phone.serviceID))
        var o = options
        o.identity = Self.mac
        let toPhone = try await LinkClient.connect(to: .hostPort("127.0.0.1", phonePort), key: saved.key, options: o)
        let phoneList = try await toPhone.list().map(\.id)
        XCTAssertEqual(phoneList, ["phone-1"])
        await toPhone.close()
        try await phoneEvents.wait {
            if case .identified(let p) = $0 { return p.deviceName == "Ada’s Mac" && p.role == "mac" }
            return false
        }
        await phoneNormal.stop()

        // Phone to Mac, with the key the phone was handed in pair_key.
        let macLibrary = dir.appendingPathComponent("mac-library")
        try Fixture.project(in: macLibrary, folder: "Mac.sc", id: "mac-1", files: ["tracks/b.bin": Data([4, 5])])
        let (macServer, macPort, macEvents) = try await server(Self.mac, key: Self.macKey, mode: .normal, root: macLibrary)
        let toMac = try await LinkClient.connect(
            to: .hostPort("127.0.0.1", macPort), key: Self.macKey,
            options: LinkClient.Options(app: "simple-capture 0.1.0", connectTimeout: .seconds(5), identity: Self.phone))
        let hello = await toMac.peer
        XCTAssertEqual(hello.role, "mac")
        XCTAssertEqual(hello.deviceID, Self.mac.deviceID)
        let macList = try await toMac.list().map(\.id)
        XCTAssertEqual(macList, ["mac-1"])
        await toMac.close()
        try await macEvents.wait {
            $0 == .identified(ConnectedPeer(role: "phone", app: "simple-capture 0.1.0", deviceID: Self.phone.deviceID, deviceName: "Ada’s iPhone", model: "iPhone18,1"))
        }
        await macServer.stop()
    }

    /// A G.5 secret code pairs both ways too when the client offers its key.
    func testSecretCodePairsBothWaysWithANewClient() async throws {
        let code = try PairingCode(secret: Data(repeating: 9, count: 32), macID: Self.mac.serviceID, macName: "Ada’s Mac")
        let (s, port, log) = try await server(Self.phone, key: Self.phoneKey, mode: .pairing(secret: code.secret))
        let got = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", port), code: code, ownIdentity: Self.mac, ownKey: Self.macKey, options: Fixture.options
        ) { _ in }
        XCTAssertTrue(got.bothWays)
        XCTAssertEqual(got.key, Self.phoneKey)
        try await log.wait {
            if case .pairedBothWays(let p) = $0 { return p.key == Self.macKey }
            return false
        }
        await s.stop()
    }

    func testWrongTypedCodeFailsAndThreeFailuresSpendIt() async throws {
        let right = try PairingCode.parse("7KQ4MX2D9P")
        let (s, port, log) = try await server(Self.phone, key: Self.phoneKey, mode: .pairing(code: right))
        let wrong = try PairingCode.generate(shownBy: Self.mac.serviceID, name: "Mallory")
        for _ in 0..<3 {
            do {
                _ = try await LinkClient.pair(
                    at: .hostPort("127.0.0.1", port), code: wrong, ownIdentity: Self.mac, ownKey: Self.macKey, options: Fixture.options
                ) { _ in XCTFail("a wrong code never gets this far") }
                XCTFail("a wrong code must not complete the handshake")
            } catch LinkClientError.transport(.connectFailed) {
            }
        }
        try await log.wait(timeout: .seconds(15)) { $0 == .pairingFailed("wrong_code") }
        let rightAsShown = try PairingCode.parse("SCPAIR2.7KQ4MX2D9P.\(Self.mac.serviceID).QQ")
        do {
            _ = try await LinkClient.pair(
                at: .hostPort("127.0.0.1", port), code: rightAsShown, ownIdentity: Self.mac, ownKey: Self.macKey, options: Fixture.options
            ) { _ in }
            XCTFail("the code is spent after three wrong guesses")
        } catch LinkClientError.remote(.badRequest, let message) {
            XCTAssertTrue(message.contains("already used"), message)
        }
        let paired = await log.count(Self.isPaired)
        XCTAssertEqual(paired, 0)
        await s.stop()
    }

    // MARK: - Hand-driven sides

    /// A client that speaks the pairing messages itself, to send what a real client never would.
    func rawPair(_ port: UInt16, code: PairingCode) async throws -> (FramedConnection, PairingExchange, PairOK) {
        let conn = FramedConnection(
            NWConnection(to: .hostPort(host: "127.0.0.1", port: .init(rawValue: port)!), using: LinkTLS.parameters(identity: code.pskIdentity, key: code.psk)))
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, role: "mac", app: "raw", deviceID: Self.mac.deviceID, deviceName: "Raw Mac", model: "Mac14,2")))
        guard case .helloOK = try await RawPhone.message(conn) else { throw LinkTransportError.closed }
        let exchange = PairingExchange()
        try await conn.send(
            .pair(PairRequest(
                id: 2, macID: Self.mac.serviceID, macName: "Raw Mac", deviceID: Self.mac.deviceID, deviceName: "Raw Mac", model: "Mac14,2",
                role: "mac", epk: exchange.publicKey)))
        guard case .pairOK(let ok) = try await RawPhone.message(conn) else { throw LinkTransportError.closed }
        return (conn, exchange, ok)
    }

    func keys(_ exchange: PairingExchange, _ code: PairingCode, _ ok: PairOK) throws -> PairingExchange.Keys {
        try exchange.keys(
            code: code, peerPublicKey: try XCTUnwrap(ok.epk), clientID: Self.mac.deviceID, serverID: ok.deviceID,
            clientEPK: exchange.publicKey, serverEPK: try XCTUnwrap(ok.epk))
    }

    func testTheServerSendsItsKeyOnlySealedAndAClientKeyThatWasTamperedWithFails() async throws {
        let code = try PairingCode.parse("SCPAIR2.ABCDEFGHJK.\(Self.mac.serviceID).QQ")
        let (s, port, log) = try await server(Self.phone, key: Self.phoneKey, mode: .pairing(code: code))
        let (conn, exchange, ok) = try await rawPair(port, code: code)
        XCTAssertNil(ok.key, "never in the clear")
        let k = try keys(exchange, code, ok)
        XCTAssertTrue(PairingExchange.verify(try XCTUnwrap(ok.confirm), k, from: .server))
        XCTAssertEqual(try PairingExchange.open(try XCTUnwrap(ok.sealed), k, from: .server), Self.phoneKey)
        XCTAssertNil(try XCTUnwrap(ok.sealed).range(of: Self.phoneKey), "the sealed box does not hold the key in the clear")

        var sealed = try PairingExchange.seal(Self.macKey, k, from: .client)
        sealed[sealed.count / 2] ^= 0x01
        try await conn.send(.pairKey(PairKey(id: 3, sealed: sealed, confirm: PairingExchange.confirm(k, from: .client))))
        guard case .error(let e) = try await RawPhone.message(conn) else { return XCTFail("a tampered key is refused") }
        XCTAssertEqual(e.code, .badRequest)
        try await log.wait { $0 == .pairingFailed("bad_key") }
        try await conn.send(.pairDone(PairDone()))
        try await Task.sleep(for: .milliseconds(200))
        let paired = await log.count(Self.isPaired)
        XCTAssertEqual(paired, 0, "nothing is saved from a tampered pairing")
        conn.cancel()
        await s.stop()
    }

    func testAClientConfirmationThatDoesNotMatchFails() async throws {
        let code = try PairingCode.parse("SCPAIR2.ABCDEFGHJK.\(Self.mac.serviceID).QQ")
        let (s, port, log) = try await server(Self.phone, key: Self.phoneKey, mode: .pairing(code: code))
        let (conn, exchange, ok) = try await rawPair(port, code: code)
        let k = try keys(exchange, code, ok)
        // The server's own confirmation sent back is not the client's.
        try await conn.send(
            .pairKey(PairKey(id: 3, sealed: try PairingExchange.seal(Self.macKey, k, from: .client), confirm: PairingExchange.confirm(k, from: .server))))
        guard case .error = try await RawPhone.message(conn) else { return XCTFail("a wrong confirmation is refused") }
        try await log.wait { $0 == .pairingFailed("bad_key") }
        conn.cancel()
        await s.stop()
    }

    func testATypedCodeRefusesAPairWithoutAnEphemeralKey() async throws {
        let code = try PairingCode.parse("ABCDE-FGHJK")
        let (s, port, _) = try await server(Self.phone, key: Self.phoneKey, mode: .pairing(code: code))
        let conn = FramedConnection(
            NWConnection(to: .hostPort(host: "127.0.0.1", port: .init(rawValue: port)!), using: LinkTLS.parameters(identity: code.pskIdentity, key: code.psk)))
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, app: "old mac")))
        _ = try await RawPhone.message(conn)
        try await conn.send(.pair(PairRequest(id: 2, macID: "89abcdef", macName: "Old Mac")))
        guard case .error(let e) = try await RawPhone.message(conn) else { return XCTFail("no key in the clear for a typed code") }
        XCTAssertEqual(e.code, .badRequest)
        conn.cancel()
        await s.stop()
    }

    /// A pairing server written by hand: answers `pair` with `answer` (given the keys), so tests
    /// can play a G.5 phone or a server whose sealed key was tampered with.
    final class RawPairingServer: @unchecked Sendable {
        let listener: NWListener
        let port: UInt16
        private let queue = DispatchQueue(label: "sclink.rawpair")

        init(code: PairingCode, answer: @escaping @Sendable (PairRequest, PairingExchange.Keys?, Data) throws -> PairOK) async throws {
            let params = LinkTLS.parameters(identity: code.pskIdentity, key: code.psk)
            params.requiredInterfaceType = .loopback
            params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
            let listener = try NWListener(using: params)
            listener.newConnectionHandler = { nw in
                let conn = FramedConnection(nw)
                _ = Task {
                    try await conn.start(timeout: .seconds(5))
                    guard case .hello(let h) = try await RawPhone.message(conn) else { return }
                    try await conn.send(
                        .helloOK(HelloOK(re: h.id, deviceID: MutualPairingTests.phone.deviceID, deviceName: "Raw", model: "iPhone18,1", app: "raw")))
                    guard case .pair(let p) = try await RawPhone.message(conn) else { return }
                    let exchange = PairingExchange()
                    let keys = try p.epk.map {
                        try exchange.keys(
                            code: code, peerPublicKey: $0, clientID: p.deviceID ?? p.macID, serverID: MutualPairingTests.phone.deviceID,
                            clientEPK: $0, serverEPK: exchange.publicKey)
                    }
                    try await conn.send(.pairOK(try answer(p, keys, exchange.publicKey)))
                    while true { _ = try await RawPhone.message(conn, timeout: .seconds(10)) }
                }
            }
            let queue = queue
            port = try await withCheckedThrowingContinuation { c in
                let once = OneShot(c)
                listener.stateUpdateHandler = { state in
                    switch state {
                    case .ready: once.resume(.success(listener.port?.rawValue ?? 0))
                    case .failed(let e), .waiting(let e): once.resume(.failure(e))
                    default: break
                    }
                }
                listener.start(queue: queue)
            }
            self.listener = listener
        }

        func stop() { listener.cancel() }
    }

    func testTheClientRefusesATamperedSealedKey() async throws {
        let code = try PairingCode.generate(shownBy: Self.mac.serviceID, name: "Ada’s Mac")
        let raw = try await RawPairingServer(code: code) { p, keys, epk in
            let k = try XCTUnwrap(keys)
            var sealed = try PairingExchange.seal(Self.phoneKey, k, from: .server)
            sealed[sealed.count - 1] ^= 0x80
            return PairOK(
                re: p.id, deviceID: Self.phone.deviceID, deviceName: "Raw", model: "iPhone18,1", key: nil, epk: epk, sealed: sealed,
                confirm: PairingExchange.confirm(k, from: .server))
        }
        let persisted = Box(false)
        do {
            _ = try await LinkClient.pair(
                at: .hostPort("127.0.0.1", raw.port), code: code, ownIdentity: Self.mac, ownKey: Self.macKey, options: Fixture.options
            ) { _ in persisted.set(true) }
            XCTFail("a tampered key must not pair")
        } catch LinkClientError.protocolViolation(let why) {
            XCTAssertTrue(why.contains("did not check out"), why)
        }
        XCTAssertFalse(persisted.get)
        raw.stop()
    }

    func testAG5PhoneAnswersASecretCodeInTheClearButNeverATypedOne() async throws {
        let secret = try PairingCode(secret: Data(repeating: 3, count: 32), macID: Self.mac.serviceID, macName: "Ada’s Mac")
        let g5: @Sendable (PairRequest, PairingExchange.Keys?, Data) throws -> PairOK = { p, _, _ in
            PairOK(re: p.id, deviceID: Self.phone.deviceID, deviceName: "Old iPhone", model: "iPhone15,2", key: Self.phoneKey)
        }
        let old = try await RawPairingServer(code: secret, answer: g5)
        let got = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", old.port), code: secret, ownIdentity: Self.mac, ownKey: Self.macKey, options: Fixture.options
        ) { _ in }
        XCTAssertEqual(got.key, Self.phoneKey)
        XCTAssertFalse(got.bothWays, "a G.5 phone takes no key back")
        old.stop()

        let typed = try PairingCode.generate(shownBy: Self.mac.serviceID, name: "Ada’s Mac")
        let clear = try await RawPairingServer(code: typed, answer: g5)
        do {
            _ = try await LinkClient.pair(
                at: .hostPort("127.0.0.1", clear.port), code: typed, ownIdentity: Self.mac, ownKey: Self.macKey, options: Fixture.options
            ) { _ in XCTFail("not saved") }
            XCTFail("a key in the clear under a typed code is refused")
        } catch LinkClientError.protocolViolation {
        }
        clear.stop()
    }

    /// An app written for G.5 passes `code.secret` whatever code it parsed.
    func testTheSecretFormOfThePairingModeTakesEitherCode() throws {
        let typed = try PairingCode.parse("7KQ4M-X2D9P")
        XCTAssertEqual(LinkServer.Mode.pairing(secret: typed.secret), .pairing(code: typed))
        let secret = try PairingCode(secret: Data(repeating: 1, count: 32), macID: "00000000", macName: "")
        XCTAssertEqual(LinkServer.Mode.pairing(secret: secret.secret), .pairing(code: secret))
        guard case .pairing(let junk) = LinkServer.Mode.pairing(secret: Data([1, 2, 3])) else { return XCTFail() }
        XCTAssertEqual(junk.form, .secret, "never pairs, never crashes")
    }

    func testKeysDependOnTheCodeAndBothIds() throws {
        let a = PairingExchange()
        let b = PairingExchange()
        let code = try PairingCode.parse("ABCDEFGHJK")
        let other = try PairingCode.parse("ABCDEFGHJ0")
        func k(_ c: PairingCode, _ client: String) throws -> Data {
            let keys = try a.keys(code: c, peerPublicKey: b.publicKey, clientID: client, serverID: "s", clientEPK: a.publicKey, serverEPK: b.publicKey)
            return PairingExchange.confirm(keys, from: .client)
        }
        let base = try k(code, "c")
        let mirrored = try b.keys(code: code, peerPublicKey: a.publicKey, clientID: "c", serverID: "s", clientEPK: a.publicKey, serverEPK: b.publicKey)
        XCTAssertEqual(PairingExchange.confirm(mirrored, from: .client), base, "both sides derive the same keys")
        XCTAssertNotEqual(try k(other, "c"), base)
        XCTAssertNotEqual(try k(code, "d"), base)
        XCTAssertThrowsError(
            try a.keys(code: code, peerPublicKey: Data(count: 32), clientID: "c", serverID: "s", clientEPK: a.publicKey, serverEPK: Data(count: 32)))
    }
}
