import Foundation
import Network
import SCLinkProtocol
import Security

/// TLS 1.2 with a pre-shared key and the single cipher suite TLS_PSK_WITH_AES_128_GCM_SHA256, set
/// up as in Apple's "Building a custom peer-to-peer protocol" sample (G.5).
enum LinkTLS {
    static func parameters(identity: String, key: Data) -> NWParameters {
        parameters(psks: [(identity, key)])
    }

    /// A server may offer several keys (ADR-091): the handshake picks the one whose identity the
    /// client sends, and fails for any other identity or a wrong key.
    static func parameters(psks: [(identity: String, key: Data)]) -> NWParameters {
        let tls = NWProtocolTLS.Options()
        let sec = tls.securityProtocolOptions
        for (identity, key) in psks {
            let keyData = key.withUnsafeBytes { DispatchData(bytes: $0) }
            let identityData = Data(identity.utf8).withUnsafeBytes { DispatchData(bytes: $0) }
            sec_protocol_options_add_pre_shared_key(sec, keyData as __DispatchData, identityData as __DispatchData)
        }
        sec_protocol_options_append_tls_ciphersuite(sec, tls_ciphersuite_t(rawValue: UInt16(TLS_PSK_WITH_AES_128_GCM_SHA256))!)
        sec_protocol_options_set_min_tls_protocol_version(sec, .TLSv12)
        sec_protocol_options_set_max_tls_protocol_version(sec, .TLSv12)
        // ADR-091: every connection proves its key in a full handshake. A resumed session would
        // skip the PSK, so a device whose key was revoked could come back on a cached session.
        sec_protocol_options_set_tls_resumption_enabled(sec, false)
        sec_protocol_options_set_tls_tickets_enabled(sec, false)

        let tcp = NWProtocolTCP.Options()
        tcp.noDelay = true
        tcp.enableKeepalive = true
        tcp.keepaliveIdle = 15

        let params = NWParameters(tls: tls, tcp: tcp)
        params.includePeerToPeer = true
        return params
    }
}

/// Where a `LinkClient` connects: a Bonjour service from `LinkBrowser`, or a host and port
/// (`SC_LINK_ENDPOINT`, tests).
public struct LinkEndpoint: Hashable, Sendable, CustomStringConvertible {
    let nw: NWEndpoint

    init(_ nw: NWEndpoint) { self.nw = nw }

    public static func hostPort(_ host: String, _ port: UInt16) -> LinkEndpoint {
        LinkEndpoint(.hostPort(host: NWEndpoint.Host(host), port: NWEndpoint.Port(rawValue: port) ?? .any))
    }

    /// Parses `host:port` (an IPv6 host in brackets).
    public static func parse(_ text: String) -> LinkEndpoint? {
        guard let colon = text.lastIndex(of: ":"), let port = UInt16(text[text.index(after: colon)...]), port != 0
        else { return nil }
        var host = String(text[..<colon])
        if host.hasPrefix("["), host.hasSuffix("]") { host = String(host.dropFirst().dropLast()) }
        guard !host.isEmpty else { return nil }
        return .hostPort(host, port)
    }

    public var description: String { nw.debugDescription }
}

public enum LinkTransportError: Error, Equatable, Sendable {
    /// The TLS handshake or TCP connect failed (a wrong key ends here).
    case connectFailed(String)
    case closed
    case timeout
    case frame(FrameError)
    case network(String)
}

/// Resumes a continuation once, whichever callback gets there first.
final class OneShot<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<T, any Error>?

    init(_ c: CheckedContinuation<T, any Error>) { continuation = c }

    /// Returns whether this call resumed the continuation.
    @discardableResult
    func resume(_ result: Result<T, any Error>) -> Bool {
        lock.lock()
        let c = continuation
        continuation = nil
        lock.unlock()
        c?.resume(with: result)
        return c != nil
    }
}

/// Runs `body`; if it takes longer than `limit`, calls `onTimeout` (which must make `body`
/// return, for example by cancelling its connection) and throws `.timeout`.
func withTimeout<T: Sendable>(
    _ limit: Duration, onTimeout: @escaping @Sendable () -> Void, _ body: @escaping @Sendable () async throws -> T
) async throws -> T {
    try await withThrowingTaskGroup(of: T.self) { group in
        group.addTask { try await body() }
        group.addTask {
            try await Task.sleep(for: limit)
            onTimeout()
            throw LinkTransportError.timeout
        }
        defer { group.cancelAll() }
        return try await group.next()!
    }
}

