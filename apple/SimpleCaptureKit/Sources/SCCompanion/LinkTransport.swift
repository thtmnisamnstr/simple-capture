import Foundation
import SCLink
import SCLinkProtocol

/// A device seen on the network (or the `SC_LINK_ENDPOINT` test address).
public struct DiscoveredService: Equatable, Sendable {
    public var name: String
    /// TXT `id`: the first eight hex digits of the device's `device_id`.
    public var id: String?
    /// TXT `pair=1`.
    public var pairing: Bool
    public var endpoint: LinkEndpoint
    /// TXT `cap` (ADR-086): the phone waits in "Record for this Mac" offering these roles.
    public var capture: CaptureRoles?

    public init(name: String, id: String?, pairing: Bool, endpoint: LinkEndpoint, capture: CaptureRoles? = nil) {
        self.name = name
        self.id = id
        self.pairing = pairing
        self.endpoint = endpoint
        self.capture = capture
    }
}

public enum BrowseUpdate: Equatable, Sendable {
    case state(LinkBrowser.State)
    case services([DiscoveredService])
}

public protocol BrowseHandle: Sendable {
    func stop()
}

/// One connection to a phone, opened with its link key.
public protocol LinkConnection: Sendable {
    var peer: HelloOK { get async }
    func list() async throws -> [ProjectSummary]
    /// Writes the phone's poster for `project` to `destination` (replacing it).
    func poster(project: String, rev: String?, sha256: String, to destination: URL) async throws
    func pull(project: String, into partDir: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> ManifestOK
    func done(project: String, rev: String) async throws
    /// The phone's exported videos (ADR-074).
    func exports() async throws -> [ExportSummary]
    /// Downloads an export into `folder`; returns the file written.
    func pullExport(id: String, to folder: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> URL
    /// Sends a project folder or an export file to the phone.
    func push(kind: PushKind, source: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> LandResult
    func close(reason: ByeReason?) async
    // Feature "capture" (ADR-086): this Mac records with a phone's camera or microphone.
    func syncPing() async throws -> SyncSample
    func capHello() async throws -> CapHelloOK
    func capArm(session: String, mic: Bool, camera: CaptureLens?, title: String?, macProjectID: String?) async throws -> [CaptureTrackInfo]
    func capSync(session: String, anchorMacNs: Int64, offsetNs: Int64, skewPpm: Double, rttNs: Int64) async throws -> CaptureState
    func capStart(session: String, startMacNs: Int64) async throws -> CaptureState
    func capPause(session: String, atMacNs: Int64) async throws -> CaptureState
    func capResume(session: String, atMacNs: Int64) async throws -> CaptureState
    func capStop(session: String, atMacNs: Int64) async throws -> CapStopOK
    func capCancel(session: String) async throws -> CaptureState
    func capStatus() async throws -> CapStatusOK
    func capList() async throws -> [CaptureSummary]
    /// Feature "capture_preview" (ADR-088): throws `remote(.unknownType, …)` without asking a
    /// phone that does not list it.
    func capPreview(sinceSeq: Int64?) async throws -> CapPreviewOK
}

/// A connection without the capture feature answers every capture request as an older phone
/// would.
extension LinkConnection {
    private var noCapture: LinkClientError { .remote(.unknownType, "this device does not record for a Mac") }
    public func syncPing() async throws -> SyncSample { throw noCapture }
    public func capHello() async throws -> CapHelloOK { throw noCapture }
    public func capArm(session: String, mic: Bool, camera: CaptureLens?, title: String?, macProjectID: String?) async throws
        -> [CaptureTrackInfo]
    { throw noCapture }
    public func capSync(session: String, anchorMacNs: Int64, offsetNs: Int64, skewPpm: Double, rttNs: Int64) async throws
        -> CaptureState
    { throw noCapture }
    public func capStart(session: String, startMacNs: Int64) async throws -> CaptureState { throw noCapture }
    public func capPause(session: String, atMacNs: Int64) async throws -> CaptureState { throw noCapture }
    public func capResume(session: String, atMacNs: Int64) async throws -> CaptureState { throw noCapture }
    public func capStop(session: String, atMacNs: Int64) async throws -> CapStopOK { throw noCapture }
    public func capCancel(session: String) async throws -> CaptureState { throw noCapture }
    public func capStatus() async throws -> CapStatusOK { throw noCapture }
    public func capList() async throws -> [CaptureSummary] { throw noCapture }
    public func capPreview(sinceSeq: Int64?) async throws -> CapPreviewOK { throw noCapture }
}

/// What the helper needs from the device link; tests swap in a fake.
public protocol LinkTransport: Sendable {
    /// Starts Bonjour browsing. Never called in `SC_LINK_ENDPOINT` mode.
    func browse(_ onUpdate: @escaping @Sendable (BrowseUpdate) -> Void) -> any BrowseHandle
    /// Connects with a device's link key or the pair's own key (ADR-091), as `Peer.credential` says.
    func connect(to endpoint: LinkEndpoint, credential: LinkCredential) async throws -> any LinkConnection
    /// G.5 pairing steps 3 and 4 with ADR-076's sealed keys, both ways when `ownKey` is given:
    /// `persist` runs before `pair_done` is sent.
    func pair(
        at endpoint: LinkEndpoint, code: PairingCode, ownIdentity: DeviceInfo?, ownKey: Data?, handshakeTimeout: Duration,
        persist: @escaping @Sendable (PairedPeer) async throws -> Void
    ) async throws -> PairedPeer
}

/// The real transport: `LinkBrowser` and `LinkClient`.
public struct SystemLinkTransport: LinkTransport {
    public let options: LinkClient.Options

    /// `identity` is sent in every `hello` (ADR-076).
    /// Pairs with pair keys where the other device has them (ADR-091).
    public init(app: String, identity: DeviceInfo? = nil) {
        options = LinkClient.Options(app: app, identity: identity, usesPairKeys: true)
    }

    private final class Browser: BrowseHandle {
        let browser: LinkBrowser
        init(_ b: LinkBrowser) { browser = b }
        func stop() { browser.stop() }
    }

    public func browse(_ onUpdate: @escaping @Sendable (BrowseUpdate) -> Void) -> any BrowseHandle {
        let b = LinkBrowser(
            onState: { onUpdate(.state($0)) },
            onServices: { services in
                onUpdate(
                    .services(
                        services.map {
                            DiscoveredService(name: $0.name, id: $0.id, pairing: $0.pairing, endpoint: $0.endpoint, capture: $0.capture)
                        }))
            })
        b.start()
        return Browser(b)
    }

    public func connect(to endpoint: LinkEndpoint, credential: LinkCredential) async throws -> any LinkConnection {
        ClientConnection(client: try await LinkClient.connect(to: endpoint, credential: credential, options: options))
    }

    public func pair(
        at endpoint: LinkEndpoint, code: PairingCode, ownIdentity: DeviceInfo?, ownKey: Data?, handshakeTimeout: Duration,
        persist: @escaping @Sendable (PairedPeer) async throws -> Void
    ) async throws -> PairedPeer {
        try await LinkClient.pair(
            at: endpoint, code: code, ownIdentity: ownIdentity ?? options.identity, ownKey: ownKey, options: options,
            handshakeTimeout: handshakeTimeout, persist: persist)
    }
}

struct ClientConnection: LinkConnection {
    let client: LinkClient

    var peer: HelloOK { get async { await client.peer } }

    func list() async throws -> [ProjectSummary] { try await client.list() }

    func poster(project: String, rev: String?, sha256: String, to destination: URL) async throws {
        try? FileManager.default.removeItem(at: destination)
        try await client.get(project: project, rev: rev ?? "", path: LinkConstants.posterPath, to: destination, expectedSHA256: sha256)
    }

    func pull(project: String, into partDir: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> ManifestOK {
        try await client.pull(project: project, into: partDir, progress: progress)
    }

    func done(project: String, rev: String) async throws { try await client.done(project: project, rev: rev) }

    func exports() async throws -> [ExportSummary] { try await client.exports() }

    func pullExport(id: String, to folder: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> URL {
        try await client.pullExport(id: id, to: folder, progress: progress)
    }

    func push(kind: PushKind, source: URL, progress: @escaping @Sendable (PullProgress) -> Void) async throws -> LandResult {
        try await client.push(kind: kind, source: source, progress: progress)
    }

    func close(reason: ByeReason?) async { await client.close(reason: reason) }

    func syncPing() async throws -> SyncSample { try await client.syncPing() }
    func capHello() async throws -> CapHelloOK { try await client.capHello() }
    func capArm(session: String, mic: Bool, camera: CaptureLens?, title: String?, macProjectID: String?) async throws
        -> [CaptureTrackInfo]
    {
        try await client.capArm(session: session, mic: mic, camera: camera, title: title, macProjectID: macProjectID)
    }
    func capSync(session: String, anchorMacNs: Int64, offsetNs: Int64, skewPpm: Double, rttNs: Int64) async throws -> CaptureState {
        try await client.capSync(session: session, anchorMacNs: anchorMacNs, offsetNs: offsetNs, skewPpm: skewPpm, rttNs: rttNs)
    }
    func capStart(session: String, startMacNs: Int64) async throws -> CaptureState {
        try await client.capStart(session: session, startMacNs: startMacNs)
    }
    func capPause(session: String, atMacNs: Int64) async throws -> CaptureState { try await client.capPause(session: session, atMacNs: atMacNs) }
    func capResume(session: String, atMacNs: Int64) async throws -> CaptureState {
        try await client.capResume(session: session, atMacNs: atMacNs)
    }
    func capStop(session: String, atMacNs: Int64) async throws -> CapStopOK { try await client.capStop(session: session, atMacNs: atMacNs) }
    func capCancel(session: String) async throws -> CaptureState { try await client.capCancel(session: session) }
    func capStatus() async throws -> CapStatusOK { try await client.capStatus() }
    func capList() async throws -> [CaptureSummary] { try await client.capList() }
    func capPreview(sinceSeq: Int64?) async throws -> CapPreviewOK { try await client.capPreview(sinceSeq: sinceSeq) }
}
