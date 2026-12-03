import Foundation
import Network
import SCLinkProtocol

public enum LinkServerEvent: Equatable, Sendable {
    case listening(port: UInt16)
    case connected
    case disconnected
    /// Pairing finished: the Mac saved this phone (it sent `pair_done`).
    case paired(macID: String, macName: String)
    case markedDone(project: String, rev: String)
    case failed(String)
}

/// The phone side of the device link (G.5): one `NWListener`, one connection at a time.
public actor LinkServer {
    public enum Mode: Equatable, Sendable {
        /// Identity `sc-link-1`, key = the phone's link key.
        case normal
        /// Identity `sc-pair-1`, key = the scanned QR secret; TXT `pair=1`. The link key is handed
        /// over once, in `pair_ok`.
        case pairing(secret: Data)
    }

    public struct Configuration: Sendable {
        public var mode: Mode
        /// The phone's 32-byte link key.
        public var linkKey: Data
        /// 0 picks a free port.
        public var port: UInt16
        /// Advertise `_simplecapture._tcp` over Bonjour. Tests and the fixture never do.
        public var advertise: Bool
        /// Listen on 127.0.0.1 only (tests, fixture).
        public var loopbackOnly: Bool
        public var maxChunk: Int
        /// A session that sends nothing for this long is closed; the Mac pings every 10 s.
        public var idleTimeout: Duration

        public init(
            mode: Mode = .normal, linkKey: Data, port: UInt16 = 0, advertise: Bool = true, loopbackOnly: Bool = false,
            maxChunk: Int = FrameLimits.defaultMaxChunk, idleTimeout: Duration = .seconds(45)
        ) {
            self.mode = mode
            self.linkKey = linkKey
            self.port = port
            self.advertise = advertise
            self.loopbackOnly = loopbackOnly
            self.maxChunk = maxChunk
            self.idleTimeout = idleTimeout
        }
    }

    public nonisolated let events: AsyncStream<LinkServerEvent>
    private let eventSink: AsyncStream<LinkServerEvent>.Continuation
    private let provider: any ProjectProvider
    private let device: DeviceInfo
    private let config: Configuration
    private let queue = DispatchQueue(label: "sclink.listener")
    private var listener: NWListener?
    private var session: ServerSession?
    private var pairingConsumed = false

    public init(provider: any ProjectProvider, device: DeviceInfo, configuration: Configuration) {
        self.provider = provider
        self.device = device
        self.config = configuration
        (events, eventSink) = AsyncStream.makeStream(bufferingPolicy: .unbounded)
    }

    /// Starts listening and returns the port.
    public func start() async throws -> UInt16 {
        precondition(listener == nil, "LinkServer.start called twice")
        let identity: String
        let key: Data
        switch config.mode {
        case .normal:
            identity = LinkConstants.linkIdentity
            key = config.linkKey
        case .pairing(let secret):
            identity = LinkConstants.pairIdentity
            key = secret
        }
        let params = LinkTLS.parameters(identity: identity, key: key)
        params.allowLocalEndpointReuse = true
        let port = NWEndpoint.Port(rawValue: config.port) ?? .any
        if config.loopbackOnly {
            params.requiredInterfaceType = .loopback
            params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: port)
        }
        let listener = config.loopbackOnly ? try NWListener(using: params) : try NWListener(using: params, on: port)
        if config.advertise {
            var txt = NWTXTRecord()
            txt["v"] = "\(LinkConstants.protocolVersion)"
            txt["id"] = device.serviceID
            if case .pairing = config.mode { txt["pair"] = "1" }
            listener.service = NWListener.Service(
                name: device.deviceName, type: LinkConstants.serviceType, domain: LinkConstants.serviceDomain, txtRecord: txt)
        }
        listener.newConnectionHandler = { [weak self] conn in
            Task { await self?.accept(conn) }
        }
        self.listener = listener
        let queue = queue
        let bound: UInt16 = try await withCheckedThrowingContinuation { c in
            let once = OneShot(c)
            listener.stateUpdateHandler = { [weak self] state in
                switch state {
                case .ready: once.resume(.success(listener.port?.rawValue ?? 0))
                case .failed(let e), .waiting(let e):
                    once.resume(.failure(LinkTransportError.network("\(e)")))
                    Task { await self?.emit(.failed("\(e)")) }
                case .cancelled: once.resume(.failure(LinkTransportError.closed))
                default: break
                }
            }
            listener.start(queue: queue)
        }
        emit(.listening(port: bound))
        return bound
    }

    /// Says `bye{reason}` to the connected Mac and closes that connection; keeps listening.
    public func disconnect(reason: ByeReason) async {
        await session?.close(reason: reason)
    }

    /// Says `bye{reason}` to the connected Mac, if any, and stops listening.
    public func stop(reason: ByeReason = .user) async {
        listener?.newConnectionHandler = nil
        listener?.cancel()
        listener = nil
        await session?.close(reason: reason)
        session = nil
        eventSink.finish()
    }

    /// A connection takes the session slot only once its TLS handshake has finished, so a Mac
    /// with a wrong key never blocks the right one.
    private func accept(_ nw: NWConnection) async {
        let conn = FramedConnection(nw)
        Task {
            do {
                try await conn.start(timeout: .seconds(10))
            } catch {
                conn.cancel()
                return
            }
            await self.attach(conn)
        }
    }

    private func attach(_ conn: FramedConnection) async {
        guard session == nil, listener != nil else {
            Task.detached {
                try? await conn.send(.error(ErrorMessage(re: nil, code: .busy, message: "another Mac is connected")))
                conn.cancel()
            }
            return
        }
        let s = ServerSession(
            conn: conn, provider: provider, device: device, mode: config.mode, linkKey: config.linkKey,
            maxChunk: config.maxChunk, idleTimeout: config.idleTimeout,
            consumePairing: { [weak self] in await self?.consumePairing() ?? false },
            onEvent: { [weak self] e in Task { await self?.emit(e) } })
        session = s
        Task {
            await s.run()
            self.sessionEnded(s)
        }
    }

    /// The QR secret works once: the first `pair` request takes it, whatever happens next.
    private func consumePairing() -> Bool {
        guard !pairingConsumed else { return false }
        pairingConsumed = true
        return true
    }

    private func sessionEnded(_ s: ServerSession) {
        if session === s { session = nil }
        emit(.disconnected)
    }

    private func emit(_ e: LinkServerEvent) {
        eventSink.yield(e)
    }
}

