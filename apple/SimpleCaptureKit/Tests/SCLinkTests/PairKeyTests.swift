import CryptoKit
import Foundation
import Network
import SCLinkProtocol
import XCTest

@testable import SCLink

/// ADR-091 over 127.0.0.1: pairing makes a key for the pair alone, connections use it, and
/// forgetting a device revokes it; devices paired before keep working with the link keys.
final class PairKeyTests: XCTestCase {
    static let phone = MutualPairingTests.phone
    static let phoneKey = MutualPairingTests.phoneKey
    static let mac = MutualPairingTests.mac
    static let macKey = MutualPairingTests.macKey
    static let ipad = DeviceInfo(
        deviceID: "fedcba9800000000000000000000cafe", deviceName: "Ada’s iPad", model: "iPad16,3", app: "simple-capture 0.1.0",
        role: LinkConstants.rolePhone)

    var dir: URL!

    override func setUp() async throws {
        dir = try Fixture.tempDir("pairkeys")
        try Fixture.project(in: dir, folder: "Take.sc", id: "p1", files: ["tracks/a.bin": Data([1, 2, 3])])
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    func server(
        _ device: DeviceInfo, mode: LinkServer.Mode = .normal, key: Data = phoneKey, pairKeys: [LinkPairKey] = [],
        acceptsLinkKey: Bool = true, offersPairKeys: Bool = true
    ) async throws -> (LinkServer, UInt16, EventLog) {
        let server = LinkServer(
            provider: DirectoryProjectProvider(root: dir), device: device,
            configuration: .init(
                mode: mode, linkKey: key, port: 0, advertise: false, loopbackOnly: true, pairKeys: pairKeys, acceptsLinkKey: acceptsLinkKey,
                offersPairKeys: offersPairKeys))
        let log = EventLog(server.events)
        return (server, try await server.start(), log)
    }

    func options(_ me: DeviceInfo, usesPairKeys: Bool = true) -> LinkClient.Options {
        LinkClient.Options(app: me.app, connectTimeout: .seconds(5), identity: me, busyRetries: [], usesPairKeys: usesPairKeys)
    }

    func connect(_ port: UInt16, _ credential: LinkCredential, as me: DeviceInfo = mac) async throws -> LinkClient {
        try await LinkClient.connect(to: .hostPort("127.0.0.1", port), credential: credential, options: options(me))
    }

    static func pairedPeer(_ log: EventLog) async -> Peer? {
        await log.events.compactMap {
            if case .pairedBothWays(let p) = $0 { return p }
            return nil
        }.first
    }

    /// The phone listens with a typed code the Mac shows; both end with the same pair key.
    func pairNewWay() async throws -> (macSide: PairedPeer, phoneSide: Peer) {
        let shown = try PairingCode.generate(shownBy: Self.mac.serviceID, name: Self.mac.deviceName)
        let (server, port, log) = try await server(Self.phone, mode: .pairing(code: try PairingCode.parse(try XCTUnwrap(shown.typed))))
        let got = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", port), code: shown, ownIdentity: Self.mac, ownKey: Self.macKey, options: options(Self.mac)
        ) { _ in }
        try await log.wait { if case .pairedBothWays = $0 { return true } else { return false } }
        let recorded = await Self.pairedPeer(log)
        let phoneSide = try XCTUnwrap(recorded)
        await server.stop()
        return (got, phoneSide)
    }

    // MARK: - Golden values

