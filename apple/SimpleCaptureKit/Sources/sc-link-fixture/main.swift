#if os(macOS)
import Foundation
import SCLink
import SCLinkProtocol

let usage = """
    usage: sc-link-fixture --serve DIR --port 0 --key HEX [--pair-secret HEX] [--max-chunk N]

    Serves every *.sc folder in DIR over the device link on 127.0.0.1 only, without Bonjour,
    and prints port=N once listening. With --pair-secret it runs in pairing mode and hands out
    --key in pair_ok. Runs until killed.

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
let server = LinkServer(
    provider: DirectoryProjectProvider(root: URL(fileURLWithPath: dir)), device: device,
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
