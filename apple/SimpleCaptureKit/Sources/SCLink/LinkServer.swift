import CryptoKit
import Foundation
import Network
import SCLinkProtocol

/// Who is connected, from its `hello` (ADR-076). A G.5 Mac sends only `role` and `app`.
public struct ConnectedPeer: Equatable, Sendable {
    /// `mac`, `phone` or `peer`.
    public var role: String
    public var app: String
    public var deviceID: String?
    public var deviceName: String?
    public var model: String?
    /// The pair key the connection proved (ADR-091): `deviceID` is then certain. Nil for a
    /// connection made with the link key, whose `deviceID` is only what the device said.
    public var pairKeyID: String?

    public init(
        role: String, app: String, deviceID: String? = nil, deviceName: String? = nil, model: String? = nil, pairKeyID: String? = nil
    ) {
        self.role = role
        self.app = app
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.pairKeyID = pairKeyID
    }
}

public enum LinkServerEvent: Equatable, Sendable {
    case listening(port: UInt16)
    case connected
    /// The connected device said who it is (ADR-076), so a UI can say "Connected to Ada's Mac".
    case identified(ConnectedPeer)
    case disconnected
    /// Pairing finished one way: the client saved this device (it sent `pair_done`) but sent no
    /// key of its own (a G.5 Mac, or a client that did not offer one), so this device cannot
    /// connect back to it.
    case paired(macID: String, macName: String)
    /// Pairing finished both ways (ADR-076): the client saved this device and handed over its own
    /// link key, sealed. Save `peer` (for example in a `PeerStore`) to connect to it later.
    case pairedBothWays(Peer)
    /// Pairing stopped without a pairing: `wrong_code` after `maxFailedPairingHandshakes` failed
    /// TLS handshakes with a typed code, or `bad_key` when the client's sealed key or
    /// confirmation did not check out. The code is spent either way.
    case pairingFailed(String)
    case markedDone(project: String, rev: String)
    /// A push landed (or was already there) under `name`.
    case received(kind: PushKind, name: String, already: Bool)
    /// Bytes of an item moving through this server (ADR-091): a push being received, or a
    /// project's files or a video being copied by the connected device. Sent when the item
    /// starts moving (a resumed item starts above 0), at most every
    /// `Configuration.progressInterval` while it moves, and when its last byte has moved.
    case transferProgress(ServedTransfer)
    /// The item stopped moving on this connection: `completed` when every byte arrived (a push
    /// landed, a copied project was marked `done`, a video went out whole, or all bytes had moved
    /// when the connection ended); otherwise the push was cancelled, failed to land, or the
    /// connection ended early (the other device may resume it, with the same `id`).
    case transferEnded(ServedTransfer, completed: Bool)
    case failed(String)
}

