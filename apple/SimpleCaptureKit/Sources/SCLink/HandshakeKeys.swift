import Foundation
import Network

enum HandshakeKey: Equatable, Sendable {
    case named(String)
    case unnamed
}

/// The keys named on one listener's connections. Network.framework doesn't tell a server which of
/// its keys a client used, but in TLS 1.2 the client sends the key's identity in the clear (RFC
/// 4279), so a framer below TLS reads it on the way through.
final class HandshakeKeys: @unchecked Sendable {
    private let lock = NSLock()
    private var keys: [Remote: HandshakeKey] = [:]

    func take(_ remote: NWEndpoint) -> HandshakeKey? {
        lock.withLock { keys.removeValue(forKey: Remote(remote)) }
    }

    fileprivate func put(_ key: HandshakeKey, _ remote: NWEndpoint) {
        lock.withLock { keys[Remote(remote)] = key }
    }

    /// An address and port however they are written: the interface of a link-local address and an
    /// IPv4 address inside an IPv6 one are not always the same below TLS as on the connection.
    private struct Remote: Hashable {
        var address: Data
        var port: UInt16

        init(_ endpoint: NWEndpoint) {
            guard case .hostPort(let host, let port) = endpoint else {
                (address, self.port) = (Data(endpoint.debugDescription.utf8), 0)
                return
            }
            self.port = port.rawValue
            address =
                switch host {
                case .ipv4(let a): a.rawValue
                case .ipv6(let a): a.asIPv4?.rawValue ?? a.rawValue
                default: Data(host.debugDescription.utf8)
                }
        }
    }

    func watch(_ params: NWParameters) {
        let options = NWProtocolFramer.Options(definition: HandshakeFramer.definition)
        options[HandshakeFramer.keysOption] = self
        params.defaultProtocolStack.applicationProtocols.append(options)
    }
}

private final class HandshakeFramer: NWProtocolFramerImplementation {
    static let label = "sc-handshake"
    static let definition = NWProtocolFramer.Definition(implementation: HandshakeFramer.self)
    static let keysOption = "keys"

    private var handshake = ClientHandshake()

    init(framer: NWProtocolFramer.Instance) {}

    func start(framer: NWProtocolFramer.Instance) -> NWProtocolFramer.StartResult {
        framer.passThroughOutput()
        return .ready
    }

    func handleInput(framer: NWProtocolFramer.Instance) -> Int {
        while true {
            var bytes = Data()
            let parsed = framer.parseInput(minimumIncompleteLength: 1, maximumLength: 1 << 16) { buffer, _ in
                bytes = buffer.map { Data($0) } ?? Data()
                return bytes.count
            }
            guard parsed, !bytes.isEmpty else { return 0 }
            let key = handshake.read(bytes)
            if let key, let remote = framer.remote, let keys = framer.options[Self.keysOption] as? HandshakeKeys {
                keys.put(key, remote)
            }
            framer.deliverInput(data: bytes, message: .init(instance: framer), isComplete: false)
            if key != nil {
                framer.passThroughInput()
                return 0
            }
        }
    }

    func handleOutput(framer: NWProtocolFramer.Instance, message: NWProtocolFramer.Message, messageLength: Int, isComplete: Bool) {}
    func wakeup(framer: NWProtocolFramer.Instance) {}
    func stop(framer: NWProtocolFramer.Instance) -> Bool { true }
    func cleanup(framer: NWProtocolFramer.Instance) {}
}

/// Reads a TLS 1.2 client's side of a handshake up to its ClientKeyExchange, whose body with a
/// PSK cipher suite is the key's identity (RFC 4279 section 2).
struct ClientHandshake {
    private static let limit = 1 << 16
    private var records = Data()
    private var messages = Data()

    mutating func read(_ bytes: Data) -> HandshakeKey? {
        records.append(bytes)
        while records.count >= 5 {
            let head = [UInt8](records.prefix(5))
            let length = Int(head[3]) << 8 | Int(head[4])
            guard records.count >= 5 + length else { break }
            let body = records.dropFirst(5).prefix(length)
            records = Data(records.dropFirst(5 + length))
            switch head[0] {
            case 22: messages.append(body)
            // A warning alert may come between two handshake messages.
            case 21: continue
            default: return .unnamed
            }
            while messages.count >= 4 {
                let head = [UInt8](messages.prefix(4))
                let length = Int(head[1]) << 16 | Int(head[2]) << 8 | Int(head[3])
                guard messages.count >= 4 + length else { break }
                let body = [UInt8](messages.dropFirst(4).prefix(length))
                messages = Data(messages.dropFirst(4 + length))
                guard head[0] == 16 else { continue }
                guard body.count >= 2, body.count == 2 + (Int(body[0]) << 8 | Int(body[1])) else { return .unnamed }
                return .named(String(decoding: body.dropFirst(2), as: UTF8.self))
            }
        }
        return records.count + messages.count > Self.limit ? .unnamed : nil
    }
}
