import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

/// A recorder for the remote tests: a `seq` that long polls wait on, a log of actions, and
/// switches for "remote control off" and the paired devices.
actor FakeRemote: RemoteControlProvider {
    var enabled = true
    var paired: Set<String>
    private(set) var seq: Int64 = 1
    private(set) var current = RemoteState(phase: .idle, can: RemoteCan(record: true, pause: false, switch: true, camera: false, mark: false))
    private(set) var actions: [(RemoteActionRequest, String?)] = []
    private var waiters: [CheckedContinuation<Void, Never>] = []

    init(paired: Set<String>) { self.paired = paired }

    func setEnabled(_ on: Bool) { enabled = on }

    func publish(_ state: RemoteState) {
        seq += 1
        current = state
        for w in waiters { w.resume() }
        waiters = []
    }

    nonisolated func isEnabled() async -> Bool { await enabled }

    nonisolated func allows(deviceID: String) async -> Bool { await paired.contains(deviceID) }

    nonisolated func state(since: Int64, waitMs: Int) async -> (seq: Int64, state: RemoteState) {
        await wait(since: since, waitMs: waitMs)
    }

    private func wait(since: Int64, waitMs: Int) async -> (seq: Int64, state: RemoteState) {
        if seq > since { return (seq, current) }
        let timer = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(waitMs))
            await self?.wakeAll()
        }
        await withCheckedContinuation { waiters.append($0) }
        timer.cancel()
        return (seq, current)
    }

    private func wakeAll() {
        for w in waiters { w.resume() }
        waiters = []
    }

    nonisolated func action(_ request: RemoteActionRequest, from peer: ConnectedPeer) async throws -> RemoteActionResult {
        try await act(request, peer.deviceID)
    }

    private func act(_ request: RemoteActionRequest, _ device: String?) throws -> RemoteActionResult {
        if let want = request.expect, want != current.phase {
            throw RemoteControlError(.changed, "the recorder is \(current.phase) now")
        }
        actions.append((request, device))
        if request.action == .record {
            publish(RemoteState(phase: .countdown, countdownLeft: 3))
            return RemoteActionResult(seq: seq, state: current, pending: true)
        }
        return RemoteActionResult(seq: seq, state: current, pending: false)
    }

    nonisolated func sources() async throws -> (sources: [RemoteSource], pickOnMac: Bool) {
        ([RemoteSource(id: "1", name: "Built-in Display", current: true)], true)
    }
}

final class RemoteTests: XCTestCase {
    static let phoneID = "fedcba9800000000000000000000cafe"
    var root: URL!

