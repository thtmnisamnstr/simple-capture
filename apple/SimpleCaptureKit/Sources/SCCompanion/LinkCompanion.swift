import CryptoKit
import Foundation
import SCLink
import SCLinkProtocol

/// `sc-companion link` (docs/IOS_PLAN.md G.6): one JSON command per stdin line in, one JSON event
/// per stdout line out. Keys, the QR secret and `peers.json` stay inside this process; no event
/// and no log line carries them.
public actor LinkCompanion {
    public struct Configuration: Sendable {
        /// Holds `peers.json` (mode 0600) and `mac_id`.
        public var stateDir: URL
        /// Posters go to `<cacheDir>/posters/<device>/<project>.jpg`.
        public var cacheDir: URL
        /// `SC_LINK_ENDPOINT`: talk to this address only, never browse with Bonjour.
        public var endpoint: LinkEndpoint?
        /// `SC_LINK_KEY`: the link key for `endpoint`.
        public var endpointKey: Data?
        public var pairLifetime: Duration = LinkConstants.pairSecretLifetime
        public var pairHandshakeTimeout: Duration = .seconds(5)
        public var pairRetry: Duration = .seconds(1)
        public var maxPairCandidates = 8
        /// At most four `progress` events a second.
        public var progressInterval: Duration = .milliseconds(250)

        public init(stateDir: URL, cacheDir: URL, endpoint: LinkEndpoint? = nil, endpointKey: Data? = nil) {
            self.stateDir = stateDir
            self.cacheDir = cacheDir
            self.endpoint = endpoint
            self.endpointKey = endpointKey
        }
    }

    public typealias Emit = @Sendable (JSONValue) -> Void

    private let config: Configuration
    private let transport: any LinkTransport
    private let emit: Emit
    private let peers: PeerStore
    private let log: @Sendable (String) -> Void

    private var browser: (any BrowseHandle)?
    private var services: [DiscoveredService] = []
    /// The phone behind `SC_LINK_ENDPOINT`, once a `hello` has named it.
    private var endpointPeer: HelloOK?

    private var pairTask: Task<Void, Never>?
    private var pairGeneration = 0
    private var pull: (project: String, task: Task<Void, Never>, connection: (any LinkConnection)?, canceled: Bool)?
    private var pullGeneration = 0

    public init(
        configuration: Configuration, transport: any LinkTransport, emit: @escaping Emit,
        log: @escaping @Sendable (String) -> Void = { _ in }
    ) {
        config = configuration
        self.transport = transport
        self.emit = emit
        self.log = log
        peers = PeerStore(directory: configuration.stateDir)
    }

    /// The first event.
    public func start() {
        emit(["ev": "ready", "v": 1])
    }

    /// Handles one stdin line. Long work (list, pull, pairing) runs in its own task, so `cancel`
    /// and `pair_cancel` are read while it runs. Lines that are not a known command are skipped.
    public func handle(line: Data) async {
        guard let cmd = JSONValue.parse(line), let name = cmd["cmd"]?.string else {
            log("skipped a line that is not a command")
            return
        }
        switch name {
        case "browse_start": await browseStart()
        case "pair_begin": pairBegin(macName: cmd["mac_name"]?.string ?? Self.defaultMacName())
        case "pair_cancel": pairCancel()
        case "list":
            guard let device = cmd["device"]?.string else { return log("list without device") }
            Task { await self.list(device: device) }
        case "pull":
            guard let device = cmd["device"]?.string, let project = cmd["project"]?.string, let dest = cmd["dest"]?.string else {
                return log("pull without device, project or dest")
            }
            pullStart(device: device, project: project, dest: dest)
        case "exports":
            guard let device = cmd["device"]?.string else { return log("exports without device") }
            Task { await self.exports(device: device) }
        case "pull_export":
            guard let device = cmd["device"]?.string, let export = cmd["export"]?.string, let dest = cmd["dest"]?.string else {
                return log("pull_export without device, export or dest")
            }
            pullExportStart(device: device, export: export, dest: dest)
        case "push":
            guard let device = cmd["device"]?.string, let path = cmd["path"]?.string, let kind = cmd["kind"]?.string else {
                return log("push without device, path or kind")
            }
            pushStart(device: device, path: path, kind: kind)
        case "cancel": await cancelPull()
        case "forget":
            guard let device = cmd["device"]?.string else { return log("forget without device") }
            forget(device: device)
        default: log("unknown command \(name)")
        }
    }

    /// Stops browsing and closes any connection.
    public func shutdown() async {
        browser?.stop()
        browser = nil
        pairTask?.cancel()
        if let c = pull?.connection { await c.close(reason: .user) }
        pull?.task.cancel()
    }

    static func defaultMacName() -> String {
        #if os(macOS)
        return Host.current().localizedName ?? "Mac"
        #else
        return "Mac"
        #endif
    }

    // MARK: - Devices

    private func browseStart() async {
        if config.endpoint != nil {
            emit(["ev": "state", "browse": "ready"])
            await refreshEndpointPeer()
            emitDevices()
            return
        }
        guard browser == nil else {
            emitDevices()
            return
        }
        browser = transport.browse { update in
            Task { await self.browseUpdate(update) }
        }
    }

    private func browseUpdate(_ update: BrowseUpdate) {
        switch update {
        case .state(.ready): emit(["ev": "state", "browse": "ready"])
        case .state(.denied): emit(["ev": "state", "browse": "denied"])
        case .state(.failed(let why)):
            log("browse failed: \(why)")
            emit(["ev": "state", "browse": "failed"])
        case .services(let s):
            services = s
            emitDevices()
        }
    }

    private func refreshEndpointPeer() async {
        guard let endpoint = config.endpoint, let key = config.endpointKey else { return }
        do {
            let c = try await transport.connect(to: endpoint, key: key)
            endpointPeer = await c.peer
            await c.close(reason: .done)
        } catch {
            log("SC_LINK_ENDPOINT: \(error)")
        }
    }

    private func storedPeers() -> [Peer] {
        do { return try peers.load() } catch {
            log("cannot read peers.json")
            return []
        }
    }

    private func emitDevices() {
        var list: [JSONValue] = []
        var seen = Set<String>()
        if let p = endpointPeer {
            seen.insert(p.deviceID)
            list.append(["id": .string(p.deviceID), "name": .string(p.deviceName), "model": .string(p.model), "online": true])
        }
        for p in storedPeers() where !seen.contains(p.deviceID) {
            let online = config.endpoint == nil && service(for: p) != nil
            list.append(["id": .string(p.deviceID), "name": .string(p.deviceName), "model": .string(p.model), "online": .bool(online)])
        }
        emit(["ev": "devices", "devices": .array(list)])
    }

    private func service(for peer: Peer) -> DiscoveredService? {
        services.first { !$0.pairing && $0.id == peer.serviceID }
    }

    private enum Route {
        case found(LinkEndpoint, Data)
        case failed(code: String, message: String)
    }

    /// Where to reach `device` and with which key.
    private func route(_ device: String) -> Route {
        if let endpoint = config.endpoint {
            if let key = config.endpointKey { return .found(endpoint, key) }
            if let p = storedPeers().first(where: { $0.deviceID == device }) { return .found(endpoint, p.key) }
            return .failed(code: "unknown_device", message: "no key for this device")
        }
        guard let p = storedPeers().first(where: { $0.deviceID == device }) else {
            return .failed(code: "unknown_device", message: "this device is not paired")
        }
        guard let s = service(for: p) else { return .failed(code: "offline", message: "\(p.deviceName) is not on the network") }
        return .found(s.endpoint, p.key)
    }

    private func forget(device: String) {
        do {
            try peers.remove(deviceID: device)
        } catch {
            log("cannot update peers.json")
        }
        if endpointPeer?.deviceID == device { endpointPeer = nil }
        emitDevices()
    }

    // MARK: - Projects

    private func posterDir(_ device: String) -> URL {
        config.cacheDir.appendingPathComponent("posters").appendingPathComponent(Self.safeName(device) ?? "unknown")
    }

    private func list(device: String) async {
        let dir = posterDir(device)
        func failed(_ code: String, _ message: String) {
            emit([
                "ev": "projects", "device": .string(device), "projects": [], "poster_dir": .string(dir.path),
                "error": ["code": .string(code), "message": .string(message)],
            ])
        }
        guard case .found(let endpoint, let key) = route(device) else {
            if case .failed(let code, let message) = route(device) { failed(code, message) }
            return
        }
        let connection: any LinkConnection
        do { connection = try await transport.connect(to: endpoint, key: key) } catch {
            let f = Self.failure(error)
            return failed(f.code, f.message)
        }
        do {
            let projects = try await connection.list()
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            for p in projects {
                guard let poster = p.poster, let name = Self.safeName(p.id) else { continue }
                let url = dir.appendingPathComponent("\(name).jpg")
                if (try? FileHash.sha256(of: url)) == poster.sha256 { continue }
                do {
                    try await connection.poster(project: p.id, rev: p.rev, sha256: poster.sha256, to: url)
                } catch {
                    try? FileManager.default.removeItem(at: url)
                    log("no poster for a project: \(Self.failure(error).code)")
                }
            }
            await connection.close(reason: .done)
            emit(["ev": "projects", "device": .string(device), "projects": try JSONValue.from(projects), "poster_dir": .string(dir.path)])
        } catch {
            await connection.close(reason: nil)
            let f = Self.failure(error)
            failed(f.code, f.message)
        }
    }

    // MARK: - Pull

    private func pullStart(device: String, project: String, dest: String) {
        guard pull == nil else {
            emit(Self.pullFailed(project, code: "busy", message: "another copy is running", resumable: true))
            return
        }
        guard dest.hasPrefix("/") else {
            emit(Self.pullFailed(project, code: "bad_request", message: "dest must be an absolute path", resumable: false))
            return
        }
        pullGeneration += 1
        let generation = pullGeneration
        let task = Task { await self.runPull(device: device, project: project, dest: URL(fileURLWithPath: dest), generation: generation) }
        pull = (project, task, nil, false)
    }

    private func runPull(device: String, project: String, dest: URL, generation: Int) async {
        defer { if pullGeneration == generation { pull = nil } }
        let route = route(device)
        guard case .found(let endpoint, let key) = route else {
            if case .failed(let code, let message) = route {
                emit(Self.pullFailed(project, code: code, message: message, resumable: code == "offline"))
            }
            return
        }
        let connection: any LinkConnection
        do { connection = try await transport.connect(to: endpoint, key: key) } catch {
            let f = Self.failure(error)
            emit(Self.pullFailed(project, code: f.code, message: f.message, resumable: f.resumable))
            return
        }
        guard pull != nil, pullGeneration == generation, pull?.canceled == false else {
            await connection.close(reason: .user)
            emit(Self.pullFailed(project, code: "canceled", message: "canceled", resumable: true))
            return
        }
        pull?.connection = connection
        let meter = ProgressMeter("project", project, interval: config.progressInterval, emit: emit)
        do {
            let m = try await connection.pull(project: project, into: dest) { p in meter.report(p) }
            do { try await connection.done(project: project, rev: m.rev) } catch { log("done not acknowledged: \(Self.failure(error).code)") }
            await connection.close(reason: .done)
            emit(["ev": "pull_done", "project": .string(project), "rev": .string(m.rev), "dest": .string(dest.path)])
        } catch {
            await connection.close(reason: nil)
            if pull?.canceled == true {
                emit(Self.pullFailed(project, code: "canceled", message: "canceled", resumable: true))
            } else {
                let f = Self.failure(error)
                emit(Self.pullFailed(project, code: f.code, message: f.message, resumable: f.resumable))
            }
        }
    }

    private func cancelPull() async {
        guard pull != nil else { return }
        pull?.canceled = true
        if let c = pull?.connection { await c.close(reason: .user) }
    }

    // MARK: - Exports and push (ADR-074)

    private func exports(device: String) async {
        func failed(_ code: String, _ message: String) {
            emit(["ev": "exports", "device": .string(device), "exports": [], "error": ["code": .string(code), "message": .string(message)]])
        }
        guard case .found(let endpoint, let key) = route(device) else {
            if case .failed(let code, let message) = route(device) { failed(code, message) }
            return
        }
        let connection: any LinkConnection
        do { connection = try await transport.connect(to: endpoint, key: key) } catch {
            let f = Self.failure(error)
            return failed(f.code, f.message)
        }
        do {
            let list = try await connection.exports()
            await connection.close(reason: .done)
            emit(["ev": "exports", "device": .string(device), "exports": try JSONValue.from(list)])
        } catch {
            await connection.close(reason: nil)
            let f = Self.failure(error)
            failed(f.code, f.message)
        }
    }

    private func pullExportStart(device: String, export: String, dest: String) {
        let failed: Failed = { code, message, resumable in
            ["ev": "pull_failed", "export": .string(export), "code": .string(code), "message": .string(message), "resumable": .bool(resumable)]
        }
        guard dest.hasPrefix("/") else { return emit(failed("bad_request", "dest must be an absolute path", false)) }
        let folder = URL(fileURLWithPath: dest)
        transferStart(label: export, device: device, failed: failed, meter: ("export", export)) { connection, meter in
            let file = try await connection.pullExport(id: export, to: folder) { p in meter.report(p) }
            return ["ev": "pull_done", "export": .string(export), "dest": .string(folder.path), "path": .string(file.path)]
        }
    }

    private func pushStart(device: String, path: String, kind: String) {
        let failed: Failed = { code, message, resumable in
            [
                "ev": "push_failed", "device": .string(device), "path": .string(path), "code": .string(code), "message": .string(message),
                "resumable": .bool(resumable),
            ]
        }
        let pushKind = PushKind(rawValue: kind)
        guard pushKind == .project || pushKind == .export else { return emit(failed("bad_request", "kind must be project or export", false)) }
        guard path.hasPrefix("/") else { return emit(failed("bad_request", "path must be absolute", false)) }
        let source = URL(fileURLWithPath: path)
        transferStart(label: path, device: device, failed: failed, meter: ("push", path)) { connection, meter in
            let landed = try await connection.push(kind: pushKind, source: source) { p in meter.report(p) }
            return [
                "ev": "push_done", "device": .string(device), "path": .string(path), "name": .string(landed.name),
                "already": .bool(landed.already),
            ]
        }
    }

    typealias Failed = @Sendable (_ code: String, _ message: String, _ resumable: Bool) -> JSONValue

    /// Runs one transfer in the single transfer slot that `pull` uses: `cancel` stops it and any
    /// other transfer meanwhile answers `busy`.
    private func transferStart(
        label: String, device: String, failed: @escaping Failed, meter: (field: String, value: String),
        work: @escaping @Sendable (any LinkConnection, ProgressMeter) async throws -> JSONValue
    ) {
        guard pull == nil else { return emit(failed("busy", "another copy is running", true)) }
        pullGeneration += 1
        let generation = pullGeneration
        let progress = ProgressMeter(meter.field, meter.value, interval: config.progressInterval, emit: emit)
        let task = Task { await self.runTransfer(device: device, generation: generation, failed: failed, meter: progress, work: work) }
        pull = (label, task, nil, false)
    }

    private func runTransfer(
        device: String, generation: Int, failed: Failed, meter: ProgressMeter,
        work: @Sendable (any LinkConnection, ProgressMeter) async throws -> JSONValue
    ) async {
        defer { if pullGeneration == generation { pull = nil } }
        let route = route(device)
        guard case .found(let endpoint, let key) = route else {
            if case .failed(let code, let message) = route { emit(failed(code, message, code == "offline")) }
            return
        }
        let connection: any LinkConnection
        do { connection = try await transport.connect(to: endpoint, key: key) } catch {
            let f = Self.failure(error)
            emit(failed(f.code, f.message, f.resumable))
            return
        }
        guard pull != nil, pullGeneration == generation, pull?.canceled == false else {
            await connection.close(reason: .user)
            emit(failed("canceled", "canceled", true))
            return
        }
        pull?.connection = connection
        do {
            let done = try await work(connection, meter)
            await connection.close(reason: .done)
            emit(done)
        } catch {
            await connection.close(reason: nil)
            if pull?.canceled == true {
                emit(failed("canceled", "canceled", true))
            } else {
                let f = Self.failure(error)
                emit(failed(f.code, f.message, f.resumable))
            }
        }
    }

    static func pullFailed(_ project: String, code: String, message: String, resumable: Bool) -> JSONValue {
        ["ev": "pull_failed", "project": .string(project), "code": .string(code), "message": .string(message), "resumable": .bool(resumable)]
    }

    /// A failure as a `pull_failed` code: the G.5 error codes, plus `background` (the phone left
    /// the foreground), `offline` (no connection), `no_space` and `unknown_device`. `resumable`
    /// means the `.part` folder is kept and a retry continues from it.
    static func failure(_ error: any Error) -> (code: String, message: String, resumable: Bool) {
        guard let e = error as? LinkClientError else { return ("internal", "\(type(of: error))", false) }
        switch e {
        case .peerBye(let r) where r == .background:
            return ("background", "open simple-capture on your iPhone or iPad", true)
        case .peerBye: return ("canceled", "the phone closed the connection", true)
        case .remote(let code, let message):
            let resumable: Set<LinkErrorCode> = [.busy, .notReady, .io, .changed, .canceled]
            return (code.rawValue, message, resumable.contains(code))
        case .transport(.connectFailed): return ("offline", "cannot connect to the phone", true)
        case .transport: return ("io", "the connection was lost", true)
        case .shaMismatch(let path, _, _): return ("io", "\(path) arrived damaged", true)
        case .io(let message): return ("io", message, true)
        case .insufficientSpace(let needed, _):
            return ("no_space", "not enough free space (\(ByteCountFormatter.string(fromByteCount: needed, countStyle: .file)) needed)", true)
        case .protocolViolation(let message): return ("bad_request", message, false)
        case .badPath(let path): return ("bad_request", "bad path \(path)", false)
        }
    }

    /// A device or project id safe to use as a file name.
    static func safeName(_ id: String) -> String? {
        let ok = !id.isEmpty && id.count <= 128
            && id.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) && $0.isASCII || $0 == "-" || $0 == "_" }
        return ok ? id : nil
    }

    // MARK: - Pairing

    private func pairBegin(macName: String) {
        pairTask?.cancel()
        pairGeneration += 1
        let generation = pairGeneration
        let code: PairingCode
        do {
            let secret = SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) }
            code = try PairingCode(secret: secret, macID: try macID(), macName: String(macName.prefix(64)))
        } catch {
            emit(["ev": "pair_failed", "code": "internal"])
            return
        }
        guard let rows = QRMatrix.rows(for: code.text) else {
            emit(["ev": "pair_failed", "code": "internal"])
            return
        }
        let seconds = Int64(config.pairLifetime.components.seconds)
        emit(["ev": "pair_qr", "rows": .array(rows.map { .string($0) }), "expires_s": .int(seconds)])
        if config.endpoint == nil, browser == nil {
            browser = transport.browse { update in Task { await self.browseUpdate(update) } }
        }
        pairTask = Task { await self.runPairing(code: code, generation: generation) }
    }

    private func pairCancel() {
        guard pairTask != nil else { return }
        pairTask?.cancel()
        pairTask = nil
        pairGeneration += 1
        emit(["ev": "pair_failed", "code": "canceled"])
    }

    private func pairCandidates() -> [(key: String, endpoint: LinkEndpoint)] {
        if let e = config.endpoint { return [("endpoint", e)] }
        return services.filter(\.pairing).prefix(config.maxPairCandidates).map { ($0.name, $0.endpoint) }
    }

    private func runPairing(code: PairingCode, generation: Int) async {
        let deadline = ContinuousClock.now + config.pairLifetime
        var refused = Set<String>()
        let store = peers
        while ContinuousClock.now < deadline, !Task.isCancelled, pairGeneration == generation {
            let candidates = pairCandidates()
            if config.endpoint == nil { refused.formIntersection(candidates.map(\.key)) }
            for c in candidates where !refused.contains(c.key) {
                guard !Task.isCancelled, pairGeneration == generation, ContinuousClock.now < deadline else { break }
                do {
                    let peer = try await transport.pair(at: c.endpoint, code: code, handshakeTimeout: config.pairHandshakeTimeout) { p in
                        try store.save(Peer(p))
                    }
                    guard pairGeneration == generation else { return }
                    pairTask = nil
                    pairGeneration += 1
                    emit(["ev": "paired", "device": .string(peer.deviceID)])
                    emitDevices()
                    return
                } catch {
                    if config.endpoint == nil { refused.insert(c.key) }
                    log("pairing candidate refused: \(Self.failure(error).code)")
                }
            }
            try? await Task.sleep(for: config.pairRetry)
        }
        guard pairGeneration == generation, !Task.isCancelled else { return }
        pairTask = nil
        pairGeneration += 1
        emit(["ev": "pair_failed", "code": "expired"])
    }

    /// This Mac's 8-hex-digit `mac_id`, made once and kept in the state folder.
    private func macID() throws -> String {
        let url = config.stateDir.appendingPathComponent("mac_id")
        if let s = try? String(contentsOf: url, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines),
            Hex.isLowerHex(s, count: 8)
        {
            return s
        }
        let id = Hex.encode(SymmetricKey(size: .bits128).withUnsafeBytes { Array($0.prefix(4)) })
        try FileManager.default.createDirectory(at: config.stateDir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        try Data(id.utf8).write(to: url, options: .atomic)
        return id
    }
}

