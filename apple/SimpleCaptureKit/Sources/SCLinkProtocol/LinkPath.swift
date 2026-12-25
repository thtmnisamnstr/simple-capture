import Foundation

/// Rules for the paths a project's files travel under (G.5): `/`-separated, NFC, relative, no
/// `..` and no empty segment.
public enum LinkPath {
    public static let projectFile = "project.json"

    /// Throws unless `path` is a relative project path the Mac may write. Segments that start
    /// with a dot are rejected too, since the phone never sends them.
    public static func validate(_ path: String) throws(LinkProtocolError) {
        func bad(_ reason: String) -> LinkProtocolError { .badPath(path, reason: reason) }
        if path.isEmpty { throw bad("empty") }
        if path.utf8.count > 1024 { throw bad("too long") }
        if path.hasPrefix("/") { throw bad("absolute") }
        if path.unicodeScalars.contains(where: { $0 == "\\" || $0 == "\0" || $0.properties.generalCategory == .control }) {
            throw bad("forbidden character")
        }
        if !path.unicodeScalars.elementsEqual(path.precomposedStringWithCanonicalMapping.unicodeScalars) {
            throw bad("not NFC")
        }
        for segment in path.split(separator: "/", omittingEmptySubsequences: false) {
            if segment.isEmpty { throw bad("empty segment") }
            if segment == ".." { throw bad("parent segment") }
            if segment.hasPrefix(".") { throw bad("dot segment") }
        }
    }

    /// Throws unless `name` is one path segment under the same rules: an export's file name or a
    /// pushed project's folder name.
    public static func validateName(_ name: String) throws(LinkProtocolError) {
        try validate(name)
        if name.contains("/") { throw .badPath(name, reason: "not one segment") }
    }

    public static func isValidName(_ name: String) -> Bool {
        (try? validateName(name)) != nil
    }

    /// A device or project id that is safe as a file or folder name: 1 to 128 ASCII letters,
    /// digits, `-` and `_`.
    public static func isPlainID(_ id: String) -> Bool {
        (1...128).contains(id.utf8.count)
            && id.unicodeScalars.allSatisfy { $0.isASCII && CharacterSet.alphanumerics.contains($0) || $0 == "-" || $0 == "_" }
    }

    public static func isValid(_ path: String) -> Bool {
        (try? validate(path)) != nil
    }

    /// Whether the phone sends this file: everything except `.lock`, `thumbs/**` and any path
    /// with a segment that starts with a dot.
    public static func isSent(_ path: String) -> Bool {
        let segments = path.split(separator: "/", omittingEmptySubsequences: false)
        if segments.first == "thumbs" { return false }
        return !segments.contains { $0.hasPrefix(".") || $0.isEmpty }
    }

    /// Byte order of the UTF-8 encoding, the order `rev` lines are sorted in.
    public static func byteOrder(_ a: String, _ b: String) -> Bool {
        a.utf8.lexicographicallyPrecedes(b.utf8)
    }

    /// Transfer order (G.5): `tracks/**` first, then every other file but `project.json`, then
    /// `project.json`; byte order within each group.
    public static func transferOrder(_ files: [FileEntry]) -> [FileEntry] {
        func group(_ path: String) -> Int {
            if path == projectFile { return 2 }
            return path.hasPrefix("tracks/") ? 0 : 1
        }
        return files.sorted {
            let (a, b) = (group($0.path), group($1.path))
            return a != b ? a < b : byteOrder($0.path, $1.path)
        }
    }
}

public struct FileEntry: Codable, Hashable, Sendable {
    public var path: String
    public var bytes: Int64
    /// Lowercase hex SHA-256 of the file.
    public var sha256: String

    public init(path: String, bytes: Int64, sha256: String) {
        self.path = path
        self.bytes = bytes
        self.sha256 = sha256
    }
}
