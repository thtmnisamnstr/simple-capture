import Foundation
import SCLinkProtocol

/// A paired device as this device remembers it: an iPhone, an iPad or a Mac (ADR-076). Its `key`
/// is the one this device connects to it with.
public struct Peer: Codable, Equatable, Sendable {
    public var deviceID: String
    public var deviceName: String
    public var model: String
    /// The peer's 32-byte link key, standard base64 in the file.
    public var key: Data
    /// `phone`, `mac` or `peer`; nil in files written before ADR-076 (those peers are phones).
    public var role: String?

    enum CodingKeys: String, CodingKey {
        case model, key, role
        case deviceID = "device_id"
        case deviceName = "device_name"
    }

    public init(deviceID: String, deviceName: String, model: String, key: Data, role: String? = nil) {
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.key = key
        self.role = role
    }

    public init(_ p: PairedPeer) {
        self.init(deviceID: p.deviceID, deviceName: p.deviceName, model: p.model, key: p.key, role: p.role)
    }

    /// The Bonjour TXT `id` this peer advertises.
    public var serviceID: String { String(deviceID.prefix(8)).lowercased() }
}

/// `peers.json` (G.5 keys, ADR-076 `role`): on the Mac read and written only by `sc-companion`;
/// the phone app keeps its own in its container. Mode 0600 in a 0700 folder, replaced
/// atomically. Keys never leave this file except to open a connection.
public struct PeerStore: Sendable {
    public let directory: URL
    public var fileURL: URL { directory.appendingPathComponent("peers.json") }

    private struct File: Codable {
        var v = 1
        var peers: [Peer]
    }

    public init(directory: URL) {
        self.directory = directory
    }

    public func load() throws -> [Peer] {
        guard FileManager.default.fileExists(atPath: fileURL.path) else { return [] }
        return try JSONDecoder().decode(File.self, from: Data(contentsOf: fileURL)).peers
    }

    /// Adds the peer, or replaces the one with the same `device_id`.
    public func save(_ peer: Peer) throws {
        var peers = try load().filter { $0.deviceID != peer.deviceID }
        peers.append(peer)
        try write(peers)
    }

    /// Returns whether a peer was removed.
    @discardableResult
    public func remove(deviceID: String) throws -> Bool {
        let peers = try load()
        let kept = peers.filter { $0.deviceID != deviceID }
        guard kept.count != peers.count else { return false }
        try write(kept)
        return true
    }

    /// Forgets every peer.
    public func removeAll() throws {
        try write([])
    }

    /// The peer whose `device_id` starts with a service's TXT `id`.
    public func peer(serviceID: String) throws -> Peer? {
        try load().first { $0.serviceID == serviceID.lowercased() }
    }

    private func write(_ peers: [Peer]) throws {
        let fm = FileManager.default
        try fm.createDirectory(at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .prettyPrinted]
        let data = try encoder.encode(File(peers: peers.sorted { $0.deviceID < $1.deviceID }))
        let tmp = directory.appendingPathComponent(".peers.json.\(UUID().uuidString)")
        let fd = open(tmp.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard fd >= 0 else { throw CocoaError(.fileWriteNoPermission) }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        do {
            try handle.write(contentsOf: data)
            try handle.synchronize()
            try handle.close()
        } catch {
            try? fm.removeItem(at: tmp)
            throw error
        }
        guard rename(tmp.path, fileURL.path) == 0 else {
            try? fm.removeItem(at: tmp)
            throw CocoaError(.fileWriteUnknown)
        }
    }
}
