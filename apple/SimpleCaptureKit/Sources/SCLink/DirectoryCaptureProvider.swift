import CoreGraphics
import Foundation
import ImageIO
import SCLinkProtocol

/// A canned phone in "Record for this Mac" (ADR-086), for tests and `sc-link-fixture --capture`:
/// it records nothing, and at `cap_stop` copies a template capture folder (`tracks/…` and a
/// `capture.json`) to `<root>/<session>/`, with `capture.json`'s `session`, `mac_device_id`,
/// `start_mac_ns`, `stop_mac_ns`, `pauses_mac`, `ended` and `device` set from what the Mac sent.
/// It follows the rules the iPhone app's `MacCaptureSession` must: the session belongs to the
/// device that armed it (the same device may arm again or take it over), a pause or resume at an
/// instant it already has changes nothing, a stop or cancel of a capture already stopped answers
/// as before, and arming needs 2 GB free with a camera and 500 MB without. With `preview` on
/// (the default) it answers `cap_preview` (ADR-088) with a 320×180 JPEG of one colour that
/// changes with each frame, mirrored for the front camera, while it offers a camera and is ready.
public actor DirectoryCaptureProvider: CaptureProvider {
    public static let minFreeWithCamera: Int64 = 2_000_000_000
    public static let minFreeMicOnly: Int64 = 500_000_000

    public let template: URL
    public let root: URL
    private let device: DeviceInfo
    private let offerMic: Bool
    private let offerCamera: CaptureLens?
    private var freeBytes: Int64
    private var ready = true
    public nonisolated let offersPreview: Bool
    private var previewSeq: Int64 = 0

    private struct Current {
        var session: String
        var owner: String
        var mic: Bool
        var camera: CaptureLens?
        var macProjectID: String?
        var title: String?
        var startMacNs: Int64?
        var startedAt: Int64?
        var pauses: [(Int64, Int64?)] = []
        var sync: CapSyncRequest?
    }

    private var state: CaptureState = .waiting
    private var current: Current?
    private var finished: [String: (result: CaptureStopResult, macProjectID: String?)] = [:]
    private var merged: Set<String> = []
    /// Every request, as `t session…`, for tests.
    public private(set) var log: [String] = []

    public init(
        template: URL, root: URL, device: DeviceInfo, mic: Bool = true, camera: CaptureLens? = .front, freeBytes: Int64 = 64_000_000_000,
        preview: Bool = true
    ) {
        offersPreview = preview
        self.template = template
        self.root = root
        self.device = device
        offerMic = mic
        offerCamera = camera
        self.freeBytes = freeBytes
    }

    /// Leaves or enters "Record for this Mac": `cap_hello` answers `not_ready` while left.
    public func setReady(_ on: Bool) { ready = on }

    public func setFreeBytes(_ n: Int64) { freeBytes = n }

    /// The last fit `cap_sync` handed over.
    public func lastSync() -> CapSyncRequest? { current?.sync }

    /// The Mac said `done` for this capture.
    public func markMerged(session: String) { merged.insert(session) }

    /// The capture folder of a finished session, or nil.
    public func folder(session: String) -> URL? {
        guard finished[session] != nil else { return nil }
        return root.appendingPathComponent(session)
    }

    // MARK: - CaptureProvider

    public func hello(from peer: ConnectedPeer) async throws -> CaptureOffer {
        log.append("cap_hello")
        guard ready else { throw CaptureError(.notReady, "the phone is not in Record for this Mac") }
        if state == .waiting { state = .connected }
        return CaptureOffer(mic: offerMic, camera: offerCamera, state: state, session: current?.session, freeBytes: freeBytes)
    }

    public func arm(_ r: CapArmRequest, from peer: ConnectedPeer) async throws -> [CaptureTrackInfo] {
        log.append("cap_arm \(r.session)")
        guard ready else { throw CaptureError(.notReady, "the phone is not in Record for this Mac") }
        let owner = peer.deviceID ?? ""
        if let c = current, [.armed, .recording, .paused].contains(state) {
            guard c.owner == owner else { throw CaptureError(.busy, "another Mac is recording with this phone") }
            if c.session == r.session { return try tracks(mic: c.mic, camera: c.camera) }
            guard state == .armed else { throw CaptureError(.changed, "the phone is recording another session") }
        }
        guard r.mic || r.camera != nil else { throw CaptureError(.badRequest, "neither the microphone nor the camera was asked for") }
        guard r.camera == nil || offerCamera != nil else { throw CaptureError(.notReady, "the phone does not offer its camera") }
        guard r.mic == false || offerMic else { throw CaptureError(.notReady, "the phone does not offer its microphone") }
        let need = r.camera == nil ? Self.minFreeMicOnly : Self.minFreeWithCamera
        guard freeBytes >= need else { throw CaptureError(.noSpace, "not enough free space on the phone") }
        let out = try tracks(mic: r.mic, camera: r.camera)
        current = Current(session: r.session, owner: owner, mic: r.mic, camera: r.camera, macProjectID: r.macProjectID, title: r.title)
        state = .armed
        return out
    }

    public func sync(_ r: CapSyncRequest, from peer: ConnectedPeer) async throws -> CaptureState {
        log.append("cap_sync \(r.session)")
        if finished[r.session] != nil { return .finished }
        try own(r.session, peer)
        current?.sync = r
        return state
    }

    public func start(_ r: CapStartRequest, from peer: ConnectedPeer) async throws -> CaptureState {
        log.append("cap_start \(r.session) \(r.startMacNs)")
        if finished[r.session] != nil { return .finished }
        try own(r.session, peer)
        if let s = current?.startMacNs {
            guard s == r.startMacNs else { throw CaptureError(.changed, "the capture started at another time") }
            return state
        }
        current?.startMacNs = r.startMacNs
        current?.startedAt = HostClock.nowNs()
        state = .recording
        return state
    }

    public func pause(_ r: CapPauseRequest, from peer: ConnectedPeer) async throws -> CaptureState {
        log.append("cap_pause \(r.session) \(r.atMacNs)")
        if finished[r.session] != nil { return .finished }
        try own(r.session, peer)
        guard let c = current, c.startMacNs != nil else { throw CaptureError(.changed, "the capture has not started") }
        if c.pauses.contains(where: { $0.0 == r.atMacNs }) || state == .paused { return state }
        current?.pauses.append((r.atMacNs, nil))
        state = .paused
        return state
    }

    public func resume(_ r: CapResumeRequest, from peer: ConnectedPeer) async throws -> CaptureState {
        log.append("cap_resume \(r.session) \(r.atMacNs)")
        if finished[r.session] != nil { return .finished }
        try own(r.session, peer)
        guard let c = current, c.startMacNs != nil else { throw CaptureError(.changed, "the capture has not started") }
        if c.pauses.contains(where: { $0.1 == r.atMacNs }) || state != .paused { return state }
        current?.pauses[c.pauses.count - 1].1 = r.atMacNs
        state = .recording
        return state
    }

    public func stop(_ r: CapStopRequest, from peer: ConnectedPeer) async throws -> CaptureStopResult {
        log.append("cap_stop \(r.session) \(r.atMacNs)")
        if let done = finished[r.session] { return done.result }
        try own(r.session, peer)
        guard let c = current, let start = c.startMacNs else { throw CaptureError(.changed, "the capture has not started") }
        state = .finishing
        let pauses = c.pauses.map { [$0.0, $0.1 ?? r.atMacNs] }
        let result: CaptureStopResult
        do {
            result = try write(c, start: start, stop: r.atMacNs, pauses: pauses)
        } catch {
            state = .failed
            throw CaptureError(.io, "cannot write the capture: \(error)")
        }
        finished[r.session] = (result, c.macProjectID)
        current = nil
        state = .finished
        return result
    }

    public func cancel(_ r: CapCancelRequest, from peer: ConnectedPeer) async throws -> CaptureState {
        log.append("cap_cancel \(r.session)")
        if finished[r.session] != nil {
            try? FileManager.default.removeItem(at: root.appendingPathComponent(r.session))
            finished[r.session] = nil
            return state
        }
        guard let c = current, c.session == r.session else { return state }
        guard c.owner == (peer.deviceID ?? "") else { throw CaptureError(.busy, "another Mac owns this session") }
        current = nil
        state = ready ? .connected : .idle
        return state
    }

    public func status(from peer: ConnectedPeer) async throws -> CaptureStatusResult {
        log.append("cap_status")
        var elapsed: Int64 = 0
        if let at = current?.startedAt { elapsed = max(0, HostClock.nowNs() - at) }
        return CaptureStatusResult(state: state, session: current?.session, elapsedNs: elapsed, freeBytes: freeBytes)
    }

    public func list(from peer: ConnectedPeer) async throws -> [CaptureSummary] {
        log.append("cap_list")
        var out: [CaptureSummary] = []
        if let c = current {
            out.append(
                CaptureSummary(
                    session: c.session, project: CaptureSessionID.project(c.session), macProjectID: c.macProjectID, state: state, bytes: 0,
                    merged: false))
        }
        for (session, f) in finished.sorted(by: { $0.key < $1.key }) {
            out.append(
                CaptureSummary(
                    session: session, project: f.result.project, macProjectID: f.macProjectID, state: .finished, bytes: f.result.totalBytes,
                    merged: merged.contains(session)))
        }
        return out
    }

    /// `cap_preview`: a new frame on every request, so `seq` grows by one each time.
    public func preview(sinceSeq: Int64?, from peer: ConnectedPeer) async throws -> CapturePreviewFrame {
        log.append("cap_preview")
        guard ready, offerCamera != nil else { throw CaptureError(.notReady, "the phone has no camera picture") }
        previewSeq += 1
        let (w, h) = (320, 180)
        guard let jpeg = Self.jpeg(width: w, height: h, seq: previewSeq) else { throw CaptureError(.internal, "cannot encode the preview") }
        return CapturePreviewFrame(seq: previewSeq, jpeg: jpeg, width: w, height: h, mirrored: offerCamera == .front)
    }

    /// A one-colour JPEG whose colour follows `seq`.
    static func jpeg(width: Int, height: Int, seq: Int64) -> Data? {
        guard
            let ctx = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
        else { return nil }
        let g = CGFloat(seq % 8) / 7
        ctx.setFillColor(CGColor(red: 0.8, green: g, blue: 0.2, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        guard let image = ctx.makeImage() else { return nil }
        let out = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(out, "public.jpeg" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.7] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { return nil }
        return out as Data
    }

    // MARK: - Internals

    private func own(_ session: String, _ peer: ConnectedPeer) throws {
        guard let c = current, c.session == session else { throw CaptureError(.notReady, "no such session") }
        guard c.owner == (peer.deviceID ?? "") else { throw CaptureError(.busy, "another Mac owns this session") }
    }

    private func templateManifest() throws -> [String: Any] {
        let data = try Data(contentsOf: template.appendingPathComponent("capture.json"))
        guard let json = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw CaptureError(.io, "the template capture.json is not an object")
        }
        return json
    }

    private static func wanted(_ track: [String: Any], camera: CaptureLens?) -> Bool {
        let kind = track["kind"] as? String
        return kind == "mic" || (kind == "camera" && camera != nil)
    }

    private func tracks(mic: Bool, camera: CaptureLens?) throws -> [CaptureTrackInfo] {
        let json: [String: Any]
        do { json = try templateManifest() } catch { throw CaptureError(.io, "no template capture: \(error)") }
        let list = (json["tracks"] as? [[String: Any]] ?? []).filter { Self.wanted($0, camera: camera) }
        return list.map { t in
            let video = t["video"] as? [String: Any]
            let audio = t["audio"] as? [String: Any]
            return CaptureTrackInfo(
                kind: t["kind"] as? String ?? "", codec: t["codec"] as? String ?? "", sampleRate: audio?["sample_rate"] as? Int,
                width: video?["width"] as? Int, height: video?["height"] as? Int, fps: video?["fps"] as? Int)
        }
    }

    private func write(_ c: Current, start: Int64, stop: Int64, pauses: [[Int64]]) throws -> CaptureStopResult {
        let fm = FileManager.default
        let dest = root.appendingPathComponent(c.session)
        try? fm.removeItem(at: dest)
        try fm.createDirectory(at: dest, withIntermediateDirectories: true)
        var json = try templateManifest()
        let tracks = (json["tracks"] as? [[String: Any]] ?? []).filter { Self.wanted($0, camera: c.camera) }
        var total: Int64 = 0
        for t in tracks {
            guard let file = t["file"] as? String, LinkPath.isValid(file) else { throw CaptureError(.io, "bad track file") }
            let to = dest.appendingPathComponent(file)
            try fm.createDirectory(at: to.deletingLastPathComponent(), withIntermediateDirectories: true)
            try fm.copyItem(at: template.appendingPathComponent(file), to: to)
            total += Int64((try fm.attributesOfItem(atPath: to.path)[.size] as? NSNumber)?.int64Value ?? 0)
        }
        json["tracks"] = tracks
        json["session"] = c.session
        json["mac_device_id"] = c.owner
        json["start_mac_ns"] = start
        json["stop_mac_ns"] = stop
        json["pauses_mac"] = pauses
        json["ended"] = CaptureEnded.stopped
        json["device"] = ["name": device.deviceName, "model": device.model, "id": device.deviceID]
        let data = try JSONSerialization.data(withJSONObject: json, options: [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes])
        try data.write(to: dest.appendingPathComponent("capture.json"))
        total += Int64(data.count)
        return CaptureStopResult(project: CaptureSessionID.project(c.session), totalBytes: total, ended: CaptureEnded.stopped)
    }

    // MARK: - Serving the finished folders

    fileprivate func files(session: String) throws -> [FileEntry] {
        guard let dir = folder(session: session) else { throw ProviderError.notReady }
        let base = dir.standardizedFileURL.resolvingSymlinksInPath().path
        guard let walker = FileManager.default.enumerator(at: URL(fileURLWithPath: base), includingPropertiesForKeys: [.isRegularFileKey])
        else { throw ProviderError.io("cannot read \(session)") }
        var out: [FileEntry] = []
        for case let url as URL in walker {
            guard (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true else { continue }
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(base + "/") else { continue }
            let rel = String(full.dropFirst(base.count + 1))
            guard LinkPath.isSent(rel), LinkPath.isValid(rel) else { continue }
            let size = (try FileManager.default.attributesOfItem(atPath: full)[.size] as? NSNumber)?.int64Value ?? 0
            do {
                out.append(FileEntry(path: rel, bytes: size, sha256: try FileHash.sha256(of: url)))
            } catch {
                throw ProviderError.io("cannot hash \(rel)")
            }
        }
        return LinkPath.transferOrder(out)
    }
}

/// Serves `base`'s projects, plus each finished capture of `captures` as project `cap-<session>`
/// (pulled with `manifest`, `get` and `done`, never listed). `done` marks the capture merged.
public struct CaptureFolderProjects: ProjectProvider {
    public let base: any ProjectProvider
    public let captures: DirectoryCaptureProvider

    public init(base: any ProjectProvider, captures: DirectoryCaptureProvider) {
        self.base = base
        self.captures = captures
    }

    public func projects() async throws -> [ProjectSummary] {
        try await base.projects()
    }

    public func files(of project: String) async throws -> [FileEntry] {
        guard let s = CaptureSessionID.session(ofProject: project) else { return try await base.files(of: project) }
        return try await captures.files(session: s)
    }

    public func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader {
        guard let s = CaptureSessionID.session(ofProject: project) else {
            return try await base.openFile(project: project, path: path, offset: offset)
        }
        guard let dir = await captures.folder(session: s), LinkPath.isValid(path), LinkPath.isSent(path) else {
            throw ProviderError.notFound
        }
        do {
            return try FileHandleReader(url: dir.appendingPathComponent(path), offset: offset)
        } catch {
            throw ProviderError.notFound
        }
    }

    public func poster(of project: String) async throws -> Data? {
        guard CaptureSessionID.session(ofProject: project) == nil else { return nil }
        return try await base.poster(of: project)
    }

    public func markDone(project: String, rev: String) async throws {
        guard let s = CaptureSessionID.session(ofProject: project) else { return try await base.markDone(project: project, rev: rev) }
        guard await captures.folder(session: s) != nil else { throw ProviderError.notFound }
        await captures.markMerged(session: s)
    }
}
