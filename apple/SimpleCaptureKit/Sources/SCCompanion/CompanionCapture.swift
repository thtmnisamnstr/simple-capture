import Foundation
import SCLink
import SCLinkProtocol

/// How often the helper talks to a phone recording for this Mac (ADR-086).
public struct CaptureTiming: Sendable {
    /// `cap_hello` (no session yet) or `cap_status` (a session) this often.
    public var poll: Duration = .seconds(2)
    /// A lost connection is tried again this often while the capture is open.
    public var reconnect: Duration = .seconds(3)
    /// A burst of timed pings this often while the phone records, besides one when armed and
    /// one before the stop.
    public var syncEvery: Duration = .seconds(15)
    public var burstPings = 8
    public var burstGap: Duration = .milliseconds(20)
    /// `cap_preview` this often while the Mac's preview shows a phone camera (ADR-088).
    public var previewEvery: Duration = CapturePreviewLimits.interval
    /// After `not_ready`, ask again this much later.
    public var previewNotReady: Duration = .seconds(1)
    /// A phone that does not list `capture_preview` is not asked; its connection is tried again
    /// this much later, in case the app on it was updated.
    public var previewUnsupported: Duration = .seconds(30)

    public init() {}
}

/// One phone recording for this Mac (`cap_open{device}` to `cap_close`): a connection of its
/// own that takes the app's capture commands in order, polls the phone, runs the clock-sync
/// bursts, and comes back every `timing.reconnect` after it is lost. Commands that arrive while
/// the phone is unreachable wait for the next connection; the app also replays its whole log on
/// a reconnect, which the phone takes as it took it the first time.
///
/// Events: `cap_state{device, connected, ready?, state?, session?, mic?, camera?, free_bytes?,
/// elapsed_ns?, warning?, ended?}` when any of these change (`elapsed_ns` alone does not count),
/// `cap_samples{device, session, samples:[{t1,t2,t3,t4}]}` after each burst,
/// `cap_stopped{device, session, project, total_bytes, ended}` once the phone's files are
/// complete, and `cap_failed{device, op, session?, code, message}` when the phone refuses a
/// command.
actor CaptureLink {
    let device: String
    private let connect: @Sendable () async throws -> any LinkConnection
    private let emit: LinkCompanion.Emit
    private let timing: CaptureTiming
    private let log: @Sendable (String) -> Void

    private var connection: (any LinkConnection)?
    private var queue: [JSONValue] = []
    private var open = true
    /// Closed with a `cap_cancel` the phone doesn't have yet: until when to keep trying. After ten
    /// minutes without this Mac the phone ends its recording by itself.
    private var cancelBy: ContinuousClock.Instant?
    private var cancelling = false
    private var wake: CheckedContinuation<Void, Never>?
    private var loop: Task<Void, Never>?

    /// What the phone said last.
    private var connected: Bool?
    private var ready = false
    private var mic: Bool?
    private var camera: CaptureLens??
    private var freeBytes: Int64?
    private var state: CaptureState?
    private var session: String?
    private var elapsedNs: Int64?
    private var warning: String?
    private var ended: String?
    private var lastEmitted: JSONValue?

    private var lastPoll: ContinuousClock.Instant?
    private var lastBurst: ContinuousClock.Instant?

    init(
        device: String, connect: @escaping @Sendable () async throws -> any LinkConnection, emit: @escaping LinkCompanion.Emit,
        timing: CaptureTiming, log: @escaping @Sendable (String) -> Void
    ) {
        self.device = device
        self.connect = connect
        self.emit = emit
        self.timing = timing
        self.log = log
    }

    func start() {
        guard loop == nil else { return }
        loop = Task { await self.run() }
    }

    /// A command for this phone; it runs after the ones before it.
    func enqueue(_ cmd: JSONValue) {
        queue.append(cmd)
        poke()
    }

    /// `cap_close`: ends the connection and the loop. This says the last `cap_state`: a later one
    /// could come after that of a new link to the same phone.
    func close() async {
        guard open else { return }
        queue = queue.filter { $0["cmd"]?.string == "cap_cancel" }
        if queue.isEmpty, !cancelling {
            connected = false
            publish()
        } else {
            cancelBy = .now + Self.cancelWithin
        }
        open = false
        poke()
        if !going { await disconnect() }
    }

    func finished() async { await loop?.value }

    private static let cancelWithin: Duration = .seconds(600)

    private var going: Bool {
        open || (cancelBy.map { .now < $0 } ?? false) && (!queue.isEmpty || cancelling)
    }

    private func disconnect() async {
        guard let c = connection else { return }
        connection = nil
        await c.close(reason: .done)
    }

    // MARK: - The loop

    private func run() async {
        while going {
            if connection == nil {
                do {
                    let c = try await connect()
                    connection = c
                    guard going else { break }
                    lastPoll = nil
                    connected = true
                    await poll()
                } catch {
                    connected = false
                    publish()
                    await sleep(for: timing.reconnect)
                    continue
                }
            }
            if !queue.isEmpty {
                let cmd = queue.removeFirst()
                cancelling = cmd["cmd"]?.string == "cap_cancel"
                await run(cmd)
                cancelling = false
                continue
            }
            let now = ContinuousClock.now
            if lastPoll.map({ now - $0 >= timing.poll }) ?? true {
                await poll()
                continue
            }
            if [.recording, .paused].contains(state), let s = session, lastBurst.map({ now - $0 >= timing.syncEvery }) ?? true {
                await burst(session: s)
                continue
            }
            let nextPoll = (lastPoll ?? now) + timing.poll
            await sleep(until: nextPoll)
        }
        await disconnect()
    }

    private func poke() {
        wake?.resume()
        wake = nil
    }

    private func sleep(until deadline: ContinuousClock.Instant) async {
        guard queue.isEmpty, open else { return }
        let timer = Task { [weak self] in
            do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
            await self?.poke()
        }
        await withCheckedContinuation { wake = $0 }
        timer.cancel()
    }

    /// Waits out a reconnect pause; only `cap_close` cuts it short.
    private func sleep(for d: Duration) async {
        let deadline = ContinuousClock.now + d
        while going, ContinuousClock.now < deadline {
            let timer = Task { [weak self] in
                do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
                await self?.poke()
            }
            await withCheckedContinuation { wake = $0 }
            timer.cancel()
        }
    }

    /// The connection broke: report it and try again later.
    private func lost(_ error: any Error) async {
        log("capture link to a phone lost: \(LinkCompanion.failure(error).code)")
        if let c = connection {
            connection = nil
            await c.close(reason: nil)
        }
        connected = false
        publish()
    }

    private static func isTransport(_ error: any Error) -> Bool {
        guard let e = error as? LinkClientError else { return false }
        switch e {
        case .transport, .peerBye: return true
        default: return false
        }
    }

    // MARK: - Polling

    /// `cap_hello` while the phone has no session (it names the roles it offers), `cap_status`
    /// once it has one.
    private func poll() async {
        lastPoll = .now
        guard let c = connection else { return }
        do {
            if session == nil || state == .finished || state == .failed || state == .idle || state == .waiting
                || state == .connected
            {
                let h = try await c.capHello()
                ready = true
                mic = h.mic
                camera = .some(h.camera)
                freeBytes = h.freeBytes
                state = h.state
                session = h.session
            } else {
                let s = try await c.capStatus()
                state = s.state
                session = s.session ?? session
                elapsedNs = s.elapsedNs
                freeBytes = s.freeBytes
                warning = s.warning
                ended = s.ended
                ready = s.state != .idle
            }
        } catch LinkClientError.remote(let code, _) where code == .notReady || code == .unknownType {
            ready = false
            state = .idle
        } catch {
            if Self.isTransport(error) { return await lost(error) }
            log("capture poll: \(LinkCompanion.failure(error).code)")
        }
        publish()
    }

    private func publish() {
        guard open else { return }
        var v: JSONValue = ["ev": "cap_state", "device": .string(device), "connected": .bool(connected == true)]
        if connected == true {
            v["ready"] = .bool(ready)
            if let state { v["state"] = .string(state.rawValue) }
            if let session { v["session"] = .string(session) }
            if let mic { v["mic"] = .bool(mic) }
            if let camera { v["camera"] = camera.map { .string($0.rawValue) } ?? .null }
            if let freeBytes { v["free_bytes"] = .int(freeBytes) }
            if let warning { v["warning"] = .string(warning) }
            if let ended { v["ended"] = .string(ended) }
        }
        guard v != lastEmitted else { return }
        lastEmitted = v
        if let elapsedNs, connected == true { v["elapsed_ns"] = .int(elapsedNs) }
        emit(v)
    }

    // MARK: - Clock sync

    /// `burstPings` timed pings `burstGap` apart, reported as one `cap_samples`.
    private func burst(session: String) async {
        lastBurst = .now
        guard let c = connection else { return }
        var samples: [JSONValue] = []
        for i in 0..<timing.burstPings {
            if i > 0 { try? await Task.sleep(for: timing.burstGap) }
            do {
                let s = try await c.syncPing()
                samples.append(["t1": .int(s.t1), "t2": .int(s.t2), "t3": .int(s.t3), "t4": .int(s.t4)])
            } catch {
                if Self.isTransport(error) { return await lost(error) }
                log("sync ping: \(LinkCompanion.failure(error).code)")
                break
            }
        }
        guard !samples.isEmpty else { return }
        emit(["ev": "cap_samples", "device": .string(device), "session": .string(session), "samples": .array(samples)])
    }

    // MARK: - Commands

    private func failed(_ op: String, _ session: String?, _ error: any Error) {
        let f = LinkCompanion.failure(error)
        var v: JSONValue = ["ev": "cap_failed", "device": .string(device), "op": .string(op), "code": .string(f.code), "message": .string(f.message)]
        if let session { v["session"] = .string(session) }
        emit(v)
    }

    private static func lens(_ v: JSONValue?) -> CaptureLens? {
        v?.string.map { CaptureLens(rawValue: $0) }
    }

    private static func number(_ v: JSONValue?) -> Double? {
        switch v {
        case .int(let i)?: Double(i)
        case .double(let d)?: d
        default: nil
        }
    }

    /// Runs one app command on the connection. A broken connection puts the command back at the
    /// front, so it goes out first once the phone is back.
    private func run(_ cmd: JSONValue) async {
        guard let c = connection else {
            queue.insert(cmd, at: 0)
            return
        }
        let name = cmd["cmd"]?.string ?? ""
        let s = cmd["session"]?.string
        do {
            switch name {
            case "cap_arm":
                guard let s, let m = cmd["mic"]?.boolValue else { return log("cap_arm without session or mic") }
                _ = try await c.capArm(session: s, mic: m, camera: Self.lens(cmd["camera"]))
                session = s
                state = .armed
                ended = nil
                publish()
                await burst(session: s)
            case "cap_sync":
                guard let s, let anchor = cmd["anchor_mac_ns"]?.int, let offset = cmd["offset_ns"]?.int,
                    let skew = Self.number(cmd["skew_ppm"]), let rtt = cmd["rtt_ns"]?.int
                else { return log("cap_sync without its fields") }
                state = try await c.capSync(session: s, anchorMacNs: anchor, offsetNs: offset, skewPpm: skew, rttNs: rtt)
                publish()
            case "cap_start":
                guard let s, let at = cmd["start_mac_ns"]?.int else { return log("cap_start without session or start_mac_ns") }
                state = try await c.capStart(session: s, startMacNs: at)
                session = s
                publish()
            case "cap_pause", "cap_resume":
                guard let s, let at = cmd["at_mac_ns"]?.int else { return log("\(name) without session or at_mac_ns") }
                state =
                    name == "cap_pause"
                    ? try await c.capPause(session: s, atMacNs: at) : try await c.capResume(session: s, atMacNs: at)
                publish()
            case "cap_stop":
                guard let s, let at = cmd["at_mac_ns"]?.int else { return log("cap_stop without session or at_mac_ns") }
                await burst(session: s)
                guard connection != nil else {
                    queue.insert(cmd, at: 0)
                    return
                }
                let r = try await c.capStop(session: s, atMacNs: at)
                state = .finished
                ended = r.ended
                publish()
                emit([
                    "ev": "cap_stopped", "device": .string(device), "session": .string(s), "project": .string(r.project),
                    "total_bytes": .int(r.totalBytes), "ended": .string(r.ended),
                ])
            case "cap_cancel":
                guard let s else { return log("cap_cancel without session") }
                state = try await c.capCancel(session: s)
                if session == s { session = nil }
                publish()
            default:
                log("unknown capture command \(name)")
            }
        } catch {
            if Self.isTransport(error) {
                if open || name == "cap_cancel" { queue.insert(cmd, at: 0) }
                if !open, !queue.isEmpty, cancelBy == nil { cancelBy = .now + Self.cancelWithin }
                return await lost(error)
            }
            failed(name, s, error)
        }
    }
}
