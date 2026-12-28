import CryptoKit
import Foundation
import SCLinkProtocol
import XCTest

@testable import SCLink

final class HashingTests: XCTestCase {
    var dir: URL!
    var cacheFile: URL { dir.appendingPathComponent("cache/hashes.json") }

    override func setUp() async throws {
        dir = try Fixture.tempDir("hashing")
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    private var library: URL { dir.appendingPathComponent("Library") }

    private func gated(_ open: Box<Bool>) -> @Sendable (URL) throws -> String {
        { url in
            while url.lastPathComponent == "slow.mp4", !open.get { usleep(2_000) }
            return try FileHash.sha256(of: url)
        }
    }

    func testAListingDoesNotWaitForAProjectStillBeingHashed() async throws {
        try Fixture.project(in: library, folder: "A.sc", id: "quick", files: ["tracks/a.mp4": Fixture.bytes(1000, seed: 1)])
        try Fixture.project(in: library, folder: "B.sc", id: "slow", files: ["tracks/slow.mp4": Fixture.bytes(1000, seed: 2)])
        let open = Box(false)
        defer { open.set(true) }
        let provider = DirectoryProjectProvider(
            root: library, cache: LinkHashCache(url: cacheFile, hasher: gated(open)), listWait: .milliseconds(200))
        let (server, port, _) = try await Fixture.server(provider)
        let client = try await Fixture.connect(port)

        let started = ContinuousClock.now
        let first = try await client.list()
        XCTAssertLessThan(ContinuousClock.now - started, .seconds(3))
        XCTAssertEqual(Set(first.map(\.id)), ["quick", "slow"])
        XCTAssertNotNil(first.first { $0.id == "quick" }?.rev)
        let slow = try XCTUnwrap(first.first { $0.id == "slow" })
        XCTAssertNil(slow.rev)
        XCTAssertEqual(slow.state, .ready)
        XCTAssertGreaterThan(slow.bytes, 1000)
        let quick = try await client.manifest(project: "quick")
        XCTAssertEqual(quick.rev, first.first { $0.id == "quick" }?.rev, "copying another project goes on meanwhile")

        open.set(true)
        let m = try await client.manifest(project: "slow")
        let later = try await client.list()
        XCTAssertEqual(later.first { $0.id == "slow" }?.rev, m.rev)
        await client.close()
        await server.stop()
    }

    func testHashesAreKeptForTheNextLaunchAndOldOnesDropped() async throws {
        let folder = try Fixture.project(in: library, folder: "A.sc", id: "p1", files: ["tracks/a.mp4": Fixture.bytes(1000, seed: 1)])
        let first = LinkHashCache(url: cacheFile)
        let revs = try await DirectoryProjectProvider(root: library, cache: first).projects().map(\.rev)
        XCTAssertNotNil(try XCTUnwrap(revs.first))
        let read = await first.hashedFiles
        XCTAssertEqual(read, 2)

        let second = LinkHashCache(url: cacheFile)
        let again = DirectoryProjectProvider(root: library, cache: second)
        let known = try await again.projects().map(\.rev)
        XCTAssertEqual(known, revs)
        let reread = await second.hashedFiles
        XCTAssertEqual(reread, 0)

        try Fixture.bytes(2000, seed: 3).write(to: folder.appendingPathComponent("tracks/a.mp4"))
        let changed = try await again.projects().map(\.rev)
        XCTAssertNotEqual(changed, revs)
        let once = await second.hashedFiles
        XCTAssertEqual(once, 1, "only the file that changed")
        let deadline = ContinuousClock.now + .seconds(5)
        var entries = 3
        while entries != 2, ContinuousClock.now < deadline {
            let json = try JSONSerialization.jsonObject(with: Data(contentsOf: cacheFile)) as? [String: Any]
            entries = (json?["entries"] as? [Any])?.count ?? 0
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(entries, 2, "the file's older version is gone")
    }

    func testTheCacheAnswersWhileItHashesAndHashesAFileOnce() async throws {
        let slow = dir.appendingPathComponent("slow.mp4")
        try Fixture.bytes(1000, seed: 1).write(to: slow)
        let quick = dir.appendingPathComponent("quick.mp4")
        try Fixture.bytes(1000, seed: 2).write(to: quick)
        let open = Box(false)
        defer { open.set(true) }
        let cache = LinkHashCache(url: nil, hasher: gated(open))
        let slowKey = LinkHashCache.Key(path: "a/slow.mp4", size: 1000, mtime_ns: 1)
        let quickKey = LinkHashCache.Key(path: "a/quick.mp4", size: 1000, mtime_ns: 1)
        let waiting = (0..<3).map { _ in Task { try await cache.hash(slowKey, file: slow) } }
        try await Task.sleep(for: .milliseconds(50))
        let answered = Box(false)
        Task {
            _ = try? await cache.hash(quickKey, file: quick)
            answered.set(true)
        }
        let deadline = ContinuousClock.now + .seconds(3)
        while !answered.get, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(answered.get, "another file waits for the slow one")
        open.set(true)
        for t in waiting {
            let sha = try await t.value
            XCTAssertEqual(sha, try FileHash.sha256(of: slow))
        }
        let read = await cache.hashedFiles
        XCTAssertEqual(read, 2)
    }

    /// The format the iPhone app wrote before it used this cache.
    func testItReadsThePhonesCacheFile() async throws {
        try FileManager.default.createDirectory(at: cacheFile.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(#"{"v":1,"entries":[{"key":{"path":"Take.sc/tracks/a.mp4","size":7,"mtime_ns":1700000000123456789},"sha256":"ab"}]}"#.utf8)
            .write(to: cacheFile)
        let sha = await LinkHashCache(url: cacheFile).cached(.init(path: "Take.sc/tracks/a.mp4", size: 7, mtime_ns: 1_700_000_000_123_456_789))
        XCTAssertEqual(sha, "ab")
    }

    func testAPushTakesTheHashesAListingMade() async throws {
        let folder = try Fixture.project(in: library, folder: "A.sc", id: "p1", files: ["tracks/a.mp4": Fixture.bytes(1000, seed: 1)])
        let cache = LinkHashCache(url: nil)
        _ = try await DirectoryProjectProvider(root: library, cache: cache).projects()
        let before = await cache.hashedFiles
        let items = try await LinkClient.pushItems(kind: .project, source: folder, hashes: cache.pushHashes(folder: folder)).items
        XCTAssertEqual(items.map(\.entry.sha256), try items.map { try FileHash.sha256(of: $0.url) })
        let after = await cache.hashedFiles
        XCTAssertEqual(after, before)
    }

    func testAResumeThatTakesLongToHashKeepsItsConnection() async throws {
        let size: Int64 = 2 << 30
        let sparse = dir.appendingPathComponent("have.mp4")
        FileManager.default.createFile(atPath: sparse.path, contents: nil)
        let handle = try FileHandle(forWritingTo: sparse)
        try handle.truncate(atOffset: UInt64(size))
        try handle.close()
        let (server, port, _) = try await Fixture.server(BigFile(bytes: size + 1000), idleTimeout: .milliseconds(300))
        var options = Fixture.options
        options.pingInterval = .milliseconds(100)
        let client = try await Fixture.connect(port, options: options)
        let m = try await client.manifest(project: "big")
        let started = ContinuousClock.now
        do {
            try await client.get(project: "big", rev: m.rev, path: "tracks/big.mp4", to: sparse)
            XCTFail("the hash is made up")
        } catch LinkClientError.shaMismatch {}
        XCTAssertGreaterThan(ContinuousClock.now - started, .milliseconds(400), "too quick to tell")
        await client.close()
        await server.stop()
    }

    func testResumingABigPushLeavesTheHashToTheEnd() async throws {
        let inbox = StagingInbox(root: dir.appendingPathComponent("staging"), resumeHashLimit: 10_000)
        let data = Fixture.bytes(100_000, seed: 7)
        let file = FileEntry(path: "Clip.mp4", bytes: Int64(data.count), sha256: FileHash.sha256(of: data))
        let (token, _) = try await inbox.begin(kind: .export, name: "Clip.mp4", totalBytes: file.bytes, files: [file])
        func resume(at offset: Int, with rest: Data) async throws -> Bool {
            let (writer, _) = try await inbox.openForWrite(token: token, path: "Clip.mp4", offset: Int64(offset))
            try writer.write(rest)
            await inbox.streamed(token: token, path: "Clip.mp4", size: file.bytes, sha256: writer.digest())
            writer.close()
            return try await inbox.finish(token: token, path: "Clip.mp4")
        }
        let (writer, _) = try await inbox.openForWrite(token: token, path: "Clip.mp4", offset: 0)
        try writer.write(data.prefix(40_000))
        writer.close()
        let (again, _) = try await inbox.openForWrite(token: token, path: "Clip.mp4", offset: 40_000)
        again.close()
        let read = await inbox.bytesHashedFromDisk
        XCTAssertEqual(read, 0, "put_ok goes out without reading what is there")
        let good = try await resume(at: 40_000, with: data.dropFirst(40_000))
        XCTAssertTrue(good)

        var bad = data.dropFirst(40_000)
        bad[bad.startIndex] ^= 1
        let damaged = try await resume(at: 40_000, with: bad)
        XCTAssertFalse(damaged)
    }

    func testAProjectWhoseIDIsAPathIsNeitherListedNorCopied() async throws {
        let ids = ["../../evil", "a/b", ".hidden", "", "p1", "cap-5f1c2a9e0b7d4c31"]
        let (server, port, _) = try await Fixture.server(NamedProjects(ids: ids))
        let client = try await Fixture.connect(port)
        let listed = try await client.list().map(\.id)
        XCTAssertEqual(listed, ["p1", "cap-5f1c2a9e0b7d4c31"])
        let part = dir.appendingPathComponent("part")
        try FileManager.default.createDirectory(at: part, withIntermediateDirectories: true)
        try Data("mine".utf8).write(to: part.appendingPathComponent("project.json"))
        do {
            _ = try await client.pull(project: "../../evil", into: part)
            XCTFail("copied")
        } catch LinkClientError.badPath {}
        XCTAssertEqual(try Data(contentsOf: part.appendingPathComponent("project.json")), Data("mine".utf8))
        _ = try await client.pull(project: "p1", into: dir.appendingPathComponent("p1.part"))
        await client.close()
        await server.stop()
    }
}

private struct BigFile: ProjectProvider {
    let bytes: Int64

    struct Zeros: ProjectFileReader {
        func read(upTo count: Int) async throws -> Data { Data(count: count) }
        func close() async {}
    }

    func projects() async throws -> [ProjectSummary] { [] }
    func files(of project: String) async throws -> [FileEntry] {
        [FileEntry(path: "tracks/big.mp4", bytes: bytes, sha256: String(repeating: "0", count: 64))]
    }
    func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader { Zeros() }
    func poster(of project: String) async throws -> Data? { nil }
    func markDone(project: String, rev: String) async throws {}
}

private struct NamedProjects: ProjectProvider {
    let ids: [String]
    static let json = Data(#"{"id":"x"}"#.utf8)

    struct Reader: ProjectFileReader {
        func read(upTo count: Int) async throws -> Data { NamedProjects.json.prefix(count) }
        func close() async {}
    }

    func projects() async throws -> [ProjectSummary] {
        ids.map { ProjectSummary(id: $0, name: "x.sc", title: "", createdAt: "", durationNs: 0, bytes: 10, rev: nil, state: .ready, poster: nil) }
    }
    func files(of project: String) async throws -> [FileEntry] {
        [FileEntry(path: LinkPath.projectFile, bytes: Int64(Self.json.count), sha256: FileHash.sha256(of: Self.json))]
    }
    func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader { Reader() }
    func poster(of project: String) async throws -> Data? { nil }
    func markDone(project: String, rev: String) async throws {}
}
