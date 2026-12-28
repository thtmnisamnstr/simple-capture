import Foundation
import SCLink
import SCLinkProtocol

/// The Mac app's recorder as `LinkServer` sees it (feature `remote`, ADR-085). The app pushes
/// the recorder's state (`remote_state{seq, state}`) and whether remote control is on
/// (`remote_enable{on}`); long polls wait here for the next state. A phone's action goes to the
/// app as `remote{id, …}`, the way pushes go as `received`, and waits for its `remote_done`.
actor CompanionRemote: RemoteControlProvider {
    private let emit: LinkCompanion.Emit
    private let peers: PeerStore
    private let timeout: Duration
    /// How long after the last long poll ends without another the remote counts as gone: a
    /// phone polls again at once, so a short gap means it left.
    private let goneAfter: Duration
    private var enabled = false
    private var seq: Int64 = 0
    private var current = RemoteState(phase: .idle)
    private var waiters: [UUID: CheckedContinuation<Void, Never>] = [:]
    private var pending: [String: CheckedContinuation<JSONValue, Never>] = [:]
    private var polls = 0
    private var connected = false
    private var goneCheck: Task<Void, Never>?

    init(emit: @escaping LinkCompanion.Emit, peers: PeerStore, timeout: Duration, goneAfter: Duration = .seconds(3)) {
        self.emit = emit
        self.peers = peers
        self.timeout = timeout
        self.goneAfter = goneAfter
    }

    // MARK: - From the app

    func setEnabled(_ on: Bool) {
        enabled = on
        if !on {
            wakeAll()
            setConnected(false)
        }
    }

    /// A newer state from the app; an older or repeated `seq` is ignored.
    func publish(seq: Int64, state: RemoteState) {
        guard seq > self.seq else { return }
        self.seq = seq
        current = state
        wakeAll()
    }

    /// `remote_done{id, …}` for a waiting action or sources request.
    func done(id: String, _ reply: JSONValue) {
        pending.removeValue(forKey: id)?.resume(returning: reply)
    }

    /// Serving stopped: every waiting request ends.
    func stop() {
        for (_, c) in pending { c.resume(returning: ["ok": false, "code": "internal", "message": "this Mac stopped sharing"]) }
        pending = [:]
        wakeAll()
        setConnected(false)
    }

    // MARK: - RemoteControlProvider

    func isEnabled() -> Bool { enabled }

    func allows(deviceID: String) -> Bool {
        ((try? peers.load()) ?? []).contains { $0.deviceID == deviceID }
    }

    func state(since: Int64, waitMs: Int) async -> (seq: Int64, state: RemoteState) {
        polls += 1
        setConnected(true)
        defer { pollEnded() }
        guard seq <= since, waitMs > 0, enabled else { return (seq, current) }
        let id = UUID()
        let timer = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(waitMs))
            await self?.wake(id)
        }
        await withCheckedContinuation { waiters[id] = $0 }
        timer.cancel()
        return (seq, current)
    }

    func action(_ request: RemoteActionRequest, from peer: ConnectedPeer) async throws -> RemoteActionResult {
        var event: JSONValue = ["ev": "remote", "action": .string(request.action.rawValue)]
        if let d = peer.deviceID, LinkCompanion.safeName(d) != nil { event["device"] = .string(d) }
        if let n = peer.deviceName { event["device_name"] = .string(n) }
        if let e = request.expect { event["expect"] = .string(e.rawValue) }
        if let l = request.label { event["label"] = .string(String(l.prefix(200))) }
        if let s = request.source { event["source"] = .string(s) }
        let reply = try await ask(event)
        return RemoteActionResult(seq: seq, state: current, pending: reply["pending"]?.boolValue ?? false)
    }

    func sources() async throws -> (sources: [RemoteSource], pickOnMac: Bool) {
        let reply = try await ask(["ev": "remote", "action": "sources"])
        guard case .array(let list)? = reply["sources"] else { return ([], reply["pick_on_mac"]?.boolValue ?? false) }
        let sources = list.compactMap { v -> RemoteSource? in
            guard let id = v["id"]?.string, let name = v["name"]?.string else { return nil }
            return RemoteSource(kind: v["kind"]?.string ?? "display", id: id, name: name, current: v["current"]?.boolValue ?? false)
        }
        return (sources, reply["pick_on_mac"]?.boolValue ?? false)
    }

    // MARK: -

    /// Sends `event` with a fresh id and waits up to `timeout` for its `remote_done`; a refusal
    /// throws its code and message.
    private func ask(_ event: JSONValue) async throws -> JSONValue {
        let id = UUID().uuidString.lowercased()
        var e = event
        e["id"] = .string(id)
        let timeout = timeout
        let reply: JSONValue = await withCheckedContinuation { c in
            pending[id] = c
            emit(e)
            Task { [weak self] in
                try? await Task.sleep(for: timeout)
                await self?.done(id: id, ["ok": false, "code": "internal", "message": "the Mac app did not answer"])
            }
        }
        guard reply["ok"]?.boolValue == true else {
            let code = reply["code"]?.string ?? LinkErrorCode.internal.rawValue
            throw RemoteControlError(LinkErrorCode(rawValue: code), reply["message"]?.string ?? code)
        }
        return reply
    }

    private func wake(_ id: UUID) {
        waiters.removeValue(forKey: id)?.resume()
    }

    private func wakeAll() {
        let all = waiters.values
        waiters = [:]
        for w in all { w.resume() }
    }

    private func pollEnded() {
        polls -= 1
        guard polls == 0 else { return }
        goneCheck?.cancel()
        let after = goneAfter
        goneCheck = Task { [weak self] in
            try? await Task.sleep(for: after)
            guard !Task.isCancelled else { return }
            await self?.goneIfIdle()
        }
    }

    private func goneIfIdle() {
        if polls == 0 { setConnected(false) }
    }

    /// `remote_peer{connected}`: the app shows a "Remote" chip while a phone follows the recorder.
    private func setConnected(_ on: Bool) {
        if on { goneCheck?.cancel() }
        guard on != connected else { return }
        connected = on
        emit(["ev": "remote_peer", "connected": .bool(on)])
    }
}
