import CoreImage
import Foundation

/// The module matrix of a QR code, built with CoreImage's `CIQRCodeGenerator` (G.5 pairing step
/// 1). Rows are strings of `1` (dark) and `0` (light) without the quiet zone; the UI draws them.
public enum QRMatrix {
    public static func rows(for text: String, correction: String = "M") -> [String]? {
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(Data(text.utf8), forKey: "inputMessage")
        filter.setValue(correction, forKey: "inputCorrectionLevel")
        guard let image = filter.outputImage else { return nil }
        let extent = image.extent.integral
        let width = Int(extent.width)
        let height = Int(extent.height)
        guard width > 0, height > 0 else { return nil }
        var pixels = [UInt8](repeating: 255, count: width * height)
        let context = CIContext(options: [.useSoftwareRenderer: true, .outputColorSpace: NSNull(), .workingColorSpace: NSNull()])
        pixels.withUnsafeMutableBytes { buf in
            context.render(image, toBitmap: buf.baseAddress!, rowBytes: width, bounds: extent, format: .L8, colorSpace: nil)
        }
        // Core Image's origin is bottom left: the first bitmap row is the top of the image.
        var grid: [[Bool]] = (0..<height).map { y in (0..<width).map { x in pixels[y * width + x] < 128 } }
        while let first = grid.first, !first.contains(true) { grid.removeFirst() }
        while let last = grid.last, !last.contains(true) { grid.removeLast() }
        guard !grid.isEmpty else { return nil }
        while grid.allSatisfy({ $0.first == false }) { grid = grid.map { Array($0.dropFirst()) } }
        while grid.allSatisfy({ $0.last == false }) { grid = grid.map { Array($0.dropLast()) } }
        return grid.map { String($0.map { $0 ? "1" : "0" }) }
    }
}
