#if os(macOS)
import Foundation
import SCLink
import SCLinkProtocol
import SCSpeech

// Spike only (docs/IOS_PLAN.md D3.1, branch spike/companion, never merged).

let usage = """
    usage: sc-companion <command>

      probe-link --endpoint H:P [--key HEX] [--hold]
          TLS-PSK hello, ping and list against a link server at H:P (key from --key or
          SC_LINK_KEY), then prints ok. --hold keeps the link open until stdin closes.
      probe-link
          Browses _simplecapture._tcp (Bonjour) and prints state and service lines until stdin
          closes. Never run by tests: it can show the Local Network prompt.
      probe-speech --wav F [--locale L] [--download]
          Transcribes a 16 kHz mono 16-bit WAV with SpeechAnalyzer and prints word timings.
          Downloads the speech model from Apple only with --download (owner step, gate D3).

    """

func fail(_ message: String, code: Int32 = 2) -> Never {
    FileHandle.standardError.write(Data("sc-companion: \(message)\n".utf8))
    exit(code)
}

func say(_ line: String) {
    print(line)
    fflush(stdout)
}

/// Exits as soon as stdin reaches end of file (P6: within one second of stdin closing).
func exitWhenStdinCloses() {
    let t = Thread {
        while true {
            let d = FileHandle.standardInput.availableData
            if d.isEmpty { exit(0) }
        }
    }
    t.start()
}

func probeLink(_ args: inout ArraySlice<String>) async {
    var endpointText: String?
    var keyText = ProcessInfo.processInfo.environment["SC_LINK_KEY"]
    var hold = false
    while let a = args.popFirst() {
        switch a {
        case "--endpoint": endpointText = args.popFirst()
        case "--key": keyText = args.popFirst()
        case "--hold": hold = true
        default: fail("unknown argument \(a)\n\n\(usage)")
        }
    }
    guard let endpointText else {
        exitWhenStdinCloses()
        let browser = LinkBrowser(
            onState: { state in
                switch state {
                case .ready: say("state ready")
                case .denied: say("state denied")
                case .failed(let e): say("state failed \(e)")
                }
            },
            onServices: { services in
                for s in services {
                    say("found \(s.name) id=\(s.id ?? "-") pair=\(s.pairing ? 1 : 0) v=\(s.version ?? "-")")
                }
                if services.isEmpty { say("found nothing") }
            })
        browser.start()
        while true { try? await Task.sleep(for: .seconds(3600)) }
    }
    guard let endpoint = LinkEndpoint.parse(endpointText) else { fail("bad --endpoint \(endpointText)") }
    guard let key = keyText.flatMap(Hex.decode), key.count == LinkConstants.keyLength else {
        fail("--key or SC_LINK_KEY needs 64 hex digits")
    }
    do {
        let client = try await LinkClient.connect(to: endpoint, key: key, options: .init(app: "sc-companion probe"))
        try await client.ping()
        let projects = try await client.list()
        FileHandle.standardError.write(Data("sc-companion: \(projects.count) projects at \(endpointText)\n".utf8))
        say("ok")
        if hold {
            exitWhenStdinCloses()
            while true { try? await Task.sleep(for: .seconds(3600)) }
        }
        await client.close()
        exit(0)
    } catch {
        say("fail \(error)")
        exit(1)
    }
}

func probeSpeech(_ args: inout ArraySlice<String>) async {
    var wav: String?
    var localeID = "en-US"
    var download = false
    while let a = args.popFirst() {
        switch a {
        case "--wav": wav = args.popFirst()
        case "--locale": localeID = args.popFirst() ?? localeID
        case "--download": download = true
        default: fail("unknown argument \(a)\n\n\(usage)")
        }
    }
    guard let wav else { fail("--wav is required") }
    guard let t = Transcriber.system() else {
        say("unsupported")
        exit(3)
    }
    let locale = Locale(identifier: localeID)
    var status = await t.status(locale: locale)
    if download, status != .installed {
        say("model \(Transcriber.id(locale)) \(status.rawValue); downloading from Apple")
        do {
            try await t.download(locale: locale) { f in say(String(format: "download %.0f%%", f * 100)) }
        } catch {
            say("download failed \(error)")
            exit(1)
        }
        status = await t.status(locale: locale)
    }
    say("model \(Transcriber.id(locale)) \(status.rawValue)")
    guard status == .installed else {
        say("model not installed; not downloading it (the owner approves the download)")
        exit(4)
    }
    do {
        let started = ContinuousClock.now
        let transcript = try await t.transcribe(wav: URL(fileURLWithPath: wav), locale: locale)
        for w in transcript.words {
            say(String(format: "%8.3f %8.3f  %@", Double(w.startNs) / 1e9, Double(w.endNs) / 1e9, w.text))
        }
        say(String(decoding: try transcript.encoded(), as: UTF8.self))
        say("words \(transcript.words.count) in \(ContinuousClock.now - started)")
    } catch {
        say("fail \(error)")
        exit(1)
    }
}

func run() async {
    var args = CommandLine.arguments.dropFirst()
    switch args.popFirst() {
    case "probe-link": await probeLink(&args)
    case "probe-speech": await probeSpeech(&args)
    case "-h", "--help":
        print(usage, terminator: "")
    default:
        FileHandle.standardError.write(Data(usage.utf8))
        exit(2)
    }
}

await run()
#endif