    func testThePairKeyPSKAndProofAreFixedByTheADR() {
        let k = LinkPairKey(id: "0123456789abcdef", secret: Data(0..<32), deviceID: Self.phone.deviceID)
        XCTAssertEqual(k.pskIdentity, "sc-link-2.0123456789abcdef")
        // Computed independently with Python's hmac and hashlib (RFC 5869 HKDF).
        XCTAssertEqual(Hex.encode(k.psk(serverID: Self.mac.deviceID)), "c9d64d6e9ce0cf11ee5bacf9b4c27f205cc92c4b5f665fb9a8bbaac265731ede")
        XCTAssertEqual(Hex.encode(k.psk(serverID: Self.phone.deviceID)), "b74bee459fb233926d48a2b7ee5b8782adb9cbc5d6a8165dfe9a6ebec5280f07")
        let ekm = Data(repeating: 0x11, count: 32)
        XCTAssertEqual(
            Hex.encode(k.proof(serverID: Self.mac.deviceID, exporter: ekm)), "255807fcd9eea4bc2e719ef1bfc72635b3cd4d6e310b1bafb3fed9cdf6ea6139")
        XCTAssertTrue(k.checks(k.proof(serverID: Self.mac.deviceID, exporter: ekm), serverID: Self.mac.deviceID, exporter: ekm))
        XCTAssertFalse(k.checks(k.proof(serverID: Self.mac.deviceID, exporter: ekm), serverID: Self.phone.deviceID, exporter: ekm))
        XCTAssertTrue(LinkPairKey.isValidID("0123456789abcdef"))
        XCTAssertFalse(LinkPairKey.isValidID("0123456789ABCDEF"))
        XCTAssertFalse(LinkPairKey.isValidID("0123"))
    }

    // MARK: - Pairing

    func testPairingTheNewWayMakesOneKeyBothKeepAndHandsOverNoLinkKey() async throws {
        let (macSide, phoneSide) = try await pairNewWay()
        let keyID = try XCTUnwrap(macSide.keyID)
        XCTAssertTrue(LinkPairKey.isValidID(keyID))
        XCTAssertTrue(macSide.bothWays)
        XCTAssertEqual(macSide.deviceID, Self.phone.deviceID)
        XCTAssertEqual(macSide.key.count, 32)
        XCTAssertNotEqual(macSide.key, Self.phoneKey, "the phone's link key never crossed")
        XCTAssertNotEqual(macSide.key, Self.macKey, "the Mac's link key never crossed")
        XCTAssertEqual(phoneSide, Peer(deviceID: Self.mac.deviceID, deviceName: "Ada’s Mac", model: "Mac14,2", key: macSide.key, role: "mac", keyID: keyID))
        XCTAssertFalse(phoneSide.usesLinkKeys)
        XCTAssertEqual(Peer(macSide).pairKey, LinkPairKey(id: keyID, secret: macSide.key, deviceID: Self.phone.deviceID))

        // Another pairing makes another key.
        let (again, _) = try await pairNewWay()
        XCTAssertNotEqual(again.keyID, keyID)
        XCTAssertNotEqual(again.key, macSide.key)
    }

    /// A device of an earlier build on either side pairs the ADR-076 way, exchanging link keys.
    func testOlderDevicesStillPairTheOldWay() async throws {
        let shown = try PairingCode.generate(shownBy: Self.mac.serviceID, name: Self.mac.deviceName)
        let typed = try PairingCode.parse(try XCTUnwrap(shown.typed))
        let (oldPhone, oldPort, oldLog) = try await server(Self.phone, mode: .pairing(code: typed), offersPairKeys: false)
        let fromOld = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", oldPort), code: shown, ownIdentity: Self.mac, ownKey: Self.macKey, options: options(Self.mac)
        ) { _ in }
        XCTAssertNil(fromOld.keyID)
        XCTAssertEqual(fromOld.key, Self.phoneKey)
        try await oldLog.wait {
            $0 == .pairedBothWays(Peer(deviceID: Self.mac.deviceID, deviceName: "Ada’s Mac", model: "Mac14,2", key: Self.macKey, role: "mac"))
        }
        await oldPhone.stop()

