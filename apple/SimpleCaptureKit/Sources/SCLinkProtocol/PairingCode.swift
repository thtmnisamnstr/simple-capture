import CryptoKit
import Foundation

/// A pairing code, in either of its two forms.
///
/// - `SCPAIR1` (G.5), QR only: `SCPAIR1.<base64url secret>.<id, 8 hex>.<base64url UTF-8 name>`
///   with a random 32-byte secret.
/// - `SCPAIR2` (ADR-076): ten Crockford base32 characters (about 50 bits) that a person can type,
///   shown as two groups (`7KQ4M-X2D9P`). The QR form adds who shows it:
///   `SCPAIR2.<10 characters>.<id, 8 hex>.<base64url UTF-8 name>`.
///
/// The device that shows a code connects (`LinkClient.pair`); the device that scans or types it
/// listens (`LinkServer.Mode.pairing(code:)`). Base64url is written without padding; padding is
/// accepted when parsing.
public struct PairingCode: Equatable, Sendable {
    public enum Form: String, Equatable, Sendable {
        /// `SCPAIR1`: a 32-byte secret, carried only by a QR code.
        case secret
        /// `SCPAIR2`: ten characters a person can read and type, also carried by a QR code.
        case typed
    }

    public static let prefix = "SCPAIR1"
    public static let typedPrefix = "SCPAIR2"
    public static let maxNameBytes = 256
    /// Characters in a typed code.
    public static let typedLength = 10
    /// Crockford base32: no I, L, O or U.
    public static let alphabet: [Character] = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ")

    public private(set) var form: Form
    /// `SCPAIR1`: the 32-byte secret. `SCPAIR2`: the ten code characters, ASCII.
    public private(set) var secret: Data
    /// The first eight hex digits of the device id of whoever shows the code (a Mac's `mac_id`
    /// in G.5). Empty for a code that was typed, which carries only the characters.
    public private(set) var macID: String
    /// The name of whoever shows the code. Empty for a code that was typed.
    public private(set) var macName: String

    /// An `SCPAIR1` code (G.5).
    public init(secret: Data, macID: String, macName: String) throws(LinkProtocolError) {
        guard secret.count == LinkConstants.keyLength else {
            throw .badPairingCode("secret must be \(LinkConstants.keyLength) bytes")
        }
        self.form = .secret
        self.secret = secret
        (self.macID, self.macName) = try Self.check(id: macID, name: macName, allowEmptyID: false)
    }

    private init(typed characters: String, macID: String, macName: String) throws(LinkProtocolError) {
        form = .typed
        secret = Data(characters.utf8)
        (self.macID, self.macName) = try Self.check(id: macID, name: macName, allowEmptyID: true)
    }

    private static func check(id: String, name: String, allowEmptyID: Bool) throws(LinkProtocolError) -> (String, String) {
        let id = id.lowercased()
        guard (allowEmptyID && id.isEmpty) || Hex.isLowerHex(id, count: 8) else { throw .badPairingCode("mac_id must be 8 hex digits") }
        guard name.utf8.count <= maxNameBytes else { throw .badPairingCode("name too long") }
        return (id, name)
    }

    /// A new random `SCPAIR2` code for showing, as text (`typed`) and as a QR code (`text`).
    /// `id` is the first eight hex digits of the showing device's id.
    public static func generate(shownBy id: String, name: String) throws(LinkProtocolError) -> PairingCode {
        var rng = SystemRandomNumberGenerator()
        let characters = String((0..<typedLength).map { _ in alphabet[Int(rng.next(upperBound: UInt32(alphabet.count)))] })
        return try PairingCode(typed: characters, macID: id, macName: name)
    }

    /// The QR text: `SCPAIR1…` or `SCPAIR2…`.
    public var text: String {
        switch form {
        case .secret:
            [Self.prefix, Base64URL.encode(secret), macID, Base64URL.encode(Data(macName.utf8))].joined(separator: ".")
        case .typed:
            [Self.typedPrefix, String(decoding: secret, as: UTF8.self), macID, Base64URL.encode(Data(macName.utf8))]
                .joined(separator: ".")
        }
    }

    /// What a person reads and types, `7KQ4M-X2D9P`; nil for an `SCPAIR1` code.
    public var typed: String? {
        guard form == .typed else { return nil }
        let s = String(decoding: secret, as: UTF8.self)
        return "\(s.prefix(5))-\(s.dropFirst(5))"
    }

    /// Parses QR text (`SCPAIR1…` or `SCPAIR2…`) or a typed code. A typed code may use lower
    /// case, spaces and dashes; `O` reads as `0`, `I` and `L` as `1`.
    public static func parse(_ text: String) throws(LinkProtocolError) -> PairingCode {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = trimmed.split(separator: ".", omittingEmptySubsequences: false).map(String.init)
        if parts.count == 4, parts[0] == prefix || parts[0] == typedPrefix {
            guard let nameData = Base64URL.decode(parts[3]), let name = String(data: nameData, encoding: .utf8) else {
                throw .badPairingCode("bad name")
            }
            guard !parts[2].isEmpty else { throw .badPairingCode("mac_id must be 8 hex digits") }
            if parts[0] == prefix {
                guard let secret = Base64URL.decode(parts[1]) else { throw .badPairingCode("bad secret") }
                return try PairingCode(secret: secret, macID: parts[2], macName: name)
            }
            guard let characters = normalize(parts[1]) else { throw .badPairingCode("bad code") }
            return try PairingCode(typed: characters, macID: parts[2], macName: name)
        }
        guard let characters = normalize(trimmed) else {
            throw .badPairingCode("not a pairing code: type the \(typedLength) characters shown on the other device")
        }
        return try PairingCode(typed: characters, macID: "", macName: "")
    }

    /// The canonical ten characters, or nil.
    static func normalize(_ text: String) -> String? {
        var out = ""
        for c in text.uppercased() {
            switch c {
            case " ", "-", "\u{2010}", "\u{2011}", "\u{2012}", "\u{2013}", "\t": continue
            case "O": out.append("0")
            case "I", "L": out.append("1")
            default:
                guard alphabet.contains(c) else { return nil }
                out.append(c)
            }
        }
        return out.count == typedLength ? out : nil
    }

    // MARK: - Keys (G.5 and ADR-076)

    /// The TLS PSK identity of a pairing session: `sc-pair-1` or `sc-pair-2`.
    public var pskIdentity: String {
        form == .secret ? LinkConstants.pairIdentity : LinkConstants.pairIdentity2
    }

    /// The TLS pre-shared key: the `SCPAIR1` secret itself, or for `SCPAIR2`
    /// HKDF-SHA256(ikm: the ten characters, salt: "sc-pair-2 psk", info: empty), 32 bytes.
    public var psk: Data {
        switch form {
        case .secret: return secret
        case .typed:
            let key = HKDF<SHA256>.deriveKey(
                inputKeyMaterial: SymmetricKey(data: secret), salt: Data("sc-pair-2 psk".utf8), info: Data(),
                outputByteCount: LinkConstants.keyLength)
            return key.withUnsafeBytes { Data($0) }
        }
    }

    /// A typed code is short enough to guess offline from a captured handshake, so long-term keys
    /// may cross a pairing session only sealed under an ephemeral X25519 exchange (ADR-076).
    public var isShort: Bool { form == .typed }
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
