import Foundation
import SCSpeech

/// The one-shot speech commands of docs/IOS_PLAN.md G.6, `sc-companion transcribe --wav F
/// --locale L --out J` and `sc-companion locales`, and `sc-companion download --locale L`
/// (ADR-079, the Captions panel's "Download from Apple" button). Each ends with one JSON line:
/// `{"ok":true,...}` (exit 0) or `{"ok":false,"code","message"}` (exit 1, or 2 for bad
/// arguments); `download` prints `{"progress":F}` lines before it. A nil transcriber (before
/// macOS 26) answers `unsupported`.
public enum SpeechCommands {
    public struct Outcome: Equatable, Sendable {
        public var status: Int32
        public var line: JSONValue
    }

    public static func run(
        _ command: String, arguments: [String], transcriber: Transcriber?, progress: (@Sendable (JSONValue) -> Void)? = nil
    ) async -> Outcome {
        switch command {
        case "transcribe": return await transcribe(arguments, transcriber: transcriber)
        case "locales": return await locales(arguments, transcriber: transcriber)
        case "download": return await download(arguments, transcriber: transcriber, progress: progress)
        default: return failure("bad_request", "unknown command \(command)", status: 2)
        }
    }

    static func failure(_ code: String, _ message: String, status: Int32 = 1) -> Outcome {
        Outcome(status: status, line: ["ok": false, "code": .string(code), "message": .string(message)])
    }

    static let unsupported = failure("unsupported", "Captions need macOS 26 or later")

    static func transcribe(_ arguments: [String], transcriber: Transcriber?) async -> Outcome {
        var wav: String?
        var locale: String?
        var out: String?
        var args = arguments[...]
        while let a = args.popFirst() {
            switch a {
            case "--wav": wav = args.popFirst()
            case "--locale": locale = args.popFirst()
            case "--out": out = args.popFirst()
            default: return failure("bad_request", "unknown argument \(a)", status: 2)
            }
        }
        guard let wav, let locale, let out, !wav.isEmpty, !locale.isEmpty, !out.isEmpty else {
            return failure("bad_request", "transcribe needs --wav, --locale and --out", status: 2)
        }
        guard let transcriber else { return unsupported }
        let transcript: Transcript
        do {
            transcript = try await transcriber.transcribe(wav: URL(fileURLWithPath: wav), locale: Locale(identifier: locale))
        } catch let e as TranscriberError {
            return failure(e)
        } catch {
            return failure("recognition", "\(error)")
        }
        do {
            try transcript.encoded().write(to: URL(fileURLWithPath: out), options: .atomic)
        } catch {
            return failure("io", "cannot write \(URL(fileURLWithPath: out).lastPathComponent)")
        }
        return Outcome(status: 0, line: ["ok": true, "locale": .string(transcript.locale), "words": .int(Int64(transcript.words.count))])
    }

    static func locales(_ arguments: [String], transcriber: Transcriber?) async -> Outcome {
        guard arguments.isEmpty else { return failure("bad_request", "locales takes no arguments", status: 2) }
        guard let transcriber else { return unsupported }
        let list = await transcriber.locales()
        return Outcome(
            status: 0,
            line: ["ok": true, "locales": .array(list.map { ["id": .string($0.id), "installed": .bool($0.installed)] })])
    }

    /// Asks the OS to fetch and install the speech model for one language from Apple. Only the
    /// user's explicit "Download from Apple" runs this; `transcribe` never does.
    static func download(_ arguments: [String], transcriber: Transcriber?, progress: (@Sendable (JSONValue) -> Void)?) async
        -> Outcome
    {
        var locale: String?
        var args = arguments[...]
        while let a = args.popFirst() {
            switch a {
            case "--locale": locale = args.popFirst()
            default: return failure("bad_request", "unknown argument \(a)", status: 2)
            }
        }
        guard let locale, !locale.isEmpty else {
            return failure("bad_request", "download needs --locale", status: 2)
        }
        guard let transcriber else { return unsupported }
        let l = Locale(identifier: locale)
        do {
            try await transcriber.download(locale: l) { fraction in
                progress?(["progress": .double(min(max(fraction, 0), 1))])
            }
        } catch let e as TranscriberError {
            return failure(e)
        } catch {
            return failure("download", "\(error)")
        }
        let installed = await transcriber.status(locale: l) == .installed
        return Outcome(status: 0, line: ["ok": true, "locale": .string(Transcriber.id(l)), "installed": .bool(installed)])
    }

    static func failure(_ e: TranscriberError) -> Outcome {
        switch e {
        case .unavailable: unsupported
        case .unsupportedLocale(let l): failure("unsupported_locale", "no speech model for \(l)")
        case .modelNotInstalled(let l): failure("model_not_installed", "the speech model for \(l) is not on this Mac")
        case .badWAV(let why): failure("bad_wav", why)
        case .unsupportedTranscriptVersion(let v): failure("internal", "transcript version \(v)")
        case .recognition(let why): failure("recognition", why)
        }
    }
}
