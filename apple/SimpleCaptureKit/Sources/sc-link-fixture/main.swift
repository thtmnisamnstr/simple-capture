#if os(macOS)
import Foundation

FileHandle.standardError.write(Data("usage: sc-link-fixture --serve DIR --port 0 --key HEX\n".utf8))
exit(2)
#endif
