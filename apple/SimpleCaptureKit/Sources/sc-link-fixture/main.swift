#if os(macOS)
import Foundation
import SCLink
import SCLinkProtocol

let usage = """
    usage: sc-link-fixture --serve DIR --port 0 --key HEX [--pair-secret HEX | --pair-code CODE]
                           [--max-chunk N] [--exports EXPORTS] [--capture TEMPLATE [--capture-roles m|c|mc]]

    Serves every *.sc folder in DIR over the device link on 127.0.0.1 only, without Bonjour,
    and prints port=N once listening. With --pair-secret (an SCPAIR1 secret) or --pair-code (a
    typed SCPAIR2 code, ADR-076) it runs in pairing mode and hands out --key in pair_ok. With --exports it also serves the videos in EXPORTS and accepts pushes
    (ADR-074): pushed projects land in DIR, pushed exports in EXPORTS, staged in
    DIR/.sc-link-staging. With --capture it is a phone in "Record for this Mac" (ADR-086,
    features capture and clock) offering --capture-roles (default mc, the camera being the
    front one): at cap_stop it copies TEMPLATE (tracks/... and capture.json) to
    DIR/.sc-captures/<session>/ with the session, Mac and times filled in, and serves it as
    project cap-<session>; with a camera it also answers cap_preview (ADR-088, feature
    capture_preview) with a small one-colour JPEG per request. Runs until killed.

    """

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("sc-link-fixture: \(message)\n\n\(usage)".utf8))
    exit(2)
}

var dir: String?
var port: UInt16 = 0
var key: Data?
var pairSecret: Data?
var pairCode: PairingCode?
var maxChunk = FrameLimits.defaultMaxChunk
var exportsDir: String?
var captureTemplate: String?
var captureRoles = CaptureRoles(mic: true, camera: true)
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
    case "--pair-code":
        guard let c = args.popFirst().flatMap({ try? PairingCode.parse($0) }) else { fail("bad --pair-code") }
        pairCode = c
    case "--max-chunk":
        guard let n = args.popFirst().flatMap({ Int($0) }), n > 0, n <= 16 << 20 else { fail("bad --max-chunk") }
        maxChunk = n
    case "--exports": exportsDir = args.popFirst()
    case "--capture": captureTemplate = args.popFirst()
    case "--capture-roles":
        guard let r = CaptureRoles(txt: args.popFirst()) else { fail("--capture-roles needs m, c or mc") }
        captureRoles = r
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
let captures = captureTemplate.map {
    DirectoryCaptureProvider(
        template: URL(fileURLWithPath: $0), root: root.appendingPathComponent(".sc-captures"), device: device, mic: captureRoles.mic,
        camera: captureRoles.camera ? .front : nil)
}
let projects: any ProjectProvider = captures.map { CaptureFolderProjects(base: DirectoryProjectProvider(root: root), captures: $0) }
    ?? DirectoryProjectProvider(root: root)
let server = LinkServer(
    provider: projects, exports: exportsURL.map { DirectoryExportProvider(folder: $0) },
    receiver: exportsURL.map { DirectoryLinkReceiver(projects: root, exports: $0) }, capture: captures,
    stagingRoot: root.appendingPathComponent(".sc-link-staging"), device: device,
    configuration: .init(
        mode: pairCode.map { .pairing(code: $0) } ?? pairSecret.map { .pairing(secret: $0) } ?? .normal, linkKey: key, port: port, advertise: false, loopbackOnly: true,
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
    // Never print a key.
    let text = if case .pairedBothWays(let p) = event { "pairedBothWays(\(p.deviceID))" } else { "\(event)" }
    FileHandle.standardError.write(Data("sc-link-fixture: \(text)\n".utf8))
}
#endif
