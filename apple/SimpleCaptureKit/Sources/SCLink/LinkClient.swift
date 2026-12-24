import CryptoKit
import Foundation
import Network
import SCLinkProtocol

public enum LinkClientError: Error, Equatable, Sendable {
    /// The phone answered with `error{code}`.
    case remote(LinkErrorCode, String)
    /// The phone said `bye{reason}` (for example `background` when its app left the screen).
    case peerBye(ByeReason)
    case transport(LinkTransportError)
    /// The file on disk does not hash to what the phone said; it has been deleted.
    case shaMismatch(path: String, expected: String, actual: String)
    case protocolViolation(String)
    case badPath(String)
    case insufficientSpace(needed: Int64, available: Int64)
    case io(String)

    /// A G.5 error code for reporting a failed pull upward.
    public var code: LinkErrorCode {
        switch self {
        case .remote(let c, _): c
        case .peerBye: .canceled
        case .transport(.timeout), .transport(.closed), .transport(.network), .transport(.connectFailed): .io
        case .transport(.frame(let e)): e.code
        case .shaMismatch, .io, .insufficientSpace: .io
        case .protocolViolation, .badPath: .badRequest
        }
    }
}

/// What pairing hands the device that showed the code; a `PeerStore` keeps it as a `Peer`.
public struct PairedPeer: Equatable, Sendable {
    public var deviceID: String
    public var deviceName: String
    public var model: String
    /// The other device's link key: connect to it with this.
    public var key: Data
    /// `phone`, `mac` or `peer` from `pair_ok`; nil from a G.5 phone.
    public var role: String?
    /// The other device took this device's own link key too (ADR-076), so it can connect back.
    /// Always true with a pair key (ADR-091), which both keep.
    public var bothWays: Bool
    /// ADR-091: the pair key's id; `key` is then the pair's secret, not the other device's link key.
    public var keyID: String?

    public init(
        deviceID: String, deviceName: String, model: String, key: Data, role: String? = nil, bothWays: Bool = false, keyID: String? = nil
    ) {
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.key = key
        self.role = role
        self.bothWays = bothWays
        self.keyID = keyID
    }
}

