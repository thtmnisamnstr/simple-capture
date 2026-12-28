import Foundation
import SCLinkProtocol
import XCTest

@testable import SCCompanion
@testable import SCLink

final class Locked<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: T
    init(_ v: T) { value = v }
    var get: T { lock.withLock { value } }
    func mutate<R>(_ f: (inout T) -> R) -> R { lock.withLock { f(&value) } }
}

/// Every event the companion wrote, with when it was written.
final class Output: @unchecked Sendable {
    private let events = Locked<[(at: ContinuousClock.Instant, value: JSONValue)]>([])

    var emit: LinkCompanion.Emit { { v in self.events.mutate { $0.append((.now, v)) } } }
    var all: [JSONValue] { events.get.map(\.value) }
    var timed: [(at: ContinuousClock.Instant, value: JSONValue)] { events.get }
    var lines: String { all.map { String(decoding: $0.line(), as: UTF8.self) }.joined(separator: "\n") }

    func named(_ ev: String) -> [JSONValue] { all.filter { $0["ev"]?.string == ev } }

    @discardableResult
    func wait(_ ev: String, count: Int = 1, timeout: Duration = .seconds(5), file: StaticString = #filePath, line: UInt = #line)
        async throws -> JSONValue
    {
        let deadline = ContinuousClock.now + timeout
        while ContinuousClock.now < deadline {
            let found = named(ev)
            if found.count >= count { return found[count - 1] }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTFail("no \(ev) event #\(count) in:\n\(lines)", file: file, line: line)
        throw CancellationError()
    }
}

/// A phone that never touches the network.
final class FakePhone: @unchecked Sendable {
    let hello: HelloOK
    let key: Data
    var projects: [ProjectSummary] = []
    var posters: [String: Data] = [:]
    /// project -> files written into the `.part` folder on pull.
    var files: [String: [String: Data]] = [:]
    /// Thrown by `pull` after the progress steps, instead of finishing.
    var pullError: (any Error)?
    /// Number of progress callbacks a pull makes, and the pause between them.
    var progressSteps = 10
    var stepPause: Duration = .milliseconds(1)
    /// A pull waits here (after its first progress report) until closed or released.
    var holdPull = false
    var exports: [ExportSummary] = []
    var exportFiles: [String: Data] = [:]
    /// Thrown by `push` instead of landing.
    var pushError: (any Error)?
    let pushes = Locked<[String]>([])
    let doneCalls = Locked<[String]>([])
    let closeReasons = Locked<[ByeReason?]>([])
    let connects = Locked(0)
    /// Connections open now, and the most that were open at once.
    let open = Locked(0)
    let mostOpen = Locked(0)
    /// How long `list` and `exports` take.
    var listPause: Duration = .zero

    init(deviceID: String = "a1b2c3d4e5f60718293a4b5c6d7e8f90", name: String = "Test iPhone", key: Data = Data(repeating: 7, count: 32)) {
        hello = HelloOK(re: 1, deviceID: deviceID, deviceName: name, model: "iPhone18,1", app: "simple-capture 0.1.0")
        self.key = key
    }
}

struct FakeConnection: LinkConnection {
    let phone: FakePhone
    let closed = Locked(false)

    var peer: HelloOK { get async { phone.hello } }

    func list() async throws -> [ProjectSummary] {
        try await Task.sleep(for: phone.listPause)
        return phone.projects
    }

    func poster(project: String, rev: String?, sha256: String, to destination: URL) async throws {
        guard let d = phone.posters[project] else { throw LinkClientError.remote(.notFound, "no poster") }
        try d.write(to: destination)
    }

    func pull(project: String, into partDir: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> ManifestOK {
        guard let files = phone.files[project] else { throw LinkClientError.remote(.notFound, "no such project") }
        let total = files.values.reduce(Int64(0)) { $0 + Int64($1.count) }
        for i in 0...phone.progressSteps {
            if closed.get { throw LinkClientError.transport(.closed) }
            progress(PullProgress(doneBytes: total * Int64(i) / Int64(phone.progressSteps), totalBytes: total))
            if i == 0, phone.holdPull {
                while !closed.get { try await Task.sleep(for: .milliseconds(5)) }
                throw LinkClientError.transport(.closed)
            }
            try await Task.sleep(for: phone.stepPause)
        }
        if let e = phone.pullError { throw e }
        let entries = files.map { FileEntry(path: $0.key, bytes: Int64($0.value.count), sha256: FileHash.sha256(of: $0.value)) }
        for (path, data) in files {
            let url = partDir.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
        return ManifestOK(re: 2, project: project, rev: Rev.compute(entries), totalBytes: total, files: entries)
    }

    func done(project: String, rev: String) async throws { phone.doneCalls.mutate { $0.append("\(project)@\(rev)") } }

    func exports() async throws -> [ExportSummary] {
        try await Task.sleep(for: phone.listPause)
        return phone.exports
    }

    func pullExport(id: String, to folder: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> URL {
        guard let data = phone.exportFiles[id] else { throw LinkClientError.remote(.notFound, "no such export") }
        progress(PullProgress(doneBytes: 0, totalBytes: Int64(data.count)))
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent(id)
        try data.write(to: url)
        progress(PullProgress(doneBytes: Int64(data.count), totalBytes: Int64(data.count)))
        return url
    }

    func push(kind: PushKind, source: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> LandResult {
        phone.pushes.mutate { $0.append("\(kind):\(source.path)") }
        progress(PullProgress(doneBytes: 0, totalBytes: 10))
        if let e = phone.pushError { throw e }
        progress(PullProgress(doneBytes: 10, totalBytes: 10))
        return LandResult(name: source.lastPathComponent, already: false)
    }

    func close(reason: ByeReason?) async {
        let first = closed.mutate { was in
            defer { was = true }
            return !was
        }
        if first { phone.open.mutate { $0 -= 1 } }
        phone.closeReasons.mutate { $0.append(reason) }
    }
}

final class FakeBrowse: BrowseHandle {
    let stopped = Locked(false)
    func stop() { stopped.mutate { $0 = true } }
}

/// Phones by endpoint port; pairing phones by port too.
final class FakeTransport: LinkTransport, @unchecked Sendable {
    let phones = Locked<[UInt16: FakePhone]>([:])
    /// A phone waiting for a QR pairing: it accepts the pairing whose secret it was shown.
    let pairing = Locked<[UInt16: (phone: FakePhone, scanned: @Sendable () -> PairingCode?)]>([:])
    let browses = Locked<[FakeBrowse]>([])
    let updates = Locked<(@Sendable (BrowseUpdate) -> Void)?>(nil)
    let pairAttempts = Locked<[UInt16]>([])
    /// What each pairing offered of the Mac itself (ADR-076).
    let pairOffers = Locked<[(identity: DeviceInfo?, key: Data?)]>([])
    let beforeConnect = Locked<(@Sendable (Int) async -> Void)?>(nil)
    private let connects = Locked(0)

    func browse(_ onUpdate: @escaping @Sendable (BrowseUpdate) -> Void) -> any BrowseHandle {
        updates.mutate { $0 = onUpdate }
        let b = FakeBrowse()
        browses.mutate { $0.append(b) }
        return b
    }

    func send(_ u: BrowseUpdate) { updates.get?(u) }

    static func port(_ e: LinkEndpoint) -> UInt16 {
        (1...UInt16(200)).first { LinkEndpoint.hostPort("127.0.0.1", $0) == e } ?? 0
    }

    func connect(to endpoint: LinkEndpoint, credential: LinkCredential) async throws -> any LinkConnection {
        let earlier = connects.mutate { n in
            defer { n += 1 }
            return n
        }
        await beforeConnect.get?(earlier)
        guard let phone = phones.get[Self.port(endpoint)] else { throw LinkClientError.transport(.connectFailed("refused")) }
        phone.connects.mutate { $0 += 1 }
        guard credential == .linkKey(phone.key) else { throw LinkClientError.transport(.connectFailed("-9820: bad MAC")) }
        let now = phone.open.mutate { n in
            n += 1
            return n
        }
        phone.mostOpen.mutate { $0 = max($0, now) }
        return FakeConnection(phone: phone)
    }

    func pair(
        at endpoint: LinkEndpoint, code: PairingCode, ownIdentity: DeviceInfo?, ownKey: Data?, handshakeTimeout: Duration,
        persist: @escaping @Sendable (PairedPeer) async throws -> Void
    ) async throws -> PairedPeer {
        let port = Self.port(endpoint)
        pairAttempts.mutate { $0.append(port) }
        pairOffers.mutate { $0.append((ownIdentity, ownKey)) }
        guard let p = pairing.get[port], let shown = p.scanned(), shown.secret == code.secret else {
            throw LinkClientError.transport(.connectFailed("-9820: bad MAC"))
        }
        let peer = PairedPeer(
            deviceID: p.phone.hello.deviceID, deviceName: p.phone.hello.deviceName, model: p.phone.hello.model, key: p.phone.key,
            role: p.phone.hello.role, bothWays: ownKey != nil)
        try await persist(peer)
        return peer
    }
}

enum T {
    static func tempDir() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("sccompanion-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    static func summary(_ id: String, poster: Data? = nil) -> ProjectSummary {
        ProjectSummary(
            id: id, name: "\(id).sc", title: "Take \(id)", createdAt: "2026-12-01T10:00:00Z", durationNs: 2_000_000_000, bytes: 1000,
            rev: String(repeating: "a", count: 64), state: .ready,
            poster: poster.map { PosterInfo(bytes: Int64($0.count), sha256: FileHash.sha256(of: $0)) })
    }

    static func command(_ v: JSONValue) -> Data { v.line() }
}
