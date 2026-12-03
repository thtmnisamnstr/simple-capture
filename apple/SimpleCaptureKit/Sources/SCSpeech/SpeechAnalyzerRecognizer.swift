import AVFoundation
import CoreMedia
import Foundation
import Speech

/// On-device recognition with SpeechAnalyzer and SpeechTranscriber (macOS 26, iOS 26). Audio
/// never leaves the device; the language model is installed through AssetInventory only from
/// `downloadModel`.
@available(macOS 26.0, iOS 26.0, *)
public struct SpeechAnalyzerRecognizer: Recognizer {
    public init() {}

    private func module(_ locale: Locale) -> SpeechTranscriber {
        SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: [.audioTimeRange])
    }

    private func resolve(_ locale: Locale) async throws -> Locale {
        guard let l = await SpeechTranscriber.supportedLocale(equivalentTo: locale) else {
            throw TranscriberError.unsupportedLocale(Transcriber.id(locale))
        }
        return l
    }

    public func supportedLocales() async -> [Locale] {
        await SpeechTranscriber.supportedLocales
    }

    public func installedLocales() async -> [Locale] {
        await SpeechTranscriber.installedLocales
    }

    public func modelStatus(for locale: Locale) async -> ModelStatus {
        guard SpeechTranscriber.isAvailable, let l = try? await resolve(locale) else { return .unsupported }
        switch await AssetInventory.status(forModules: [module(l)]) {
        case .installed: return .installed
        case .downloading: return .downloading
        case .supported: return .supported
        case .unsupported: return .unsupported
        @unknown default: return .unsupported
        }
    }

    public func downloadModel(for locale: Locale, progress: (@Sendable (Double) -> Void)?) async throws {
        let l = try await resolve(locale)
        if !(await AssetInventory.reservedLocales.contains(l)) {
            try await AssetInventory.reserve(locale: l)
        }
        guard let request = try await AssetInventory.assetInstallationRequest(supporting: [module(l)]) else { return }
        let fraction = request.progress
        let watcher = progress.map { report in
            Task {
                while !Task.isCancelled {
                    report(fraction.fractionCompleted)
                    try? await Task.sleep(for: .milliseconds(250))
                }
            }
        }
        defer { watcher?.cancel() }
        try await request.downloadAndInstall()
        progress?(1)
    }

    public func recognize(wav: URL, locale: Locale) async throws -> [Word] {
        let l = try await resolve(locale)
        let transcriber = module(l)
        let file: AVAudioFile
        do { file = try AVAudioFile(forReading: wav) } catch { throw TranscriberError.badWAV("\(error.localizedDescription)") }
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        let results = transcriber.results
        let collector = Task { try await Self.collect(results) }
        do {
            if let last = try await analyzer.analyzeSequence(from: file) {
                try await analyzer.finalizeAndFinish(through: last)
            } else {
                await analyzer.cancelAndFinishNow()
            }
        } catch {
            collector.cancel()
            await analyzer.cancelAndFinishNow()
            throw TranscriberError.recognition("\(error.localizedDescription)")
        }
        do {
            return try await collector.value
        } catch {
            throw TranscriberError.recognition("\(error.localizedDescription)")
        }
    }

    private static func collect<S: AsyncSequence & Sendable>(_ results: S) async throws -> [Word]
    where S.Element == SpeechTranscriber.Result {
        var words: [Word] = []
        for try await result in results where result.isFinal {
            for run in result.text.runs {
                guard let range = run.audioTimeRange else { continue }
                let text = String(result.text[run.range].characters)
                words.append(Word(startNs: nanoseconds(range.start), endNs: nanoseconds(range.end), text: text))
            }
        }
        return words
    }

    private static func nanoseconds(_ t: CMTime) -> Int64 {
        guard t.isNumeric else { return 0 }
        return CMTimeConvertScale(t, timescale: 1_000_000_000, method: .roundHalfAwayFromZero).value
    }
}