/// The serving side of the device link (G.5): one `NWListener`. Since ADR-082 it serves up to
/// `maxSessions` connections at once (one while pairing), so a Mac can list projects and videos
/// and copy at the same moment, and moves at most one transfer per project, video or push at a
/// time. `connected` is reported when the first connection opens and `disconnected` when the
/// last one closes.
public actor LinkServer {
    public enum Mode: Equatable, Sendable {
        /// Identity `sc-link-1`, key = this device's link key (while `acceptsLinkKey`), and
        /// identity `sc-link-2.<id>` for each pair key (ADR-091).
        case normal
        /// The code this device scanned or a person typed: identity `sc-pair-1` (an `SCPAIR1`
        /// code, key = its secret) or `sc-pair-2` (an `SCPAIR2` code, key derived from it); TXT
        /// `pair=1`. The link key is handed over once, in `pair_ok`: sealed when the client sends
        /// `epk` (always, for an `SCPAIR2` code), in the clear for a G.5 client. A client that
        /// also sends `pair_key` is reported with `pairedBothWays`.
        case pairing(code: PairingCode)

        /// G.5 pairing with a scanned `SCPAIR1` secret (32 bytes); the same as
        /// `.pairing(code:)` with that code. Given the `secret` of an `SCPAIR2` code (its ten
        /// characters) it listens with that code; anything else can never pair.
        public static func pairing(secret: Data) -> Mode {
            // The id is not used by the listening side.
            if let code = try? PairingCode(secret: secret, macID: "00000000", macName: "") { return .pairing(code: code) }
            if let code = try? PairingCode.parse(String(decoding: secret, as: UTF8.self)) { return .pairing(code: code) }
            return .pairing(code: try! PairingCode(secret: Data(SHA256.hash(data: secret)), macID: "00000000", macName: ""))
        }
    }

    public struct Configuration: Sendable {
        public var mode: Mode
        /// This device's 32-byte link key: handed to a device that pairs the G.5 or ADR-076 way,
        /// and accepted from devices paired that way while `acceptsLinkKey`.
        public var linkKey: Data
        /// ADR-091: the keys made with each device paired since, which `.normal` accepts.
        public var pairKeys: [LinkPairKey]
        /// ADR-091: accept `sc-link-1` with `linkKey`. Keep it on while any paired device was
        /// paired before pair keys (`PeerStore.serverKeys`); off, only pair keys connect.
        public var acceptsLinkKey: Bool
        /// ADR-091: offer `pair_keys` when pairing. Off (the default, so an app that has not
        /// adopted pair keys keeps pairing as before) pairs the ADR-076 way.
        public var offersPairKeys: Bool
        /// 0 picks a free port.
        public var port: UInt16
        /// Advertise `_simplecapture._tcp` over Bonjour. Tests and the fixture never do.
        public var advertise: Bool
        /// Listen on 127.0.0.1 only (tests, fixture).
        public var loopbackOnly: Bool
        public var maxChunk: Int
        /// A session that sends nothing for this long is closed; the Mac pings every 10 s.
        public var idleTimeout: Duration
        /// With a typed (`SCPAIR2`) code, pairing stops after this many failed TLS handshakes:
        /// each is one online guess of the code (ADR-076).
        public var maxFailedPairingHandshakes: Int
        /// Connections served at once in `.normal` mode (ADR-082); one more is answered `busy`.
        /// A pairing listener always serves one.
        public var maxSessions: Int
        /// More Bonjour TXT keys, such as `cap` (ADR-086); `v`, `id` and `pair` are the server's
        /// own and cannot be replaced. Change them while listening with `setTXT`.
        public var txt: [String: String]
        /// The host clock that times pings (`pong.t2`, `t3`); tests give it an offset.
        public var clock: @Sendable () -> Int64
        /// At most one `transferProgress` per item this often (ADR-091), besides its first and
        /// last.
        public var progressInterval: Duration

        public init(
            mode: Mode = .normal, linkKey: Data, port: UInt16 = 0, advertise: Bool = true, loopbackOnly: Bool = false,
            maxChunk: Int = FrameLimits.defaultMaxChunk, idleTimeout: Duration = .seconds(45), maxFailedPairingHandshakes: Int = 3,
            maxSessions: Int = 4, txt: [String: String] = [:], clock: @escaping @Sendable () -> Int64 = HostClock.nowNs,
            progressInterval: Duration = .milliseconds(250), pairKeys: [LinkPairKey] = [], acceptsLinkKey: Bool = true,
            offersPairKeys: Bool = false
        ) {
            self.mode = mode
            self.linkKey = linkKey
            self.pairKeys = pairKeys
            self.acceptsLinkKey = acceptsLinkKey
            self.offersPairKeys = offersPairKeys
            self.port = port
            self.advertise = advertise
            self.loopbackOnly = loopbackOnly
            self.maxChunk = maxChunk
            self.idleTimeout = idleTimeout
            self.maxFailedPairingHandshakes = maxFailedPairingHandshakes
            self.maxSessions = maxSessions
            self.txt = txt
            self.clock = clock
            self.progressInterval = progressInterval
        }
    }

    public nonisolated let events: AsyncStream<LinkServerEvent>
    private let eventSink: AsyncStream<LinkServerEvent>.Continuation
    private let provider: any ProjectProvider
    private let exports: (any ExportProvider)?
    private let receiver: (any LinkReceiver)?
    private let remote: (any RemoteControlProvider)?
    private let capture: (any CaptureProvider)?
    private let inbox: StagingInbox?
    private let device: DeviceInfo
    private var config: Configuration
    private var txt: [String: String]
    /// What `.normal` accepts now (ADR-091); `setKeys` changes it.
    private var pairKeys: [LinkPairKey]
    private var acceptsLinkKey: Bool
    private var boundPort: UInt16 = 0
    private let queue = DispatchQueue(label: "sclink.listener")
    private var listener: NWListener?
    private var sessions: [ServerSession] = []
    /// Who moves each project, video or push now (ADR-082): key -> session and its device id.
    private var transfers: [String: (session: ServerSession, device: String?)] = [:]
    private var pairingConsumed = false
    private var failedHandshakes = 0
    private var stopped = false
    private var opening = false
    private var waitingToOpen: [CheckedContinuation<Void, Never>] = []

    /// `exports` turns on feature `exports` and `receiver` feature `push` (ADR-074), `remote`
    /// feature `remote` while it is enabled (ADR-085), `capture` features `capture` and `clock`
    /// (ADR-086); `hello_ok` lists the features present.
    /// Pushes are staged under `stagingRoot` (default: a folder in the temporary directory); put
    /// it on the receiver's volume so landing is a rename.
    public init(
        provider: any ProjectProvider, exports: (any ExportProvider)? = nil, receiver: (any LinkReceiver)? = nil,
        remote: (any RemoteControlProvider)? = nil, capture: (any CaptureProvider)? = nil, stagingRoot: URL? = nil,
        device: DeviceInfo, configuration: Configuration
    ) {
        self.provider = provider
        self.exports = exports
        self.receiver = receiver
        self.remote = remote
        self.capture = capture
        inbox = receiver.map { _ in
            StagingInbox(root: stagingRoot ?? FileManager.default.temporaryDirectory.appendingPathComponent("sc-link-staging"))
        }
        self.device = device
        self.config = configuration
        txt = configuration.txt
        pairKeys = configuration.pairKeys
        acceptsLinkKey = configuration.acceptsLinkKey
        (events, eventSink) = AsyncStream.makeStream(bufferingPolicy: .unbounded)
    }

    /// Starts listening and returns the port.
    public func start() async throws -> UInt16 {
        precondition(listener == nil, "LinkServer.start called twice")
        await takeTurn()
        defer { endTurn() }
        guard !stopped else { throw LinkTransportError.closed }
        let bound = try await listen(on: config.port)
        boundPort = bound
        emit(.listening(port: bound))
        return bound
    }

    /// The TLS keys this server accepts now.
    private func psks() -> [(identity: String, key: Data)] {
        switch config.mode {
        case .pairing(let code):
            return [(code.pskIdentity, code.psk)]
        case .normal:
            var out: [(identity: String, key: Data)] = acceptsLinkKey ? [(LinkConstants.linkIdentity, config.linkKey)] : []
            for k in pairKeys where LinkPairKey.isValidID(k.id) && k.secret.count == LinkConstants.keyLength {
                out.append((k.pskIdentity, k.psk(serverID: device.deviceID)))
            }
            // With nothing to accept, a key nobody has keeps the listener valid and refuses all.
            if out.isEmpty { out.append(("sc-link-none", SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) })) }
            return out
        }
    }

    private func listen(on portNumber: UInt16) async throws -> UInt16 {
        let params = LinkTLS.parameters(psks: psks())
        params.allowLocalEndpointReuse = true
        let handshakes = HandshakeKeys()
        if case .normal = config.mode { handshakes.watch(params) }
        let port = NWEndpoint.Port(rawValue: portNumber) ?? .any
        if config.loopbackOnly {
            params.requiredInterfaceType = .loopback
            params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: port)
        }
        let listener = config.loopbackOnly ? try NWListener(using: params) : try NWListener(using: params, on: port)
        if config.advertise { listener.service = service() }
        listener.newConnectionHandler = { [weak self] conn in
            Task { await self?.accept(conn, handshakes) }
        }
        self.listener = listener
        let queue = queue
        return try await withCheckedThrowingContinuation { c in
            let once = OneShot(c)
            listener.stateUpdateHandler = { [weak self, weak listener] state in
                switch state {
                case .ready: once.resume(.success(listener?.port?.rawValue ?? 0))
                case .failed(let e), .waiting(let e):
                    once.resume(.failure(LinkTransportError.network("\(e)")))
                    Task { await self?.listenerFailed(listener, "\(e)") }
                case .cancelled: once.resume(.failure(LinkTransportError.closed))
                default: break
                }
            }
            listener.start(queue: queue)
        }
    }

    private func listenerFailed(_ l: NWListener?, _ why: String) {
        // A listener this server replaced may report on its way out; only the current one counts.
        guard let l, l === listener else { return }
        emit(.failed(why))
    }

    /// Changes the keys `.normal` accepts (ADR-091), for example after a pairing or after
    /// forgetting a device. The listener is replaced on the same port (Network.framework fixes a
    /// listener's keys when it is made); open connections stay, except those made with a key
    /// that is no longer accepted, which are closed at once: a forgotten device loses its
    /// connection as well as the next one. `linkKey` replaces this device's link key when given.
    public func setKeys(pairKeys: [LinkPairKey], acceptsLinkKey: Bool, linkKey: Data? = nil) async throws {
        if let linkKey { config.linkKey = linkKey }
        let kept = Set(pairKeys.map(\.id))
        let removed = self.pairKeys.contains { !kept.contains($0.id) }
        self.pairKeys = pairKeys
        self.acceptsLinkKey = acceptsLinkKey
        guard case .normal = config.mode else { return }
        for s in sessions where await s.isRevoked(kept: kept, acceptsLinkKey: acceptsLinkKey, removed: removed) { await s.abort() }
        await takeTurn()
        defer { endTurn() }
        guard !stopped, boundPort != 0 else { return }
        listener?.newConnectionHandler = nil
        listener?.stateUpdateHandler = nil
        listener?.cancel()
        listener = nil
        var lastError: (any Error)?
        for attempt in 0..<20 {
            do {
                _ = try await listen(on: boundPort)
                return
            } catch {
                guard !stopped else { return }
                lastError = error
                listener?.cancel()
                listener = nil
                try? await Task.sleep(for: .milliseconds(attempt < 5 ? 20 : 100))
                guard !stopped else { return }
            }
        }
        emit(.failed("cannot listen again with the new keys: \(lastError.map { "\($0)" } ?? "unknown")"))
        throw lastError ?? LinkTransportError.closed
    }

    private func takeTurn() async {
        if opening { await withCheckedContinuation { waitingToOpen.append($0) } }
        opening = true
    }

    private func endTurn() {
        if waitingToOpen.isEmpty { opening = false } else { waitingToOpen.removeFirst().resume() }
    }

    /// The Bonjour TXT record the server advertises (or would, with `advertise` off).
    public func advertisedTXT() -> [String: String] {
        var out = txt
        out["v"] = "\(LinkConstants.protocolVersion)"
        out["id"] = device.serviceID
        out["pair"] = nil
        if case .pairing = config.mode { out["pair"] = "1" }
        return out
    }

    /// Replaces the extra TXT keys (`Configuration.txt`) and, while advertising, the Bonjour
    /// service with them, for example `["cap": "mc"]` while the phone waits for a Mac and `[:]`
    /// after.
    public func setTXT(_ extra: [String: String]) {
        txt = extra
        if config.advertise, let listener { listener.service = service() }
    }

    private func service() -> NWListener.Service {
        var record = NWTXTRecord()
        for (k, v) in advertisedTXT() { record[k] = v }
        return NWListener.Service(
            name: device.deviceName, type: LinkConstants.serviceType, domain: LinkConstants.serviceDomain, txtRecord: record)
    }

    /// Says `bye{reason}` on every open connection and closes them; keeps listening (tests).
    func disconnect(reason: ByeReason) async {
        for s in sessions { await s.close(reason: reason) }
    }

    /// Says `bye{reason}` on every open connection and stops listening.
    public func stop(reason: ByeReason = .user) async {
        stopped = true
        listener?.newConnectionHandler = nil
        listener?.cancel()
        listener = nil
        let open = sessions
        sessions = []
        transfers = [:]
        for s in open { await s.close(reason: reason) }
        eventSink.finish()
    }

    private var sessionLimit: Int {
        if case .pairing = config.mode { return 1 }
        return max(1, config.maxSessions)
    }

    /// A connection takes the session slot only once its TLS handshake has finished, so a Mac
    /// with a wrong key never blocks the right one.
    private func accept(_ nw: NWConnection, _ handshakes: HandshakeKeys) async {
        let conn = FramedConnection(nw)
        Task {
            do {
                try await conn.start(timeout: .seconds(10))
            } catch {
                conn.cancel()
                _ = handshakes.take(nw.endpoint)
                self.handshakeFailed()
                return
            }
            await self.attach(conn, handshakes.take(nw.endpoint))
        }
    }

    private func attach(_ conn: FramedConnection, _ handshake: HandshakeKey?) async {
        guard sessions.count < sessionLimit, listener != nil else {
            Task.detached {
                try? await conn.send(.error(ErrorMessage(re: nil, code: .busy, message: "too many devices are connected")))
                conn.cancel()
            }
            return
        }
        // Events go straight into the stream, so they arrive in the order the session reports them
        // (a transfer's progress before its end).
        let sink = eventSink
        let s = ServerSession(
            conn: conn, handshake: handshake, provider: provider, exports: exports, receiver: receiver, remote: remote, capture: capture,
            inbox: inbox, device: device, mode: config.mode, clock: config.clock,
            linkKey: config.linkKey,
            maxChunk: config.maxChunk, idleTimeout: config.idleTimeout, progressInterval: config.progressInterval,
            offersPairKeys: config.offersPairKeys,
            keys: { [weak self] in await self?.acceptedKeys() ?? ([], false) },
            consumePairing: { [weak self] in await self?.consumePairing() ?? false },
            claim: { [weak self] key, session, device in await self?.claim(key, by: session, device: device) ?? false },
            release: { [weak self] session in await self?.release(session) },
            onEvent: { e in sink.yield(e) })
        sessions.append(s)
        if sessions.count == 1 { emit(.connected) }
        Task {
            await s.run()
            self.sessionEnded(s)
        }
    }

    private func acceptedKeys() -> (pairKeys: [LinkPairKey], acceptsLinkKey: Bool) { (pairKeys, acceptsLinkKey) }

    /// The QR secret works once: the first `pair` request takes it, whatever happens next.
    private func consumePairing() -> Bool {
        guard !pairingConsumed else { return false }
        pairingConsumed = true
        return true
    }

    /// A failed handshake while pairing with a typed code is a wrong guess of it (or a stray
    /// client trying its own code); after `maxFailedPairingHandshakes` the code is spent.
    private func handshakeFailed() {
        guard case .pairing(let code) = config.mode, code.isShort, !pairingConsumed else { return }
        failedHandshakes += 1
        if failedHandshakes >= config.maxFailedPairingHandshakes {
            pairingConsumed = true
            emit(.pairingFailed("wrong_code"))
        }
    }

    private func sessionEnded(_ s: ServerSession) {
        guard let i = sessions.firstIndex(where: { $0 === s }) else { return }
        sessions.remove(at: i)
        release(s)
        if sessions.isEmpty { emit(.disconnected) }
    }

    /// Lets `s` move `key` (`project:<id>`, `export:<id>`, `push:<token>`), dropping what it
    /// moved before. Another connection moving the same thing keeps it, unless that one comes
    /// from the same device: then it is a dead connection the device has replaced, and it is
    /// closed.
    private func claim(_ key: String, by s: ServerSession, device: String?) -> Bool {
        if let holder = transfers[key], holder.session !== s {
            guard let device, holder.device == device else { return false }
            let old = holder.session
            Task { await old.abort() }
        }
        transfers = transfers.filter { $0.value.session !== s }
        transfers[key] = (s, device)
        return true
    }

    private func release(_ s: ServerSession) {
        transfers = transfers.filter { $0.value.session !== s }
    }

    private func emit(_ e: LinkServerEvent) {
        eventSink.yield(e)
    }
}

