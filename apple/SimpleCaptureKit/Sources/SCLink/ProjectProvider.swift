import Foundation
import SCLinkProtocol

/// Who this device is: what `hello_ok` and `pair_ok` report when it serves, and what `hello` and
/// `pair` report when it connects (ADR-076).
public struct DeviceInfo: Equatable, Sendable {
    /// Lowercase hex; the first eight digits are the Bonjour TXT `id`.
    public var deviceID: String
    public var deviceName: String
    public var model: String
    public var app: String
    /// `phone` (an iPhone or iPad), `mac` or `peer`: `LinkConstants.role…`.
    public var role: String

    public init(deviceID: String, deviceName: String, model: String, app: String, role: String = LinkConstants.rolePhone) {
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.app = app
        self.role = role
    }

    public var serviceID: String { String(deviceID.prefix(8)) }
}

/// What a provider throws; the server answers with the matching G.5 error code.
public enum ProviderError: Error, Equatable, Sendable {
    case notFound
    case notReady
    case io(String)

    var code: LinkErrorCode {
        switch self {
        case .notFound: .notFound
        case .notReady: .notReady
        case .io: .io
        }
    }
}

/// Reads one file from an offset, piece by piece.
public protocol ProjectFileReader: Sendable {
    /// Up to `count` bytes; empty at the end of the file.
    func read(upTo count: Int) async throws -> Data
    func close() async
}

/// The phone app's projects, as the link server sees them.
public protocol ProjectProvider: Sendable {
    /// Every project in the Library, with `state` `ready`, `recording` or `busy`.
    func projects() async throws -> [ProjectSummary]
    /// The files of a ready project with their sizes and SHA-256. The server drops paths it does
    /// not send (G.5) and computes `rev` and the transfer order itself. Throws `notFound` or
    /// `notReady`.
    func files(of project: String) async throws -> [FileEntry]
    /// Opens a file returned by `files(of:)` for reading at `offset`.
    func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader
    /// The poster JPEG (at most 480 px wide), or nil when there is none.
    func poster(of project: String) async throws -> Data?
    /// The Mac has the project at this `rev`; the phone shows it as "On your Mac". Never deletes.
    func markDone(project: String, rev: String) async throws
    /// Where the project's files are on this device's disk, or nil when they are not plain files
    /// in one folder. A project sent back (ADR-096) takes the tracks it shares from here.
    func localFolder(of project: String) async -> URL?
}

extension ProjectProvider {
    public func localFolder(of project: String) async -> URL? { nil }
}

/// Reads a file through a `FileHandle`.
public final class FileHandleReader: ProjectFileReader, @unchecked Sendable {
    private let handle: FileHandle
    private let lock = NSLock()

    public init(url: URL, offset: Int64) throws {
        handle = try FileHandle(forReadingFrom: url)
        if offset > 0 { try handle.seek(toOffset: UInt64(offset)) }
    }

    public func read(upTo count: Int) async throws -> Data {
        try lock.withLock { try handle.read(upToCount: count) ?? Data() }
    }

    public func close() async {
        lock.withLock { try? handle.close() }
    }
}
