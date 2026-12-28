import CryptoKit
import Foundation

public enum Rev {
    /// Lowercase hex SHA-256 of the lines `path\0bytes\0sha256\n`, sorted by path (UTF-8 byte
    /// order).
    public static func compute(_ files: [FileEntry]) -> String {
        var h = SHA256()
        for f in files.sorted(by: { LinkPath.byteOrder($0.path, $1.path) }) {
            h.update(data: Data("\(f.path)\0\(f.bytes)\0\(f.sha256)\n".utf8))
        }
        return Hex.encode(h.finalize())
    }
}

public enum Hex {
    public static func encode<S: Sequence>(_ bytes: S) -> String where S.Element == UInt8 {
        let digits = Array("0123456789abcdef".utf8)
        var out = [UInt8]()
        for b in bytes {
            out.append(digits[Int(b >> 4)])
            out.append(digits[Int(b & 0x0f)])
        }
        return String(decoding: out, as: UTF8.self)
    }

    /// Decodes upper- or lowercase hex; nil on odd length or a non-hex character.
    public static func decode(_ text: String) -> Data? {
        let chars = Array(text.utf8)
        guard chars.count % 2 == 0 else { return nil }
        func nibble(_ c: UInt8) -> UInt8? {
            switch c {
            case UInt8(ascii: "0")...UInt8(ascii: "9"): c - UInt8(ascii: "0")
            case UInt8(ascii: "a")...UInt8(ascii: "f"): c - UInt8(ascii: "a") + 10
            case UInt8(ascii: "A")...UInt8(ascii: "F"): c - UInt8(ascii: "A") + 10
            default: nil
            }
        }
        var out = Data(capacity: chars.count / 2)
        var i = 0
        while i < chars.count {
            guard let hi = nibble(chars[i]), let lo = nibble(chars[i + 1]) else { return nil }
            out.append(hi << 4 | lo)
            i += 2
        }
        return out
    }

    public static func isLowerHex(_ text: String, count: Int) -> Bool {
        text.utf8.count == count
            && text.utf8.allSatisfy { (UInt8(ascii: "0")...UInt8(ascii: "9")).contains($0) || (UInt8(ascii: "a")...UInt8(ascii: "f")).contains($0) }
    }
}

public enum FileHash {
    /// Lowercase hex SHA-256 of a file, read in 1 MiB pieces.
    public static func sha256(of url: URL) throws -> String {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var h = SHA256()
        while let chunk = try handle.read(upToCount: 1 << 20), !chunk.isEmpty {
            h.update(data: chunk)
        }
        return Hex.encode(h.finalize())
    }

    public static func sha256(of data: Data) -> String {
        Hex.encode(SHA256.hash(data: data))
    }

    /// Feeds the file's first `count` bytes into `hash` (ADR-091: a resumed transfer hashes what
    /// is already on disk once, then the bytes as they arrive). Throws when the file is shorter.
    public static func update(_ hash: inout SHA256, with url: URL, upTo count: Int64) throws {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var left = count
        while left > 0 {
            guard let chunk = try handle.read(upToCount: Int(min(left, 1 << 20))), !chunk.isEmpty else {
                throw CocoaError(.fileReadCorruptFile)
            }
            hash.update(data: chunk)
            left -= Int64(chunk.count)
        }
    }
}