/// One Mac's connection: reads requests and answers them, one at a time.
actor ServerSession {
    private let conn: FramedConnection
    private let handshake: HandshakeKey?
    private let provider: any ProjectProvider
    private let exports: (any ExportProvider)?
    private let receiver: (any LinkReceiver)?
    private let remote: (any RemoteControlProvider)?
    private let capture: (any CaptureProvider)?
    private let inbox: StagingInbox?
    private let device: DeviceInfo
    private let mode: LinkServer.Mode
    private let clock: @Sendable () -> Int64
    /// Host time right after the request being handled arrived (`pong.t2`).
    private var receivedAt: Int64 = 0
    private let linkKey: Data
    private let maxChunk: Int
    private let idleTimeout: Duration
    private let onEvent: @Sendable (LinkServerEvent) -> Void
    private var helloDone = false
    private let consumePairing: @Sendable () async -> Bool
    private let claimKey: @Sendable (String, ServerSession, String?) async -> Bool
    private let releaseKeys: @Sendable (ServerSession) async -> Void
    private var pendingPair: PairRequest?
    /// The ADR-076 keys of this pairing session, once `pair` carried `epk`.
    private var pairKeys: PairingExchange.Keys?
    /// The client's link key from `pair_key`.
    private var clientKey: Data?
    private var client: ConnectedPeer?
    private var closed = false
    private let progressInterval: Duration
    /// What this connection moves now (ADR-091; one item per connection, as ADR-082 claims).
    private var moving: Moving?
    private let offersPairKeys: Bool
    private let keys: @Sendable () async -> (pairKeys: [LinkPairKey], acceptsLinkKey: Bool)
    /// The pair key this connection proved in `hello` (ADR-091); nil for the link key.
    private var boundKeyID: String?
    /// A pairing with `pair_keys`: what it derived, for `pair_done`'s confirmation.
    private var pairKeyExchange: PairKeyExchange?

    private struct Moving {
        var transfer: ServedTransfer
        var lastReport: ContinuousClock.Instant
        /// A push: bytes the receiver has of each file.
        var have: [String: Int64] = [:]
    }

    init(
        conn: FramedConnection, handshake: HandshakeKey? = nil, provider: any ProjectProvider, exports: (any ExportProvider)?,
        receiver: (any LinkReceiver)?,
        remote: (any RemoteControlProvider)? = nil, capture: (any CaptureProvider)? = nil, inbox: StagingInbox?, device: DeviceInfo,
        mode: LinkServer.Mode, clock: @escaping @Sendable () -> Int64 = HostClock.nowNs, linkKey: Data, maxChunk: Int,
        idleTimeout: Duration, progressInterval: Duration = .milliseconds(250), offersPairKeys: Bool = true,
        keys: @escaping @Sendable () async -> (pairKeys: [LinkPairKey], acceptsLinkKey: Bool) = { ([], true) },
        consumePairing: @escaping @Sendable () async -> Bool,
        claim: @escaping @Sendable (String, ServerSession, String?) async -> Bool = { _, _, _ in true },
        release: @escaping @Sendable (ServerSession) async -> Void = { _ in },
        onEvent: @escaping @Sendable (LinkServerEvent) -> Void
    ) {
        self.conn = conn
        self.handshake = handshake
        self.provider = provider
        self.exports = exports
        self.receiver = receiver
        self.remote = remote
        self.capture = capture
        self.inbox = inbox
        self.device = device
        self.mode = mode
        self.clock = clock
        self.linkKey = linkKey
        self.maxChunk = maxChunk
        self.idleTimeout = idleTimeout
        self.progressInterval = progressInterval
        self.offersPairKeys = offersPairKeys
        self.keys = keys
        self.consumePairing = consumePairing
        claimKey = claim
        releaseKeys = release
        self.onEvent = onEvent
    }

    /// Serves the connection, whose handshake has already finished, until either side closes it.
    func run() async {
        while !closed {
            let frame: Frame
            do {
                frame = try await conn.receiveFrame(maxChunk: maxChunk, timeout: idleTimeout)
                receivedAt = clock()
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
        endMoving(completed: nil)
    }

    // MARK: - Progress (ADR-091)

    /// Starts reporting `t` (ending what this connection moved before) and reports it at once.
    private func beginMoving(_ t: ServedTransfer, have: [String: Int64] = [:]) {
        if moving?.transfer.id != t.id { endMoving(completed: nil) }
        moving = Moving(transfer: t, lastReport: .now, have: have)
        onEvent(.transferProgress(t))
    }

    /// Reports `done` for the item `id`, at most every `progressInterval` unless `force`.
    private func advance(_ id: String, to done: Int64, force: Bool = false) {
        guard var m = moving, m.transfer.id == id else { return }
        m.transfer.doneBytes = done
        let now = ContinuousClock.now
        let report = force || done >= m.transfer.totalBytes || now - m.lastReport >= progressInterval
        if report { m.lastReport = now }
        moving = m
        if report { onEvent(.transferProgress(m.transfer)) }
    }

    /// A push's file `path` now has `bytes` on this device.
    private func pushed(_ id: String, path: String, bytes: Int64, force: Bool = false) {
        guard moving?.transfer.id == id else { return }
        moving?.have[path] = bytes
        advance(id, to: moving?.have.values.reduce(0, +) ?? 0, force: force)
    }

    /// Ends what this connection moves; `completed` nil means "if every byte moved".
    private func endMoving(_ id: String? = nil, completed: Bool?) {
        guard let m = moving, id == nil || m.transfer.id == id else { return }
        moving = nil
        onEvent(.transferEnded(m.transfer, completed: completed ?? (m.transfer.doneBytes >= m.transfer.totalBytes)))
    }

    func close(reason: ByeReason) async {
        guard !closed else { return }
        closed = true
        await conn.close(saying: reason)
    }

    /// Whether this connection was made with a key the server no longer accepts. One whose key
    /// is not known goes with any pair key that is `removed`: it may be that key's.
    func isRevoked(kept: Set<String>, acceptsLinkKey: Bool, removed: Bool) -> Bool {
        if let boundKeyID { return !kept.contains(boundKeyID) }
        switch handshake {
        case .named(LinkConstants.linkIdentity): return !acceptsLinkKey
        case .named(let identity): return !kept.contains { LinkConstants.pairKeyIdentityPrefix + $0 == identity }
        case .unnamed, nil: return helloDone && (removed || !acceptsLinkKey)
        }
    }

    /// Closes without a word: the device has replaced this connection with a new one, or the
    /// key it connected with was revoked.
    func abort() {
        closed = true
        conn.cancel()
    }

    /// Takes `key` for this connection's transfer, or answers `busy` and returns false.
    private func claim(_ key: String, _ id: Int64) async throws -> Bool {
        guard await claimKey(key, self, client?.deviceID) else {
            try await fail(id, .busy, "another device is copying this now")
            return false
        }
        return true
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
            var peer = ConnectedPeer(role: m.role, app: m.app, deviceID: m.deviceID, deviceName: m.deviceName, model: m.model)
            if case .normal = mode {
                let bound = await bindKey(m)
                guard bound.ok else { throw LinkTransportError.closed }
                if let id = bound.deviceID {
                    peer.deviceID = id
                    peer.pairKeyID = boundKeyID
                }
            }
            helloDone = true
            client = peer
            try await send(
                .helloOK(HelloOK(
                    re: m.id, deviceID: device.deviceID, deviceName: device.deviceName, model: device.model, app: device.app,
                    maxChunk: maxChunk, features: await features(), role: device.role)))
            onEvent(.identified(peer))
        case .ping(let m):
            if let t1 = m.t1 {
                try await send(.pong(Pong(re: m.id, t1: t1, t2: receivedAt, t3: clock())))
            } else {
                try await send(.pong(Pong(re: m.id)))
            }
        case .bye:
            throw LinkTransportError.closed
        case .unknown(let t, let id):
            try await fail(id, .unknownType, "unknown message \(t)")
        case .pair(let m):
            try await pair(m)
        case .pairKey(let m):
            try await pairKey(m)
        case .pairDone(let done):
            if case .pairing = mode, let p = pendingPair {
                pendingPair = nil
                if let made = pairKeyExchange, let id = p.deviceID {
                    pairKeyExchange = nil
                    guard let confirm = done.confirm, made.verify(confirm, from: .client) else {
                        onEvent(.pairingFailed("bad_key"))
                        return
                    }
                    let peer = Peer(
                        deviceID: id, deviceName: p.deviceName ?? p.macName, model: p.model ?? "", key: made.secret,
                        role: p.role ?? client?.role, keyID: made.keyID)
                    onEvent(.pairedBothWays(peer))
                } else if let key = clientKey, let id = p.deviceID {
                    let peer = Peer(
                        deviceID: id, deviceName: p.deviceName ?? p.macName, model: p.model ?? "", key: key,
                        role: p.role ?? client?.role)
                    onEvent(.pairedBothWays(peer))
                } else {
                    onEvent(.paired(macID: p.macID, macName: p.macName))
                }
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
            if m.path != LinkConstants.posterPath {
                guard try await claim("project:" + m.project, m.id) else { return }
            }
            try await get(m)
        case .done(let m):
            guard try await normalMode(m.id) else { return }
            do {
                guard Rev.compute(try await manifest(m.project)) == m.rev else {
                    return try await fail(m.id, .changed, "the project changed")
                }
                try await provider.markDone(project: m.project, rev: m.rev)
                await releaseKeys(self)
                endMoving("project:" + m.project, completed: true)
                onEvent(.markedDone(project: m.project, rev: m.rev))
                try await send(.doneOK(DoneOK(re: m.id)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .exports(let m):
            guard try await normalMode(m.id), let exports = try await feature(exports, m.id, message.t) else { return }
            do {
                try await send(.exportsOK(ExportsOK(re: m.id, exports: try await exports.exports().filter { LinkPath.isValidName($0.id) })))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .getExport(let m):
            guard try await normalMode(m.id), let exports = try await feature(exports, m.id, message.t) else { return }
            guard try await claim("export:" + m.export, m.id) else { return }
            try await getExport(m, exports)
        case .putBegin(let m):
            guard try await normalMode(m.id), let push = try await pushFeature(m.id, message.t) else { return }
            do {
                try StagingInbox.validate(kind: m.kind, name: m.name, totalBytes: m.totalBytes, files: m.files)
                let replaces = m.kind == .project && push.receiver.replacesOriginals ? m.replaces : nil
                let local = await localFiles(replaces)
                if let free = push.receiver.freeBytes() {
                    let missing = await push.inbox.missingBytes(kind: m.kind, name: m.name, files: m.files, local: local)
                    if Double(missing) * 1.1 > Double(free) {
                        return try await fail(m.id, .tooLarge, "not enough free space on this device")
                    }
                }
                guard try await claim("push:" + StagingInbox.token(kind: m.kind, name: m.name, files: m.files), m.id) else { return }
                let (token, have) = try await push.inbox.begin(
                    kind: m.kind, name: m.name, totalBytes: m.totalBytes, files: m.files, replaces: replaces, local: local)
                var staged: [String: Int64] = [:]
                for h in have { staged[h.path] = h.bytes }
                beginMoving(
                    ServedTransfer(
                        id: "push:" + token, direction: .receiving, kind: m.kind, name: m.name, peer: client,
                        doneBytes: staged.values.reduce(0, +), totalBytes: m.totalBytes), have: staged)
                try await send(.putBeginOK(PutBeginOK(re: m.id, token: token, have: have)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .put(let m):
            guard try await normalMode(m.id), let push = try await pushFeature(m.id, message.t) else { return }
            guard try await claim("push:" + m.token, m.id) else { return }
            try await put(m, push.inbox)
        case .putEnd(let m):
            guard try await normalMode(m.id), let push = try await pushFeature(m.id, message.t) else { return }
            guard try await claim("push:" + m.token, m.id) else { return }
            do {
                guard try await push.inbox.finish(token: m.token, path: m.path) else {
                    pushed("push:" + m.token, path: m.path, bytes: 0, force: true)
                    return try await fail(m.id, .io, "\(m.path) does not match its sha256")
                }
                try await send(.putEndOK(PutEndOK(re: m.id)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .putCommit(let m):
            guard try await normalMode(m.id), let push = try await pushFeature(m.id, message.t) else { return }
            guard try await claim("push:" + m.token, m.id) else { return }
            do {
                let item = try await push.inbox.ready(token: m.token)
                let landed: LandResult
                do {
                    if let original = item.replaces {
                        landed = try await push.receiver.land(
                            back: item.staged, name: item.name, replaces: original, rev: item.rev, from: client)
                    } else {
                        landed = try await push.receiver.land(
                            kind: item.kind, name: item.name, staged: item.staged, rev: item.rev, from: client)
                    }
                } catch {
                    endMoving("push:" + m.token, completed: false)
                    throw error
                }
                try? await push.inbox.remove(token: m.token)
                await releaseKeys(self)
                endMoving("push:" + m.token, completed: true)
                onEvent(.received(kind: item.kind, name: landed.name, already: landed.already))
                try await send(.putCommitOK(
                    PutCommitOK(
                        re: m.id, name: landed.name, already: landed.already, replaced: landed.replaced ? true : nil, rev: landed.rev,
                        kept: landed.kept)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .putCancel(let m):
            guard try await normalMode(m.id), let push = try await pushFeature(m.id, message.t) else { return }
            guard try await claim("push:" + m.token, m.id) else { return }
            do {
                try await push.inbox.remove(token: m.token)
                await releaseKeys(self)
                endMoving("push:" + m.token, completed: false)
                try await send(.putCancelOK(PutCancelOK(re: m.id)))
            } catch {
                try await fail(m.id, Self.code(error), "\(error)")
            }
        case .remoteState(let m):
            guard try await normalMode(m.id), let remote = try await remoteFeature(m.id, message.t) else { return }
            let wait = max(0, min(m.waitMs, remoteStateMaxWaitMs))
            let (seq, state) = await remote.state(since: m.since, waitMs: wait)
            try await send(.remoteStateOK(RemoteStateOK(re: m.id, seq: seq, state: state)))
        case .remoteAction(let m):
            guard try await normalMode(m.id), let remote = try await remoteFeature(m.id, message.t), let client else { return }
            do {
                let r = try await remote.action(m, from: client)
                try await send(.remoteActionOK(RemoteActionOK(re: m.id, seq: r.seq, state: r.state, pending: r.pending)))
            } catch {
                try await fail(m.id, Self.code(error), Self.message(error))
            }
        case .remoteSources(let m):
            guard try await normalMode(m.id), let remote = try await remoteFeature(m.id, message.t) else { return }
            do {
                let r = try await remote.sources()
                try await send(.remoteSourcesOK(RemoteSourcesOK(re: m.id, sources: r.sources, pickOnMac: r.pickOnMac)))
            } catch {
                try await fail(m.id, Self.code(error), Self.message(error))
            }
        case .capHello, .capArm, .capSync, .capStart, .capPause, .capResume, .capStop, .capCancel, .capStatus, .capList:
            try await handleCapture(message)
        case .capPreview(let m):
            try await handlePreview(m)
        case .helloOK, .listOK, .manifestOK, .getOK, .getEnd, .doneOK, .pong, .pairOK, .pairKeyOK, .error, .exportsOK, .putBeginOK, .putOK,
            .putEndOK, .putCommitOK, .putCancelOK, .remoteStateOK, .remoteActionOK, .remoteSourcesOK, .capHelloOK, .capArmOK, .capOK,
            .capStopOK, .capStatusOK, .capListOK, .capPreviewOK:
            break
        }
    }

    /// ADR-091: a `hello` naming a pair key must prove it on this TLS session, and then the
    /// connection is that pair's device whatever else `hello` says. One that names none must have
    /// connected with the link key, while this server accepts it, and may not say it is a device
    /// that has a pair key. `ok` is false after refusing; `deviceID` is the pair's device.
    private func bindKey(_ m: Hello) async -> (ok: Bool, deviceID: String?) {
        let accepted = await keys()
        guard let keyID = m.keyID else {
            let withLinkKey = handshake == nil || handshake == .named(LinkConstants.linkIdentity)
            guard withLinkKey, accepted.acceptsLinkKey, !accepted.pairKeys.contains(where: { $0.deviceID == m.deviceID }) else {
                try? await fail(m.id, .badRequest, "this device needs to pair again")
                return (false, nil)
            }
            return (true, nil)
        }
        guard let key = accepted.pairKeys.first(where: { $0.id == keyID }), let proof = m.keyProof,
            let ekm = conn.exporter(LinkPairKey.exporterLabel), key.checks(proof, serverID: device.deviceID, exporter: ekm)
        else {
            try? await fail(m.id, .badRequest, "this key is not one this device accepts")
            return (false, nil)
        }
        if let claimed = m.deviceID, claimed != key.deviceID {
            try? await fail(m.id, .badRequest, "this key belongs to another device")
            return (false, nil)
        }
        boundKeyID = keyID
        return (true, key.deviceID)
    }

    /// The `cap_*` requests (ADR-086): `unknown_type` without a capture provider, `bad_request`
    /// for a malformed session id. A request naming a session takes `capture:<session>` for this
    /// connection the way a transfer takes its item (ADR-082), so the same Mac on a new
    /// connection closes its dead one and another device hears `busy`.
    private func handleCapture(_ message: Message) async throws {
        guard let id = message.id, try await normalMode(id), let capture = try await feature(capture, id, message.t), let client else {
            return
        }
        let session: String? =
            switch message {
            case .capArm(let m): m.session
            case .capSync(let m): m.session
            case .capStart(let m): m.session
            case .capPause(let m): m.session
            case .capResume(let m): m.session
            case .capStop(let m): m.session
            case .capCancel(let m): m.session
            default: nil
            }
        if let session {
            guard CaptureSessionID.isValid(session) else { return try await fail(id, .badRequest, "bad session") }
            guard await claimKey("capture:" + session, self, client.deviceID) else {
                return try await fail(id, .busy, "another device is recording with this phone")
            }
        }
        do {
            let reply: Message
            switch message {
            case .capHello:
                let o = try await capture.hello(from: client)
                reply = .capHelloOK(
                    CapHelloOK(re: id, mic: o.mic, camera: o.camera, state: o.state, session: o.session, freeBytes: o.freeBytes))
            case .capArm(let m):
                reply = .capArmOK(CapArmOK(re: id, tracks: try await capture.arm(m, from: client)))
            case .capSync(let m):
                reply = .capOK(CapOK(re: id, state: try await capture.sync(m, from: client)))
            case .capStart(let m):
                reply = .capOK(CapOK(re: id, state: try await capture.start(m, from: client)))
            case .capPause(let m):
                reply = .capOK(CapOK(re: id, state: try await capture.pause(m, from: client)))
            case .capResume(let m):
                reply = .capOK(CapOK(re: id, state: try await capture.resume(m, from: client)))
            case .capStop(let m):
                let r = try await capture.stop(m, from: client)
                reply = .capStopOK(CapStopOK(re: id, project: r.project, totalBytes: r.totalBytes, ended: r.ended))
            case .capCancel(let m):
                reply = .capOK(CapOK(re: id, state: try await capture.cancel(m, from: client)))
            case .capStatus:
                let r = try await capture.status(from: client)
                reply = .capStatusOK(
                    CapStatusOK(
                        re: id, state: r.state, session: r.session, elapsedNs: r.elapsedNs, freeBytes: r.freeBytes, warning: r.warning,
                        ended: r.ended))
            case .capList:
                reply = .capListOK(CapListOK(re: id, captures: try await capture.list(from: client)))
            default:
                return
            }
            try await send(reply)
        } catch let e as LinkTransportError {
            throw e
        } catch {
            try await fail(id, Self.code(error), Self.message(error))
        }
    }

    /// `cap_preview` (ADR-088): `unknown_type` unless the capture provider offers it. It names no
    /// session, so it takes no key and runs beside a capture on another connection.
    private func handlePreview(_ m: CapPreviewRequest) async throws {
        guard try await normalMode(m.id), let capture = try await feature(capture?.offersPreview == true ? capture : nil, m.id, CapPreviewRequest.t),
            let client
        else { return }
        do {
            let f = try await capture.preview(sinceSeq: m.sinceSeq, from: client)
            guard f.jpeg.count <= CapturePreviewLimits.maxJPEGBytes else {
                return try await fail(m.id, .internal, "the preview frame is too large")
            }
            try await send(
                .capPreviewOK(CapPreviewOK(re: m.id, seq: f.seq, jpeg: f.jpeg, width: f.width, height: f.height, mirrored: f.mirrored)))
        } catch let e as LinkTransportError {
            throw e
        } catch {
            try await fail(m.id, Self.code(error), Self.message(error))
        }
    }

    /// `hello_ok.features`: the ADR-074 features this server was given, `remote` while its
    /// provider is enabled, `capture` and `clock` with a capture provider, and `capture_preview`
    /// when that provider offers it (ADR-088).
    private func features() async -> [String] {
        var out = (exports == nil ? [] : [LinkFeature.exports]) + (receiver == nil ? [] : [LinkFeature.push])
        if receiver?.replacesOriginals == true { out.append(LinkFeature.sendBack) }
        if offersPairKeys, case .pairing = mode { out.append(LinkFeature.pairKeys) }
        if let remote, await remote.isEnabled() { out.append(LinkFeature.remote) }
        if let capture {
            out += [LinkFeature.capture, LinkFeature.clock]
            if capture.offersPreview { out.append(LinkFeature.capturePreview) }
        }
        return out
    }

    /// The files of the project a push is sent back to replace, where they are on this disk.
    private func localFiles(_ project: String?) async -> [FileEntry: URL] {
        guard let project, let folder = await provider.localFolder(of: project), let files = try? await provider.files(of: project)
        else { return [:] }
        return Dictionary(files.map { ($0, folder.appendingPathComponent($0.path)) }, uniquingKeysWith: { a, _ in a })
    }

    /// The remote provider, or nil after answering: `unknown_type` when this server has none (as
    /// an older Mac would), `forbidden` while remote control is off or for a device that is not
    /// paired with this one.
    private func remoteFeature(_ id: Int64, _ t: String) async throws -> (any RemoteControlProvider)? {
        guard let remote = try await feature(remote, id, t) else { return nil }
        guard await remote.isEnabled() else {
            try await fail(id, .forbidden, "remote control is off on this Mac")
            return nil
        }
        guard let device = client?.deviceID, await remote.allows(deviceID: device) else {
            try await fail(id, .forbidden, "this device is not paired with this Mac")
            return nil
        }
        return remote
    }

    /// The feature's provider, or nil after answering `unknown_type` as for any request the
    /// phone does not serve.
    private func feature<P>(_ provider: P?, _ id: Int64, _ t: String) async throws -> P? {
        guard let provider else {
            try await fail(id, .unknownType, "unknown message \(t)")
            return nil
        }
        return provider
    }

    private func pushFeature(_ id: Int64, _ t: String) async throws -> (receiver: any LinkReceiver, inbox: StagingInbox)? {
        guard let receiver, let inbox else {
            try await fail(id, .unknownType, "unknown message \(t)")
            return nil
        }
        return (receiver, inbox)
    }

    /// `get_export`: like `get`, with the SHA-256 worked out while the file is read, so the
    /// provider needs no cached hash. Bytes before `offset` are read and hashed, not sent.
    private func getExport(_ m: GetExportRequest, _ exports: any ExportProvider) async throws {
        let size: Int64
        let reader: any ProjectFileReader
        do {
            guard let entry = try await exports.exports().first(where: { $0.id == m.export && LinkPath.isValidName($0.id) }) else {
                return try await fail(m.id, .notFound, "no such export")
            }
            guard m.offset >= 0, m.offset <= entry.bytes else { return try await fail(m.id, .badRequest, "bad offset") }
            size = entry.bytes
            reader = try await exports.openExport(id: m.export, offset: 0)
        } catch {
            return try await fail(m.id, Self.code(error), "\(error)")
        }
        try await send(.getOK(GetOK(re: m.id, bytes: size, offset: m.offset)))
        let moveID = "export:" + m.export
        beginMoving(
            ServedTransfer(
                id: moveID, direction: .sending, kind: .export, name: m.export, peer: client, doneBytes: m.offset, totalBytes: size))
        var hash = SHA256()
        var at: Int64 = 0
        do {
            while at < size {
                var want = min(Int64(maxChunk), size - at)
                if at < m.offset { want = min(want, m.offset - at) }
                let chunk = try await reader.read(upTo: Int(want))
                guard !closed else { throw LinkTransportError.closed }
                if chunk.isEmpty {
                    await reader.close()
                    return try await fail(m.id, .io, "the export is shorter than listed")
                }
                hash.update(data: chunk)
                if at >= m.offset { try await conn.send(.data(chunk)) }
                at += Int64(chunk.count)
                if at > m.offset { advance(moveID, to: at) }
            }
        } catch let e as LinkTransportError {
            await reader.close()
            throw e
        } catch {
            await reader.close()
            return try await fail(m.id, .io, "\(error)")
        }
        await reader.close()
        try await send(.getEnd(GetEnd(re: m.id, sha256: Hex.encode(hash.finalize()))))
        endMoving(moveID, completed: true)
    }

    /// `put`: answers `put_ok`, then reads data frames totalling `bytes − offset` into the staged
    /// file. Anything else on the wire meanwhile, or a write failure, ends the connection; the
    /// bytes already written stay for a resume.
    private func put(_ m: PutRequest, _ inbox: StagingInbox) async throws {
        let writer: StagedFileWriter
        let bytes: Int64
        do {
            (writer, bytes) = try await inbox.openForWrite(token: m.token, path: m.path, offset: m.offset)
        } catch {
            return try await fail(m.id, Self.code(error), "\(error)")
        }
        defer { writer.close() }
        try await send(.putOK(PutOK(re: m.id)))
        let moveID = "push:" + m.token
        pushed(moveID, path: m.path, bytes: m.offset, force: true)
        var left = bytes - m.offset
        while left > 0 {
            let frame = try await conn.receiveFrame(maxChunk: maxChunk, timeout: LinkConstants.requestTimeout)
            guard case .data(let chunk) = frame else {
                try? await fail(nil, .badRequest, "expected data for \(m.path)")
                throw LinkTransportError.closed
            }
            guard Int64(chunk.count) <= left else {
                try? await fail(nil, .badRequest, "more data than \(m.path) holds")
                throw LinkTransportError.closed
            }
            do {
                try writer.write(chunk)
            } catch {
                try? await fail(nil, .io, "cannot write \(m.path)")
                throw LinkTransportError.closed
            }
            left -= Int64(chunk.count)
            pushed(moveID, path: m.path, bytes: bytes - left)
        }
        await inbox.streamed(token: m.token, path: m.path, size: bytes, sha256: writer.digest())
    }

    private func normalMode(_ id: Int64) async throws -> Bool {
        guard case .normal = mode else {
            try await fail(id, .badRequest, "pairing only")
            return false
        }
        return true
    }

    private func pair(_ m: PairRequest) async throws {
        guard case .pairing(let code) = mode else { return try await fail(m.id, .badRequest, "not pairing") }
        guard Hex.isLowerHex(m.macID, count: 8) else { return try await fail(m.id, .badRequest, "bad mac_id") }
        if let id = m.deviceID {
            guard (8...64).contains(id.count), Hex.isLowerHex(id, count: id.count), id.hasPrefix(m.macID) else {
                return try await fail(m.id, .badRequest, "bad device_id")
            }
        }
        // A typed code is short: the link key may cross only sealed (ADR-076).
        guard m.epk != nil || !code.isShort else {
            return try await fail(m.id, .badRequest, "this code needs a newer simple-capture on the other device")
        }
        guard await consumePairing() else { return try await fail(m.id, .badRequest, "this code was already used") }
        guard let epk = m.epk else {
            pendingPair = m
            return try await send(
                .pairOK(PairOK(re: m.id, deviceID: device.deviceID, deviceName: device.deviceName, model: device.model, key: linkKey,
                    role: device.role)))
        }
        let exchange = PairingExchange()
        if offersPairKeys, let clientID = m.deviceID, m.features?.contains(LinkFeature.pairKeys) == true {
            // ADR-091: a key for this pair alone; no link key crosses.
            let made: PairKeyExchange
            do {
                made = try exchange.pairKey(
                    code: code, peerPublicKey: epk, clientID: clientID, serverID: device.deviceID, clientEPK: epk,
                    serverEPK: exchange.publicKey)
            } catch {
                onEvent(.pairingFailed("bad_key"))
                return try await fail(m.id, .badRequest, "bad epk")
            }
            pendingPair = m
            pairKeyExchange = made
            return try await send(
                .pairOK(PairOK(
                    re: m.id, deviceID: device.deviceID, deviceName: device.deviceName, model: device.model, key: nil, role: device.role,
                    epk: exchange.publicKey, confirm: made.confirmation(from: .server), keyID: made.keyID)))
        }
        let keys: PairingExchange.Keys
        do {
            keys = try exchange.keys(
                code: code, peerPublicKey: epk, clientID: m.deviceID ?? m.macID, serverID: device.deviceID, clientEPK: epk,
                serverEPK: exchange.publicKey)
        } catch {
            onEvent(.pairingFailed("bad_key"))
            return try await fail(m.id, .badRequest, "bad epk")
        }
        let sealed = try PairingExchange.seal(linkKey, keys, from: .server)
        pendingPair = m
        pairKeys = keys
        try await send(
            .pairOK(PairOK(
                re: m.id, deviceID: device.deviceID, deviceName: device.deviceName, model: device.model, key: nil, role: device.role,
                epk: exchange.publicKey, sealed: sealed, confirm: PairingExchange.confirm(keys, from: .server))))
    }

    /// `pair_key`: the client's own link key, sealed, so this device can connect back. A key or
    /// confirmation that does not check out ends the pairing and the connection.
    private func pairKey(_ m: PairKey) async throws {
        guard case .pairing = mode, let p = pendingPair, let keys = pairKeys, clientKey == nil, p.deviceID != nil else {
            return try await fail(m.id, .badRequest, "no sealed pairing to add a key to")
        }
        guard PairingExchange.verify(m.confirm, keys, from: .client), let key = try? PairingExchange.open(m.sealed, keys, from: .client)
        else {
            pendingPair = nil
            pairKeys = nil
            onEvent(.pairingFailed("bad_key"))
            try? await fail(m.id, .badRequest, "the sealed key did not check out")
            throw LinkTransportError.closed
        }
        clientKey = key
        try await send(.pairKeyOK(PairKeyOK(re: m.id)))
    }

    private func manifest(_ project: String) async throws -> [FileEntry] {
        let files = try await provider.files(of: project).filter { LinkPath.isSent($0.path) && LinkPath.isValid($0.path) }
        return LinkPath.transferOrder(files)
    }

    private func get(_ m: GetRequest) async throws {
        let size: Int64
        let sha: String
        let reader: any ProjectFileReader
        // A project's file: where it sits in the whole copy (files before it in transfer order
        // are on the other device already, since a pull goes through them in that order).
        var place: (before: Int64, total: Int64)?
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
                let before = files.prefix { $0.path != m.path }.reduce(Int64(0)) { $0 + $1.bytes }
                place = (before, files.reduce(Int64(0)) { $0 + $1.bytes })
                reader = try await provider.openFile(project: m.project, path: m.path, offset: m.offset)
            }
        } catch {
            return try await fail(m.id, Self.code(error), "\(error)")
        }
        try await send(.getOK(GetOK(re: m.id, bytes: size, offset: m.offset)))
        let moveID = "project:" + m.project
        if let place {
            let t = ServedTransfer(
                id: moveID, direction: .sending, kind: .project, name: m.project, peer: client, doneBytes: place.before + m.offset,
                totalBytes: place.total)
            if moving?.transfer.id == moveID {
                moving?.transfer.totalBytes = place.total
                advance(moveID, to: t.doneBytes, force: true)
            } else {
                beginMoving(t)
            }
        }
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
                if let place { advance(moveID, to: place.before + size - left) }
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
        if let e = error as? ReceiverError { return e.code }
        if let e = error as? RemoteControlError { return e.code }
        if let e = error as? CaptureError { return e.code }
        return .internal
    }

    private static func message(_ error: any Error) -> String {
        if let e = error as? RemoteControlError { return e.message }
        if let e = error as? CaptureError { return e.message }
        return "\(error)"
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
