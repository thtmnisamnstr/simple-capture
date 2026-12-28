import Foundation
import SCLinkProtocol
import XCTest

final class PathTests: XCTestCase {
    func testAccepts() {
        for p in ["project.json", "tracks/screen.mp4", "fonts/Caf\u{e9}.ttf", "a/b/c/d", "tracks/cam 1.mov", "@poster.jpg"] {
            XCTAssertNoThrow(try LinkPath.validate(p), p)
        }
    }

    func testRejects() {
        let cases: [(String, String)] = [
            ("", "empty"),
            ("..", "parent segment"),
            ("../x", "parent segment"),
            ("tracks/../../etc", "parent segment"),
            ("/etc/passwd", "absolute"),
            ("/", "absolute"),
            ("tracks//a", "empty segment"),
            ("tracks/", "empty segment"),
            ("./a", "dot segment"),
            ("tracks/.hidden", "dot segment"),
            ("fonts/Cafe\u{301}.ttf", "not NFC"),
            ("a\\b", "forbidden character"),
            ("a\u{0}b", "forbidden character"),
            ("a\nb", "forbidden character"),
            (String(repeating: "a", count: 1025), "too long"),
        ]
        for (p, reason) in cases {
            XCTAssertThrowsError(try LinkPath.validate(p), p.debugDescription) {
                XCTAssertEqual($0 as? LinkProtocolError, .badPath(p, reason: reason), p.debugDescription)
            }
            XCTAssertFalse(LinkPath.isValid(p))
        }
    }

    func testNFCIsCheckedByScalarsNotByStringEquality() {
        let decomposed = "e\u{301}"
        XCTAssertEqual(decomposed, "\u{e9}")
        XCTAssertFalse(LinkPath.isValid(decomposed))
        XCTAssertTrue(LinkPath.isValid("\u{e9}"))
    }

    func testWhatIsSent() {
        XCTAssertTrue(LinkPath.isSent("project.json"))
        XCTAssertTrue(LinkPath.isSent("tracks/screen.mp4"))
        XCTAssertFalse(LinkPath.isSent(".lock"))
        XCTAssertFalse(LinkPath.isSent("thumbs/a.png"))
        XCTAssertFalse(LinkPath.isSent("thumbs"))
        XCTAssertFalse(LinkPath.isSent("tracks/.DS_Store"))
        XCTAssertTrue(LinkPath.isSent("tracks/thumbs/x"))
    }

    func testTransferOrder() {
        let files = ["project.json", "tracks/screen.mp4", "journal.jsonl", "fonts/a.ttf", "tracks/mic.m4a", "zz.bin", "tracksx"]
            .map { FileEntry(path: $0, bytes: 1, sha256: "") }
        XCTAssertEqual(
            LinkPath.transferOrder(files).map(\.path),
            ["tracks/mic.m4a", "tracks/screen.mp4", "fonts/a.ttf", "journal.jsonl", "tracksx", "zz.bin", "project.json"])
    }
}

final class RevTests: XCTestCase {
    func testGoldenRev() {
        let files = [
            FileEntry(path: "tracks/screen.mp4", bytes: 1234, sha256: String(repeating: "a", count: 64)),
            FileEntry(path: "project.json", bytes: 512, sha256: String(repeating: "b", count: 64)),
            FileEntry(path: "tracks/mic.m4a", bytes: 99, sha256: String(repeating: "c", count: 64)),
            FileEntry(path: "fonts/Caf\u{e9}.ttf", bytes: 7, sha256: String(repeating: "d", count: 64)),
        ]
        XCTAssertEqual(Rev.compute(files), "2cf605f844e31e48311d65cda6ffd91f1f8c618fd9cf1dc325121e58af9efee7")
        XCTAssertEqual(Rev.compute(files.reversed()), Rev.compute(files))
    }

