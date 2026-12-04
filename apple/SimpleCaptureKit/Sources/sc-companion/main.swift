#if os(macOS)
import Foundation
import SCCompanion
import SCLink
import SCLinkProtocol
import SCSpeech

let usage = """
    usage: sc-companion <command>

    commands (docs/IOS_PLAN.md G.6):
      link --state-dir D --cache-dir C
          JSON lines on stdin and stdout; exits within a second of stdin closing.
          Test hooks: SC_LINK_ENDPOINT=HOST:PORT (no Bonjour) and SC_LINK_KEY=<64 hex digits>;
          SC_LINK_LOOPBACK=1 serves and listens for pairing on 127.0.0.1 without Bonjour (also on
          with SC_LINK_ENDPOINT); SC_LINK_SERVE_PORT=N picks the serving port.
      identity --state-dir D
          Prints {"ok":true,"device_id","device_name"}: this Mac as the link and Handoff name it
          (made once in D, like `link`). No network.
      transcribe --wav F --locale L --out J
          Writes {"v":1,"locale":L,"words":[{"start_ns","end_ns","text"}]} to J from a 16 kHz
          mono 16-bit WAV. Never downloads a speech model.
      locales
          The languages on-device recognition supports, and whether each model is installed.
      download --locale L
          Asks macOS to fetch and install the speech model for L from Apple (the Captions
          panel's "Download from Apple" button only); prints {"progress":F} lines first.
      Each ends with one JSON line, {"ok":true,...} or {"ok":false,"code","message"};
      "unsupported" before macOS 26.

    """

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("sc-companion: \(message)\n\n\(usage)".utf8))
    exit(2)
}

let output = NSLock()

func emitLine(_ v: JSONValue) {
    var line = v.line()
    line.append(0x0A)
    output.withLock { FileHandle.standardOutput.write(line) }
}

func logLine(_ s: String) {
    FileHandle.standardError.write(Data("sc-companion: \(s)\n".utf8))
}

/// stdin, one line at a time, ending when stdin closes.
func stdinLines() -> AsyncStream<Data> {
    AsyncStream { continuation in
        let t = Thread {
            var buffer = Data()
            while true {
                let chunk = FileHandle.standardInput.availableData
                if chunk.isEmpty { break }
                buffer.append(chunk)
                while let nl = buffer.firstIndex(of: 0x0A) {
                    continuation.yield(buffer[buffer.startIndex..<nl])
                    buffer.removeSubrange(buffer.startIndex...nl)
                }
            }
            continuation.finish()
        }
        t.start()
    }
}

func runLink(_ args: ArraySlice<String>) async -> Never {
    var args = args
    var stateDir: String?
    var cacheDir: String?
    while let a = args.popFirst() {
        switch a {
        case "--state-dir": stateDir = args.popFirst()
        case "--cache-dir": cacheDir = args.popFirst()
        default: fail("unknown argument \(a)")
        }
    }
    guard let stateDir, let cacheDir else { fail("link needs --state-dir and --cache-dir") }
    var config = LinkCompanion.Configuration(stateDir: URL(fileURLWithPath: stateDir), cacheDir: URL(fileURLWithPath: cacheDir))
    let env = ProcessInfo.processInfo.environment
    if let e = env["SC_LINK_ENDPOINT"], !e.isEmpty {
        guard let endpoint = LinkEndpoint.parse(e) else { fail("SC_LINK_ENDPOINT must be HOST:PORT") }
        config.endpoint = endpoint
    }
    if let k = env["SC_LINK_KEY"], !k.isEmpty {
        guard let key = Hex.decode(k), key.count == LinkConstants.keyLength else { fail("SC_LINK_KEY needs 64 hex digits") }
        config.endpointKey = key
    }
    if env["SC_LINK_LOOPBACK"] == "1" { config.loopback = true }
    if let p = env["SC_LINK_SERVE_PORT"], !p.isEmpty {
        guard let port = UInt16(p) else { fail("SC_LINK_SERVE_PORT must be a port number") }
        config.servePort = port
    }
    let identity = try? LocalDevice.info(stateDir: config.stateDir, name: LinkCompanion.defaultMacName(), app: config.app)
    let companion = LinkCompanion(
        configuration: config, transport: SystemLinkTransport(app: config.app, identity: identity), emit: emitLine, log: logLine)
    await companion.start()
    for await line in stdinLines() {
        await companion.handle(line: line)
    }
    let watchdog = Thread {
        Thread.sleep(forTimeInterval: 0.5)
        exit(0)
    }
    watchdog.start()
    await companion.shutdown()
    exit(0)
}

func runIdentity(_ args: ArraySlice<String>) -> Never {
    var args = args
    var stateDir: String?
    while let a = args.popFirst() {
        switch a {
        case "--state-dir": stateDir = args.popFirst()
        default: fail("unknown argument \(a)")
        }
    }
    guard let stateDir else { fail("identity needs --state-dir") }
    let line = LocalDevice.identityLine(stateDir: URL(fileURLWithPath: stateDir), name: LinkCompanion.defaultMacName())
    emitLine(line)
    exit(line["ok"]?.boolValue == true ? 0 : 1)
}

func run() async {
    var args = CommandLine.arguments.dropFirst()
    switch args.popFirst() {
    case "link": await runLink(args)
    case "identity": runIdentity(args)
    case let command? where command == "transcribe" || command == "locales" || command == "download":
        let outcome = await SpeechCommands.run(
            command, arguments: Array(args), transcriber: Transcriber.system(), progress: { emitLine($0) })
        emitLine(outcome.line)
        exit(outcome.status)
    case "-h", "--help": print(usage, terminator: "")
    default:
        FileHandle.standardError.write(Data(usage.utf8))
        exit(2)
    }
}

await run()
#endif
