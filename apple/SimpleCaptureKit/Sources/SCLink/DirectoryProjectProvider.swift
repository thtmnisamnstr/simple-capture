import Foundation
import ImageIO
import SCLinkProtocol

/// Serves every `*.sc` folder directly inside `root`: the fixture's provider, the Mac helper's
/// provider for its Library (ADR-076), and a reference for the phone app's own. Hashes are cached
/// by (path, size, modification time), as G.5 asks of the phone.
public actor DirectoryProjectProvider: ProjectProvider {
    public let root: URL
    public static let posterPath = "thumbs/poster.jpg"
    /// The Mac Library's poster; sent as a JPEG at most 480 px wide when there is no
    /// `posterPath`.
    public static let macPosterPath = "thumbs/poster-v1.png"

    private struct CacheKey: Hashable {
        var path: String
        var size: Int64
        var modified: Date
    }

    private var hashes: [CacheKey: String] = [:]
    private var posters: [CacheKey: Data] = [:]
    private var doneRevs: [String: String] = [:]

    public init(root: URL) {
        self.root = root.standardizedFileURL
    }

    /// The `rev` each project was last marked done at.
    public func done() -> [String: String] { doneRevs }

    public func projects() async throws -> [ProjectSummary] {
        var out: [ProjectSummary] = []
        for folder in projectFolders() {
            guard let meta = Self.readMeta(folder) else { continue }
            let state = Self.state(folder, meta)
            // One that can't be read, or is being moved away, must not hide the others.
            guard let files = try? scan(folder, hashing: state == .ready) else { continue }
            var poster: PosterInfo?
            if let data = posterData(folder) {
                poster = PosterInfo(bytes: Int64(data.count), sha256: FileHash.sha256(of: data))
            }
            out.append(
                ProjectSummary(
                    id: meta.id, name: folder.lastPathComponent, title: meta.title, createdAt: meta.createdAt,
                    durationNs: meta.durationNs, bytes: files.reduce(0) { $0 + $1.bytes },
                    rev: state == .ready ? Rev.compute(files) : nil, state: state, poster: poster, edited: meta.edited))
        }
        return out.sorted { $0.createdAt > $1.createdAt }
    }

    public func files(of project: String) async throws -> [FileEntry] {
        let folder = try folder(of: project)
        guard let meta = Self.readMeta(folder) else { throw ProviderError.notFound }
        guard Self.state(folder, meta) == .ready else { throw ProviderError.notReady }
        return try scan(folder)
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
        let key = CacheKey(path: png.path, size: Int64(v.fileSize ?? 0), modified: v.contentModificationDate ?? .distantPast)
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
        doneRevs[project] = rev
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
        for folder in projectFolders() where Self.readMeta(folder)?.id == project {
            return folder
        }
        throw ProviderError.notFound
    }

    /// Every file the link sends, with cached hashes. Symbolic links and paths that fail
    /// `LinkPath.validate` are left out. Without `hashing` the hashes are empty: a recording in
    /// progress changes all the time, and only its size is listed.
    private func scan(_ folder: URL, hashing: Bool = true) throws -> [FileEntry] {
        let base = folder.standardizedFileURL.resolvingSymlinksInPath().path
        let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey, .contentModificationDateKey]
        guard let walker = FileManager.default.enumerator(at: URL(fileURLWithPath: base), includingPropertiesForKeys: keys)
        else { throw ProviderError.io("cannot read \(folder.lastPathComponent)") }
        var out: [FileEntry] = []
        for case let url as URL in walker {
            let values = try url.resourceValues(forKeys: Set(keys))
            guard values.isRegularFile == true, values.isSymbolicLink != true else { continue }
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(base + "/") else { continue }
            let rel = String(full.dropFirst(base.count + 1))
            guard LinkPath.isSent(rel), LinkPath.isValid(rel) else { continue }
            let size = Int64(values.fileSize ?? 0)
            let key = CacheKey(path: full, size: size, modified: values.contentModificationDate ?? .distantPast)
            let sha: String
            if !hashing {
                sha = ""
            } else if let cached = hashes[key] {
                sha = cached
            } else {
                do {
                    sha = try FileHash.sha256(of: url)
                } catch {
                    throw ProviderError.io("cannot hash \(rel)")
                }
                hashes[key] = sha
            }
            out.append(FileEntry(path: rel, bytes: size, sha256: sha))
        }
        return LinkPath.transferOrder(out)
    }

    private static func isDirectory(_ url: URL) -> Bool {
        (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
    }

    private static func isRegularFile(_ url: URL) -> Bool {
        let v = try? url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        return v?.isRegularFile == true && v?.isSymbolicLink != true
    }
}
