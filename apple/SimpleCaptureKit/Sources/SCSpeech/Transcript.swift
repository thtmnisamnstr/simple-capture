import Foundation

/// One recognized word, in the WAV's own time (recording time for a track's audio).
public struct Word: Codable, Equatable, Sendable {
    public var startNs: Int64
    public var endNs: Int64
    public var text: String

    enum CodingKeys: String, CodingKey {
        case text
        case startNs = "start_ns"
        case endNs = "end_ns"
    }

    public init(startNs: Int64, endNs: Int64, text: String) {
        self.startNs = startNs
        self.endNs = endNs
        self.text = text
    }
}

/// `sc-companion transcribe` output (docs/IOS_PLAN.md G.6):
/// `{"v":1,"locale":L,"words":[{"start_ns","end_ns","text"}]}`.
public struct Transcript: Codable, Equatable, Sendable {
    public static let version = 1

    public var v: Int
    /// BCP 47, for example `en-US`.
    public var locale: String
    public var words: [Word]

    public init(locale: String, words: [Word]) {
        v = Self.version
        self.locale = locale
        self.words = words
    }

    /// Sorted keys, so equal transcripts give equal bytes.
    public func encoded() throws -> Data {
        let e = JSONEncoder()
        e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return try e.encode(self)
    }

    public static func decode(_ data: Data) throws -> Transcript {
        let t = try JSONDecoder().decode(Transcript.self, from: data)
        guard t.v == version else { throw TranscriberError.unsupportedTranscriptVersion(t.v) }
        return t
    }
}

/// Where a locale's on-device speech model stands.
public enum ModelStatus: String, Codable, Sendable {
    /// No model exists for this language.
    case unsupported
    /// A model exists but is not on this device; only an explicit download fetches it.
    case supported
    case downloading
    case installed
}

public struct LocaleInfo: Codable, Equatable, Sendable {
    /// BCP 47, for example `en-US`.
    public var id: String
    public var installed: Bool

    public init(id: String, installed: Bool) {
        self.id = id
        self.installed = installed
    }
}

public enum TranscriberError: Error, Equatable, Sendable {
    /// SpeechAnalyzer needs macOS 26 or iOS 26.
    case unavailable
    case unsupportedLocale(String)
    /// The model is not installed. Transcribing never downloads it.
    case modelNotInstalled(String)
    case badWAV(String)
    case unsupportedTranscriptVersion(Int)
    case recognition(String)
}