/// One TLS connection carrying G.5 frames. Sends are issued in call order; callers serialize
/// receives.
final class FramedConnection: Sendable {
    let connection: NWConnection
    private let queue: DispatchQueue
    private let sendTimeout: DispatchTimeInterval

    init(_ connection: NWConnection, sendTimeout: DispatchTimeInterval = .seconds(Int(LinkConstants.requestTimeout.components.seconds))) {
        self.connection = connection
        self.sendTimeout = sendTimeout
        queue = DispatchQueue(label: "sclink.connection")
    }

    /// Starts the connection and waits for the TLS handshake. Fails on any error, including the
    /// `waiting` state a refused or misconfigured connection reports.
    func start(timeout: Duration) async throws {
        let conn = connection
        let queue = queue
        try await withTimeout(timeout, onTimeout: { conn.cancel() }) {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, any Error>) in
                let once = OneShot(c)
                conn.stateUpdateHandler = { state in
                    switch state {
                    case .ready: once.resume(.success(()))
                    case .failed(let e), .waiting(let e):
                        // Only while connecting: later the peer's close must not drop bytes still
                        // waiting to be read.
                        if once.resume(.failure(LinkTransportError.connectFailed("\(e)"))) { conn.cancel() }
                    case .cancelled: once.resume(.failure(LinkTransportError.closed))
                    default: break
                    }
                }
                conn.start(queue: queue)
            }
        }
    }

    /// Ends the connection when the other device stops reading. The bytes are handed over before
    /// this suspends, which keeps the order of the calls.
    func send(_ frame: Frame) async throws {
        let bytes = frame.encoded()
        let stuck = DispatchWorkItem { [connection] in connection.cancel() }
        queue.asyncAfter(deadline: .now() + sendTimeout, execute: stuck)
        defer { stuck.cancel() }
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, any Error>) in
            connection.send(
                content: bytes,
                completion: .contentProcessed { error in
                    if let error { c.resume(throwing: LinkTransportError.network("\(error)")) } else { c.resume() }
                })
        }
    }

    func send(_ message: Message) async throws {
        try await send(.message(message))
    }

    func receive(exactly count: Int) async throws -> Data {
        if count == 0 { return Data() }
        return try await withCheckedThrowingContinuation { (c: CheckedContinuation<Data, any Error>) in
            connection.receive(minimumIncompleteLength: count, maximumLength: count) { data, _, _, error in
                if let data, data.count == count {
                    c.resume(returning: data)
                } else if let error {
                    c.resume(throwing: LinkTransportError.network("\(error)"))
                } else {
                    c.resume(throwing: LinkTransportError.closed)
                }
            }
        }
    }

    /// Reads one frame. A header with an unknown type or an oversized length throws
    /// `.frame` before its payload is read.
    func receiveFrame(maxChunk: Int) async throws -> Frame {
        let header: FrameHeader
        let type: FrameType
        do {
            header = try FrameHeader.parse(try await receive(exactly: FrameLimits.headerSize))
            type = try header.check(maxChunk: maxChunk)
        } catch let e as FrameError {
            throw LinkTransportError.frame(e)
        }
        let payload = try await receive(exactly: Int(header.length))
        return type == .json ? .json(payload) : .data(payload)
    }

    func receiveFrame(maxChunk: Int, timeout: Duration) async throws -> Frame {
        let conn = connection
        return try await withTimeout(timeout, onTimeout: { conn.cancel() }) {
            try await self.receiveFrame(maxChunk: maxChunk)
        }
    }

    /// Says `bye` and closes. A device that stopped reading never takes the bye: cancelling is
    /// what ends the send.
    func close(saying reason: ByeReason) async {
        let deadline = Task {
            try? await Task.sleep(for: .seconds(1))
            cancel()
        }
        try? await send(.bye(Bye(reason: reason)))
        deadline.cancel()
        cancel()
    }

    func cancel() {
        connection.cancel()
    }
}
