import Foundation
import ImageIO
import SCLinkProtocol

/// Serves every `*.sc` folder directly inside `root`: the fixture's provider, the Mac helper's
/// provider for its Library (ADR-076), and a reference for the phone app's own. A project is
/// listed with `rev` nil until its files are hashed, which goes on in the background; `cache`
/// keeps the hashes.
public actor DirectoryProjectProvider: ProjectProvider {
    public let root: URL
    public static let posterPath = "thumbs/poster.jpg"
    /// The Mac Library's poster; sent as a JPEG at most 480 px wide when there is no
    /// `posterPath`.
    public static let macPosterPath = "thumbs/poster-v1.png"

    private let cache: LinkHashCache
    private let listWait: Duration
    private var hashing: Task<Void, Never>?
    private var posters: [LinkHashCache.Key: Data] = [:]
    private var folders: [String: URL] = [:]

    /// A listing waits up to `listWait` for hashes it doesn't have, so a small Library is listed
    /// complete the first time.
    public init(root: URL, cache: LinkHashCache = LinkHashCache(url: nil), listWait: Duration = .seconds(2)) {
        self.root = root.standardizedFileURL
        self.cache = cache
        self.listWait = listWait
    }

    public func projects() async throws -> [ProjectSummary] {
        // One that can't be read, or is being moved away, must not hide the others.
        let found = projectFolders().compactMap { folder -> (folder: URL, meta: Meta, state: ProjectState, files: [ProjectFiles.Item])? in
            guard let meta = Self.readMeta(folder), let files = try? ProjectFiles.scan(folder) else { return nil }
            return (folder, meta, Self.state(folder, meta), files)
        }
        folders = Dictionary(found.map { ($0.meta.id, $0.folder) }, uniquingKeysWith: { first, _ in first })
        var revs = await revs(found.map { $0.state == .ready ? $0.files : nil })
        if zip(found, revs).contains(where: { $0.state == .ready && $1 == nil }) {
            await finishes(hash(), within: listWait)
            revs = await self.revs(found.map { $0.state == .ready ? $0.files : nil })
        }
        var out: [ProjectSummary] = []
        for (p, rev) in zip(found, revs) {
            var poster: PosterInfo?
            if let data = posterData(p.folder) {
                poster = PosterInfo(bytes: Int64(data.count), sha256: FileHash.sha256(of: data))
            }
            out.append(
                ProjectSummary(
                    id: p.meta.id, name: p.folder.lastPathComponent, title: p.meta.title, createdAt: p.meta.createdAt,
                    durationNs: p.meta.durationNs, bytes: p.files.reduce(0) { $0 + $1.entry.bytes }, rev: rev, state: p.state,
                    poster: poster, edited: p.meta.edited))
        }
        return out.sorted { $0.createdAt > $1.createdAt }
    }

    public func stopHashing() {
        hashing?.cancel()
        hashing = nil
    }

    private func revs(_ files: [[ProjectFiles.Item]?]) async -> [String?] {
        var out: [String?] = []
        for f in files {
            guard let f, let known = await cache.known(f) else {
                out.append(nil)
                continue
            }
            out.append(Rev.compute(known))
        }
        return out
    }

    private func hash() -> Task<Void, Never> {
        if let hashing { return hashing }
        let run = Task(priority: .utility) {
            var keep = Set<LinkHashCache.Key>()
            for folder in projectFolders() where !Task.isCancelled {
                guard let meta = Self.readMeta(folder), let files = try? ProjectFiles.scan(folder) else { continue }
                keep.formUnion(files.map(\.key))
                for f in files where Self.state(folder, meta) == .ready && !Task.isCancelled {
                    _ = try? await cache.hash(f.key, file: f.url)
                }
                await cache.save()
            }
            guard !Task.isCancelled else { return }
            await cache.prune(keeping: keep)
            await cache.save()
            hashing = nil
        }
        hashing = run
        return run
    }

    private func finishes(_ run: Task<Void, Never>, within limit: Duration) async {
        try? await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, any Error>) in
            let once = OneShot(c)
            Task {
                await run.value
                once.resume(.success(()))
            }
            Task {
                try? await Task.sleep(for: limit)
                once.resume(.success(()))
            }
        }
    }

    public func files(of project: String) async throws -> [FileEntry] {
        let folder = try folder(of: project)
        guard let meta = Self.readMeta(folder) else { throw ProviderError.notFound }
        guard Self.state(folder, meta) == .ready else { throw ProviderError.notReady }
        return try await cache.hashed(ProjectFiles.scan(folder))
    }

    public func openFile(project: String, path: String, offset: Int64) async throws -> any ProjectFileReader {
        let folder = try folder(of: project)
        guard LinkPath.isValid(path), LinkPath.isSent(path) else { throw ProviderError.notFound }
        let url = folder.appendingPathComponent(path)
        guard Self.isRegularFile(url) else { throw ProviderError.notFound }
        do {
            return try FileHandleReader(url: url, offset: offset)
        } catch {
            throw ProviderError.io("\(error.localizedDescription)")
        }
    }

    public func poster(of project: String) async throws -> Data? {
        posterData(try folder(of: project))
    }

    /// `thumbs/poster.jpg` as it is, or the Mac's PNG poster made into a JPEG (cached).
    private func posterData(_ folder: URL) -> Data? {
        if let data = try? Data(contentsOf: folder.appendingPathComponent(Self.posterPath)) { return data }
        let png = folder.appendingPathComponent(Self.macPosterPath)
        guard let v = try? png.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey, .contentModificationDateKey]),
            v.isRegularFile == true
        else { return nil }
        let key = LinkHashCache.Key(path: png.path, size: Int64(v.fileSize ?? 0), mtime_ns: LinkHashCache.mtimeNs(v.contentModificationDate))
        if let cached = posters[key] { return cached }
        guard let jpeg = Self.jpeg(png, maxWidth: 480) else { return nil }
        posters[key] = jpeg
        return jpeg
    }

    static func jpeg(_ url: URL, maxWidth: Int) -> Data? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: maxWidth,
            kCGImageSourceCreateThumbnailWithTransform: true,
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        let out = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(out, "public.jpeg" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.8] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { return nil }
        return out as Data
    }

    public func markDone(project: String, rev: String) async throws {
        _ = try folder(of: project)
    }

    public func localFolder(of project: String) async -> URL? { try? folder(of: project) }

    // MARK: - Folder scanning

    private struct Meta {
        var id: String
        var title: String
        var createdAt: String
        var state: String
        var durationNs: Int64
        var edited: ProjectEdit?
    }

    private struct ProjectJSON: Decodable {
        struct Recording: Decodable {
            var start_host_ns: Int64?
            var stop_host_ns: Int64?
        }
        struct Edited: Decodable { var at: Int64? }
        struct From: Decodable { var edited_at: Int64? }
        var id: String
        var title: String?
        var created_at: String?
        var state: String?
        var recording: Recording?
        var edited: Edited?
        var imported_from: From?
    }

    private static func readMeta(_ folder: URL) -> Meta? {
        guard let data = try? Data(contentsOf: folder.appendingPathComponent(LinkPath.projectFile)),
            let p = try? JSONDecoder().decode(ProjectJSON.self, from: data)
        else { return nil }
        var duration: Int64 = 0
        if let start = p.recording?.start_host_ns, let stop = p.recording?.stop_host_ns {
            let (length, overflow) = stop.subtractingReportingOverflow(start)
            duration = overflow ? 0 : max(0, length)
        }
        let edited = p.edited?.at.map { ProjectEdit(at: $0, base: p.imported_from?.edited_at) }
        return Meta(
            id: p.id, title: p.title ?? "", createdAt: p.created_at ?? "", state: p.state ?? "", durationNs: duration,
            edited: edited)
    }

    private static func state(_ folder: URL, _ meta: Meta) -> ProjectState {
        if meta.state == "recording" { return .recording }
        if FileManager.default.fileExists(atPath: folder.appendingPathComponent(".lock").path) { return .busy }
        return .ready
    }

    private func projectFolders() -> [URL] {
        let items = (try? FileManager.default.contentsOfDirectory(
            at: root, includingPropertiesForKeys: [.isDirectoryKey], options: [.skipsHiddenFiles])) ?? []
        return items.filter { $0.pathExtension == "sc" && Self.isDirectory($0) }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    private func folder(of project: String) throws -> URL {
        if let known = folders[project], Self.readMeta(known)?.id == project { return known }
        guard let folder = projectFolders().first(where: { Self.readMeta($0)?.id == project }) else { throw ProviderError.notFound }
        folders[project] = folder
        return folder
    }

    private static func isDirectory(_ url: URL) -> Bool {
        (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
    }

    private static func isRegularFile(_ url: URL) -> Bool {
        let v = try? url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        return v?.isRegularFile == true && v?.isSymbolicLink != true
    }
}
