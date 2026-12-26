import Foundation
import SwiftUI
#if canImport(ImageIO)
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers
#endif

/// Turns image bytes into something SwiftUI can draw. Why not SwiftUI alone: `Image` cannot be made from bytes.
/// A large photo is never decoded at full size.
enum PlatformImage {
    /// Decodes `data` at no more than `maxPixel` on its long side. Nil when the bytes are no image, and always where
    /// ImageIO is missing.
    @concurrent nonisolated static func decode(_ data: Data, maxPixel: Int) async -> Image? {
        #if canImport(ImageIO)
        thumbnail(data, maxPixel: maxPixel).map { Image(decorative: $0, scale: 1) }
        #else
        nil
        #endif
    }

    /// Reads an image of the web with a connection of its own, without cookies and without a cache.
    @concurrent nonisolated static func bytes(from url: URL) async -> Data? {
        #if canImport(ImageIO)
        let session = URLSession(configuration: .ephemeral)
        defer { session.finishTasksAndInvalidate() }
        return try? await session.data(from: url).0
        #else
        nil
        #endif
    }

    /// The pixel size of an image without decoding it. Nil when the bytes are no image.
    nonisolated static func pixelSize(of data: Data) -> (width: Int, height: Int)? {
        #if canImport(ImageIO)
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let facts = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = facts[kCGImagePropertyPixelWidth] as? Int, let height = facts[kCGImagePropertyPixelHeight] as? Int else { return nil }
        // Orientations 5 to 8 lie on their side.
        return (facts[kCGImagePropertyOrientation] as? Int ?? 1) > 4 ? (height, width) : (width, height)
        #else
        return nil
        #endif
    }

    /// Re-encodes an image as JPEG with its long side at most `maxPixel`. Nil when the bytes are no image.
    @concurrent nonisolated static func jpeg(from data: Data, maxPixel: Int, quality: Double) async -> Data? {
        #if canImport(ImageIO)
        guard let image = thumbnail(data, maxPixel: maxPixel), let space = CGColorSpace(name: CGColorSpace.sRGB),
              let canvas = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                     bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        // JPEG has no transparency: what is clear becomes white, not black.
        let area = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        canvas.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
        canvas.fill(area)
        canvas.draw(image, in: area)
        let out = NSMutableData()
        guard let flat = canvas.makeImage(), let file = CGImageDestinationCreateWithData(out as CFMutableData, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(file, flat, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
        return CGImageDestinationFinalize(file) ? out as Data : nil
        #else
        return nil
        #endif
    }

    #if canImport(ImageIO)
    private nonisolated static func thumbnail(_ data: Data, maxPixel: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        return CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true, kCGImageSourceThumbnailMaxPixelSize: maxPixel,
        ] as CFDictionary)
    }
    #endif
}