    override func setUp() async throws {
        root = try Fixture.tempDir()
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func phone(_ id: String = phoneID) -> LinkClient.Options {
        var o = Fixture.options
        o.identity = DeviceInfo(deviceID: id, deviceName: "Ada’s iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")
        return o
    }

    func testFeatureIsListedOnlyWhileEnabled() async throws {
        let remote = FakeRemote(paired: [Self.phoneID])
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), remote: remote)
        let on = try await Fixture.connect(port, options: phone())
        let features = await on.peer.features
        XCTAssertTrue(features.contains(LinkFeature.remote), "\(features)")
        await on.close()
        await remote.setEnabled(false)
        let off = try await Fixture.connect(port, options: phone())
        let offFeatures = await off.peer.features
        XCTAssertFalse(offFeatures.contains(LinkFeature.remote), "\(offFeatures)")
        do {
            _ = try await off.remoteState(since: 0, waitMs: 0)
            XCTFail("remote control is off")
        } catch LinkClientError.remote(let code, let message) {
            XCTAssertEqual(code, .forbidden)
            XCTAssertEqual(message, "remote control is off on this Mac")
        }
        await off.close()
        await server.stop()
    }

    func testAServerWithoutARemoteAnswersUnknownTypeAndListsNoFeature() async throws {
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root))
        let c = try await Fixture.connect(port, options: phone())
        let features = await c.peer.features
        XCTAssertEqual(features, [])
        do {
            _ = try await c.remoteAction(.record)
            XCTFail("no remote here")
        } catch LinkClientError.remote(let code, _) {
            XCTAssertEqual(code, .unknownType)
        }
        let listed = try await c.list()
        XCTAssertEqual(listed, [], "the connection carries on")
        await c.close()
        await server.stop()
    }

    func testADeviceThatIsNotPairedIsForbidden() async throws {
        let remote = FakeRemote(paired: [Self.phoneID])
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), remote: remote)
        for options in [phone("0000000000000000000000000000dead"), Fixture.options] {
            let c = try await Fixture.connect(port, options: options)
            for call in 0..<3 {
                do {
                    switch call {
                    case 0: _ = try await c.remoteState(since: 0, waitMs: 0)
                    case 1: _ = try await c.remoteAction(.record)
                    default: _ = try await c.remoteSources()
                    }
                    XCTFail("call \(call) should be forbidden")
                } catch LinkClientError.remote(let code, let message) {
                    XCTAssertEqual(code, .forbidden)
                    XCTAssertEqual(message, "this device is not paired with this Mac")
                }
            }
            await c.close()
        }
        let actions = await remote.actions
        XCTAssertTrue(actions.isEmpty)
        await server.stop()
    }

    func testLongPollAnswersAtOnceWakesOnAChangeAndTimesOut() async throws {
        let remote = FakeRemote(paired: [Self.phoneID])
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), remote: remote)
        let poll = try await Fixture.connect(port, options: phone())
        let first = try await poll.remoteState(since: 0, waitMs: 20_000)
        XCTAssertEqual(first.seq, 1, "past since: answered at once")
        XCTAssertEqual(first.state.phase, .idle)

        let started = ContinuousClock.now
        async let woken = poll.remoteState(since: first.seq, waitMs: 20_000)
        try await Task.sleep(for: .milliseconds(200))
        await remote.publish(RemoteState(phase: .recording, elapsedNs: 1_000, markers: 1))
        let w = try await woken
        XCTAssertEqual(w.seq, 2)
        XCTAssertEqual(w.state.phase, .recording)
        XCTAssertLessThan(ContinuousClock.now - started, .seconds(5), "woke on the change, not the timeout")

        let quiet = ContinuousClock.now
        let same = try await poll.remoteState(since: w.seq, waitMs: 300)
        let took = ContinuousClock.now - quiet
        XCTAssertEqual(same.seq, 2, "nothing changed")
        XCTAssertGreaterThanOrEqual(took, .milliseconds(290))
        XCTAssertLessThan(took, .seconds(5))
        await poll.close()
        await server.stop()
    }

    /// Phase 2 of the spec: the long poll runs on one connection while actions go over another.
    func testActionsOnASecondConnectionWhileAPollWaits() async throws {
        let remote = FakeRemote(paired: [Self.phoneID])
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), remote: remote)
        let poll = try await Fixture.connect(port, options: phone())
        let act = try await Fixture.connect(port, options: phone())
        let base = try await poll.remoteState(since: 0, waitMs: 0)
        async let next = poll.remoteState(since: base.seq, waitMs: 20_000)
        try await Task.sleep(for: .milliseconds(100))
        let ok = try await act.remoteAction(.record, expect: .idle)
        XCTAssertTrue(ok.pending)
        XCTAssertEqual(ok.state.phase, .countdown)
        XCTAssertEqual(ok.state.countdownLeft, 3)
        let n = try await next
        XCTAssertEqual(n.seq, ok.seq)
        XCTAssertEqual(n.state, ok.state)

        do {
            _ = try await act.remoteAction(.record, expect: .idle)
            XCTFail("a second tap sees the countdown")
        } catch LinkClientError.remote(let code, let message) {
            XCTAssertEqual(code, .changed)
            XCTAssertEqual(message, "the recorder is countdown now")
        }
        let mark = try await act.remoteAction(.mark, label: "Intro")
        XCTAssertFalse(mark.pending)
        let actions = await remote.actions
        XCTAssertEqual(actions.map(\.0.action), [.record, .mark])
        XCTAssertEqual(actions.last?.0.label, "Intro")
        XCTAssertEqual(actions.map(\.1), [Self.phoneID, Self.phoneID], "the provider knows who asked")

        let sources = try await act.remoteSources()
        XCTAssertEqual(sources.sources, [RemoteSource(id: "1", name: "Built-in Display", current: true)])
        XCTAssertTrue(sources.pickOnMac)
        await poll.close()
        await act.close()
        await server.stop()
    }

    /// A G.5 client (no identity, no remote requests) sees exactly what it saw before.
    func testAG5ClientSeesNoChange() async throws {
        try Fixture.project(in: root, folder: "a.sc", id: "a", files: ["tracks/screen.mov": Fixture.bytes(64, seed: 1)])
        let remote = FakeRemote(paired: [])
        let (server, port, _) = try await Fixture.server(DirectoryProjectProvider(root: root), remote: remote)
        let mac = try await Fixture.connect(port)
        let list = try await mac.list()
        XCTAssertEqual(list.map(\.id), ["a"])
        try await mac.ping()
        await mac.close()
        let actions = await remote.actions
        XCTAssertTrue(actions.isEmpty)
        await server.stop()
    }
}