        let shown2 = try PairingCode.generate(shownBy: Self.mac.serviceID, name: Self.mac.deviceName)
        let (newPhone, newPort, newLog) = try await server(Self.phone, mode: .pairing(code: try PairingCode.parse(try XCTUnwrap(shown2.typed))))
        let oldMac = try await LinkClient.pair(
            at: .hostPort("127.0.0.1", newPort), code: shown2, ownIdentity: Self.mac, ownKey: Self.macKey,
            options: options(Self.mac, usesPairKeys: false)
        ) { _ in }
        XCTAssertNil(oldMac.keyID)
        XCTAssertEqual(oldMac.key, Self.phoneKey)
        try await newLog.wait {
            $0 == .pairedBothWays(Peer(deviceID: Self.mac.deviceID, deviceName: "Ada’s Mac", model: "Mac14,2", key: Self.macKey, role: "mac"))
        }
        await newPhone.stop()
    }

    // MARK: - Connecting

    func testEachSideConnectsWithThePairKeyAndNotWithALinkKey() async throws {
        let (macSide, phoneSide) = try await pairNewWay()
        let phoneKeys = [try XCTUnwrap(phoneSide.pairKey)]
        let (phone, phonePort, phoneLog) = try await server(Self.phone, pairKeys: phoneKeys, acceptsLinkKey: false)

        let toPhone = try await connect(phonePort, Peer(macSide).credential)
        let listed = try await toPhone.list().map(\.id)
        XCTAssertEqual(listed, ["p1"])
        try await phoneLog.wait {
            if case .identified(let p) = $0 { return p.deviceID == Self.mac.deviceID }
            return false
        }
        await toPhone.close()

        do {
            _ = try await connect(phonePort, .linkKey(Self.phoneKey))
            XCTFail("the phone accepts only pair keys now")
        } catch LinkClientError.transport(.connectFailed) {}
        var wrongSecret = try XCTUnwrap(Peer(macSide).pairKey)
        wrongSecret.secret = Data(repeating: 9, count: 32)
        do {
            _ = try await connect(phonePort, .pairKey(wrongSecret))
            XCTFail("a wrong secret fails the handshake")
        } catch LinkClientError.transport(.connectFailed) {}
        await phone.stop()

        // The other way: the phone connects to the Mac with the same pair key.
        let (macServer, macPort, _) = try await server(
            Self.mac, key: Self.macKey, pairKeys: [try XCTUnwrap(Peer(macSide).pairKey)], acceptsLinkKey: false)
        let toMac = try await connect(macPort, phoneSide.credential, as: Self.phone)
        let fromMac = try await toMac.list().map(\.id)
        XCTAssertEqual(fromMac, ["p1"])
        await toMac.close()
        await macServer.stop()
    }

    /// A key is made for one direction's server: pointing it at the wrong device fails, so a
    /// connection cannot be turned back on the device that made it.
    func testAPairKeyOnlyOpensTheDeviceItWasMadeFor() async throws {
        let (macSide, phoneSide) = try await pairNewWay()
        // The Mac's own server holds the key; a connection meant for the phone redirected to it fails.
        let (macServer, macPort, _) = try await server(
            Self.mac, key: Self.macKey, pairKeys: [try XCTUnwrap(Peer(macSide).pairKey)], acceptsLinkKey: false)
        do {
            _ = try await connect(macPort, Peer(macSide).credential)
            XCTFail("a key derived for the phone must not open the Mac")
        } catch LinkClientError.transport(.connectFailed) {}
        await macServer.stop()
        _ = phoneSide
    }

    func testForgettingADeviceClosesItsConnectionAndRefusesTheNext() async throws {
        let (macSide, phoneSide) = try await pairNewWay()
        let (phone, port, log) = try await server(Self.phone, pairKeys: [try XCTUnwrap(phoneSide.pairKey)], acceptsLinkKey: false)
        let open = try await connect(port, Peer(macSide).credential)
        _ = try await open.list()

        try await phone.setKeys(pairKeys: [], acceptsLinkKey: false)
        try await log.wait { $0 == .disconnected }
        do {
            _ = try await open.list()
            XCTFail("the forgotten device's connection is closed")
        } catch {}
        do {
            _ = try await connect(port, Peer(macSide).credential)
            XCTFail("the forgotten device cannot connect again")
        } catch LinkClientError.transport(.connectFailed) {}
        await phone.stop()
    }

    /// Migration: a device paired before pair keys keeps its link key while any such device is
    /// paired; once none is, the link key is no longer accepted and its open connection ends,
    /// while pair keys keep working on the same port.
    func testLinkKeyDevicesKeepWorkingUntilTheLastOneGoes() async throws {
        let (macSide, phoneSide) = try await pairNewWay()
        let pairKey = try XCTUnwrap(phoneSide.pairKey)
        let (phone, port, _) = try await server(Self.phone, pairKeys: [pairKey], acceptsLinkKey: true)

        let old = try await connect(port, .linkKey(Self.phoneKey), as: Self.ipad)
        let oldList = try await old.list().map(\.id)
        XCTAssertEqual(oldList, ["p1"])
        let new = try await connect(port, Peer(macSide).credential)
        _ = try await new.list()

        try await phone.setKeys(pairKeys: [pairKey], acceptsLinkKey: false)
        do {
            _ = try await old.list()
            XCTFail("the link key's connection ends when it is no longer accepted")
        } catch {}
        do {
            _ = try await connect(port, .linkKey(Self.phoneKey), as: Self.ipad)
            XCTFail("the link key is no longer accepted")
        } catch LinkClientError.transport(.connectFailed) {}
        let stillOpen = try await new.list().map(\.id)
        XCTAssertEqual(stillOpen, ["p1"], "a pair key's connection stays")
        let again = try await connect(port, Peer(macSide).credential)
        let againList = try await again.list().map(\.id)
        XCTAssertEqual(againList, ["p1"], "the listener came back on the same port")
        await again.close()
        await new.close()
        await phone.stop()
    }

    // MARK: - Proof in hello

    func testAReplacedLinkKeyReachesTheRunningServer() async throws {
        let (server, port, _) = try await server(Self.phone)
        let new = Data(repeating: 9, count: 32)
        try await server.setKeys(pairKeys: [], acceptsLinkKey: false)
        try await server.setKeys(pairKeys: [], acceptsLinkKey: true, linkKey: new)
        let client = try await connect(port, .linkKey(new))
        _ = try await client.list()
        await client.close()
        do {
            _ = try await connect(port, .linkKey(Self.phoneKey))
            XCTFail("the old link key still opens the server")
        } catch {}
        await server.stop()
    }

    func testStoppingDoesNotWaitForADeviceThatStoppedReading() async throws {
        try Fixture.project(in: dir, folder: "Big.sc", id: "big", files: ["tracks/a.bin": Data(count: 64 << 20)])
        let (server, port, _) = try await server(Self.phone)
        let nw = NWConnection(
            host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!,
            using: LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Self.phoneKey))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, app: Self.mac.app, deviceID: Self.mac.deviceID, deviceName: "Mac")))
        _ = try await conn.receiveFrame(maxChunk: 1 << 20)
        try await conn.send(.manifest(ManifestRequest(id: 2, project: "big")))
        guard case .manifestOK(let m) = try await reply(conn) else { return XCTFail("no manifest") }
        try await conn.send(.get(GetRequest(id: 3, project: "big", rev: m.rev, path: "tracks/a.bin", offset: 0)))
        try await Task.sleep(for: .seconds(1))
        let started = ContinuousClock.now
        await server.stop()
        XCTAssertLessThan(ContinuousClock.now - started, .seconds(5))
        conn.cancel()
    }

    func raw(_ port: UInt16, _ key: LinkPairKey) async throws -> FramedConnection {
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: key.pskIdentity, key: key.psk(serverID: Self.phone.deviceID)))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        return conn
    }

    func reply(_ conn: FramedConnection) async throws -> Message {
        let f = try await conn.receiveFrame(maxChunk: FrameLimits.defaultMaxChunk, timeout: .seconds(5))
        guard case .json(let json) = f else { throw LinkTransportError.closed }
        return try Message.decode(json)
    }

    /// A paired device cannot pose as another: it would need that pair's key to prove it on its
    /// own TLS session.
    func testHelloMustProveThePairKeyItNames() async throws {
        let a = LinkPairKey(id: "aaaaaaaaaaaaaaaa", secret: Data(repeating: 1, count: 32), deviceID: Self.mac.deviceID)
        let b = LinkPairKey(id: "bbbbbbbbbbbbbbbb", secret: Data(repeating: 2, count: 32), deviceID: Self.ipad.deviceID)
        let (phone, port, _) = try await server(Self.phone, pairKeys: [a, b], acceptsLinkKey: false)

        // Connected with A, claiming B with A's proof.
        let conn = try await raw(port, a)
        let ekm = try XCTUnwrap(conn.exporter(LinkPairKey.exporterLabel))
        try await conn.send(.hello(Hello(id: 1, app: "raw", deviceID: Self.ipad.deviceID, keyID: b.id, keyProof: a.proof(serverID: Self.phone.deviceID, exporter: ekm))))
        guard case .error(let e) = try await reply(conn) else { return XCTFail("no refusal") }
        XCTAssertEqual(e.code, .badRequest)

        // A proof from another session does not carry over.
        let first = try await raw(port, a)
        let stale = a.proof(serverID: Self.phone.deviceID, exporter: try XCTUnwrap(first.exporter(LinkPairKey.exporterLabel)))
        let second = try await raw(port, a)
        try await second.send(.hello(Hello(id: 1, app: "raw", keyID: a.id, keyProof: stale)))
        guard case .error = try await reply(second) else { return XCTFail("a replayed proof must fail") }

        // The right key with someone else's device id.
        let liar = try await raw(port, a)
        let proof = a.proof(serverID: Self.phone.deviceID, exporter: try XCTUnwrap(liar.exporter(LinkPairKey.exporterLabel)))
        try await liar.send(.hello(Hello(id: 1, app: "raw", deviceID: Self.ipad.deviceID, keyID: a.id, keyProof: proof)))
        guard case .error(let e3) = try await reply(liar) else { return XCTFail("a claimed id must match the key's") }
        XCTAssertEqual(e3.code, .badRequest)

        // No key named on a server that takes only pair keys.
        let silent = try await raw(port, a)
        try await silent.send(.hello(Hello(id: 1, app: "raw")))
        guard case .error = try await reply(silent) else { return XCTFail("a pair key connection must name its key") }

        // Done right, the connection is A's device whatever hello says.
        let honest = try await raw(port, a)
        let p = a.proof(serverID: Self.phone.deviceID, exporter: try XCTUnwrap(honest.exporter(LinkPairKey.exporterLabel)))
        try await honest.send(.hello(Hello(id: 1, app: "raw", keyID: a.id, keyProof: p)))
        guard case .helloOK = try await reply(honest) else { return XCTFail("a proven key is welcome") }
        for c in [conn, first, second, liar, silent, honest] { c.cancel() }
        await phone.stop()
    }

    /// The server records the client only when `pair_done` carries a confirmation that checks out.
    func testPairDoneWithoutTheClientsConfirmationRecordsNothing() async throws {
        let shown = try PairingCode.generate(shownBy: Self.mac.serviceID, name: Self.mac.deviceName)
        let code = try PairingCode.parse(try XCTUnwrap(shown.typed))
        let (phone, port, log) = try await server(Self.phone, mode: .pairing(code: code))
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!), using: LinkTLS.parameters(identity: code.pskIdentity, key: code.psk))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(Hello(id: 1, role: "mac", app: "raw", deviceID: Self.mac.deviceID, deviceName: "Raw Mac", model: "Mac14,2")))
        guard case .helloOK(let hello) = try await reply(conn) else { return XCTFail("no hello_ok") }
        XCTAssertTrue(hello.features.contains(LinkFeature.pairKeys))
        let exchange = PairingExchange()
        try await conn.send(
            .pair(PairRequest(
                id: 2, macID: Self.mac.serviceID, macName: "Raw Mac", deviceID: Self.mac.deviceID, deviceName: "Raw Mac", model: "Mac14,2",
                role: "mac", epk: exchange.publicKey, features: [LinkFeature.pairKeys])))
        guard case .pairOK(let ok) = try await reply(conn) else { return XCTFail("no pair_ok") }
        XCTAssertNotNil(ok.keyID)
        XCTAssertNil(ok.sealed)
        XCTAssertNil(ok.key)
        try await conn.send(.pairDone(PairDone(confirm: Data(repeating: 0, count: 32))))
        try await log.wait { $0 == .pairingFailed("bad_key") }
        let saved = await Self.pairedPeer(log)
        XCTAssertNil(saved)
        conn.cancel()
        await phone.stop()
    }

    static let pairA = LinkPairKey(id: "aaaaaaaaaaaaaaaa", secret: Data(repeating: 1, count: 32), deviceID: mac.deviceID)

    func rawLink(_ port: UInt16, _ hello: Hello) async throws -> FramedConnection {
        let nw = NWConnection(
            to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!),
            using: LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Self.phoneKey))
        let conn = FramedConnection(nw)
        try await conn.start(timeout: .seconds(5))
        try await conn.send(.hello(hello))
        return conn
    }

    func testAPairKeyConnectionCannotPassForADevicePairedTheOldWay() async throws {
        let (phone, port, _) = try await server(Self.phone, pairKeys: [Self.pairA], acceptsLinkKey: true)
        for claimed in [Self.ipad.deviceID, nil] {
            let conn = try await raw(port, Self.pairA)
            try await conn.send(.hello(Hello(id: 1, app: "raw", deviceID: claimed)))
            guard case .error(let e) = try await reply(conn) else { return XCTFail("welcomed as \(claimed ?? "nobody")") }
            XCTAssertEqual(e.code, .badRequest)
            conn.cancel()
        }
        await phone.stop()
    }

    /// Old peers: a device paired the old way still connects with the link key, and so does a G.5
    /// Mac, which says no id. Neither may say it is a device that has a pair key.
    func testTheLinkKeyOpensTheServerForOldDevicesOnly() async throws {
        let (phone, port, _) = try await server(Self.phone, pairKeys: [Self.pairA], acceptsLinkKey: true)
        for hello in [Hello(id: 1, app: "old", deviceID: Self.ipad.deviceID), Hello(id: 1, app: "g5")] {
            let conn = try await rawLink(port, hello)
            guard case .helloOK = try await reply(conn) else { return XCTFail("an old device is welcome") }
            conn.cancel()
        }
        let liar = try await rawLink(port, Hello(id: 1, app: "raw", deviceID: Self.mac.deviceID))
        guard case .error(let e) = try await reply(liar) else { return XCTFail("the Mac has a pair key and would use it") }
        XCTAssertEqual(e.code, .badRequest)
        liar.cancel()
        await phone.stop()
    }

    func testForgettingADeviceClosesAConnectionThatHasNotSaidHello() async throws {
        let (phone, port, log) = try await server(Self.phone, pairKeys: [Self.pairA], acceptsLinkKey: true)
        let old = try await connect(port, .linkKey(Self.phoneKey), as: Self.ipad)
        _ = try await old.list()
        let quiet = try await raw(port, Self.pairA)
        try await Task.sleep(for: .milliseconds(200))

        try await phone.setKeys(pairKeys: [], acceptsLinkKey: true)
        do {
            _ = try await quiet.receiveFrame(maxChunk: 1 << 20, timeout: .seconds(3))
            XCTFail("nothing to read")
        } catch let e as LinkTransportError {
            XCTAssertNotEqual(e, .timeout, "the forgotten device's connection is still open")
        }
        let still = try await old.list().map(\.id)
        XCTAssertEqual(still, ["p1"])
        let gone = await log.count { $0 == .disconnected }
        XCTAssertEqual(gone, 0)
        await old.close()
        await phone.stop()
    }

    func testTheHandshakeNamesTheKeyOverIPv4AndIPv6() async throws {
        for host in [NWEndpoint.Host.ipv4(.loopback), .ipv6(.loopback)] {
            let keys = HandshakeKeys()
            let params = LinkTLS.parameters(psks: [(LinkConstants.linkIdentity, Self.phoneKey), (Self.pairA.pskIdentity, Self.pairA.secret)])
            keys.watch(params)
            params.requiredInterfaceType = .loopback
            params.requiredLocalEndpoint = .hostPort(host: host, port: .any)
            let listener = try NWListener(using: params)
            let seen = Box<[HandshakeKey?]>([])
            listener.newConnectionHandler = { nw in
                let conn = FramedConnection(nw)
                Task {
                    try? await conn.start(timeout: .seconds(5))
                    seen.set(seen.get + [keys.take(nw.endpoint)])
                    try? await conn.send(.ping(Ping(id: 1)))
                }
            }
            let port: UInt16 = try await withCheckedThrowingContinuation { c in
                let once = OneShot(c)
                listener.stateUpdateHandler = { [weak listener] state in
                    if case .ready = state { once.resume(.success(listener?.port?.rawValue ?? 0)) }
                    if case .failed(let e) = state { once.resume(.failure(e)) }
                }
                listener.start(queue: .global())
            }
            for (identity, key) in [(Self.pairA.pskIdentity, Self.pairA.secret), (LinkConstants.linkIdentity, Self.phoneKey)] {
                let conn = FramedConnection(
                    NWConnection(
                        to: .hostPort(host: host, port: NWEndpoint.Port(rawValue: port)!), using: LinkTLS.parameters(identity: identity, key: key)))
                try await conn.start(timeout: .seconds(5))
                _ = try await conn.receiveFrame(maxChunk: 1 << 20, timeout: .seconds(5))
                conn.cancel()
            }
            XCTAssertEqual(seen.get, [.named(Self.pairA.pskIdentity), .named(LinkConstants.linkIdentity)], "\(host)")
            listener.cancel()
        }
    }

    func testReadingTheKeyFromAHandshake() {
        func record(_ type: UInt8, _ body: [UInt8]) -> [UInt8] { [type, 3, 3, UInt8(body.count >> 8), UInt8(body.count & 0xff)] + body }
        func message(_ type: UInt8, _ body: [UInt8]) -> [UInt8] { [type, 0, UInt8(body.count >> 8), UInt8(body.count & 0xff)] + body }
        let hello = message(1, [UInt8](repeating: 7, count: 300))
        let exchange = message(16, [0, 9] + Array("sc-link-1".utf8))

        var whole = ClientHandshake()
        XCTAssertNil(whole.read(Data(record(22, hello))))
        XCTAssertEqual(whole.read(Data(record(22, exchange) + record(20, [1]))), .named("sc-link-1"))

        var pieces = ClientHandshake()
        let split = record(22, hello) + record(21, [1, 90]) + record(22, Array(exchange.prefix(6))) + record(22, Array(exchange.dropFirst(6)))
        var found: [HandshakeKey] = []
        for byte in split { if let key = pieces.read(Data([byte])) { found.append(key) } }
        XCTAssertEqual(found, [.named("sc-link-1")])

        var none = ClientHandshake()
        XCTAssertEqual(none.read(Data(record(22, hello) + record(20, [1]))), .unnamed)
        var wrong = ClientHandshake()
        XCTAssertEqual(wrong.read(Data(record(22, message(16, [0, 200, 1])))), .unnamed)
        var endless = ClientHandshake()
        var last: HandshakeKey?
        for _ in 0..<20 where last == nil { last = endless.read(Data(record(22, [1, 0xff, 0xff, 0xff] + [UInt8](repeating: 0, count: 8000)))) }
        XCTAssertEqual(last, .unnamed)
    }

    func testKeyChangesAtTheSameTimeAllFinish() async throws {
        let (phone, port, _) = try await server(Self.phone, pairKeys: [], acceptsLinkKey: true)
        let changes = 8
        let finished = Counter()
        for _ in 0..<changes {
            Task {
                do { try await phone.setKeys(pairKeys: [], acceptsLinkKey: true) } catch { XCTFail("\(error)") }
                await finished.add(1)
            }
        }
        let deadline = ContinuousClock.now + .seconds(10)
        while await finished.values.count < changes, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(20)) }
        let count = await finished.values.count
        XCTAssertEqual(count, changes, "a key change never finished")

        try await phone.setKeys(pairKeys: [Self.pairA], acceptsLinkKey: false)
        var key = Self.pairA
        key.deviceID = Self.phone.deviceID
        let client = try await connect(port, .pairKey(key))
        let listed = try await client.list().map(\.id)
        XCTAssertEqual(listed, ["p1"])
        await client.close()
        await phone.stop()
    }

    func testStoppingWhileKeysChangeStaysStopped() async throws {
        for _ in 0..<5 {
            let (phone, port, _) = try await server(Self.phone, pairKeys: [], acceptsLinkKey: true)
            let change = Task { try await phone.setKeys(pairKeys: [], acceptsLinkKey: true) }
            await Task.yield()
            await phone.stop()
            try? await change.value
            try await Task.sleep(for: .milliseconds(100))
            do {
                let client = try await connect(port, .linkKey(Self.phoneKey))
                await client.close()
                return XCTFail("the stopped server listens again")
            } catch LinkClientError.transport {}
        }
    }
}