/// Turns transfer progress into `progress` events, at most one per `interval`. `field` names what
/// moves: `project`, `export` or `push`.
final class ProgressMeter: @unchecked Sendable {
    private let lock = NSLock()
    private let field: String
    private let value: String
    private let interval: Duration
    private let emit: LinkCompanion.Emit
    private let started = ContinuousClock.now
    private var startBytes: Int64?
    private var last: ContinuousClock.Instant?

    init(_ field: String, _ value: String, interval: Duration, emit: @escaping LinkCompanion.Emit) {
        self.field = field
        self.value = value
        self.interval = interval
        self.emit = emit
    }

    func report(_ p: PullProgress) {
        let now = ContinuousClock.now
        let event: JSONValue? = lock.withLock {
            if startBytes == nil { startBytes = p.doneBytes }
            if let last, now - last < interval { return nil }
            last = now
            let elapsed = Double((now - started).components.attoseconds) / 1e18 + Double((now - started).components.seconds)
            let moved = p.doneBytes - (startBytes ?? p.doneBytes)
            let bps = elapsed > 0 ? Int64(Double(moved) / elapsed) : 0
            return [
                "ev": "progress", field: .string(value), "done_bytes": .int(p.doneBytes), "total_bytes": .int(p.totalBytes), "bps": .int(bps),
            ]
        }
        if let event { emit(event) }
    }
}
