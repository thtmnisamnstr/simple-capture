import Foundation

/// A speech recognizer. The real one is `SpeechAnalyzerRecognizer`; tests use a fake, so no test
/// ever touches a microphone, a model or the network.
public protocol Recognizer: Sendable {
    func supportedLocales() async -> [Locale]
    func installedLocales() async -> [Locale]
    func modelStatus(for locale: Locale) async -> ModelStatus
    /// Downloads and installs the model from Apple. Called only when the user asks.
    func downloadModel(for locale: Locale, progress: (@Sendable (Double) -> Void)?) async throws
    /// Words with time ranges in the file's own time.
    func recognize(wav: URL, locale: Locale) async throws -> [Word]
}

/// Turns one track's 16 kHz mono 16-bit WAV into a `Transcript` (docs/IOS_PLAN.md G.7).
public struct Transcriber: Sendable {
    public let recognizer: any Recognizer

    public init(recognizer: any Recognizer) {
        self.recognizer = recognizer
    }

    /// The on-device recognizer, or nil before macOS 26 and iOS 26 (callers answer
    /// `unsupported`).
    public static func system() -> Transcriber? {
        if #available(macOS 26.0, iOS 26.0, *) {
            return Transcriber(recognizer: SpeechAnalyzerRecognizer())
        }
        return nil
    }

    /// Every language the recognizer supports, sorted by BCP 47 identifier. `installed` is the
    /// model status `transcribe` checks, not `installedLocales`: on macOS 26 that list can name a
    /// model AssetInventory still reports as only `supported` for this process (ADR-073).
    public func locales() async -> [LocaleInfo] {
        var installed: [String: Bool] = [:]
        for l in await recognizer.supportedLocales() where installed[Self.id(l)] == nil {
            installed[Self.id(l)] = await recognizer.modelStatus(for: l) == .installed
        }
        return installed.keys.sorted().map { LocaleInfo(id: $0, installed: installed[$0] ?? false) }
    }

    public func status(locale: Locale) async -> ModelStatus {
        await recognizer.modelStatus(for: locale)
    }

    /// The explicit "Download from Apple" action.
    public func download(locale: Locale, progress: (@Sendable (Double) -> Void)? = nil) async throws {
        switch await recognizer.modelStatus(for: locale) {
        case .unsupported: throw TranscriberError.unsupportedLocale(Self.id(locale))
        case .installed: return
        case .supported, .downloading: try await recognizer.downloadModel(for: locale, progress: progress)
        }
    }

    /// Checks the WAV format and that the model is installed (it never downloads), recognizes,
    /// and tidies the words: trimmed, empty ones dropped, clamped to the file's length, sorted
    /// by start.
    public func transcribe(wav: URL, locale: Locale) async throws -> Transcript {
        let info = try WAVInfo.read(wav)
        guard info.isSpeechFormat else {
            throw TranscriberError.badWAV(
                "need 16 kHz mono 16-bit, got \(info.sampleRate) Hz, \(info.channels) ch, \(info.bitsPerSample) bit")
        }
        switch await recognizer.modelStatus(for: locale) {
        case .unsupported: throw TranscriberError.unsupportedLocale(Self.id(locale))
        case .supported, .downloading: throw TranscriberError.modelNotInstalled(Self.id(locale))
        case .installed: break
        }
        let raw = try await recognizer.recognize(wav: wav, locale: locale)
        return Transcript(locale: Self.id(locale), words: Self.tidy(raw, durationNs: info.durationNs))
    }

    static func tidy(_ words: [Word], durationNs: Int64) -> [Word] {
        let limit = max(durationNs, 0)
        let cleaned: [Word] = words.compactMap { w in
            let text = w.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return nil }
            let start = min(max(w.startNs, 0), limit)
            let end = min(max(w.endNs, start), limit)
            return Word(startNs: start, endNs: end, text: text)
        }
        return cleaned.enumerated().sorted { a, b in
            a.element.startNs != b.element.startNs ? a.element.startNs < b.element.startNs : a.offset < b.offset
        }.map(\.element)
    }

    public static func id(_ locale: Locale) -> String {
        locale.identifier(.bcp47)
    }
}
