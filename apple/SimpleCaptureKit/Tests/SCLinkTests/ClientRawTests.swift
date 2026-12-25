import Foundation
import Network
import SCLinkProtocol
import XCTest

@testable import SCLink

/// A hand-driven phone on 127.0.0.1 (no Bonjour) that checks what the client sends.
final class RawPhone: @unchecked Sendable {
    let listener: NWListener
    let port: UInt16
    private let accepted: AsyncStream<FramedConnection>
    private let queue = DispatchQueue(label: "sclink.rawphone")

    init() async throws {
        let params = LinkTLS.parameters(identity: LinkConstants.linkIdentity, key: Fixture.linkKey)
        params.requiredInterfaceType = .loopback
        params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
        let listener = try NWListener(using: params)
        let (stream, cont) = AsyncStream<FramedConnection>.makeStream()
        let queue = queue
        listener.newConnectionHandler = { nw in
            let conn = FramedConnection(nw)
            Task {
                try? await conn.start(timeout: .seconds(5))
                cont.yield(conn)
            }
        }
        port = try await withCheckedThrowingContinuation { c in
            let once = OneShot(c)
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: once.resume(.success(listener.port?.rawValue ?? 0))
                case .failed(let e), .waiting(let e): once.resume(.failure(e))
                case .cancelled: once.resume(.failure(LinkTransportError.closed))
                default: break
                }
            }
            listener.start(queue: queue)
        }
        self.listener = listener
        accepted = stream
    }

    /// Accepts the client and answers its `hello`.
    func accept(maxChunk: Int = FrameLimits.defaultMaxChunk, features: [String] = []) async throws -> FramedConnection {
        var it = accepted.makeAsyncIterator()
        guard let conn = await it.next() else { throw LinkTransportError.closed }
        guard case .hello(let h) = try await Self.message(conn) else { throw LinkTransportError.closed }
        try await conn.send(
            .helloOK(HelloOK(
                re: h.id, deviceID: Fixture.device.deviceID, deviceName: "Raw", model: "x", app: "raw", maxChunk: maxChunk, features: features)))
        return conn
    }

    static func message(_ conn: FramedConnection, timeout: Duration = .seconds(5)) async throws -> Message {
        let f = try await conn.receiveFrame(maxChunk: FrameLimits.defaultMaxChunk, timeout: timeout)
        guard case .json(let json) = f else { throw LinkTransportError.closed }
        return try Message.decode(json)
    }

    func stop() { listener.cancel() }
}

final class ClientRawTests: XCTestCase {
    func testClientAnswersABadFrameWithAnErrorThenCloses() async throws {
        let phone = try await RawPhone()
        async let accepted = phone.accept()
        let client = try await Fixture.connect(phone.port)
        let conn = try await accepted

        async let listed = client.list()
        guard case .list(let req) = try await RawPhone.message(conn) else { return XCTFail() }
        XCTAssertEqual(req.id, 2)
        try await conn.send(Data([0x07, 0, 0, 0, 1, 0xff]))
        do {
            _ = try await listed
            XCTFail("an unknown frame type ends the request")
        } catch LinkClientError.transport(.frame(let e)) {
            XCTAssertEqual(e.code, .unknownType)
        }
        guard case .error(let err) = try await RawPhone.message(conn) else { return XCTFail("the Mac says why it closes") }
        XCTAssertEqual(err.code, .unknownType)
        XCTAssertNil(err.re)
        conn.cancel()

        async let again = phone.accept()
        let second = try await Fixture.connect(phone.port)
        let conn2 = try await again
        async let listed2 = second.list()
        _ = try await RawPhone.message(conn2)
        try await conn2.send(FrameHeader(type: 1, length: UInt32(FrameLimits.maxJSON + 1)).encoded())
        do {
            _ = try await listed2
            XCTFail("an oversized frame ends the request")
        } catch LinkClientError.transport(.frame) {}
        guard case .error(let err2) = try await RawPhone.message(conn2) else { return XCTFail() }
        XCTAssertEqual(err2.code, .tooLarge)
        conn2.cancel()
        phone.stop()
    }

    func testIdlePingFollowsTheLastActivityByOneInterval() async throws {
        let phone = try await RawPhone()
        let interval = Duration.milliseconds(600)
        var options = Fixture.options
        options.pingInterval = interval
        async let accepted = phone.accept()
        let client = try await Fixture.connect(phone.port, options: options)
        let conn = try await accepted

        // A request early in the first interval: a fixed-tick pinger would skip the first tick
        // and ping almost two intervals after this reply.
        try await Task.sleep(for: .milliseconds(100))
        async let listed = client.list()
        guard case .list(let req) = try await RawPhone.message(conn) else { return XCTFail() }
        try await conn.send(.listOK(ListOK(re: req.id, projects: [])))
        let replied = ContinuousClock.now
        _ = try await listed

        guard case .ping(let p) = try await RawPhone.message(conn, timeout: .seconds(3)) else { return XCTFail("expected a ping") }
        let gap = ContinuousClock.now - replied
        XCTAssertGreaterThanOrEqual(gap, .milliseconds(500))
        XCTAssertLessThan(gap, .milliseconds(900), "pinged \(gap) after the last reply")
        try await conn.send(.pong(Pong(re: p.id)))

        await client.close()
        conn.cancel()
        phone.stop()
    }

    func testCloseEndsAPushToADeviceThatStoppedReading() async throws {
        let phone = try await RawPhone()
        async let accepted = phone.accept(features: [LinkFeature.push])
        let client = try await Fixture.connect(phone.port)
        let conn = try await accepted
        let dir = try Fixture.tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("Big.mp4")
        XCTAssertTrue(FileManager.default.createFile(atPath: file.path, contents: nil))
        let h = try FileHandle(forWritingTo: file)
        try h.truncate(atOffset: 200 << 20)
        try h.close()

        let sent = Box<Int64>(0)
        let push = Task { try await client.push(kind: .export, source: file) { sent.set($0.doneBytes) } }
        guard case .putBegin(let begin) = try await RawPhone.message(conn) else { return XCTFail() }
        try await conn.send(.putBeginOK(PutBeginOK(re: begin.id, token: String(repeating: "a", count: 32), have: [])))
        guard case .put(let put) = try await RawPhone.message(conn) else { return XCTFail() }
        try await conn.send(.putOK(PutOK(re: put.id)))
        var (last, since) = (Int64(0), ContinuousClock.now)
        while last == 0 || ContinuousClock.now - since < .seconds(3) {
            if sent.get != last { (last, since) = (sent.get, .now) }
            try await Task.sleep(for: .milliseconds(50))
        }
        XCTAssertLessThan(last, 200 << 20, "the copy is stuck partway")

        let closed = expectation(description: "closed")
        Task {
            await client.close(reason: .user)
            closed.fulfill()
        }
        await fulfillment(of: [closed], timeout: 10)
        conn.cancel()
        do {
            _ = try await push.value
            XCTFail("the push ends with the connection")
        } catch {}
        phone.stop()
    }
}
