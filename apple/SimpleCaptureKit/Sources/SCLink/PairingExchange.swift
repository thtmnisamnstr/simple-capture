import CryptoKit
import Foundation
import SCLinkProtocol

/// The ADR-076 key exchange inside a pairing session. Each side makes an ephemeral X25519 key;
/// both derive
///
///     K = HKDF-SHA256(ikm:  X25519(own private, peer public),
///                     salt: SHA-256("sc-pair-2 salt\0" ‖ code secret),
///                     info: "sc-pair-2 keys\0" ‖ client id ‖ "\0" ‖ server id ‖ "\0" ‖ client epk ‖ server epk,
///                     64 bytes)
///
/// and split it into a sealing key (first 32 bytes, AES-256-GCM) and a confirmation key (last
/// 32, HMAC-SHA256). A long-term link key crosses the session only sealed under K, so someone who
/// recorded the session and later guesses a short code still lacks the X25519 secret.
struct PairingExchange {
    enum Side: String {
        case client
        case server
    }

    struct Keys {
        let seal: SymmetricKey
        let confirm: SymmetricKey
        let transcript: Data
    }

    enum Failure: Error, Equatable {
        case badPublicKey
        case badKey
        case notConfirmed
        case cannotOpen
    }

    private let privateKey = Curve25519.KeyAgreement.PrivateKey()

    var publicKey: Data { privateKey.publicKey.rawRepresentation }

    func keys(code: PairingCode, peerPublicKey: Data, clientID: String, serverID: String, clientEPK: Data, serverEPK: Data) throws
        -> Keys
    {
        let (bytes, transcript) = try derive(
            "sc-pair-2 keys", 64, code: code, peerPublicKey: peerPublicKey, clientID: clientID, serverID: serverID, clientEPK: clientEPK,
            serverEPK: serverEPK)
        return Keys(seal: SymmetricKey(data: bytes.prefix(32)), confirm: SymmetricKey(data: bytes.suffix(32)), transcript: transcript)
    }

    /// ADR-091: the same exchange, making a key for this pair alone instead of sealing link keys.
    ///
    ///     OKM = HKDF-SHA256(ikm: X25519 secret, salt: as above,
    ///                       info: "sc-pair-3 keys\0" ‖ transcript, 72 bytes)
    ///
    /// The first 32 bytes confirm (HMAC-SHA256 over `"sc-pair-3 confirm <side>\0" ‖ transcript`),
    /// the next 32 are the pair's secret, the last 8 its key id (16 lowercase hex digits).
    func pairKey(code: PairingCode, peerPublicKey: Data, clientID: String, serverID: String, clientEPK: Data, serverEPK: Data) throws
        -> PairKeyExchange
    {
        let (bytes, transcript) = try derive(
            "sc-pair-3 keys", 72, code: code, peerPublicKey: peerPublicKey, clientID: clientID, serverID: serverID, clientEPK: clientEPK,
            serverEPK: serverEPK)
        let b = [UInt8](bytes)
        return PairKeyExchange(
            confirm: SymmetricKey(data: Data(b[0..<32])), secret: Data(b[32..<64]), keyID: Hex.encode(Data(b[64..<72])),
            transcript: transcript)
    }

    private func derive(
        _ label: String, _ count: Int, code: PairingCode, peerPublicKey: Data, clientID: String, serverID: String, clientEPK: Data,
        serverEPK: Data
    ) throws -> (Data, Data) {
        guard peerPublicKey.count == 32, let peer = try? Curve25519.KeyAgreement.PublicKey(rawRepresentation: peerPublicKey),
            let shared = try? privateKey.sharedSecretFromKeyAgreement(with: peer)
        else { throw Failure.badPublicKey }
        let raw = shared.withUnsafeBytes { Data($0) }
        guard raw.contains(where: { $0 != 0 }) else { throw Failure.badPublicKey }
        let salt = Data(SHA256.hash(data: Data("sc-pair-2 salt\0".utf8) + code.secret))
        var transcript = Data(clientID.utf8)
        transcript.append(0)
        transcript.append(contentsOf: serverID.utf8)
        transcript.append(0)
        transcript.append(clientEPK)
        transcript.append(serverEPK)
        let okm = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: raw), salt: salt, info: Data("\(label)\0".utf8) + transcript, outputByteCount: count)
        return (okm.withUnsafeBytes { Data($0) }, transcript)
    }

    private static func aad(_ side: Side) -> Data { Data("sc-pair-2 \(side.rawValue) key".utf8) }

    /// `side`'s 32-byte link key in AES-GCM combined form (nonce, ciphertext, tag).
    static func seal(_ linkKey: Data, _ keys: Keys, from side: Side) throws -> Data {
        guard linkKey.count == LinkConstants.keyLength else { throw Failure.badKey }
        guard let combined = try AES.GCM.seal(linkKey, using: keys.seal, authenticating: aad(side)).combined else {
            throw Failure.badKey
        }
        return combined
    }

    static func open(_ sealed: Data, _ keys: Keys, from side: Side) throws -> Data {
        guard let box = try? AES.GCM.SealedBox(combined: sealed),
            let key = try? AES.GCM.open(box, using: keys.seal, authenticating: aad(side)),
            key.count == LinkConstants.keyLength
        else { throw Failure.cannotOpen }
        return key
    }

    /// HMAC-SHA256(confirm key, "sc-pair-2 confirm <side>\0" ‖ transcript).
    static func confirm(_ keys: Keys, from side: Side) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: Data("sc-pair-2 confirm \(side.rawValue)\0".utf8) + keys.transcript, using: keys.confirm))
    }

    static func verify(_ mac: Data, _ keys: Keys, from side: Side) -> Bool {
        HMAC<SHA256>.isValidAuthenticationCode(mac, authenticating: Data("sc-pair-2 confirm \(side.rawValue)\0".utf8) + keys.transcript, using: keys.confirm)
    }
}

/// What a pairing with `pair_keys` derives (ADR-091): the pair's secret and key id, and the key
/// each side confirms with.
struct PairKeyExchange {
    let confirm: SymmetricKey
    let secret: Data
    let keyID: String
    let transcript: Data

    private static func label(_ side: PairingExchange.Side) -> Data { Data("sc-pair-3 confirm \(side.rawValue)\0".utf8) }

    func confirmation(from side: PairingExchange.Side) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: Self.label(side) + transcript, using: confirm))
    }

    func verify(_ mac: Data, from side: PairingExchange.Side) -> Bool {
        HMAC<SHA256>.isValidAuthenticationCode(mac, authenticating: Self.label(side) + transcript, using: confirm)
    }
}
