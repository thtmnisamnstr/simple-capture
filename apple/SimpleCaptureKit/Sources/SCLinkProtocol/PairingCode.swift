import Foundation

/// The text of the pairing QR code: `SCPAIR1.<base64url secret>.<mac_id, 8 hex>.<base64url
/// UTF-8 Mac name>`. Base64url is written without padding; padding is accepted when parsing.
public struct PairingCode: Equatable, Sendable {
    public static let prefix = "SCPAIR1"
    public static let maxNameBytes = 256

    public var secret: Data
    /// Eight lowercase hex digits.
    public var macID: String
    public var macName: String

    public init(secret: Data, macID: String, macName: String) throws(LinkProtocolError) {
        guard secret.count == LinkConstants.keyLength else {
            throw .badPairingCode("secret must be \(LinkConstants.keyLength) bytes")
        }
        let id = macID.lowercased()
        guard Hex.isLowerHex(id, count: 8) else { throw .badPairingCode("mac_id must be 8 hex digits") }
        guard macName.utf8.count <= Self.maxNameBytes else { throw .badPairingCode("name too long") }
        self.secret = secret
        self.macID = id
        self.macName = macName
    }

    public var text: String {
        [Self.prefix, Base64URL.encode(secret), macID, Base64URL.encode(Data(macName.utf8))]
            .joined(separator: ".")
    }

    public static func parse(_ text: String) throws(LinkProtocolError) -> PairingCode {
        let parts = text.split(separator: ".", omittingEmptySubsequences: false).map(String.init)
        guard parts.count == 4, parts[0] == prefix else { throw .badPairingCode("not an SCPAIR1 code") }
        guard let secret = Base64URL.decode(parts[1]) else { throw .badPairingCode("bad secret") }
        guard let nameData = Base64URL.decode(parts[3]),
            let name = String(data: nameData, encoding: .utf8)
        else { throw .badPairingCode("bad name") }
        return try PairingCode(secret: secret, macID: parts[2], macName: name)
    }
}

public enum Base64URL {
    public static func encode(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    public static func decode(_ text: String) -> Data? {
        guard text.utf8.allSatisfy({ c in
            (UInt8(ascii: "A")...UInt8(ascii: "Z")).contains(c) || (UInt8(ascii: "a")...UInt8(ascii: "z")).contains(c)
                || (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(c) || c == UInt8(ascii: "-") || c == UInt8(ascii: "_")
                || c == UInt8(ascii: "=")
        }) else { return nil }
        var s = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        s = s.replacingOccurrences(of: "=", with: "")
        if s.count % 4 == 1 { return nil }
        s += String(repeating: "=", count: (4 - s.count % 4) % 4)
        return Data(base64Encoded: s)
    }
}