/// The connecting side of one device link connection (G.5; any device since ADR-076): request
/// and reply with one request in flight, a `ping` every 10 s while idle, resumable file
/// transfers checked by SHA-256.
public actor LinkClient {
    public struct Options: Sendable {
        public var app: String
        public var connectTimeout: Duration
        public var requestTimeout: Duration
        public var manifestTimeout: Duration
        public var pingInterval: Duration
        /// Who this device is, sent in `hello` and `pair` (ADR-076). Nil sends what a G.5 Mac
        /// sends: `role: "mac"` and no ids.
        public var identity: DeviceInfo?
        /// `connect` tries again after each of these pauses while the other device answers
        /// `busy` (ADR-082): it serves a few connections at once and is often free a moment later.
        public var busyRetries: [Duration]
        /// The host clock `syncPing` times with (`t1`, `t4`); tests give it an offset.
        public var clock: @Sendable () -> Int64
        /// Ask for a key for the pair alone when pairing (ADR-091). Off (the default, so an app
        /// that has not adopted pair keys keeps pairing as before) pairs the ADR-076 way.
        public var usesPairKeys: Bool

        public init(
            app: String, connectTimeout: Duration = .seconds(10), requestTimeout: Duration = LinkConstants.requestTimeout,
            manifestTimeout: Duration = LinkConstants.manifestTimeout, pingInterval: Duration = LinkConstants.pingInterval,
            identity: DeviceInfo? = nil, busyRetries: [Duration] = [.milliseconds(300), .seconds(1), .seconds(2)],
            clock: @escaping @Sendable () -> Int64 = HostClock.nowNs, usesPairKeys: Bool = false
        ) {
            self.app = app
            self.connectTimeout = connectTimeout
            self.requestTimeout = requestTimeout
            self.manifestTimeout = manifestTimeout
            self.pingInterval = pingInterval
            self.identity = identity
            self.busyRetries = busyRetries
            self.clock = clock
            self.usesPairKeys = usesPairKeys
        }
    }

    /// What the phone said in `hello_ok`.
    public private(set) var peer: HelloOK
    private let conn: FramedConnection
    private let options: Options
    private var nextID: Int64 = 1
    private var busy = false
    private var waiters: [CheckedContinuation<Void, Never>] = []
    private var lastActivity = ContinuousClock.now
    private var pingTask: Task<Void, Never>?
    private var closed = false
    /// The pair key this connection was made with (ADR-091), proven in `hello`.
    private var pairKey: LinkPairKey?
    /// Bytes read back from disk to hash them: only the part of a resumed file that was already
    /// there (ADR-091). Tests show what hashing while writing saves.
    private(set) var bytesHashedFromDisk: Int64 = 0

    private init(conn: FramedConnection, options: Options) {
        self.conn = conn
        self.options = options
        peer = HelloOK(re: 0, deviceID: "", deviceName: "", model: "", app: "")
    }

    /// Connects with the other device's link key (identity `sc-link-1`) and says `hello`. A
    /// `busy` answer is tried again after each of `options.busyRetries`.
    public static func connect(to endpoint: LinkEndpoint, key: Data, options: Options) async throws -> LinkClient {
        try await connect(to: endpoint, credential: .linkKey(key), options: options)
    }

    /// Connects with the other device's link key, or with the pair's own key (ADR-091: identity
    /// `sc-link-2.<key id>`, proven in `hello`), as `Peer.credential` says.
    public static func connect(to endpoint: LinkEndpoint, credential: LinkCredential, options: Options) async throws -> LinkClient {
        var retries = options.busyRetries[...]
        while true {
            do {
                return try await open(endpoint, credential: credential, options: options, pings: true)
            } catch LinkClientError.remote(.busy, let message) where !retries.isEmpty {
                do { try await Task.sleep(for: retries.removeFirst()) } catch { throw LinkClientError.remote(.busy, message) }
            }
        }
    }

    /// Pairs one way, as a G.5 Mac does: `pair(at:code:ownIdentity:ownKey:…)` with
    /// `options.identity` and no key of this device's own.
    @discardableResult
    public static func pair(
        at endpoint: LinkEndpoint, code: PairingCode, options: Options, handshakeTimeout: Duration = .seconds(5),
        persist: @Sendable (PairedPeer) async throws -> Void
    ) async throws -> PairedPeer {
        try await pair(
            at: endpoint, code: code, ownIdentity: options.identity, ownKey: nil, options: options, handshakeTimeout: handshakeTimeout,
            persist: persist)
    }

    /// Pairs with the device that scanned or typed `code`, which this device shows (G.5 pairing
    /// steps 3 and 4, ADR-076). Connects with the code's PSK identity and key, says `hello` and
    /// `pair` with an ephemeral X25519 key, and opens the other device's link key from the sealed
    /// `pair_ok` after checking its confirmation. With `ownKey` (this device's 32-byte link key,
    /// which needs `ownIdentity`) it then sends `pair_key`, so the other device can connect back:
    /// pairing both ways. It calls `persist` and only after that succeeds answers `pair_done` and
    /// `bye{done}`; if `persist` throws, the connection closes without `pair_done`, so the other
    /// device records nothing, and that error is rethrown. A G.5 phone answers an `SCPAIR1` code
    /// with its key in the clear and takes no key back; the result says `bothWays: false`.
    @discardableResult
    public static func pair(
        at endpoint: LinkEndpoint, code: PairingCode, ownIdentity: DeviceInfo?, ownKey: Data?, options: Options,
        handshakeTimeout: Duration = .seconds(5), persist: @Sendable (PairedPeer) async throws -> Void
    ) async throws -> PairedPeer {
        if let ownKey {
            guard ownIdentity != nil else { throw LinkClientError.protocolViolation("ownKey needs ownIdentity") }
            guard ownKey.count == LinkConstants.keyLength else { throw LinkClientError.protocolViolation("ownKey must be 32 bytes") }
        }
        var o = options
        o.connectTimeout = handshakeTimeout
        o.identity = ownIdentity
        let client = try await open(endpoint, identity: code.pskIdentity, key: code.psk, pairKey: nil, options: o, pings: false)
        do {
            let (peer, confirm) = try await client.pairRequest(code: code, ownKey: ownKey)
            try await persist(peer)
            try await client.sendOneWay(.pairDone(PairDone(confirm: confirm)))
            await client.close(reason: .done)
            return peer
        } catch {
            await client.close(reason: nil)
            throw error
        }
    }

    private static func open(_ endpoint: LinkEndpoint, credential: LinkCredential, options: Options, pings: Bool) async throws
        -> LinkClient
    {
        switch credential {
        case .linkKey(let key):
            return try await open(endpoint, identity: LinkConstants.linkIdentity, key: key, pairKey: nil, options: options, pings: pings)
        case .pairKey(let k):
            guard LinkPairKey.isValidID(k.id), k.secret.count == LinkConstants.keyLength else {
                throw LinkClientError.protocolViolation("bad pair key")
            }
            return try await open(
                endpoint, identity: k.pskIdentity, key: k.psk(serverID: k.deviceID), pairKey: k, options: options, pings: pings)
        }
    }

    private static func open(
        _ endpoint: LinkEndpoint, identity: String, key: Data, pairKey: LinkPairKey?, options: Options, pings: Bool
    ) async throws -> LinkClient {
        let nw = NWConnection(to: endpoint.nw, using: LinkTLS.parameters(identity: identity, key: key))
        let conn = FramedConnection(nw)
        do {
            try await conn.start(timeout: options.connectTimeout)
        } catch let e as LinkTransportError {
            conn.cancel()
            throw LinkClientError.transport(e == .timeout ? .connectFailed("handshake timed out") : e)
        }
        let client = LinkClient(conn: conn, options: options)
        await client.use(pairKey)
        do {
            try await client.hello()
        } catch {
            await client.close(reason: nil)
            throw error
        }
        if pings { await client.startPinging() }
        return client
    }

    // MARK: - Requests

    public func list() async throws -> [ProjectSummary] {
        let reply = try await request(timeout: options.requestTimeout) { .list(ListRequest(id: $0)) }
        guard case .listOK(let m) = reply else { throw unexpected(reply) }
        return m.projects
    }

    public func manifest(project: String) async throws -> ManifestOK {
        let reply = try await request(timeout: options.manifestTimeout) { .manifest(ManifestRequest(id: $0, project: project)) }
        guard case .manifestOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    public func done(project: String, rev: String) async throws {
        let reply = try await request(timeout: options.requestTimeout) { .done(DoneRequest(id: $0, project: project, rev: rev)) }
        guard case .doneOK = reply else { throw unexpected(reply) }
    }

    public func ping() async throws {
        let reply = try await request(timeout: options.requestTimeout) { .ping(Ping(id: $0)) }
        guard case .pong = reply else { throw unexpected(reply) }
    }

    /// Downloads `path` to `destination`, resuming from the length already on disk, and compares
    /// the whole file's SHA-256 with `get_end.sha256` (and `expectedSHA256` when given). The hash
    /// is worked out while the bytes are written (ADR-091); a resumed file's existing bytes are
    /// read and hashed once first. On a mismatch the file is deleted and `shaMismatch` thrown.
    /// Returns the offset it resumed from.
    @discardableResult
    public func get(
        project: String, rev: String, path: String, to destination: URL, expectedSHA256: String? = nil,
        progress: (@Sendable (_ fileBytes: Int64) -> Void)? = nil
    ) async throws -> Int64 {
        if path != LinkConstants.posterPath {
            do { try LinkPath.validate(path) } catch { throw LinkClientError.badPath(path) }
        }
        await acquire()
        defer { release() }
        let fm = FileManager.default
        if !fm.fileExists(atPath: destination.path) {
            guard fm.createFile(atPath: destination.path, contents: nil) else {
                throw LinkClientError.io("cannot create \(destination.lastPathComponent)")
            }
        }
        let handle: FileHandle
        let offset: Int64
        do {
            handle = try FileHandle(forWritingTo: destination)
            offset = Int64(try handle.seekToEnd())
        } catch {
            throw LinkClientError.io("cannot open \(destination.lastPathComponent)")
        }
        defer { try? handle.close() }
        var hash = SHA256()
        if offset > 0 {
            do { try FileHash.update(&hash, with: destination, upTo: offset) } catch { throw LinkClientError.io("cannot hash \(path)") }
            bytesHashedFromDisk += offset
        }

        let id = takeID()
        try await sendMessage(.get(GetRequest(id: id, project: project, rev: rev, path: path, offset: offset)))
        let first = try await receiveReply(id: id, timeout: options.requestTimeout)
        guard case .getOK(let ok) = first else { throw unexpected(first) }
        guard ok.offset == offset, ok.bytes >= offset else {
            throw LinkClientError.protocolViolation("get_ok offset \(ok.offset), bytes \(ok.bytes) for a request at \(offset)")
        }
        var have = offset
        progress?(have)
        while have < ok.bytes {
            let frame = try await receiveFrame(timeout: options.requestTimeout)
            switch frame {
            case .data(let chunk):
                guard have + Int64(chunk.count) <= ok.bytes else {
                    throw LinkClientError.protocolViolation("more data than get_ok announced")
                }
                do { try handle.write(contentsOf: chunk) } catch { throw LinkClientError.io("write failed: \(error)") }
                hash.update(data: chunk)
                have += Int64(chunk.count)
                progress?(have)
            case .json(let json):
                let m = try decode(json)
                throw failure(for: m, re: id)
            }
        }
        let last = try await receiveReply(id: id, timeout: options.requestTimeout)
        guard case .getEnd(let end) = last else { throw unexpected(last) }
        do {
            try handle.synchronize()
            try handle.close()
        } catch {
            throw LinkClientError.io("cannot finish \(destination.lastPathComponent)")
        }
        let actual = Hex.encode(hash.finalize())
        for expected in [end.sha256, expectedSHA256].compactMap({ $0 }) where expected != actual {
            try? fm.removeItem(at: destination)
            throw LinkClientError.shaMismatch(path: path, expected: expected, actual: actual)
        }
        return offset
    }

    // MARK: - Exports and push (ADR-074)

    /// The phone's exported videos (feature `exports`).
    public func exports() async throws -> [ExportSummary] {
        let reply = try await request(timeout: options.requestTimeout) { .exports(ExportsRequest(id: $0)) }
        guard case .exportsOK(let m) = reply else { throw unexpected(reply) }
        return m.exports
    }

    /// Downloads export `id` into `folder` and returns the file it wrote: `<id>`, or `<stem> 2.ext`
    /// and so on when that name is taken (nothing is overwritten). The bytes go to a hidden
    /// partial file first; it is hashed against `get_end.sha256` and deleted on any failure.
    public func pullExport(id: String, to folder: URL, progress: (@Sendable (PullProgress) -> Void)? = nil) async throws -> URL {
        do { try LinkPath.validateName(id) } catch { throw LinkClientError.badPath(id) }
        let listed = try await exports()
        guard let entry = listed.first(where: { $0.id == id }) else { throw LinkClientError.remote(.notFound, "no such export") }
        let fm = FileManager.default
        do {
            try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        } catch {
            throw LinkClientError.io("cannot create \(folder.lastPathComponent)")
        }
        let needed = Self.withMargin(entry.bytes)
        if let free = Self.volumeFreeSpace(folder), free < needed { throw LinkClientError.insufficientSpace(needed: needed, available: free) }

        let partial = folder.appendingPathComponent(".\(id).sc-part")
        try? fm.removeItem(at: partial)
        guard fm.createFile(atPath: partial.path, contents: nil), let handle = try? FileHandle(forWritingTo: partial) else {
            throw LinkClientError.io("cannot create a file in \(folder.lastPathComponent)")
        }
        var finished = false
        defer {
            try? handle.close()
            if !finished { try? fm.removeItem(at: partial) }
        }
        await acquire()
        defer { release() }
        let rid = takeID()
        try await sendMessage(.getExport(GetExportRequest(id: rid, export: id, offset: 0)))
        let first = try await receiveReply(id: rid, timeout: options.requestTimeout)
        guard case .getOK(let ok) = first else { throw unexpected(first) }
        guard ok.offset == 0, ok.bytes >= 0 else { throw LinkClientError.protocolViolation("get_ok offset \(ok.offset), bytes \(ok.bytes)") }
        var have: Int64 = 0
        var hash = SHA256()
        progress?(PullProgress(doneBytes: 0, totalBytes: ok.bytes))
        while have < ok.bytes {
            let frame = try await receiveFrame(timeout: options.requestTimeout)
            switch frame {
            case .data(let chunk):
                guard have + Int64(chunk.count) <= ok.bytes else { throw LinkClientError.protocolViolation("more data than get_ok announced") }
                do { try handle.write(contentsOf: chunk) } catch { throw LinkClientError.io("write failed: \(error)") }
                hash.update(data: chunk)
                have += Int64(chunk.count)
                progress?(PullProgress(doneBytes: have, totalBytes: ok.bytes))
            case .json(let json):
                throw failure(for: try decode(json), re: rid)
            }
        }
        let last = try await receiveReply(id: rid, timeout: options.requestTimeout)
        guard case .getEnd(let end) = last else { throw unexpected(last) }
        do {
            try handle.synchronize()
            try handle.close()
        } catch {
            throw LinkClientError.io("cannot finish \(id)")
        }
        let actual = Hex.encode(hash.finalize())
        guard actual == end.sha256 else { throw LinkClientError.shaMismatch(path: id, expected: end.sha256, actual: actual) }
        for n in 1...9999 {
            let dest = folder.appendingPathComponent(DirectoryLinkReceiver.candidate(id, n))
            if fm.fileExists(atPath: dest.path) { continue }
            do {
                try fm.moveItem(at: partial, to: dest)
            } catch {
                throw LinkClientError.io("cannot move \(dest.lastPathComponent) into place")
            }
            finished = true
            return dest
        }
        throw LinkClientError.io("no free name for \(id) in \(folder.lastPathComponent)")
    }

    /// `put_begin`; the phone may hash staged files before it answers, so this waits as long as
    /// `manifest`.
    func putBegin(kind: PushKind, name: String, files: [FileEntry], replaces: String? = nil) async throws -> PutBeginOK {
        let total = files.reduce(Int64(0)) { $0 + $1.bytes }
        let reply = try await request(timeout: options.manifestTimeout) {
            .putBegin(PutBegin(id: $0, kind: kind, name: name, totalBytes: total, files: files, replaces: replaces))
        }
        guard case .putBeginOK(let m) = reply else { throw unexpected(reply) }
        guard Hex.isLowerHex(m.token, count: 32) else { throw LinkClientError.protocolViolation("bad token") }
        return m
    }

    /// `put` from `offset`, the data frames (at most `max_chunk` each) read from `source`, then
    /// `put_end`, as one exchange. `progress` gets the file bytes sent so far.
    func putFile(token: String, entry: FileEntry, source: URL, offset: Int64, progress: ((Int64) -> Void)? = nil) async throws {
        let handle: FileHandle
        do {
            handle = try FileHandle(forReadingFrom: source)
            try handle.seek(toOffset: UInt64(offset))
        } catch {
            throw LinkClientError.io("cannot read \(entry.path)")
        }
        defer { try? handle.close() }
        await acquire()
        defer { release() }
        let id = takeID()
        try await sendMessage(.put(PutRequest(id: id, token: token, path: entry.path, offset: offset)))
        let ok = try await receiveReply(id: id, timeout: options.requestTimeout)
        guard case .putOK = ok else { throw unexpected(ok) }
        var at = offset
        let chunkSize = Int64(max(1, peer.maxChunk))
        while at < entry.bytes {
            let chunk: Data
            do { chunk = try handle.read(upToCount: Int(min(chunkSize, entry.bytes - at))) ?? Data() } catch { chunk = Data() }
            if chunk.isEmpty {
                // The phone still waits for data; this connection cannot carry another request.
                abandon()
                throw LinkClientError.io("\(entry.path) changed while it was being sent")
            }
            try await sendFrame(.data(chunk))
            at += Int64(chunk.count)
            progress?(at)
        }
        let endID = takeID()
        try await sendMessage(.putEnd(PutEnd(id: endID, token: token, path: entry.path)))
        let end = try await receiveReply(id: endID, timeout: options.manifestTimeout)
        guard case .putEndOK = end else { throw unexpected(end) }
    }

    /// `put_commit`: the phone lands the verified files.
    func putCommit(token: String) async throws -> PutCommitOK {
        let reply = try await request(timeout: options.manifestTimeout) { .putCommit(PutCommit(id: $0, token: token)) }
        guard case .putCommitOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    /// `put_cancel`: the phone deletes what it staged for `token`.
    public func putCancel(token: String) async throws {
        let reply = try await request(timeout: options.requestTimeout) { .putCancel(PutCancel(id: $0, token: token)) }
        guard case .putCancelOK = reply else { throw unexpected(reply) }
    }

    // MARK: - Feature "remote" (ADR-085)

    /// `remote_state`: the Mac's recorder state once its `seq` is past `since`, or the current
    /// one after `waitMs` (the Mac holds at most 20 s). Run it on its own connection: the reply
    /// can take that long and only one request is in flight per connection.
    public func remoteState(since: Int64, waitMs: Int) async throws -> RemoteStateOK {
        let wait = max(0, min(waitMs, remoteStateMaxWaitMs))
        let reply = try await request(timeout: .milliseconds(wait) + .seconds(10)) {
            .remoteState(RemoteStateRequest(id: $0, since: since, waitMs: wait))
        }
        guard case .remoteStateOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    /// `remote_action`: start, stop, pause, resume, show or hide the camera, mark, or switch.
    /// With `expect`, the Mac answers `error changed` unless its recorder is in that phase.
    public func remoteAction(
        _ action: RemoteActionKind, expect: RemotePhase? = nil, label: String? = nil, source: String? = nil
    ) async throws -> RemoteActionOK {
        let reply = try await request(timeout: options.requestTimeout) {
            .remoteAction(RemoteActionRequest(id: $0, action: action, expect: expect, label: label, source: source))
        }
        guard case .remoteActionOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    /// `remote_sources`: what the Mac can switch to.
    public func remoteSources() async throws -> RemoteSourcesOK {
        let reply = try await request(timeout: options.requestTimeout) { .remoteSources(RemoteSourcesRequest(id: $0)) }
        guard case .remoteSourcesOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    // MARK: - Features "clock" and "capture" (ADR-086)

    /// One timed ping: `t1` and `t4` in this device's host clock (`options.clock`), `t2` and `t3`
    /// in the other device's. Throws `protocolViolation` when the other device does not time
    /// pings (no feature `clock`).
    public func syncPing() async throws -> SyncSample {
        await acquire()
        defer { release() }
        let id = takeID()
        let t1 = options.clock()
        try await sendMessage(.ping(Ping(id: id, t1: t1)))
        let reply = try await receiveReply(id: id, timeout: options.requestTimeout)
        let t4 = options.clock()
        guard case .pong(let p) = reply else { throw unexpected(reply) }
        guard p.t1 == t1, let t2 = p.t2, let t3 = p.t3 else {
            throw LinkClientError.protocolViolation("the other device does not time pings")
        }
        return SyncSample(t1: t1, t2: t2, t3: t3, t4: t4)
    }

    /// `cap_hello`: whether the phone is in "Record for this Mac", and with which roles. Throws
    /// `remote(.notReady, …)` when it is not.
    public func capHello() async throws -> CapHelloOK {
        let reply = try await request(timeout: options.requestTimeout) { .capHello(CapHelloRequest(id: $0)) }
        guard case .capHelloOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    /// `cap_arm`: the tracks the phone will record. Throws `remote(.busy, …)` while another Mac
    /// owns a session and `remote(.noSpace, …)` without room.
    public func capArm(session: String, mic: Bool, camera: CaptureLens?, title: String? = nil, macProjectID: String? = nil)
        async throws -> [CaptureTrackInfo]
    {
        let reply = try await request(timeout: options.requestTimeout) {
            .capArm(CapArmRequest(id: $0, session: session, mic: mic, camera: camera, title: title, macProjectID: macProjectID))
        }
        guard case .capArmOK(let m) = reply else { throw unexpected(reply) }
        return m.tracks
    }

    /// `cap_sync`: hands the phone the latest clock fit.
    @discardableResult
    public func capSync(session: String, anchorMacNs: Int64, offsetNs: Int64, skewPpm: Double, rttNs: Int64) async throws
        -> CaptureState
    {
        try await capOK {
            .capSync(CapSyncRequest(id: $0, session: session, anchorMacNs: anchorMacNs, offsetNs: offsetNs, skewPpm: skewPpm, rttNs: rttNs))
        }
    }

    @discardableResult
    public func capStart(session: String, startMacNs: Int64) async throws -> CaptureState {
        try await capOK { .capStart(CapStartRequest(id: $0, session: session, startMacNs: startMacNs)) }
    }

    @discardableResult
    public func capPause(session: String, atMacNs: Int64) async throws -> CaptureState {
        try await capOK { .capPause(CapPauseRequest(id: $0, session: session, atMacNs: atMacNs)) }
    }

    @discardableResult
    public func capResume(session: String, atMacNs: Int64) async throws -> CaptureState {
        try await capOK { .capResume(CapResumeRequest(id: $0, session: session, atMacNs: atMacNs)) }
    }

    /// `cap_stop`: answered once the phone's writers have finished, so it waits as long as
    /// `manifest`.
    public func capStop(session: String, atMacNs: Int64) async throws -> CapStopOK {
        let reply = try await request(timeout: options.manifestTimeout) {
            .capStop(CapStopRequest(id: $0, session: session, atMacNs: atMacNs))
        }
        guard case .capStopOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    @discardableResult
    public func capCancel(session: String) async throws -> CaptureState {
        try await capOK { .capCancel(CapCancelRequest(id: $0, session: session)) }
    }

    public func capStatus() async throws -> CapStatusOK {
        let reply = try await request(timeout: options.requestTimeout) { .capStatus(CapStatusRequest(id: $0)) }
        guard case .capStatusOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    public func capList() async throws -> [CaptureSummary] {
        let reply = try await request(timeout: options.requestTimeout) { .capList(CapListRequest(id: $0)) }
        guard case .capListOK(let m) = reply else { throw unexpected(reply) }
        return m.captures
    }

    /// `cap_preview` (ADR-088): the phone's newest camera picture. A phone that does not list
    /// `capture_preview` is never asked: this throws `remote(.unknownType, …)` without sending.
    /// Throws `remote(.notReady, …)` while the phone has no picture. Run it on a connection of its
    /// own so it never holds up a capture command.
    public func capPreview(sinceSeq: Int64? = nil) async throws -> CapPreviewOK {
        guard peer.features.contains(LinkFeature.capturePreview) else {
            throw LinkClientError.remote(.unknownType, "this device sends no camera preview")
        }
        let reply = try await request(timeout: options.requestTimeout) { .capPreview(CapPreviewRequest(id: $0, sinceSeq: sinceSeq)) }
        guard case .capPreviewOK(let m) = reply else { throw unexpected(reply) }
        return m
    }

    private func capOK(_ make: (Int64) -> Message) async throws -> CaptureState {
        let reply = try await request(timeout: options.requestTimeout, make)
        guard case .capOK(let m) = reply else { throw unexpected(reply) }
        return m.state
    }

    /// Says `bye{reason}` (when given) and closes. Closing is how a pull is cancelled.
    public func close(reason: ByeReason? = .done) async {
        guard !closed else { return }
        closed = true
        pingTask?.cancel()
        pingTask = nil
        if let reason { try? await conn.send(.bye(Bye(reason: reason))) }
        conn.cancel()
    }

    // MARK: - Internals

    private func use(_ key: LinkPairKey?) { pairKey = key }

    private func hello() async throws {
        let me = options.identity
        var proof: Data?
        if let pairKey {
            guard let ekm = conn.exporter(LinkPairKey.exporterLabel) else { throw LinkClientError.protocolViolation("no TLS exporter") }
            proof = pairKey.proof(serverID: pairKey.deviceID, exporter: ekm)
        }
        let keyID = pairKey?.id
        let reply = try await request(timeout: options.requestTimeout) {
            .hello(Hello(
                id: $0, role: me?.role ?? LinkConstants.roleMac, app: self.options.app, deviceID: me?.deviceID,
                deviceName: me?.deviceName, model: me?.model, keyID: keyID, keyProof: proof))
        }
        guard case .helloOK(let ok) = reply else { throw unexpected(reply) }
        if let pairKey, ok.deviceID != pairKey.deviceID {
            throw LinkClientError.protocolViolation("the device answering is not the one this key was made with")
        }
        guard ok.proto == LinkConstants.protocolVersion else {
            throw LinkClientError.remote(.versionUnsupported, "the phone answered with protocol \(ok.proto)")
        }
        guard ok.maxChunk > 0, ok.maxChunk <= 16 << 20 else {
            throw LinkClientError.protocolViolation("max_chunk \(ok.maxChunk)")
        }
        peer = ok
    }

    /// The pairing's result and, for a pair key (ADR-091), the confirmation `pair_done` carries.
    private func pairRequest(code: PairingCode, ownKey: Data?) async throws -> (PairedPeer, Data?) {
        let me = options.identity
        let macID = me.map { String($0.deviceID.prefix(8)).lowercased() } ?? code.macID
        let macName = me?.deviceName ?? code.macName
        guard Hex.isLowerHex(macID, count: 8) else { throw LinkClientError.protocolViolation("no id to pair with") }
        let exchange = PairingExchange()
        // A pair key needs the client's full id, which the server records it by.
        let features = options.usesPairKeys && me != nil ? [LinkFeature.pairKeys] : nil
        let reply = try await request(timeout: options.requestTimeout) {
            .pair(PairRequest(
                id: $0, macID: macID, macName: macName, deviceID: me?.deviceID, deviceName: me?.deviceName, model: me?.model,
                role: me?.role, epk: exchange.publicKey, features: features))
        }
        guard case .pairOK(let ok) = reply else { throw unexpected(reply) }
        if let keyID = ok.keyID {
            guard features != nil, ok.sealed == nil, ok.key == nil, let epk = ok.epk, let confirm = ok.confirm, let me else {
                throw LinkClientError.protocolViolation("pair_ok with a key id it should not have")
            }
            let made: PairKeyExchange
            do {
                made = try exchange.pairKey(
                    code: code, peerPublicKey: epk, clientID: me.deviceID, serverID: ok.deviceID, clientEPK: exchange.publicKey, serverEPK: epk)
            } catch {
                throw LinkClientError.protocolViolation("bad epk")
            }
            guard made.verify(confirm, from: .server), made.keyID == keyID else {
                throw LinkClientError.protocolViolation("the pair key did not check out")
            }
            let peer = PairedPeer(
                deviceID: ok.deviceID, deviceName: ok.deviceName, model: ok.model, key: made.secret, role: ok.role, bothWays: true,
                keyID: made.keyID)
            return (peer, made.confirmation(from: .client))
        }
        let key: Data
        var bothWays = false
        if let sealed = ok.sealed, let epk = ok.epk, let confirm = ok.confirm {
            let keys: PairingExchange.Keys
            do {
                keys = try exchange.keys(
                    code: code, peerPublicKey: epk, clientID: me?.deviceID ?? macID, serverID: ok.deviceID, clientEPK: exchange.publicKey,
                    serverEPK: epk)
            } catch {
                throw LinkClientError.protocolViolation("bad epk")
            }
            guard PairingExchange.verify(confirm, keys, from: .server), let opened = try? PairingExchange.open(sealed, keys, from: .server)
            else { throw LinkClientError.protocolViolation("the sealed link key did not check out") }
            key = opened
            if let ownKey {
                let sealedOwn = try PairingExchange.seal(ownKey, keys, from: .client)
                let confirmOwn = PairingExchange.confirm(keys, from: .client)
                let r = try await request(timeout: options.requestTimeout) { .pairKey(PairKey(id: $0, sealed: sealedOwn, confirm: confirmOwn)) }
                guard case .pairKeyOK = r else { throw unexpected(r) }
                bothWays = true
            }
        } else if let plain = ok.key, !code.isShort {
            // A G.5 phone ignores `epk`; the 32-byte QR secret protects its key.
            key = plain
        } else {
            throw LinkClientError.protocolViolation("pair_ok without a sealed key")
        }
        guard key.count == LinkConstants.keyLength else { throw LinkClientError.protocolViolation("link key length") }
        return (PairedPeer(deviceID: ok.deviceID, deviceName: ok.deviceName, model: ok.model, key: key, role: ok.role, bothWays: bothWays), nil)
    }

    /// Pings once `pingInterval` has passed since the last frame either way, so an idle link
    /// sees a `ping` every `pingInterval`, not up to twice that.
    private func startPinging() {
        pingTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let wait = await self?.untilNextPing() else { return }
                if wait > .zero {
                    try? await Task.sleep(for: wait)
                } else {
                    await self?.pingIfIdle()
                }
            }
        }
    }

    /// Time left before the next ping is due; nil once closed. While a request is in flight the
    /// answer is a full interval, after which it is worked out again.
    private func untilNextPing() -> Duration? {
        guard !closed else { return nil }
        if busy { return options.pingInterval }
        return options.pingInterval - (ContinuousClock.now - lastActivity)
    }

    private func pingIfIdle() async {
        guard !closed, !busy, ContinuousClock.now - lastActivity >= options.pingInterval else { return }
        try? await ping()
    }

    private func request(timeout: Duration, _ make: (Int64) -> Message) async throws -> Message {
        await acquire()
        defer { release() }
        let id = takeID()
        try await sendMessage(make(id))
        return try await receiveReply(id: id, timeout: timeout)
    }

    private func sendOneWay(_ m: Message) async throws {
        await acquire()
        defer { release() }
        try await sendMessage(m)
    }

    private func takeID() -> Int64 {
        defer { nextID += 1 }
        return nextID
    }

    private func sendMessage(_ m: Message) async throws {
        guard !closed else { throw LinkClientError.transport(.closed) }
        do {
            try await conn.send(m)
        } catch let e as LinkTransportError {
            throw LinkClientError.transport(e)
        }
        lastActivity = .now
    }

    private func sendFrame(_ f: Frame) async throws {
        guard !closed else { throw LinkClientError.transport(.closed) }
        do {
            try await conn.send(f)
        } catch let e as LinkTransportError {
            throw LinkClientError.transport(e)
        }
        lastActivity = .now
    }

    private func abandon() {
        closed = true
        pingTask?.cancel()
        conn.cancel()
    }

    /// The free space a copy of `bytes` asks for: a tenth more than it needs.
    static func withMargin(_ bytes: Int64) -> Int64 {
        let needed = Double(max(0, bytes)) * 1.1
        return needed < Double(Int64.max) ? Int64(needed) : .max
    }

    static func volumeFreeSpace(_ url: URL) -> Int64? {
        let v = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey])
        if let n = v?.volumeAvailableCapacityForImportantUsage, n > 0 { return n }
        return v?.volumeAvailableCapacity.map(Int64.init)
    }

    private func receiveFrame(timeout: Duration) async throws -> Frame {
        do {
            let f = try await conn.receiveFrame(maxChunk: max(peer.maxChunk, FrameLimits.defaultMaxChunk), timeout: timeout)
            lastActivity = .now
            return f
        } catch let e as LinkTransportError {
            closed = true
            pingTask?.cancel()
            if case .frame(let fe) = e {
                try? await conn.send(.error(ErrorMessage(re: nil, code: fe.code, message: "bad frame")))
            }
            conn.cancel()
            throw LinkClientError.transport(e)
        }
    }

    private func decode(_ json: Data) throws -> Message {
        do { return try Message.decode(json) } catch { throw LinkClientError.protocolViolation("\(error)") }
    }

    /// The next JSON message, which must answer `id`; an `error`, a `bye` or a stray reply
    /// throws.
    private func receiveReply(id: Int64, timeout: Duration) async throws -> Message {
        let frame = try await receiveFrame(timeout: timeout)
        guard case .json(let json) = frame else { throw LinkClientError.protocolViolation("data frame without a get") }
        let m = try decode(json)
        if case .error = m { throw failure(for: m, re: id) }
        if case .bye = m { throw failure(for: m, re: id) }
        guard m.re == id else { throw LinkClientError.protocolViolation("reply \(m.t) for \(String(describing: m.re)), expected \(id)") }
        return m
    }

    private func failure(for m: Message, re: Int64) -> LinkClientError {
        switch m {
        case .error(let e) where e.re == nil || e.re == re:
            return .remote(e.code, e.message)
        case .bye(let b):
            closed = true
            pingTask?.cancel()
            conn.cancel()
            return .peerBye(b.reason)
        default:
            return .protocolViolation("unexpected \(m.t)")
        }
    }

    private func unexpected(_ m: Message) -> LinkClientError {
        .protocolViolation("unexpected \(m.t)")
    }

    private func acquire() async {
        if !busy {
            busy = true
            return
        }
        await withCheckedContinuation { waiters.append($0) }
    }

    private func release() {
        if waiters.isEmpty {
            busy = false
            lastActivity = .now
        } else {
            waiters.removeFirst().resume()
        }
    }
}
