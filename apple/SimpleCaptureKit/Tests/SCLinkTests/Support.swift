import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

/// Loopback-only helpers: every server listens on 127.0.0.1 without Bonjour, so no test can
/// trigger the Local Network prompt or the firewall.
enum Fixture {
    static let linkKey = Data((0..<32).map { UInt8($0 * 7 & 0xff) })
    static let device = DeviceInfo(
        deviceID: "0123abcd00000000000000000000beef", deviceName: "Test iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")
    static let options = LinkClient.Options(app: "simple-capture-tests", connectTimeout: .seconds(5))

    static func tempDir(_ name: String = "sclink") throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// Deterministic pseudo-random bytes.
    static func bytes(_ count: Int, seed: UInt64) -> Data {
        var x = seed &+ 0x9E37_79B9_7F4A_7C15
        var out = Data(capacity: count)
        for _ in 0..<count {
            x ^= x << 13
            x ^= x >> 7
            x ^= x << 17
            out.append(UInt8(truncatingIfNeeded: x))
        }
        return out
    }

    @discardableResult
    static func project(
        in root: URL, folder: String, id: String, state: String = "finalized", files: [String: Data]
    ) throws -> URL {
        let dir = root.appendingPathComponent(folder)
        for (path, data) in files {
            let url = dir.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
        let json = """
            {"schema_version":1,"id":"\(id)","created_at":"2026-12-01T10:00:00Z","app_version":"0.1.0","state":"\(state)",\
            "title":"Take \(id)","recording":{"start_host_ns":1000,"stop_host_ns":2000001000}}
            """
        try Data(json.utf8).write(to: dir.appendingPathComponent("project.json"))
        return dir
    }

    static func server(
        _ provider: any ProjectProvider, mode: LinkServer.Mode = .normal, maxChunk: Int = FrameLimits.defaultMaxChunk,
        idleTimeout: Duration = .seconds(45), exports: (any ExportProvider)? = nil, receiver: (any LinkReceiver)? = nil,
        stagingRoot: URL? = nil, maxSessions: Int = 4, remote: (any RemoteControlProvider)? = nil,
        capture: (any CaptureProvider)? = nil, txt: [String: String] = [:],
        clock: @escaping @Sendable () -> Int64 = HostClock.nowNs, progressInterval: Duration = .milliseconds(250)
    ) async throws -> (LinkServer, UInt16, EventLog) {
        let server = LinkServer(
            provider: provider, exports: exports, receiver: receiver, remote: remote, capture: capture, stagingRoot: stagingRoot,
            device: device,
            configuration: .init(
                mode: mode, linkKey: linkKey, port: 0, advertise: false, loopbackOnly: true, maxChunk: maxChunk,
                idleTimeout: idleTimeout, maxSessions: maxSessions, txt: txt, clock: clock, progressInterval: progressInterval))
        let log = EventLog(server.events)
        let port = try await server.start()
        return (server, port, log)
    }

    static func connect(_ port: UInt16, key: Data = linkKey, options: LinkClient.Options = options) async throws -> LinkClient {
        try await LinkClient.connect(to: .hostPort("127.0.0.1", port), key: key, options: options)
    }
}

/// Collects a server's events so tests can wait for one.
actor EventLog {
    private(set) var events: [LinkServerEvent] = []

    init(_ stream: AsyncStream<LinkServerEvent>) {
        Task { [weak self] in
            for await e in stream { await self?.append(e) }
        }
    }

    private func append(_ e: LinkServerEvent) { events.append(e) }

    func wait(timeout: Duration = .seconds(5), _ match: @Sendable (LinkServerEvent) -> Bool) async throws {
        let deadline = ContinuousClock.now + timeout
        while ContinuousClock.now < deadline {
            if events.contains(where: match) { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("no matching event in \(events)")
    }

    func count(_ match: @Sendable (LinkServerEvent) -> Bool) -> Int {
        events.filter(match).count
    }
}

actor Gate {
    private var isOpen = false
    private var waiters: [CheckedContinuation<Void, Never>] = []

    func wait() async {
        if isOpen { return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func open() {
        isOpen = true
        for w in waiters { w.resume() }
        waiters = []
    }
}

actor Counter {
    private(set) var values: [Int64] = []
    func add(_ v: Int64) { values.append(v) }
}

final class Box<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: T
    init(_ v: T) { value = v }
    var get: T {
        lock.lock()
        defer { lock.unlock() }
        return value
    }
    func set(_ v: T) {
        lock.lock()
        value = v
        lock.unlock()
    }
}

/// Wraps another provider: records the offsets files are opened at, can lie about one file's
/// hash, and can hold a file's reader after some bytes until a gate opens.
struct TestProvider: ProjectProvider {
    let inner: DirectoryProjectProvider
    var opens = Counter()
    let marked = Box<[String: String]>([:])
    var lieAbout: String?
    var pause: (path: String, after: Int64, gate: Gate)?

    init(root: URL) { inner = DirectoryProjectProvider(root: root) }

    func projects() async throws -> [ProjectSummary] { try await inner.projects() }

    func files(of project: String) async throws -> [FileEntry] {
        try await inner.files(of: project).map { f in
            guard f.path == lieAbout else { return f }
            return FileEntry(path: f.path, bytes: f.bytes, sha256: String(repeating: "0", count: 64))
        }
    }

    func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader {
        await opens.add(offset)
        let r = try await inner.openFile(project: project, path: path, offset: offset)
        if let pause, pause.path == path { return GatedReader(inner: r, left: pause.after - offset, gate: pause.gate) }
        return r
    }

    func poster(of project: String) async throws -> Data? { try await inner.poster(of: project) }

    func markDone(project: String, rev: String) async throws {
        try await inner.markDone(project: project, rev: rev)
        marked.set(marked.get.merging([project: rev]) { _, new in new })
    }
}

final class GatedReader: ProjectFileReader, @unchecked Sendable {
    let inner: any ProjectFileReader
    let gate: Gate
    private let left: Box<Int64>

    init(inner: any ProjectFileReader, left: Int64, gate: Gate) {
        self.inner = inner
        self.gate = gate
        self.left = Box(left)
    }

    func read(upTo count: Int) async throws -> Data {
        let l = left.get
        if l <= 0 {
            await gate.wait()
            return try await inner.read(upTo: count)
        }
        let d = try await inner.read(upTo: Int(min(Int64(count), l)))
        left.set(l - Int64(d.count))
        return d
    }

    func close() async { await inner.close() }
}