/// One Mac's connection: reads requests and answers them, one at a time.
actor ServerSession {
    private let conn: FramedConnection
    private let provider: any ProjectProvider
    private let device: DeviceInfo
    private let mode: LinkServer.Mode
    private let linkKey: Data
    private let maxChunk: Int
    private let idleTimeout: Duration
    private let onEvent: @Sendable (LinkServerEvent) -> Void
    private var helloDone = false
    private let consumePairing: @Sendable () async -> Bool
    private var pendingPair: PairRequest?
    private var closed = false

    init(
        conn: FramedConnection, provider: any ProjectProvider, device: DeviceInfo, mode: LinkServer.Mode, linkKey: Data,
        maxChunk: Int, idleTimeout: Duration, consumePairing: @escaping @Sendable () async -> Bool, onEvent: @escaping @Sendable (LinkServerEvent) -> Void
    ) {
        self.conn = conn
        self.provider = provider
        self.device = device
        self.mode = mode
        self.linkKey = linkKey
        self.maxChunk = maxChunk
        self.idleTimeout = idleTimeout
        self.consumePairing = consumePairing
        self.onEvent = onEvent
    }

    /// Serves the connection, whose handshake has already finished, until either side closes it.
    func run() async {
        onEvent(.connected)
        while !closed {
            let frame: Frame
            do {
                frame = try await conn.receiveFrame(maxChunk: maxChunk, timeout: idleTimeout)
            } catch LinkTransportError.frame(let e) {
                try? await conn.send(.error(ErrorMessage(re: nil, code: e.code, message: "bad frame")))
                break
            } catch {
                break
            }
            guard case .json(let json) = frame else {
                try? await conn.send(.error(ErrorMessage(re: nil, code: .badRequest, message: "unexpected data frame")))
                break
            }
            let message: Message
            do {
                message = try Message.decode(json)
            } catch {
                try? await send(.error(ErrorMessage(re: nil, code: .badRequest, message: "\(error)")))
                continue
            }
            do {
                try await handle(message)
            } catch {
                break
            }
        }
        closed = true
        conn.cancel()
    }

    func close(reason: ByeReason) async {
        guard !closed else { return }
        closed = true
        try? await conn.send(.bye(Bye(reason: reason)))
        conn.cancel()
    }

    private func send(_ m: Message) async throws {
        guard !closed else { throw LinkTransportError.closed }
        try await conn.send(m)
    }

    private func fail(_ re: Int64?, _ code: LinkErrorCode, _ message: String) async throws {
        try await send(.error(ErrorMessage(re: re, code: code, message: message)))
    }

    private func handle(_ message: Message) async throws {
        if !helloDone {
            switch message {
            case .hello, .ping, .bye: break
            default:
                if let id = message.id { try await fail(id, .badRequest, "hello first") }
                return
            }
        }
        switch message {
        case .hello(let m):
            guard m.proto.contains(LinkConstants.protocolVersion) else {
                try await send(
                    .error(ErrorMessage(
                        re: m.id, code: .versionUnsupported, message: "this phone speaks protocol version 1",
                        min: LinkConstants.protocolVersion, max: LinkConstants.protocolVersion)))
                throw LinkTransportError.closed
            }
            helloDone = true
            try await send(
                .helloOK(HelloOK(
                    re: m.id, deviceID: device.deviceID, deviceName: device.deviceName, model: device.model, app: device.app,
                    maxChunk: maxChunk)))
        case .ping(let m):
            try await send(.pong(Pong(re: m.id)))
        case .bye:
            throw LinkTransportError.closed
        case .unknown(let t, let id):
            try await fail(id, .unknownType, "unknown message \(t)")
        case .pair(let m):
            try await pair(m)
        case .pairDone:
            if case .pairing = mode, let p = pendingPair {
                pendingPair = nil
                onEvent(.paired(macID: p.macID, macName: p.macName))
            }
        case .list(let m):
            guard try await normalMode(m.id) else { return }
            do {
                try await send(.listOK(ListOK(re: m.id, projects: try await provider.projects())))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .manifest(let m):
            guard try await normalMode(m.id) else { return }
            do {
                let files = try await manifest(m.project)
                try await send(
                    .manifestOK(ManifestOK(
                        re: m.id, project: m.project, rev: Rev.compute(files), totalBytes: files.reduce(0) { $0 + $1.bytes },
                        files: files)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .get(let m):
            guard try await normalMode(m.id) else { return }
            try await get(m)
        case .done(let m):
            guard try await normalMode(m.id) else { return }
            do {
                guard Rev.compute(try await manifest(m.project)) == m.rev else {
                    return try await fail(m.id, .changed, "the project changed")
                }
                try await provider.markDone(project: m.project, rev: m.rev)
                onEvent(.markedDone(project: m.project, rev: m.rev))
                try await send(.doneOK(DoneOK(re: m.id)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .helloOK, .listOK, .manifestOK, .getOK, .getEnd, .doneOK, .pong, .pairOK, .error:
            break
        }
    }

    private func normalMode(_ id: Int64) async throws -> Bool {
        guard case .normal = mode else {
            try await fail(id, .badRequest, "pairing only")
            return false
        }
        return true
    }

    private func pair(_ m: PairRequest) async throws {
        guard case .pairing = mode else { return try await fail(m.id, .badRequest, "not pairing") }
        guard Hex.isLowerHex(m.macID, count: 8) else { return try await fail(m.id, .badRequest, "bad mac_id") }
        guard await consumePairing() else { return try await fail(m.id, .badRequest, "this code was already used") }
        pendingPair = m
        try await send(
            .pairOK(PairOK(re: m.id, deviceID: device.deviceID, deviceName: device.deviceName, model: device.model, key: linkKey)))
    }

    private func manifest(_ project: String) async throws -> [FileEntry] {
        let files = try await provider.files(of: project).filter { LinkPath.isSent($0.path) && LinkPath.isValid($0.path) }
        return LinkPath.transferOrder(files)
    }

    private func get(_ m: GetRequest) async throws {
        let size: Int64
        let sha: String
        let reader: any ProjectFileReader
        do {
            if m.path == LinkConstants.posterPath {
                guard let data = try await provider.poster(of: m.project) else {
                    return try await fail(m.id, .notFound, "no poster")
                }
                guard m.offset >= 0, m.offset <= Int64(data.count) else { return try await fail(m.id, .badRequest, "bad offset") }
                size = Int64(data.count)
                sha = FileHash.sha256(of: data)
                reader = DataReader(data.subdata(in: Int(m.offset)..<data.count))
            } else {
                let files = try await manifest(m.project)
                guard Rev.compute(files) == m.rev else { return try await fail(m.id, .changed, "the project changed") }
                guard let entry = files.first(where: { $0.path == m.path }) else {
                    return try await fail(m.id, .notFound, "no such file")
                }
                guard m.offset >= 0, m.offset <= entry.bytes else { return try await fail(m.id, .badRequest, "bad offset") }
                size = entry.bytes
                sha = entry.sha256
                reader = try await provider.openFile(project: m.project, path: m.path, offset: m.offset)
            }
        } catch {
            return try await fail(m.id, Self.code(error), "\(error)")
        }
        try await send(.getOK(GetOK(re: m.id, bytes: size, offset: m.offset)))
        var left = size - m.offset
        do {
            while left > 0 {
                let chunk = try await reader.read(upTo: Int(min(Int64(maxChunk), left)))
                guard !closed else { throw LinkTransportError.closed }
                if chunk.isEmpty {
                    await reader.close()
                    return try await fail(m.id, .io, "the file is shorter than its manifest entry")
                }
                try await conn.send(.data(chunk))
                left -= Int64(chunk.count)
            }
        } catch let e as LinkTransportError {
            await reader.close()
            throw e
        } catch {
            await reader.close()
            return try await fail(m.id, .io, "\(error)")
        }
        await reader.close()
        try await send(.getEnd(GetEnd(re: m.id, sha256: sha)))
    }

    private static func code(_ error: any Error) -> LinkErrorCode {
        if let e = error as? ProviderError { return e.code }
        return .internal
    }
}

private final class DataReader: ProjectFileReader, @unchecked Sendable {
    private var data: Data
    private let lock = NSLock()

    init(_ data: Data) { self.data = data }

    func read(upTo count: Int) async throws -> Data {
        lock.withLock {
            let n = min(count, data.count)
            let out = data.prefix(n)
            data = data.dropFirst(n)
            return Data(out)
        }
    }

    func close() async {}
}
