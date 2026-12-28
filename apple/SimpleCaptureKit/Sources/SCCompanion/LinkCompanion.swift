import CryptoKit
import Foundation
import SCLink
import SCLinkProtocol

/// `sc-companion link` (docs/IOS_PLAN.md G.6, ADR-074, ADR-076): one JSON command per stdin line
/// in, one JSON event per stdout line out. Keys, the QR secret and `peers.json` stay inside this
/// process; no event and no log line carries them. The typed pairing code is the one exception
/// by design: a person has to read it, so `pair_code` carries it (it is spent after one use or
/// 120 seconds).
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
        /// Serve and listen for pairing on 127.0.0.1 only, without Bonjour (tests:
        /// `SC_LINK_LOOPBACK=1`, and always with `SC_LINK_ENDPOINT`).
        public var loopback = false
        /// The port `serve_start` listens on; 0 picks a free one (`SC_LINK_SERVE_PORT`).
        public var servePort: UInt16 = 0
        /// How long a received push waits for the app's `received_done`.
        public var landTimeout: Duration = .seconds(240)
        /// How long a phone's remote action waits for the app's `remote_done` (ADR-085).
        public var remoteTimeout: Duration = .seconds(5)
        /// Polls, reconnects and clock-sync bursts of a phone recording for this Mac (ADR-086).
        public var capture = CaptureTiming()
        /// A device lists a project without `rev` while it still hashes it: ask again after each
        /// of these, until it has them all.
        public var relistAfter: [Duration] = [.seconds(3), .seconds(6), .seconds(12), .seconds(24), .seconds(48)]
        /// `hello.app` and `hello_ok.app`.
        public var app = "sc-companion 1"
        /// Keeps the Mac from idle sleep while a copy runs or a device is connected (ADR-082):
        /// starts holding with a reason and returns how to let go.
        public var keepAwake: @Sendable (String) -> @Sendable () -> Void = SystemAwake.hold

        public init(stateDir: URL, cacheDir: URL, endpoint: LinkEndpoint? = nil, endpointKey: Data? = nil) {
            self.stateDir = stateDir
            self.cacheDir = cacheDir
            self.endpoint = endpoint
            self.endpointKey = endpointKey
            loopback = endpoint != nil
        }
    }

    public typealias Emit = @Sendable (JSONValue) -> Void

    private let config: Configuration
    private let transport: any LinkTransport
    private let emit: Emit
    private let peers: PeerStore
    private let log: @Sendable (String) -> Void
    /// The recorder paired phones drive while this Mac serves (feature `remote`, ADR-085).
    private let remote: CompanionRemote

    private var browser: (any BrowseHandle)?
    private var services: [DiscoveredService] = []
    /// The phone behind `SC_LINK_ENDPOINT`, once a `hello` has named it.
    private var endpointPeer: HelloOK?

    private var pairTask: Task<Void, Never>?
    private var pairGeneration = 0
    private var pull: (project: String, task: Task<Void, Never>, connection: (any LinkConnection)?, canceled: Bool)?
    private var pullGeneration = 0
    /// The pairing listener while this Mac waits for the device whose code was entered.
    private var pairServer: LinkServer?
    /// Serving this Mac's Library and videos (`serve_start`, ADR-076).
    private var server: LinkServer?
    private var serving: DirectoryProjectProvider?
    /// Pushes waiting for the app's `received_done`, by id.
    private var landings: [String: CheckedContinuation<LandResult, any Error>] = [:]
    /// Devices with a `list` or `exports` running, and who waits for each (ADR-082): one at a
    /// time per device, so opening a device does not take several connections at once.
    private var asking: [String: [CheckedContinuation<Void, Never>]] = [:]
    private var listings: [String: Int] = [:]
    /// Let go of when the last device that connected to this Mac's server leaves.
    private var servingAwake: (@Sendable () -> Void)?
    /// The pace of each item other devices copy with this Mac's server, by its id (ADR-091).
    private var servedRates: [String: TransferRate] = [:]
    /// Phones recording for this Mac, by device (`cap_open` to `cap_close`, ADR-086).
    private var captures: [String: CaptureLink] = [:]
    private var closing: [CaptureLink] = []
    /// The Mac's preview of a phone's camera, by device (`cap_preview`, ADR-088).
    private var previews: [String: CapturePreview] = [:]

    public init(
        configuration: Configuration, transport: any LinkTransport, emit: @escaping Emit,
        log: @escaping @Sendable (String) -> Void = { _ in }
    ) {
        config = configuration
        self.transport = transport
        self.emit = emit
        self.log = log
        peers = PeerStore(directory: configuration.stateDir)
        do { try LocalDevice.prepare(stateDir: configuration.stateDir) } catch { log("state folder: \(error)") }
        remote = CompanionRemote(emit: emit, peers: peers, timeout: configuration.remoteTimeout)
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
        case "pair_begin":
            await pairCancelQuietly()
            pairBegin(macName: cmd["mac_name"]?.string ?? Self.defaultMacName())
        case "pair_enter":
            guard let code = cmd["code"]?.string else { return log("pair_enter without code") }
            await pairCancelQuietly()
            pairGeneration += 1
            let generation = pairGeneration
            let name = cmd["mac_name"]?.string ?? Self.defaultMacName()
            pairTask = Task { await self.pairEnter(text: code, macName: name, generation: generation) }
        case "pair_cancel": await pairCancel()
        case "serve_start":
            guard let library = cmd["library_root"]?.string, let exports = cmd["exports_dir"]?.string,
                let staging = cmd["staging_dir"]?.string
            else { return log("serve_start without library_root, exports_dir or staging_dir") }
            await serveStart(
                library: library, exports: exports, staging: staging, name: cmd["device_name"]?.string ?? Self.defaultMacName())
        case "serve_stop": await serveStop()
        case "remote_enable": await remote.setEnabled(cmd["on"]?.boolValue == true)
        case "remote_state":
            guard let seq = cmd["seq"]?.int, let v = cmd["state"],
                let state = try? JSONDecoder().decode(RemoteState.self, from: v.line())
            else { return log("remote_state without seq or a state") }
            await remote.publish(seq: seq, state: state)
        case "remote_done":
            guard let id = cmd["id"]?.string else { return log("remote_done without id") }
            await remote.done(id: id, cmd)
        case "received_done":
            guard let id = cmd["id"]?.string else { return log("received_done without id") }
            receivedDone(id: id, cmd)
        case "list":
            guard let device = cmd["device"]?.string else { return log("list without device") }
            Task { await self.listUntilHashed(device: device) }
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
            await forget(device: device)
        case "cap_open":
            guard let device = cmd["device"]?.string else { return log("cap_open without device") }
            captureOpen(device: device)
        case "cap_close":
            guard let device = cmd["device"]?.string else { return log("cap_close without device") }
            await previews.removeValue(forKey: device)?.stop()
            if let link = captures.removeValue(forKey: device) { await captureClose(link) }
        case "cap_preview":
            guard let device = cmd["device"]?.string, let on = cmd["on"]?.boolValue else { return log("cap_preview without device or on") }
            await capturePreview(device: device, on: on)
        case "cap_arm", "cap_sync", "cap_start", "cap_pause", "cap_resume", "cap_stop", "cap_cancel":
            guard let device = cmd["device"]?.string else { return log("\(name) without device") }
            await captureOpen(device: device).enqueue(cmd)
        case "cap_list":
            guard let device = cmd["device"]?.string else { return log("cap_list without device") }
            Task { await self.captureList(device: device) }
        default: log("unknown command \(name)")
        }
    }

    /// Stops browsing, serving and listening, and closes any connection.
    public func shutdown() async {
        browser?.stop()
        browser = nil
        pairTask?.cancel()
        await pairServer?.stop()
        pairServer = nil
        await serveStop()
        listings = [:]
        if let c = pull?.connection { await c.close(reason: .user) }
        pull?.task.cancel()
        for (_, p) in previews { await p.stop() }
        previews = [:]
        for (_, c) in captures { await captureClose(c) }
        captures = [:]
        // A phone that is there takes a cancel at once; the app gives this process half a second.
        let deadline = ContinuousClock.now + .milliseconds(300)
        while !closing.isEmpty, ContinuousClock.now < deadline { try? await Task.sleep(for: .milliseconds(5)) }
    }

    /// This Mac's name as people see it, for example "Ada's MacBook Air".
    public static func defaultMacName() -> String {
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
        case .state(.ready):
            emit(["ev": "state", "browse": "ready"])
            emitDevices()
        case .state(.denied):
            emit(["ev": "state", "browse": "denied"])
            emitDevices()
        case .state(.failed(let why)):
            log("browse failed: \(why)")
            emit(["ev": "state", "browse": "failed"])
            emitDevices()
        case .services(let s):
            services = s
            emitDevices()
        }
    }

    private func refreshEndpointPeer() async {
        guard let endpoint = config.endpoint, let key = config.endpointKey else { return }
        do {
            let c = try await transport.connect(to: endpoint, credential: .linkKey(key))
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

    /// Paired phones, iPads and Macs, with whether each is on the network now. `role` is
    /// `phone` or `mac` (ADR-076; a peer saved before then is a phone).
    private func emitDevices() {
        var list: [JSONValue] = []
        var seen = Set<String>()
        if let p = endpointPeer {
            seen.insert(p.deviceID)
            list.append([
                "id": .string(p.deviceID), "name": .string(p.deviceName), "model": .string(p.model),
                "role": .string(p.role ?? LinkConstants.rolePhone), "online": true,
            ])
        }
        for p in storedPeers() where !seen.contains(p.deviceID) {
            let found = config.endpoint == nil ? service(for: p) : nil
            // `pair_key` false: paired the old way (ADR-091), so forgetting it may not lock it out.
            var d: JSONValue = [
                "id": .string(p.deviceID), "name": .string(p.deviceName), "model": .string(p.model),
                "role": .string(p.role ?? LinkConstants.rolePhone), "online": .bool(found != nil), "pair_key": .bool(p.pairKey != nil),
            ]
            if let cap = found?.capture?.txt { d["capture"] = .string(cap) }
            list.append(d)
        }
        emit(["ev": "devices", "devices": .array(list)])
    }

    /// The TXT `id` this Mac advertises, so it never lists or pairs with itself.
    private var ownServiceID: String? {
        (try? LocalDevice.macID(stateDir: config.stateDir))
    }

    private func service(for peer: Peer) -> DiscoveredService? {
        services.first { !$0.pairing && $0.id == peer.serviceID }
    }

    private enum Route {
        case found(LinkEndpoint, LinkCredential)
        case failed(code: String, message: String)
    }

    /// Where to reach `device` and with which key: the pair's own key for a device paired since
    /// ADR-091, its link key for one paired before.
    private func route(_ device: String) -> Route {
        if let endpoint = config.endpoint {
            if let key = config.endpointKey { return .found(endpoint, .linkKey(key)) }
            if let p = storedPeers().first(where: { $0.deviceID == device }) { return .found(endpoint, p.credential) }
            return .failed(code: "unknown_device", message: "no key for this device")
        }
        guard let p = storedPeers().first(where: { $0.deviceID == device }) else {
            return .failed(code: "unknown_device", message: "this device is not paired")
        }
        guard let s = service(for: p) else { return .failed(code: "offline", message: "\(p.deviceName) is not on the network") }
        return .found(s.endpoint, p.credential)
    }

    /// Forgets `device` (ADR-091): its pair key is deleted, so it can no longer connect to this
    /// Mac, and a connection it has open is closed. A device paired before pair keys holds this
    /// Mac's link key; once no paired device uses that key any more it is no longer accepted and
    /// is replaced.
    /// Connects to a paired device and keeps the name and model it gives in `hello_ok`, so a
    /// device renamed since pairing shows its new name (in `devices`, and so in Your Devices,
    /// the recorder's menus and Handoff's messages).
    private func connect(_ device: String, _ endpoint: LinkEndpoint, _ credential: LinkCredential) async throws -> any LinkConnection {
        let c = try await transport.connect(to: endpoint, credential: credential)
        let hello = await c.peer
        if hello.deviceID == device { learn(deviceID: device, name: hello.deviceName, model: hello.model) }
        return c
    }

    /// A paired device's current name and model; a change is saved and listed at once.
    private func learn(deviceID: String, name: String?, model: String?) {
        do {
            if try peers.update(deviceID: deviceID, name: name, model: model) { emitDevices() }
        } catch {
            log("cannot update peers.json")
        }
    }

    private func forget(device: String) async {
        let had = (try? peers.serverKeys().acceptsLinkKey) ?? false
        do {
            try peers.remove(deviceID: device)
        } catch {
            log("cannot update peers.json")
        }
        if endpointPeer?.deviceID == device { endpointPeer = nil }
        await peersChanged(hadLinkKeyPeers: had)
        emitDevices()
    }

    /// After the paired devices changed: replaces this Mac's link key when the last device that
    /// used it went, and gives the server the keys it now accepts.
    private func peersChanged(hadLinkKeyPeers: Bool) async {
        guard let keys = try? peers.serverKeys() else { return log("cannot read peers.json") }
        if hadLinkKeyPeers, !keys.acceptsLinkKey {
            do { try LocalDevice.replaceLinkKey(stateDir: config.stateDir) } catch { log("cannot replace the link key") }
        }
        guard let server else { return }
        do {
            try await server.setKeys(
                pairKeys: keys.pairKeys, acceptsLinkKey: keys.acceptsLinkKey,
                linkKey: LocalDevice.linkKey(stateDir: config.stateDir))
        } catch {
            log("serving: cannot take the new keys")
        }
    }

    // MARK: - Capture (ADR-086)

    /// The capture link to `device`, started on first use.
    @discardableResult
    private func captureOpen(device: String) -> CaptureLink {
        if let c = captures[device] { return c }
        let link = CaptureLink(
            device: device,
            connect: { [weak self] in
                guard let self else { throw LinkClientError.transport(.closed) }
                return try await self.captureConnect(device)
            }, emit: emit, timing: config.capture, log: log)
        captures[device] = link
        Task { await link.start() }
        return link
    }

    private func captureClose(_ link: CaptureLink) async {
        closing.append(link)
        await link.close()
        Task {
            await link.finished()
            closing.removeAll { $0 === link }
        }
    }

    /// Starts or stops asking `device` for its camera picture (ADR-088).
    private func capturePreview(device: String, on: Bool) async {
        guard on else {
            await previews.removeValue(forKey: device)?.stop()
            return
        }
        guard previews[device] == nil else { return }
        let p = CapturePreview(
            device: device,
            connect: { [weak self] in
                guard let self else { throw LinkClientError.transport(.closed) }
                return try await self.captureConnect(device)
            }, emit: emit, timing: config.capture, log: log)
        previews[device] = p
        await p.start()
    }

    private func captureConnect(_ device: String) async throws -> any LinkConnection {
        switch route(device) {
        case .found(let endpoint, let credential): return try await connect(device, endpoint, credential)
        case .failed(let code, let message):
            throw code == "offline" ? LinkClientError.transport(.connectFailed(message)) : LinkClientError.remote(.notFound, message)
        }
    }

    /// `cap_list{device}` on a connection of its own: `cap_list{device, captures, error?}`.
    private func captureList(device: String) async {
        func failed(_ code: String, _ message: String) {
            emit(["ev": "cap_list", "device": .string(device), "captures": [], "error": ["code": .string(code), "message": .string(message)]])
        }
        let connection: any LinkConnection
        do { connection = try await captureConnect(device) } catch {
            let f = Self.failure(error)
            return failed(f.code, f.message)
        }
        do {
            let list = try await connection.capList()
            await connection.close(reason: .done)
            emit(["ev": "cap_list", "device": .string(device), "captures": try JSONValue.from(list)])
        } catch {
            await connection.close(reason: nil)
            let f = Self.failure(error)
            failed(f.code, f.message)
        }
    }

    // MARK: - Projects

    private func posterDir(_ device: String) -> URL {
        config.cacheDir.appendingPathComponent("posters").appendingPathComponent(Self.safeName(device) ?? "unknown")
    }

    private func listUntilHashed(device: String) async {
        let mine = (listings[device] ?? 0) + 1
        listings[device] = mine
        var shown = await list(device: device, after: nil)
        for wait in config.relistAfter {
            guard let list = shown, list.contains(where: { $0.state == .ready && $0.rev == nil }) else { return }
            try? await Task.sleep(for: wait)
            guard listings[device] == mine else { return }
            shown = await self.list(device: device, after: list)
        }
    }

    private func list(device: String, after shown: [ProjectSummary]?) async -> [ProjectSummary]? {
        await waitTurn(device)
        defer { endTurn(device) }
        let dir = posterDir(device)
        func failed(_ code: String, _ message: String) -> [ProjectSummary]? {
            if shown == nil {
                emit([
                    "ev": "projects", "device": .string(device), "projects": [], "poster_dir": .string(dir.path),
                    "error": ["code": .string(code), "message": .string(message)],
                ])
            }
            return nil
        }
        let endpoint: LinkEndpoint
        let credential: LinkCredential
        switch route(device) {
        case .found(let e, let c): (endpoint, credential) = (e, c)
        case .failed(let code, let message): return failed(code, message)
        }
        let connection: any LinkConnection
        do { connection = try await connect(device, endpoint, credential) } catch {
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
            if projects != shown {
                emit(["ev": "projects", "device": .string(device), "projects": try JSONValue.from(projects), "poster_dir": .string(dir.path)])
            }
            return projects
        } catch {
            await connection.close(reason: nil)
            let f = Self.failure(error)
            return failed(f.code, f.message)
        }
    }

    /// Waits until no other `list` or `exports` runs for `device`, then takes the turn.
    private func waitTurn(_ device: String) async {
        guard asking[device] != nil else {
            asking[device] = []
            return
        }
        await withCheckedContinuation { asking[device, default: []].append($0) }
    }

    private func endTurn(_ device: String) {
        guard var waiting = asking[device] else { return }
        if waiting.isEmpty {
            asking[device] = nil
        } else {
            let next = waiting.removeFirst()
            asking[device] = waiting
            next.resume()
        }
    }

    /// Connects for a copy once the listings already asked of `device` are answered, so the copy
    /// never races them for the device's connections; later listings do not wait for the copy.
    private func connectForTransfer(device: String, endpoint: LinkEndpoint, credential: LinkCredential) async throws -> any LinkConnection {
        await waitTurn(device)
        defer { endTurn(device) }
        return try await connect(device, endpoint, credential)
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
        let awake = config.keepAwake("Copying a project from another device")
        defer {
            awake()
            if pullGeneration == generation { pull = nil }
        }
        let route = route(device)
        guard case .found(let endpoint, let credential) = route else {
            if case .failed(let code, let message) = route {
                emit(Self.pullFailed(project, code: code, message: message, resumable: code == "offline"))
            }
            return
        }
        let connection: any LinkConnection
        do { connection = try await connectForTransfer(device: device, endpoint: endpoint, credential: credential) } catch {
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
        await waitTurn(device)
        defer { endTurn(device) }
        func failed(_ code: String, _ message: String) {
            emit(["ev": "exports", "device": .string(device), "exports": [], "error": ["code": .string(code), "message": .string(message)]])
        }
        guard case .found(let endpoint, let credential) = route(device) else {
            if case .failed(let code, let message) = route(device) { failed(code, message) }
            return
        }
        let connection: any LinkConnection
        do { connection = try await connect(device, endpoint, credential) } catch {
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
        let awake = config.keepAwake("Copying with another device")
        defer {
            awake()
            if pullGeneration == generation { pull = nil }
        }
        let route = route(device)
        guard case .found(let endpoint, let credential) = route else {
            if case .failed(let code, let message) = route { emit(failed(code, message, code == "offline")) }
            return
        }
        let connection: any LinkConnection
        do { connection = try await connectForTransfer(device: device, endpoint: endpoint, credential: credential) } catch {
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
    static func safeName(_ id: String) -> String? { LinkPath.isPlainID(id) ? id : nil }

    // MARK: - Pairing

    /// Shows a new typed code (ADR-076; text only, no QR code), then tries each device
    /// listening for a pairing until one takes the code, and pairs both ways: this Mac keeps the
    /// device's key and hands over its own.
    private func pairBegin(macName: String) {
        stopPairing()
        pairGeneration += 1
        let generation = pairGeneration
        let code: PairingCode
        let me: DeviceInfo
        let key: Data
        do {
            let name = String(macName.prefix(64))
            me = try LocalDevice.info(stateDir: config.stateDir, name: name, app: config.app)
            key = try LocalDevice.linkKey(stateDir: config.stateDir)
            code = try PairingCode.generate(shownBy: me.serviceID, name: name)
        } catch {
            emit(["ev": "pair_failed", "code": "internal"])
            return
        }
        guard let typed = code.typed else {
            emit(["ev": "pair_failed", "code": "internal"])
            return
        }
        let seconds = Int64(config.pairLifetime.components.seconds)
        // `text` is what a `.scpair` file holds (ADR-078): the same code, with this Mac's name.
        emit([
            "ev": "pair_code", "code": .string(typed), "text": .string(code.text), "name": .string(code.macName),
            "expires_s": .int(seconds),
        ])
        if config.endpoint == nil, browser == nil {
            browser = transport.browse { update in Task { await self.browseUpdate(update) } }
        }
        pairTask = Task { await self.runPairing(code: code, me: me, key: key, generation: generation) }
    }

    /// Cancels whichever pairing is running.
    private func pairCancel() async {
        let running = pairTask != nil || pairServer != nil
        stopPairing()
        if let s = pairServer {
            pairServer = nil
            await s.stop()
        }
        pairGeneration += 1
        if running { emit(["ev": "pair_failed", "code": "canceled"]) }
    }

    private func stopPairing() {
        pairTask?.cancel()
        pairTask = nil
    }

    private func pairCandidates() -> [(key: String, endpoint: LinkEndpoint)] {
        if let e = config.endpoint { return [("endpoint", e)] }
        let own = ownServiceID
        return services.filter { $0.pairing && ($0.id == nil || $0.id != own) }.prefix(config.maxPairCandidates).map {
            ($0.name, $0.endpoint)
        }
    }

    private func runPairing(code: PairingCode, me: DeviceInfo, key: Data, generation: Int) async {
        let deadline = ContinuousClock.now + config.pairLifetime
        var refused = Set<String>()
        let store = peers
        let had = (try? peers.serverKeys().acceptsLinkKey) ?? false
        while ContinuousClock.now < deadline, !Task.isCancelled, pairGeneration == generation {
            let candidates = pairCandidates()
            if config.endpoint == nil { refused.formIntersection(candidates.map(\.key)) }
            for c in candidates where !refused.contains(c.key) {
                guard !Task.isCancelled, pairGeneration == generation, ContinuousClock.now < deadline else { break }
                do {
                    let peer = try await transport.pair(
                        at: c.endpoint, code: code, ownIdentity: me, ownKey: key, handshakeTimeout: config.pairHandshakeTimeout
                    ) { p in
                        try store.save(Peer(p))
                    }
                    await peersChanged(hadLinkKeyPeers: had)
                    guard pairGeneration == generation else { return }
                    pairTask = nil
                    pairGeneration += 1
                    emit(["ev": "paired", "device": .string(peer.deviceID), "both_ways": .bool(peer.bothWays)])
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

    /// "Enter a code" (ADR-076): listens for pairing with the code another device shows (typed,
    /// or `SCPAIR1`/`SCPAIR2` QR text), advertising `pair=1`, until that device connects, the
    /// code is spent, or 120 seconds pass. Saves the device and its key.
    private func pairEnter(text: String, macName: String, generation: Int) async {
        let code: PairingCode
        do {
            code = try PairingCode.parse(text)
        } catch {
            guard pairGeneration == generation else { return }
            pairTask = nil
            emit(["ev": "pair_failed", "code": "bad_code"])
            return
        }
        let server: LinkServer
        let port: UInt16
        do {
            let me = try LocalDevice.info(stateDir: config.stateDir, name: String(macName.prefix(64)), app: config.app)
            let key = try LocalDevice.linkKey(stateDir: config.stateDir)
            server = LinkServer(
                provider: EmptyProvider(), device: me,
                configuration: .init(
                    mode: .pairing(code: code), linkKey: key, port: 0, advertise: !config.loopback, loopbackOnly: config.loopback,
                    offersPairKeys: true))
            port = try await server.start()
        } catch {
            log("pairing listener: \(error)")
            guard pairGeneration == generation else { return }
            pairTask = nil
            emit(["ev": "pair_failed", "code": "listen_failed"])
            return
        }
        guard pairGeneration == generation else { return await server.stop() }
        pairServer = server
        let seconds = Int64(config.pairLifetime.components.seconds)
        emit([
            "ev": "pair_waiting", "name": .string(code.macName), "expires_s": .int(seconds), "port": .int(Int64(port)),
        ])
        let lifetime = config.pairLifetime
        let events = server.events
        let timer = Task {
            try? await Task.sleep(for: lifetime)
            await server.stop()
        }
        var outcome: JSONValue = ["ev": "pair_failed", "code": "expired"]
        let had = (try? peers.serverKeys().acceptsLinkKey) ?? false
        for await e in events {
            switch e {
            case .pairedBothWays(let peer):
                do {
                    try peers.save(peer)
                    await peersChanged(hadLinkKeyPeers: had)
                    outcome = ["ev": "paired", "device": .string(peer.deviceID), "both_ways": true]
                } catch {
                    log("cannot update peers.json")
                    outcome = ["ev": "pair_failed", "code": "internal"]
                }
            case .paired:
                outcome = ["ev": "pair_failed", "code": "unsupported"]
            case .pairingFailed(let why):
                outcome = ["ev": "pair_failed", "code": .string(why)]
            default:
                continue
            }
            break
        }
        timer.cancel()
        await server.stop()
        guard pairGeneration == generation, pairServer === server else { return }
        pairServer = nil
        pairTask = nil
        pairGeneration += 1
        emit(outcome)
        if outcome["ev"]?.string == "paired" { emitDevices() }
    }

    private func pairCancelQuietly() async {
        stopPairing()
        if let s = pairServer {
            pairServer = nil
            await s.stop()
        }
    }

    // MARK: - Serving (ADR-076)

    /// Serves the Library's projects, the videos in `exports` and takes pushes, staged in
    /// `staging`, until `serve_stop`. Advertises `_simplecapture._tcp` unless in loopback mode.
    private func serveStart(library: String, exports: String, staging: String, name: String) async {
        guard [library, exports, staging].allSatisfy({ $0.hasPrefix("/") }) else {
            return emit(["ev": "serve_failed", "code": "bad_request", "message": "paths must be absolute"])
        }
        await serveStop(quiet: true)
        let libraryURL = URL(fileURLWithPath: library)
        let server: LinkServer
        do {
            let me = try LocalDevice.info(stateDir: config.stateDir, name: String(name.prefix(64)), app: config.app)
            let key = try LocalDevice.linkKey(stateDir: config.stateDir)
            let receiver = CompanionReceiver(volume: libraryURL) { kind, name, staged, rev, sender, replaces in
                try await self.receive(kind: kind, name: name, staged: staged, rev: rev, from: sender, replaces: replaces)
            }
            let projects = DirectoryProjectProvider(root: libraryURL, cache: LinkHashCache(url: config.cacheDir.appendingPathComponent("hashes.json")))
            let keys = (try? peers.serverKeys()) ?? (pairKeys: [], acceptsLinkKey: true)
            server = LinkServer(
                provider: projects, exports: DirectoryExportProvider(folder: URL(fileURLWithPath: exports)),
                receiver: receiver, remote: remote, stagingRoot: URL(fileURLWithPath: staging), device: me,
                configuration: .init(
                    mode: .normal, linkKey: key, port: config.servePort, advertise: !config.loopback, loopbackOnly: config.loopback,
                    pairKeys: keys.pairKeys, acceptsLinkKey: keys.acceptsLinkKey))
            serving = projects
        } catch {
            return emit(["ev": "serve_failed", "code": "internal", "message": "this Mac's link identity could not be made"])
        }
        self.server = server
        let events = server.events
        Task { [weak self] in
            for await e in events { await self?.serverEvent(e, from: server) }
        }
        do {
            let port = try await server.start()
            guard self.server === server else { return }
            emit(["ev": "serving", "on": true, "port": .int(Int64(port))])
        } catch {
            guard self.server === server else { return }
            self.server = nil
            await server.stop()
            emit(["ev": "serve_failed", "code": "listen_failed", "message": .string("\(error)")])
        }
    }

    private func serveStop(quiet: Bool = false) async {
        guard let s = server else { return }
        server = nil
        servingAwake?()
        servingAwake = nil
        await serving?.stopHashing()
        serving = nil
        await s.stop()
        await remote.stop()
        for (_, c) in landings { c.resume(throwing: ReceiverError.io("this Mac stopped sharing")) }
        landings = [:]
        if !quiet { emit(["ev": "serving", "on": false]) }
    }

    private func serverEvent(_ e: LinkServerEvent, from source: LinkServer) {
        guard source === server else { return }
        switch e {
        case .connected:
            if servingAwake == nil { servingAwake = config.keepAwake("Another device is copying with this Mac") }
        case .identified(let p):
            if let id = p.deviceID, let stored = storedPeers().first(where: { $0.deviceID == id }),
                stored.keyID == nil || stored.keyID == p.pairKeyID
            {
                // A device paired with a pair key is renamed only by a connection that proved it.
                learn(deviceID: id, name: p.deviceName, model: p.model)
            }
            var v: JSONValue = ["ev": "peer", "state": "connected", "role": .string(p.role)]
            if let id = p.deviceID, Self.safeName(id) != nil { v["device"] = .string(id) }
            if let n = p.deviceName { v["name"] = .string(n) }
            if let m = p.model { v["model"] = .string(m) }
            emit(v)
        case .disconnected:
            servingAwake?()
            servingAwake = nil
            emit(["ev": "peer", "state": "disconnected"])
        case .failed(let message):
            log("serving: \(message)")
        case .transferProgress(let t):
            servedRates[t.id, default: TransferRate()].add(doneBytes: t.doneBytes)
            var v = Self.served(t)
            v["ev"] = "serve_progress"
            v["bps"] = .int(servedRates[t.id]?.bytesPerSecond ?? 0)
            emit(v)
        case .transferEnded(let t, let completed):
            servedRates[t.id] = nil
            var v = Self.served(t)
            v["ev"] = "serve_ended"
            v["completed"] = .bool(completed)
            emit(v)
        default:
            break
        }
    }

    /// An item another device copies with this Mac (ADR-091), as `serve_progress` and
    /// `serve_ended` carry it: `dir` is `receiving` (a push) or `sending` (a copy from this Mac);
    /// `name` the pushed folder or file name, the project id or the video's name.
    static func served(_ t: ServedTransfer) -> JSONValue {
        var v: JSONValue = [
            "id": .string(t.id), "dir": .string(t.direction.rawValue), "kind": .string(t.kind.rawValue), "name": .string(t.name),
            "done_bytes": .int(t.doneBytes), "total_bytes": .int(t.totalBytes),
        ]
        if let d = t.peer?.deviceID, safeName(d) != nil { v["device"] = .string(d) }
        if let n = t.peer?.deviceName { v["device_name"] = .string(n) }
        return v
    }

    /// A push arrived complete: the app lands it (projects with `import::land`, videos into its
    /// downloads) and answers `received_done`, whose result goes back to the sender.
    private func receive(
        kind: PushKind, name: String, staged: URL, rev: String?, from sender: ConnectedPeer?, replaces: String?
    ) async throws -> LandResult {
        let id = UUID().uuidString.lowercased()
        var v: JSONValue = ["ev": "received", "id": .string(id), "kind": .string(kind.rawValue), "name": .string(name), "staged": .string(staged.path)]
        if let d = sender?.deviceID, Self.safeName(d) != nil { v["device"] = .string(d) }
        if let n = sender?.deviceName { v["device_name"] = .string(n) }
        if let replaces { v["replaces"] = .string(replaces) }
        if kind == .project, let rev { v["rev"] = .string(rev) }
        let timeout = config.landTimeout
        return try await withCheckedThrowingContinuation { c in
            landings[id] = c
            emit(v)
            Task {
                try? await Task.sleep(for: timeout)
                self.landTimedOut(id)
            }
        }
    }

    private func landTimedOut(_ id: String) {
        landings.removeValue(forKey: id)?.resume(throwing: ReceiverError.io("the Mac app did not take it"))
    }

    private func receivedDone(id: String, _ cmd: JSONValue) {
        guard let c = landings.removeValue(forKey: id) else { return log("received_done for nothing waiting") }
        if let code = cmd["code"]?.string {
            let message = cmd["message"]?.string ?? code
            switch code {
            case "bad_request": c.resume(throwing: ReceiverError.badRequest(message))
            case "not_ready": c.resume(throwing: ReceiverError.inUse(message))
            default: c.resume(throwing: ReceiverError.io(message))
            }
        } else {
            c.resume(
                returning: LandResult(
                    name: cmd["name"]?.string ?? "", already: cmd["already"]?.boolValue ?? false,
                    replaced: cmd["replaced"]?.boolValue ?? false, rev: cmd["rev"]?.string, kept: cmd["kept"]?.string))
        }
    }

}

/// What the pairing listener serves: nothing (pairing mode answers no project requests).
private struct EmptyProvider: ProjectProvider {
    func projects() async throws -> [ProjectSummary] { [] }
    func files(of project: String) async throws -> [FileEntry] { throw ProviderError.notFound }
    func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader { throw ProviderError.notFound }
    func poster(of project: String) async throws -> Data? { nil }
    func markDone(project: String, rev: String) async throws {}
}

/// Hands each complete push to the app (`received`) and waits for its `received_done`.
struct CompanionReceiver: LinkReceiver {
    typealias Handler = @Sendable (PushKind, String, URL, _ rev: String?, ConnectedPeer?, _ replaces: String?) async throws -> LandResult

    let volume: URL
    let replacesOriginals = true
    let handler: Handler

    init(volume: URL, handler: @escaping Handler) {
        self.volume = volume
        self.handler = handler
    }

    func land(kind: PushKind, name: String, staged: URL) async throws -> LandResult {
        try await handler(kind, name, staged, nil, nil, nil)
    }

    func land(kind: PushKind, name: String, staged: URL, rev: String, from sender: ConnectedPeer?) async throws -> LandResult {
        try await handler(kind, name, staged, rev, sender, nil)
    }

    func land(back staged: URL, name: String, replaces: String, rev: String, from sender: ConnectedPeer?) async throws -> LandResult {
        try await handler(.project, name, staged, rev, sender, replaces)
    }

    func freeBytes() -> Int64? {
        DiskSpace.free(at: volume)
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
    private var rate: TransferRate?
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
            if rate == nil { rate = TransferRate() }
            rate?.add(doneBytes: p.doneBytes, at: now)
            if let last, now - last < interval { return nil }
            last = now
            return [
                "ev": "progress", field: .string(value), "done_bytes": .int(p.doneBytes), "total_bytes": .int(p.totalBytes),
                "bps": .int(rate?.bytesPerSecond ?? 0),
            ]
        }
        guard let event else { return }
        emit(event)
        lock.withLock { last = .now }
    }
}

/// Holds a `ProcessInfo` activity that keeps the Mac from idle sleep (ADR-082).
public enum SystemAwake {
    private final class Token: @unchecked Sendable {
        let lock = NSLock()
        var activity: (any NSObjectProtocol)?
        init(_ a: any NSObjectProtocol) { activity = a }
    }

    public static func hold(_ reason: String) -> @Sendable () -> Void {
        let token = Token(ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleSystemSleepDisabled], reason: reason))
        return {
            let a: (any NSObjectProtocol)? = token.lock.withLock {
                defer { token.activity = nil }
                return token.activity
            }
            if let a { ProcessInfo.processInfo.endActivity(a) }
        }
    }
}
