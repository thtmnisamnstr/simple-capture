import Foundation
import SCLinkProtocol

/// A paired device as this device remembers it: an iPhone, an iPad or a Mac (ADR-076).
public struct Peer: Codable, Equatable, Sendable {
    public var deviceID: String
    public var deviceName: String
    public var model: String
    /// Standard base64 in the file. Without `keyID`: the peer's 32-byte link key, which this
    /// device connects to it with (G.5, ADR-076). With `keyID`: the 32-byte secret of the key
    /// the two made for each other when they paired (ADR-091), which both connect with.
    public var key: Data
    /// `phone`, `mac` or `peer`; nil in files written before ADR-076 (those peers are phones).
    public var role: String?
    /// ADR-091: the pair key's id (16 hex digits); nil for a device paired before it, which
    /// still uses the link keys.
    public var keyID: String?

    enum CodingKeys: String, CodingKey {
        case model, key, role
        case deviceID = "device_id"
        case deviceName = "device_name"
        case keyID = "key_id"
    }

    public init(deviceID: String, deviceName: String, model: String, key: Data, role: String? = nil, keyID: String? = nil) {
        self.deviceID = deviceID
        self.deviceName = deviceName
        self.model = model
        self.key = key
        self.role = role
        self.keyID = keyID
    }

    public init(_ p: PairedPeer) {
        self.init(deviceID: p.deviceID, deviceName: p.deviceName, model: p.model, key: p.key, role: p.role, keyID: p.keyID)
    }

    /// Paired before ADR-091: it may connect here with this device's link key.
    public var usesLinkKeys: Bool { pairKey == nil }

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

    /// A paired device said who it is now (its `hello` or `hello_ok`): keeps its new name and
    /// model, so a renamed phone shows its new name without pairing again. Empty values (an
    /// older device sends none) keep what is stored. Returns whether anything changed; an
    /// unknown device is not added.
    @discardableResult
    public func update(deviceID: String, name: String?, model: String?) throws -> Bool {
        var peers = try load()
        guard let i = peers.firstIndex(where: { $0.deviceID == deviceID }) else { return false }
        var p = peers[i]
        if let name = name?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty { p.deviceName = String(name.prefix(256)) }
        if let model = model?.trimmingCharacters(in: .whitespacesAndNewlines), !model.isEmpty { p.model = String(model.prefix(64)) }
        guard p != peers[i] else { return false }
        peers[i] = p
        try write(peers)
        return true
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

    /// The peer whose `device_id` starts with a service's TXT `id`.
    public func peer(serviceID: String) throws -> Peer? {
        try load().first { $0.serviceID == serviceID.lowercased() }
    }

    public func serverKeys() throws -> (pairKeys: [LinkPairKey], acceptsLinkKey: Bool) {
        Self.serverKeys(of: try load())
    }

    /// The keys a server accepts (ADR-091): every pair key, and whether any peer was paired
    /// before them and may still use this device's link key.
    public static func serverKeys(of peers: [Peer]) -> (pairKeys: [LinkPairKey], acceptsLinkKey: Bool) {
        (peers.compactMap(\.pairKey), peers.contains { $0.usesLinkKeys })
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
