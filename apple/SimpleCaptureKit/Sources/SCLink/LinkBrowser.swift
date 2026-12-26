import Foundation
import Network
import SCLinkProtocol

/// Finds phones advertising `_simplecapture._tcp` (G.5 discovery). The only type in the package
/// that uses Bonjour browsing; automated tests never create one (they connect by address).
public final class LinkBrowser: Sendable {
    public enum State: Equatable, Sendable {
        case ready
        /// Local Network access is off for this app.
        case denied
        case failed(String)
    }

    public struct Service: Hashable, Sendable {
        public let name: String
        /// TXT `id`: the first eight hex digits of the phone's `device_id`.
        public let id: String?
        /// TXT `pair=1`: the phone is waiting for a QR pairing.
        public let pairing: Bool
        /// TXT `v`.
        public let version: String?
        /// TXT `cap` (ADR-086): the phone is in "Record for this Mac" offering these roles.
        public let capture: CaptureRoles?
        public let endpoint: LinkEndpoint
    }

    private let browser: NWBrowser
    private let queue = DispatchQueue(label: "sclink.browser")

    public init(onState: @escaping @Sendable (State) -> Void, onServices: @escaping @Sendable ([Service]) -> Void) {
        let params = NWParameters()
        params.includePeerToPeer = true
        browser = NWBrowser(
            for: .bonjourWithTXTRecord(type: LinkConstants.serviceType, domain: LinkConstants.serviceDomain), using: params)
        browser.stateUpdateHandler = { state in
            switch state {
            case .ready: onState(.ready)
            case .failed(let e): onState(Self.isDenied(e) ? .denied : .failed("\(e)"))
            case .waiting(let e): if Self.isDenied(e) { onState(.denied) }
            default: break
            }
        }
        browser.browseResultsChangedHandler = { results, _ in
            onServices(results.compactMap(Self.service).sorted { $0.name < $1.name })
        }
    }

    public func start() {
        browser.start(queue: queue)
    }

    public func stop() {
        browser.cancel()
    }

    private static func isDenied(_ e: NWError) -> Bool {
        if case .dns(let code) = e { return code == DNSServiceErrorType(kDNSServiceErr_PolicyDenied) }
        return false
    }

    private static func service(_ r: NWBrowser.Result) -> Service? {
        guard case .service(let name, _, _, _) = r.endpoint else { return nil }
        var txt: [String: String] = [:]
        if case .bonjour(let record) = r.metadata { txt = record.dictionary }
        if let v = txt["v"], v != "\(LinkConstants.protocolVersion)" { return nil }
        return Service(
            name: name, id: txt["id"]?.lowercased(), pairing: txt["pair"] == "1", version: txt["v"],
            capture: CaptureRoles(txt: txt[CaptureRoles.txtKey]), endpoint: LinkEndpoint(r.endpoint))
    }
}