    func testEmptyRevIsHashOfNothing() {
        XCTAssertEqual(Rev.compute([]), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    }

    func testRevChangesWithAnyField() {
        let base = [FileEntry(path: "a", bytes: 1, sha256: "x")]
        let r = Rev.compute(base)
        XCTAssertNotEqual(Rev.compute([FileEntry(path: "b", bytes: 1, sha256: "x")]), r)
        XCTAssertNotEqual(Rev.compute([FileEntry(path: "a", bytes: 2, sha256: "x")]), r)
        XCTAssertNotEqual(Rev.compute([FileEntry(path: "a", bytes: 1, sha256: "y")]), r)
    }

    func testFileHash() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("sclink-hash-\(UUID().uuidString)")
        try Data("abc".utf8).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        XCTAssertEqual(try FileHash.sha256(of: url), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        XCTAssertEqual(FileHash.sha256(of: Data("abc".utf8)), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    }

    func testHex() {
        XCTAssertEqual(Hex.encode([0, 0xab, 0xff]), "00abff")
        XCTAssertEqual(Hex.decode("00ABff"), Data([0, 0xab, 0xff]))
        XCTAssertNil(Hex.decode("abc"))
        XCTAssertNil(Hex.decode("zz"))
        XCTAssertTrue(Hex.isLowerHex("0123abcd", count: 8))
        XCTAssertFalse(Hex.isLowerHex("0123ABCD", count: 8))
    }
}

final class PairingCodeTests: XCTestCase {
    let secret = Data(200..<232)

    func testFormatGolden() throws {
        let code = try PairingCode(secret: secret, macID: "89abcdef", macName: "Ada’s Mac mini")
        XCTAssertEqual(code.text, "SCPAIR1.yMnKy8zNzs_Q0dLT1NXW19jZ2tvc3d7f4OHi4-Tl5uc.89abcdef.QWRh4oCZcyBNYWMgbWluaQ")
        XCTAssertEqual(try PairingCode.parse(code.text), code)
    }

    func testParseAcceptsPaddingAndUppercaseId() throws {
        let code = try PairingCode.parse("SCPAIR1.yMnKy8zNzs_Q0dLT1NXW19jZ2tvc3d7f4OHi4-Tl5uc=.89ABCDEF.QWRh4oCZcyBNYWMgbWluaQ==")
        XCTAssertEqual(code.secret, secret)
        XCTAssertEqual(code.macID, "89abcdef")
        XCTAssertEqual(code.macName, "Ada’s Mac mini")
    }

    func testParseRejects() {
        let good = "yMnKy8zNzs_Q0dLT1NXW19jZ2tvc3d7f4OHi4-Tl5uc"
        for text in [
            "", "SCPAIR2.\(good).89abcdef.QQ", "SCPAIR1.\(good).89abcdef", "SCPAIR1.\(good).89abcdef.QQ.x",
            "SCPAIR1.AAAA.89abcdef.QQ", "SCPAIR1.\(good).89abcde.QQ", "SCPAIR1.\(good).89abcdeg.QQ",
            "SCPAIR1.\(good).89abcdef.Q", "SCPAIR1.\(good).89abcdef.+/", "SCPAIR1.\(good).89abcdef._w",
        ] {
            XCTAssertThrowsError(try PairingCode.parse(text), text)
        }
    }

    func testEmptyNameRoundTrips() throws {
        let code = try PairingCode(secret: secret, macID: "00000000", macName: "")
        XCTAssertEqual(try PairingCode.parse(code.text), code)
    }

    // MARK: ADR-076 typed codes

    func testTypedCodeGolden() throws {
        let code = try PairingCode.parse("SCPAIR2.7KQ4MX2D9P.89abcdef.QWRh4oCZcyBNYWM")
        XCTAssertEqual(code.form, .typed)
        XCTAssertEqual(code.typed, "7KQ4M-X2D9P")
        XCTAssertEqual(code.macID, "89abcdef")
        XCTAssertEqual(code.macName, "Ada’s Mac")
        XCTAssertEqual(code.secret, Data("7KQ4MX2D9P".utf8))
        XCTAssertEqual(code.text, "SCPAIR2.7KQ4MX2D9P.89abcdef.QWRh4oCZcyBNYWM")
        XCTAssertEqual(code.pskIdentity, "sc-pair-2")
        XCTAssertTrue(code.isShort)
        // HKDF-SHA256(ikm: "7KQ4MX2D9P", salt: "sc-pair-2 psk", info: ""), worked out outside Swift.
        XCTAssertEqual(Hex.encode(code.psk), "c68eef8e12dec34505d76058ad5228b4e5bdc648826aa0efd750a2f74a76a36c")

        let typed = try PairingCode.parse("7KQ4M-X2D9P")
        XCTAssertEqual(typed.secret, code.secret)
        XCTAssertEqual(typed.psk, code.psk)
        XCTAssertEqual(typed.macID, "")
        XCTAssertEqual(typed.macName, "")
    }

    func testTypedCodeIsForgivingAboutHowItIsTyped() throws {
        let want = Data("7KQ401X2D1".utf8)
        for text in ["7KQ401X2D1", "7kq40-1x2d1", " 7kq4o i x2dL \n", "7KQ4O‐IX2DL", "7KQ40 1X2D1"] {
            XCTAssertEqual(try PairingCode.parse(text).secret, want, text)
        }
        for text in ["7KQ4MX2D9", "7KQ4MX2D9PP", "7KQ4MX2D9U", "7KQ4M.X2D9P", "SCPAIR2.7KQ4MX2D9.89abcdef.QQ", "SCPAIR2.7KQ4MX2D9P..QQ"] {
            XCTAssertThrowsError(try PairingCode.parse(text), text)
        }
    }

    func testGeneratedCodesAreRandomAndRoundTrip() throws {
        var seen = Set<Data>()
        for _ in 0..<200 {
            let code = try PairingCode.generate(shownBy: "89ABCDEF", name: "Ada’s Mac")
            XCTAssertEqual(code.form, .typed)
            XCTAssertEqual(code.macID, "89abcdef")
            XCTAssertEqual(code.secret.count, PairingCode.typedLength)
            XCTAssertTrue(String(decoding: code.secret, as: UTF8.self).allSatisfy { PairingCode.alphabet.contains($0) })
            XCTAssertEqual(try PairingCode.parse(code.text), code)
            XCTAssertEqual(try PairingCode.parse(try XCTUnwrap(code.typed)).secret, code.secret)
            seen.insert(code.secret)
        }
        XCTAssertEqual(seen.count, 200)
        XCTAssertThrowsError(try PairingCode.generate(shownBy: "89abcde", name: "x"))
    }

    func testSecretCodesKeepTheirG5Keys() throws {
        let code = try PairingCode(secret: secret, macID: "89abcdef", macName: "x")
        XCTAssertEqual(code.form, .secret)
        XCTAssertNil(code.typed)
        XCTAssertEqual(code.psk, secret)
        XCTAssertEqual(code.pskIdentity, "sc-pair-1")
        XCTAssertFalse(code.isShort)
    }

    func testBase64URL() {
        XCTAssertEqual(Base64URL.encode(Data([0xfb, 0xff])), "-_8")
        XCTAssertEqual(Base64URL.decode("-_8"), Data([0xfb, 0xff]))
        XCTAssertNil(Base64URL.decode("a"))
    }
}
