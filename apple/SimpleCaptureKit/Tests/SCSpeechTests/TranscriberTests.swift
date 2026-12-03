import Foundation
import XCTest

@testable import SCSpeech

/// Stands in for SpeechAnalyzer: no microphone, no model, no network.
actor FakeRecognizer: Recognizer {
    var supported: [Locale] = [Locale(identifier: "en-US"), Locale(identifier: "fr-FR"), Locale(identifier: "de-DE")]
    var installed: [Locale] = []
    var words: [Word] = []
    private(set) var downloads: [String] = []
    private(set) var recognized: [String] = []

    init(installed: [String] = [], words: [Word] = []) {
        self.installed = installed.map { Locale(identifier: $0) }
        self.words = words
    }

    func supportedLocales() async -> [Locale] { supported }
    func installedLocales() async -> [Locale] { installed }

    func modelStatus(for locale: Locale) async -> ModelStatus {
        let id = Transcriber.id(locale)
        if installed.contains(where: { Transcriber.id($0) == id }) { return .installed }
        if supported.contains(where: { Transcriber.id($0) == id }) { return .supported }
        return .unsupported
    }

    func downloadModel(for locale: Locale, progress: (@Sendable (Double) -> Void)?) async throws {
        downloads.append(Transcriber.id(locale))
        progress?(0.5)
        installed.append(locale)
        progress?(1)
    }

    func recognize(wav: URL, locale: Locale) async throws -> [Word] {
        recognized.append(wav.lastPathComponent)
        return words
    }
}

