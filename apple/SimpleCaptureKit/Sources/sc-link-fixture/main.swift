#if os(macOS)
import Foundation
import SCLink
import SCLinkProtocol

let usage = """
    usage: sc-link-fixture --serve DIR --port 0 --key HEX [--pair-secret HEX] [--max-chunk N]
                           [--exports EXPORTS]

    Serves every *.sc folder in DIR over the device link on 127.0.0.1 only, without Bonjour,
    and prints port=N once listening. With --pair-secret it runs in pairing mode and hands out
    --key in pair_ok. With --exports it also serves the videos in EXPORTS and accepts pushes
    (ADR-074): pushed projects land in DIR, pushed exports in EXPORTS, staged in
    DIR/.sc-link-staging. Runs until killed.

    """

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("sc-link-fixture: \(message)\n\n\(usage)".utf8))
    exit(2)
}

var dir: String?
var port: UInt16 = 0
var key: Data?
var pairSecret: Data?
var maxChunk = FrameLimits.defaultMaxChunk
var exportsDir: String?
var args = CommandLine.arguments.dropFirst()
while let arg = args.popFirst() {
    switch arg {
    case "--serve": dir = args.popFirst()
    case "--port":
        guard let p = args.popFirst().flatMap({ UInt16($0) }) else { fail("bad --port") }
        port = p
    case "--key":
        guard let k = args.popFirst().flatMap(Hex.decode), k.count == LinkConstants.keyLength else { fail("--key needs 64 hex digits") }
        key = k
    case "--pair-secret":
        guard let s = args.popFirst().flatMap(Hex.decode), s.count == LinkConstants.keyLength else {
            fail("--pair-secret needs 64 hex digits")
        }
        pairSecret = s
    case "--max-chunk":
        guard let n = args.popFirst().flatMap({ Int($0) }), n > 0, n <= 16 << 20 else { fail("bad --max-chunk") }
        maxChunk = n
    case "--exports": exportsDir = args.popFirst()
    case "-h", "--help":
        print(usage, terminator: "")
        exit(0)
    default: fail("unknown argument \(arg)")
    }
}
guard let dir, let key else { fail("--serve and --key are required") }
var isDir: ObjCBool = false
guard FileManager.default.fileExists(atPath: dir, isDirectory: &isDir), isDir.boolValue else { fail("\(dir) is not a folder") }

let device = DeviceInfo(
    deviceID: "f1c7a5e00000400080000000000000a1", deviceName: "sc-link-fixture", model: "fixture", app: "sc-link-fixture 1")
let root = URL(fileURLWithPath: dir)
let exportsURL = exportsDir.map { URL(fileURLWithPath: $0) }
let server = LinkServer(
    provider: DirectoryProjectProvider(root: root), exports: exportsURL.map { DirectoryExportProvider(folder: $0) },
    receiver: exportsURL.map { DirectoryLinkReceiver(projects: root, exports: $0) },
    stagingRoot: root.appendingPathComponent(".sc-link-staging"), device: device,
    configuration: .init(
        mode: pairSecret.map { .pairing(secret: $0) } ?? .normal, linkKey: key, port: port, advertise: false, loopbackOnly: true,
        maxChunk: maxChunk))
do {
    let bound = try await server.start()
    print("port=\(bound)")
    fflush(stdout)
} catch {
    FileHandle.standardError.write(Data("sc-link-fixture: cannot listen: \(error)\n".utf8))
    exit(1)
}
for await event in server.events {
    FileHandle.standardError.write(Data("sc-link-fixture: \(event)\n".utf8))
}
#endif
