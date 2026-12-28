import CryptoKit
import Foundation
import Network
import SCLinkProtocol

/// A key two devices made for each other when they paired (ADR-091), kept by both. A
/// connection to the device `deviceID` uses TLS-PSK identity `sc-link-2.<id>` and the PSK
/// `HKDF-SHA256(ikm: secret, salt: "sc-link-2 psk", info: <server's device id>, 32 bytes)`, so the
/// key differs by direction and a connection cannot be turned back on its sender. Forgetting the
/// device deletes it on this side, and the other device can no longer connect here.
public struct LinkPairKey: Equatable, Sendable {
    /// 16 lowercase hex digits, the same on both devices.
    public var id: String
    /// 32 bytes; never leaves the device except inside the TLS handshake's key schedule.
    public var secret: Data
    /// The other device of the pair.
    public var deviceID: String

    public init(id: String, secret: Data, deviceID: String) {
        self.id = id
        self.secret = secret
        self.deviceID = deviceID
    }

    public static func isValidID(_ id: String) -> Bool { Hex.isLowerHex(id, count: 16) }

    public var pskIdentity: String { LinkConstants.pairKeyIdentityPrefix + id }

    /// The PSK of a connection to the device `serverID`.
    public func psk(serverID: String) -> Data {
        HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: secret), salt: Data("sc-link-2 psk".utf8), info: Data(serverID.utf8), outputByteCount: 32
        ).withUnsafeBytes { Data($0) }
    }

    /// `hello.key_proof`: HMAC-SHA256(PSK, "sc-link-2 hello\0" ‖ the session's 32-byte TLS
    /// exporter value with label `EXPORTER-sc-link-2`), so a paired device cannot claim another
    /// pair's key on a connection it made with its own.
    func proof(serverID: String, exporter: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: Data("sc-link-2 hello\0".utf8) + exporter, using: SymmetricKey(data: psk(serverID: serverID))))
    }

    func checks(_ proof: Data, serverID: String, exporter: Data) -> Bool {
        HMAC<SHA256>.isValidAuthenticationCode(
            proof, authenticating: Data("sc-link-2 hello\0".utf8) + exporter, using: SymmetricKey(data: psk(serverID: serverID)))
    }

    static let exporterLabel = "EXPORTER-sc-link-2"
}

/// How a client proves it is paired with the device it connects to.
public enum LinkCredential: Equatable, Sendable {
    /// G.5 and ADR-076: the server's one link key, identity `sc-link-1`.
    case linkKey(Data)
    /// ADR-091: the pair's own key; its `deviceID` is the server's.
    case pairKey(LinkPairKey)
}

extension Peer {
    /// The pair key, for a device paired the ADR-091 way.
    public var pairKey: LinkPairKey? {
        guard let keyID, LinkPairKey.isValidID(keyID) else { return nil }
        return LinkPairKey(id: keyID, secret: key, deviceID: deviceID)
    }

    /// What to connect to this device with.
    public var credential: LinkCredential { pairKey.map { .pairKey($0) } ?? .linkKey(key) }
}

extension FramedConnection {
    /// The TLS session's exporter value (RFC 5705) for `label`, 32 bytes.
    func exporter(_ label: String) -> Data? {
        guard let md = connection.metadata(definition: NWProtocolTLS.definition) as? NWProtocolTLS.Metadata else { return nil }
        let secret = label.withCString { sec_protocol_metadata_create_secret(md.securityProtocolMetadata, label.utf8.count, $0, 32) }
        guard let secret else { return nil }
        let data = Data(secret as DispatchData)
        return data.count == 32 ? data : nil
    }
}