final class TranscriberTests: XCTestCase {
    var dir: URL!

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("scspeech-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    /// A silent PCM WAV built in memory.
    static func wav(rate: Int = 16_000, channels: Int = 1, bits: Int = 16, seconds: Double = 2, extensible: Bool = false) -> Data {
        func le(_ v: Int, _ n: Int) -> [UInt8] { (0..<n).map { UInt8(truncatingIfNeeded: v >> (8 * $0)) } }
        let frame = channels * bits / 8
        let dataBytes = Int(Double(rate) * seconds) * frame
        var fmt = le(extensible ? 0xFFFE : 1, 2) + le(channels, 2) + le(rate, 4) + le(rate * frame, 4) + le(frame, 2) + le(bits, 2)
        if extensible { fmt += le(22, 2) + le(bits, 2) + le(0, 4) + le(1, 2) + [UInt8](repeating: 0, count: 14) }
        var out: [UInt8] = Array("RIFF".utf8) + le(4 + 8 + fmt.count + 8 + dataBytes, 4) + Array("WAVE".utf8)
        out += Array("fmt ".utf8) + le(fmt.count, 4) + fmt
        out += Array("LIST".utf8) + le(3, 4) + [1, 2, 3, 0]
        out += Array("data".utf8) + le(dataBytes, 4) + [UInt8](repeating: 0, count: dataBytes)
        return Data(out)
    }

    func write(_ data: Data, _ name: String = "speech-mic.wav") throws -> URL {
        let url = dir.appendingPathComponent(name)
        try data.write(to: url)
        return url
    }

    func testTranscribeTidiesWordsAndEncodesTheG6Shape() async throws {
        let fake = FakeRecognizer(
            installed: ["en-US"],
            words: [
                Word(startNs: 600_000_000, endNs: 900_000_000, text: " world"),
                Word(startNs: 100_000_000, endNs: 500_000_000, text: "Hello"),
                Word(startNs: 950_000_000, endNs: 960_000_000, text: "  "),
                Word(startNs: 1_900_000_000, endNs: 2_400_000_000, text: "late"),
                Word(startNs: -5, endNs: -1, text: "early"),
                Word(startNs: 700_000_000, endNs: 650_000_000, text: "backwards"),
            ])
        let t = Transcriber(recognizer: fake)
        let transcript = try await t.transcribe(wav: try write(Self.wav()), locale: Locale(identifier: "en-US"))
        XCTAssertEqual(transcript.v, 1)
        XCTAssertEqual(transcript.locale, "en-US")
        XCTAssertEqual(
            transcript.words,
            [
                Word(startNs: 0, endNs: 0, text: "early"),
                Word(startNs: 100_000_000, endNs: 500_000_000, text: "Hello"),
                Word(startNs: 600_000_000, endNs: 900_000_000, text: "world"),
                Word(startNs: 700_000_000, endNs: 700_000_000, text: "backwards"),
                Word(startNs: 1_900_000_000, endNs: 2_000_000_000, text: "late"),
            ])
        let recognized = await fake.recognized
        XCTAssertEqual(recognized, ["speech-mic.wav"])

        let json = String(decoding: try Transcript(locale: "en-US", words: [transcript.words[1]]).encoded(), as: UTF8.self)
        XCTAssertEqual(json, #"{"locale":"en-US","v":1,"words":[{"end_ns":500000000,"start_ns":100000000,"text":"Hello"}]}"#)
        XCTAssertEqual(try Transcript.decode(try transcript.encoded()), transcript)
    }

    func testNeverDownloadsWhileTranscribing() async throws {
        let fake = FakeRecognizer(installed: [], words: [Word(startNs: 0, endNs: 1, text: "x")])
        let t = Transcriber(recognizer: fake)
        let wav = try write(Self.wav())
        do {
            _ = try await t.transcribe(wav: wav, locale: Locale(identifier: "en-US"))
            XCTFail("a missing model must fail, not download")
        } catch {
            XCTAssertEqual(error as? TranscriberError, .modelNotInstalled("en-US"))
        }
        let downloads = await fake.downloads
        let recognized = await fake.recognized
        XCTAssertEqual(downloads, [])
        XCTAssertEqual(recognized, [])
        let status = await t.status(locale: Locale(identifier: "en-US"))
        XCTAssertEqual(status, .supported)

        let seen = Box<Double>()
        try await t.download(locale: Locale(identifier: "en-US")) { seen.append($0) }
        XCTAssertEqual(seen.values, [0.5, 1])
        let after = await t.status(locale: Locale(identifier: "en-US"))
        XCTAssertEqual(after, .installed)
        let words = try await t.transcribe(wav: wav, locale: Locale(identifier: "en-US")).words
        XCTAssertEqual(words, [Word(startNs: 0, endNs: 1, text: "x")])

        try await t.download(locale: Locale(identifier: "en-US"))
        let total = await fake.downloads
        XCTAssertEqual(total, ["en-US"], "an installed model is not downloaded again")
    }

    func testUnsupportedLocale() async throws {
        let t = Transcriber(recognizer: FakeRecognizer())
        let ja = Locale(identifier: "ja-JP")
        let status = await t.status(locale: ja)
        XCTAssertEqual(status, .unsupported)
        do {
            _ = try await t.transcribe(wav: try write(Self.wav()), locale: ja)
            XCTFail()
        } catch {
            XCTAssertEqual(error as? TranscriberError, .unsupportedLocale("ja-JP"))
        }
        do {
            try await t.download(locale: ja)
            XCTFail()
        } catch {
            XCTAssertEqual(error as? TranscriberError, .unsupportedLocale("ja-JP"))
        }
    }

    func testRejectsWrongWAVFormatsBeforeRecognizing() async throws {
        let fake = FakeRecognizer(installed: ["en-US"])
        let t = Transcriber(recognizer: fake)
        let cases: [(String, Data)] = [
            ("stereo.wav", Self.wav(channels: 2)),
            ("44k.wav", Self.wav(rate: 44_100)),
            ("8bit.wav", Self.wav(bits: 8)),
            ("text.wav", Data("hello".utf8)),
            ("empty.wav", Data()),
        ]
        for (name, data) in cases {
            do {
                _ = try await t.transcribe(wav: try write(data, name), locale: Locale(identifier: "en-US"))
                XCTFail(name)
            } catch TranscriberError.badWAV {
            } catch {
                XCTFail("\(name): \(error)")
            }
        }
        do {
            _ = try await t.transcribe(wav: dir.appendingPathComponent("missing.wav"), locale: Locale(identifier: "en-US"))
            XCTFail()
        } catch TranscriberError.badWAV {}
        let recognized = await fake.recognized
        XCTAssertEqual(recognized, [])
    }

    func testWAVHeader() throws {
        let info = try WAVInfo.parse(Self.wav(seconds: 1.5))
        XCTAssertEqual(info, WAVInfo(sampleRate: 16_000, channels: 1, bitsPerSample: 16, dataBytes: 48_000))
        XCTAssertEqual(info.durationNs, 1_500_000_000)
        XCTAssertTrue(info.isSpeechFormat)
        XCTAssertTrue(try WAVInfo.parse(Self.wav(extensible: true)).isSpeechFormat)
        XCTAssertThrowsError(try WAVInfo.parse(Data("RIFF\0\0\0\0WAVEdata\0\0\0\0".utf8)))
        var float = Self.wav()
        float[20] = 3
        XCTAssertThrowsError(try WAVInfo.parse(float)) { XCTAssertEqual($0 as? TranscriberError, .badWAV("not integer PCM (format 3)")) }
    }

    func testLocales() async {
        let t = Transcriber(recognizer: FakeRecognizer(installed: ["fr-FR"]))
        let locales = await t.locales()
        XCTAssertEqual(
            locales,
            [LocaleInfo(id: "de-DE", installed: false), LocaleInfo(id: "en-US", installed: false), LocaleInfo(id: "fr-FR", installed: true)])
    }

    func testInstalledFollowsModelStatusNotInstalledLocales() async {
        struct ListedButNotReserved: Recognizer {
            func supportedLocales() async -> [Locale] { [Locale(identifier: "en-US"), Locale(identifier: "fr-FR")] }
            func installedLocales() async -> [Locale] { [Locale(identifier: "en-US")] }
            func modelStatus(for locale: Locale) async -> ModelStatus { .supported }
            func downloadModel(for locale: Locale, progress: (@Sendable (Double) -> Void)?) async throws {}
            func recognize(wav: URL, locale: Locale) async throws -> [Word] { [] }
        }
        let locales = await Transcriber(recognizer: ListedButNotReserved()).locales()
        XCTAssertEqual(locales, [LocaleInfo(id: "en-US", installed: false), LocaleInfo(id: "fr-FR", installed: false)])
    }

    func testTranscriptVersionIsChecked() {
        XCTAssertThrowsError(try Transcript.decode(Data(#"{"v":2,"locale":"en-US","words":[]}"#.utf8))) {
            XCTAssertEqual($0 as? TranscriberError, .unsupportedTranscriptVersion(2))
        }
        XCTAssertThrowsError(try Transcript.decode(Data(#"{"v":1,"locale":"en-US","words":[{"start_ns":1,"text":"x"}]}"#.utf8)))
    }

    func testSystemRecognizerExistsOnTheseOSVersions() {
        if #available(macOS 26.0, iOS 26.0, *) {
            XCTAssertNotNil(Transcriber.system())
        } else {
            XCTAssertNil(Transcriber.system())
        }
    }
}

final class Box<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [T] = []
    func append(_ v: T) { lock.withLock { items.append(v) } }
    var values: [T] { lock.withLock { items } }
}
