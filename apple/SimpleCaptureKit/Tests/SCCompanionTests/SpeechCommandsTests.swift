import Foundation
import SCSpeech
import XCTest

@testable import SCCompanion

/// Stands in for SpeechAnalyzer: no microphone, no model, no network.
actor FakeRecognizer: Recognizer {
    let supported = ["en-US", "fr-FR", "de-DE"].map { Locale(identifier: $0) }
    var installed: [Locale]
    let words: [Word]
    private(set) var downloads = 0
    private(set) var recognized: [String] = []

    init(installed: [String], words: [Word] = []) {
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
        downloads += 1
        progress?(0.5)
        installed.append(locale)
        progress?(1)
    }

    func recognize(wav: URL, locale: Locale) async throws -> [Word] {
        recognized.append(wav.lastPathComponent)
        return words
    }
}

final class SpeechCommandsTests: XCTestCase {
    var dir: URL!

    override func setUp() async throws {
        dir = try T.tempDir()
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    /// A silent 16 kHz mono 16-bit WAV.
    func wav(rate: Int = 16_000, seconds: Double = 2) throws -> URL {
        func le(_ v: Int, _ n: Int) -> [UInt8] { (0..<n).map { UInt8(truncatingIfNeeded: v >> (8 * $0)) } }
        let dataBytes = Int(Double(rate) * seconds) * 2
        let fmt = le(1, 2) + le(1, 2) + le(rate, 4) + le(rate * 2, 4) + le(2, 2) + le(16, 2)
        var b: [UInt8] = Array("RIFF".utf8) + le(4 + 8 + fmt.count + 8 + dataBytes, 4) + Array("WAVE".utf8)
        b += Array("fmt ".utf8) + le(fmt.count, 4) + fmt + Array("data".utf8) + le(dataBytes, 4)
        b += [UInt8](repeating: 0, count: dataBytes)
        let url = dir.appendingPathComponent("speech-mic-\(rate).wav")
        try Data(b).write(to: url)
        return url
    }

    func run(_ args: [String], _ recognizer: FakeRecognizer?) async -> SpeechCommands.Outcome {
        await SpeechCommands.run(args[0], arguments: Array(args.dropFirst()), transcriber: recognizer.map { Transcriber(recognizer: $0) })
    }

    func testTranscribeWritesTheG6Transcript() async throws {
        let fake = FakeRecognizer(
            installed: ["en-US"],
            words: [
                Word(startNs: 700_000_000, endNs: 900_000_000, text: " world "),
                Word(startNs: 100_000_000, endNs: 500_000_000, text: "Hello"),
            ])
        let out = dir.appendingPathComponent("transcript-v1-mic-en-US.json")
        let r = await run(["transcribe", "--wav", try wav().path, "--locale", "en-US", "--out", out.path], fake)
        XCTAssertEqual(r, .init(status: 0, line: ["ok": true, "locale": "en-US", "words": 2]))

        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: out)) as? [String: Any])
        XCTAssertEqual(json["v"] as? Int, 1)
        XCTAssertEqual(json["locale"] as? String, "en-US")
        let words = try XCTUnwrap(json["words"] as? [[String: Any]])
        XCTAssertEqual(words.count, 2)
        XCTAssertEqual(Set(words[0].keys), ["start_ns", "end_ns", "text"])
        XCTAssertEqual(words.map { $0["text"] as? String }, ["Hello", "world"])
        XCTAssertEqual(words.map { $0["start_ns"] as? Int64 }, [100_000_000, 700_000_000])
        XCTAssertEqual(try Transcript.decode(Data(contentsOf: out)).words.count, 2)
        let recognized = await fake.recognized
        XCTAssertEqual(recognized, ["speech-mic-16000.wav"])
    }

    func testBeforeMacOS26EverythingIsUnsupported() async throws {
        let unsupported = SpeechCommands.Outcome(
            status: 1, line: ["ok": false, "code": "unsupported", "message": "Captions need macOS 26 or later"])
        let out = dir.appendingPathComponent("t.json")
        let t = await run(["transcribe", "--wav", try wav().path, "--locale", "en-US", "--out", out.path], nil)
        XCTAssertEqual(t, unsupported)
        XCTAssertFalse(FileManager.default.fileExists(atPath: out.path))
        let l = await run(["locales"], nil)
        XCTAssertEqual(l, unsupported)
    }

    func testAMissingModelIsReportedAndNeverDownloaded() async throws {
        let fake = FakeRecognizer(installed: [])
        let out = dir.appendingPathComponent("t.json")
        let r = await run(["transcribe", "--wav", try wav().path, "--locale", "en-US", "--out", out.path], fake)
        XCTAssertEqual(r.status, 1)
        XCTAssertEqual(r.line["code"], "model_not_installed")
        let downloads = await fake.downloads
        let recognized = await fake.recognized
        XCTAssertEqual(downloads, 0)
        XCTAssertEqual(recognized, [])
        XCTAssertFalse(FileManager.default.fileExists(atPath: out.path))
    }

    func testFailures() async throws {
        let fake = FakeRecognizer(installed: ["en-US"])
        let out = dir.appendingPathComponent("t.json").path
        let good = try wav().path

        var r = await run(["transcribe", "--wav", good, "--locale", "xx-XX", "--out", out], fake)
        XCTAssertEqual(r.line["code"], "unsupported_locale")
        r = await run(["transcribe", "--wav", try wav(rate: 44_100).path, "--locale", "en-US", "--out", out], fake)
        XCTAssertEqual(r.line["code"], "bad_wav")
        r = await run(["transcribe", "--wav", dir.appendingPathComponent("nope.wav").path, "--locale", "en-US", "--out", out], fake)
        XCTAssertEqual(r.line["code"], "bad_wav")
        r = await run(["transcribe", "--wav", good, "--locale", "en-US", "--out", dir.appendingPathComponent("no/such/dir/t.json").path], fake)
        XCTAssertEqual(r.line["code"], "io")
        XCTAssertEqual(r.status, 1)

        r = await run(["transcribe", "--wav", good, "--locale", "en-US"], fake)
        XCTAssertEqual(r.line["code"], "bad_request")
        XCTAssertEqual(r.status, 2)
        r = await run(["transcribe", "--wav", good, "--bogus"], fake)
        XCTAssertEqual(r.status, 2)
        r = await run(["locales", "--extra"], fake)
        XCTAssertEqual(r.status, 2)
        XCTAssertFalse(FileManager.default.fileExists(atPath: out))
    }

    func testDownloadInstallsTheModelOnlyWhenAskedAndReportsProgress() async throws {
        let fake = FakeRecognizer(installed: [])
        let lines = Lines()
        let r = await SpeechCommands.run(
            "download", arguments: ["--locale", "en_US"], transcriber: Transcriber(recognizer: fake), progress: { lines.add($0) })
        XCTAssertEqual(r, .init(status: 0, line: ["ok": true, "locale": "en-US", "installed": true]))
        XCTAssertEqual(lines.all, [["progress": .double(0.5)], ["progress": .double(1)]])
        var downloads = await fake.downloads
        XCTAssertEqual(downloads, 1)
        let out = dir.appendingPathComponent("t.json")
        let t = await run(["transcribe", "--wav", try wav().path, "--locale", "en-US", "--out", out.path], fake)
        XCTAssertEqual(t.status, 0, "the downloaded model is used")

        let again = await run(["download", "--locale", "en-US"], fake)
        XCTAssertEqual(again.line["ok"], true)
        downloads = await fake.downloads
        XCTAssertEqual(downloads, 1, "an installed model is not fetched again")
    }

    func testDownloadFailures() async {
        let fake = FakeRecognizer(installed: [])
        var r = await run(["download", "--locale", "xx-XX"], fake)
        XCTAssertEqual(r.line["code"], "unsupported_locale")
        XCTAssertEqual(r.status, 1)
        r = await run(["download"], fake)
        XCTAssertEqual(r.line["code"], "bad_request")
        XCTAssertEqual(r.status, 2)
        r = await run(["download", "--locale", "en-US", "--wav", "x"], fake)
        XCTAssertEqual(r.status, 2)
        r = await run(["download", "--locale", "en-US"], nil)
        XCTAssertEqual(r.line["code"], "unsupported")
        let downloads = await fake.downloads
        XCTAssertEqual(downloads, 0)
    }

    func testLocalesListsSupportedLanguagesWithInstalledFlags() async {
        let r = await run(["locales"], FakeRecognizer(installed: ["fr-FR"]))
        XCTAssertEqual(
            r,
            .init(
                status: 0,
                line: [
                    "ok": true,
                    "locales": [
                        ["id": "de-DE", "installed": false], ["id": "en-US", "installed": false], ["id": "fr-FR", "installed": true],
                    ],
                ]))
    }
}

/// Progress lines a command printed, in order.
final class Lines: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [JSONValue] = []

    func add(_ v: JSONValue) { lock.withLock { lines.append(v) } }
    var all: [JSONValue] { lock.withLock { lines } }
}
