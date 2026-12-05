import CryptoKit
import Foundation
import SCLink
import SCLinkProtocol

/// This Mac as the device link sees it (ADR-076), kept in the helper's state folder next to
/// `peers.json`: `mac_id` (G.5, eight hex digits), `device_id` (32 hex digits starting with
/// `mac_id`) and `link_key` (32 random bytes, mode 0600), each made once. The key never leaves
/// the helper except inside a sealed `pair_ok` or `pair_key`.
public enum LocalDevice {
    /// This Mac's 8-hex-digit `mac_id`.
    public static func macID(stateDir: URL) throws -> String {
        let url = stateDir.appendingPathComponent("mac_id")
        if let s = read(url), Hex.isLowerHex(s, count: 8) { return s }
        let id = Hex.encode(random(4))
        try write(Data(id.utf8), to: url, in: stateDir)
        return id
    }

    /// This Mac's `device_id`; its first eight digits are `mac_id`, the Bonjour TXT `id`.
    public static func deviceID(stateDir: URL) throws -> String {
        let mac = try macID(stateDir: stateDir)
        let url = stateDir.appendingPathComponent("device_id")
        if let s = read(url), Hex.isLowerHex(s, count: 32), s.hasPrefix(mac) { return s }
        let id = mac + Hex.encode(random(12))
        try write(Data(id.utf8), to: url, in: stateDir)
        return id
    }

    /// `sc-companion identity` (Handoff, ADR-081): `{"ok":true,"device_id","device_name"}`, the id
    /// made once as for the link. Never the key.
    public static func identityLine(stateDir: URL, name: String) -> JSONValue {
        do {
            try prepare(stateDir: stateDir)
            return ["ok": true, "device_id": .string(try deviceID(stateDir: stateDir)), "device_name": .string(name)]
        } catch {
            return ["ok": false, "code": "internal", "message": "this Mac's link identity could not be made"]
        }
    }

    /// This Mac's long-term link key: what other devices connect to it with.
    static func linkKey(stateDir: URL) throws -> Data {
        let url = stateDir.appendingPathComponent("link_key")
        if let d = try? Data(contentsOf: url), d.count == LinkConstants.keyLength { return d }
        let key = random(LinkConstants.keyLength)
        try write(key, to: url, in: stateDir)
        return key
    }

    /// Makes a new link key (ADR-091), once no paired device uses the old one: a device that
    /// was forgotten keeps the old key, and a later pairing the old way must not hand it the
    /// same one again.
    static func replaceLinkKey(stateDir: URL) throws {
        try write(random(LinkConstants.keyLength), to: stateDir.appendingPathComponent("link_key"), in: stateDir)
    }

    /// Who this Mac is in `hello`, `hello_ok` and `pair`.
    public static func info(stateDir: URL, name: String, app: String) throws -> DeviceInfo {
        DeviceInfo(deviceID: try deviceID(stateDir: stateDir), deviceName: name, model: model(), app: app, role: LinkConstants.roleMac)
    }

    /// `hw.model`, for example `Mac14,2`; "Mac" when unknown.
    public static func model() -> String {
        #if os(macOS)
        var size = 0
        guard sysctlbyname("hw.model", nil, &size, nil, 0) == 0, size > 1 else { return "Mac" }
        var buf = [CChar](repeating: 0, count: size)
        guard sysctlbyname("hw.model", &buf, &size, nil, 0) == 0 else { return "Mac" }
        let s = String(decoding: buf.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
        return s.isEmpty ? "Mac" : s
        #else
        return "Mac"
        #endif
    }

    private static func random(_ n: Int) -> Data {
        SymmetricKey(size: .init(bitCount: n * 8)).withUnsafeBytes { Data($0) }
    }

    private static func read(_ url: URL) -> String? {
        (try? String(contentsOf: url, encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Makes the state folder (0700) if needed and leaves it out of Time Machine and other
    /// backups (ADR-094): its keys belong to this Mac, and restoring them onto another one would
    /// clone its pairings. Idempotent, so a folder made by an older build gets it on next launch.
    public static func prepare(stateDir: URL) throws {
        try FileManager.default.createDirectory(at: stateDir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        var url = stateDir
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try url.setResourceValues(values)
    }

    /// Mode 0600 in a 0700 folder, replaced atomically.
    private static func write(_ data: Data, to url: URL, in dir: URL) throws {
        let fm = FileManager.default
        try prepare(stateDir: dir)
        let tmp = dir.appendingPathComponent(".\(url.lastPathComponent).\(UUID().uuidString)")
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
        guard rename(tmp.path, url.path) == 0 else {
            try? fm.removeItem(at: tmp)
            throw CocoaError(.fileWriteUnknown)
        }
    }
}
