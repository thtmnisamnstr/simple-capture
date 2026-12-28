import Foundation
import SCLinkProtocol

/// The phone app's exported videos, as the link server sees them (feature `exports`, ADR-074).
public protocol ExportProvider: Sendable {
    /// Every exported video or GIF. The server leaves out ids that are not one valid path segment.
    func exports() async throws -> [ExportSummary]
    /// Opens an export returned by `exports()` for reading at `offset`. Throws `notFound`.
    func openExport(id: String, offset: Int64) async throws -> any ProjectFileReader
}

/// Serves the video and GIF files directly inside `folder` (mp4, mov, m4v, gif); dot files,
/// folders and symbolic links are left out. The fixture's provider, and a reference for the
/// phone app's own.
public struct DirectoryExportProvider: ExportProvider {
    public let folder: URL

    public init(folder: URL) {
        self.folder = folder.standardizedFileURL
    }

    public func exports() async throws -> [ExportSummary] {
        let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey, .creationDateKey, .contentModificationDateKey]
        let items: [URL]
        do {
            items = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys, options: [.skipsHiddenFiles])
        } catch {
            if !FileManager.default.fileExists(atPath: folder.path) { return [] }
            throw ProviderError.io("cannot read the exports folder")
        }
        let rfc3339 = ISO8601DateFormatter()
        rfc3339.formatOptions = [.withInternetDateTime]
        var out: [(date: Date, summary: ExportSummary)] = []
        for url in items {
            let name = url.lastPathComponent
            guard LinkPath.isValidName(name), let kind = ExportKind.of(fileName: name) else { continue }
            guard let v = try? url.resourceValues(forKeys: Set(keys)), v.isRegularFile == true, v.isSymbolicLink != true else { continue }
            let date = v.creationDate ?? v.contentModificationDate ?? .distantPast
            out.append(
                (date, ExportSummary(id: name, name: name, bytes: Int64(v.fileSize ?? 0), createdAt: rfc3339.string(from: date), kind: kind)))
        }
        return out.sorted { $0.date != $1.date ? $0.date > $1.date : LinkPath.byteOrder($0.summary.id, $1.summary.id) }.map(\.summary)
    }

    public func openExport(id: String, offset: Int64) async throws -> any ProjectFileReader {
        guard LinkPath.isValidName(id), ExportKind.of(fileName: id) != nil else { throw ProviderError.notFound }
        let url = folder.appendingPathComponent(id)
        let v = try? url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        guard v?.isRegularFile == true, v?.isSymbolicLink != true else { throw ProviderError.notFound }
        do {
            return try FileHandleReader(url: url, offset: offset)
        } catch {
            throw ProviderError.io(error.localizedDescription)
        }
    }
}
