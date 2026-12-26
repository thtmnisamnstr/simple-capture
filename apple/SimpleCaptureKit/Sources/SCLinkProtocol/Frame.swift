import Foundation

/// Device link framing (docs/IOS_PLAN.md G.5): a 5-byte header (`type` u8, `length` u32
/// big-endian) followed by `length` bytes of payload.
public enum FrameType: UInt8, Sendable {
    case json = 0x01
    case data = 0x02
}

public enum FrameLimits {
    public static let headerSize = 5
    public static let maxJSON = 1 << 20
    public static let defaultMaxChunk = 262_144
}

public enum Frame: Equatable, Sendable {
    case json(Data)
    case data(Data)

    public var type: FrameType {
        switch self {
        case .json: .json
        case .data: .data
        }
    }

    public var payload: Data {
        switch self {
        case .json(let d), .data(let d): d
        }
    }

    public static func message(_ message: Message) throws -> Frame {
        .json(try message.encoded())
    }

    /// Header and payload as they go on the wire.
    public func encoded() -> Data {
        var out = FrameHeader(type: type.rawValue, length: UInt32(payload.count)).encoded()
        out.append(payload)
        return out
    }
}

public struct FrameHeader: Equatable, Sendable {
    public var type: UInt8
    public var length: UInt32

    public init(type: UInt8, length: UInt32) {
        self.type = type
        self.length = length
    }

    public func encoded() -> Data {
        Data([
            type,
            UInt8(truncatingIfNeeded: length >> 24),
            UInt8(truncatingIfNeeded: length >> 16),
            UInt8(truncatingIfNeeded: length >> 8),
            UInt8(truncatingIfNeeded: length),
        ])
    }

    /// Parses exactly five bytes.
    public static func parse<D: DataProtocol>(_ bytes: D) throws(FrameError) -> FrameHeader {
        let b = Array(bytes)
        guard b.count == FrameLimits.headerSize else { throw .shortHeader(b.count) }
        let length = UInt32(b[1]) << 24 | UInt32(b[2]) << 16 | UInt32(b[3]) << 8 | UInt32(b[4])
        return FrameHeader(type: b[0], length: length)
    }

    /// The frame type, or the error the receiver answers with before closing.
    public func check(maxChunk: Int) throws(FrameError) -> FrameType {
        guard let t = FrameType(rawValue: type) else { throw .unknownType(type) }
        let limit = t == .json ? FrameLimits.maxJSON : maxChunk
        guard Int(length) <= limit else { throw .tooLarge(type: type, length: length) }
        return t
    }
}

public enum FrameError: Error, Equatable, Sendable {
    case shortHeader(Int)
    case unknownType(UInt8)
    case tooLarge(type: UInt8, length: UInt32)

    /// The `error` code G.5 sends for this framing failure.
    public var code: LinkErrorCode {
        switch self {
        case .unknownType: .unknownType
        case .tooLarge: .tooLarge
        case .shortHeader: .badRequest
        }
    }
}

/// Incremental frame parser for byte streams that arrive in arbitrary pieces.
public struct FrameDecoder: Sendable {
    public let maxChunk: Int
    private var buffer = Data()

    public init(maxChunk: Int = FrameLimits.defaultMaxChunk) {
        self.maxChunk = maxChunk
    }

    public var bufferedByteCount: Int { buffer.count }

    public mutating func append<D: DataProtocol>(_ bytes: D) {
        buffer.append(contentsOf: bytes)
    }

    /// The next complete frame, or nil until more bytes arrive. A header with an unknown type or
    /// an oversized length throws as soon as its five bytes are in.
    public mutating func next() throws(FrameError) -> Frame? {
        guard buffer.count >= FrameLimits.headerSize else { return nil }
        let start = buffer.startIndex
        let header = try FrameHeader.parse(buffer[start..<start + FrameLimits.headerSize])
        let type = try header.check(maxChunk: maxChunk)
        let total = FrameLimits.headerSize + Int(header.length)
        guard buffer.count >= total else { return nil }
        let payload = Data(buffer[(start + FrameLimits.headerSize)..<(start + total)])
        buffer = Data(buffer[(start + total)...])
        switch type {
        case .json: return .json(payload)
        case .data: return .data(payload)
        }
    }
}
