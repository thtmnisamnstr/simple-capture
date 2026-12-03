import Foundation

/// The header of a PCM WAV file. Captions are recognized from 16 kHz mono 16-bit files
/// (docs/IOS_PLAN.md G.7).
public struct WAVInfo: Equatable, Sendable {
    public var sampleRate: Int
    public var channels: Int
    public var bitsPerSample: Int
    public var dataBytes: Int64

    public init(sampleRate: Int, channels: Int, bitsPerSample: Int, dataBytes: Int64) {
        self.sampleRate = sampleRate
        self.channels = channels
        self.bitsPerSample = bitsPerSample
        self.dataBytes = dataBytes
    }

    public var durationNs: Int64 {
        let frameBytes = Int64(channels * bitsPerSample / 8)
        guard frameBytes > 0, sampleRate > 0 else { return 0 }
        return dataBytes / frameBytes * 1_000_000_000 / Int64(sampleRate)
    }

    public var isSpeechFormat: Bool { sampleRate == 16_000 && channels == 1 && bitsPerSample == 16 }

    public static func read(_ url: URL) throws -> WAVInfo {
        let handle: FileHandle
        do { handle = try FileHandle(forReadingFrom: url) } catch {
            throw TranscriberError.badWAV("cannot open \(url.lastPathComponent)")
        }
        defer { try? handle.close() }
        let head = (try? handle.read(upToCount: 64 * 1024)) ?? Data()
        return try parse(head)
    }

    /// Parses the RIFF header from the first bytes of a file (the `data` chunk itself need not be
    /// there).
    public static func parse(_ bytes: Data) throws -> WAVInfo {
        let b = [UInt8](bytes)
        func u16(_ i: Int) -> Int { Int(b[i]) | Int(b[i + 1]) << 8 }
        func u32(_ i: Int) -> Int64 { Int64(b[i]) | Int64(b[i + 1]) << 8 | Int64(b[i + 2]) << 16 | Int64(b[i + 3]) << 24 }
        func tag(_ i: Int) -> String { String(decoding: b[i..<i + 4], as: UTF8.self) }
        guard b.count >= 12, tag(0) == "RIFF", tag(8) == "WAVE" else { throw TranscriberError.badWAV("not a RIFF WAVE file") }
        var i = 12
        var format: (rate: Int, channels: Int, bits: Int)?
        while i + 8 <= b.count {
            let id = tag(i)
            let size = u32(i + 4)
            let body = i + 8
            if id == "fmt " {
                guard size >= 16, body + 16 <= b.count else { throw TranscriberError.badWAV("short fmt chunk") }
                var codec = u16(body)
                if codec == 0xFFFE, size >= 40, body + 26 <= b.count { codec = u16(body + 24) }
                guard codec == 1 else { throw TranscriberError.badWAV("not integer PCM (format \(codec))") }
                format = (Int(u32(body + 4)), u16(body + 2), u16(body + 14))
            } else if id == "data" {
                guard let f = format else { throw TranscriberError.badWAV("data before fmt") }
                return WAVInfo(sampleRate: f.rate, channels: f.channels, bitsPerSample: f.bits, dataBytes: size)
            }
            i = body + Int(size) + Int(size & 1)
        }
        throw TranscriberError.badWAV("no data chunk")
    }
}
