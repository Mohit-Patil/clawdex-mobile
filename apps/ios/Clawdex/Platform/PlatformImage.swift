import SwiftUI

/// Turns image bytes into something SwiftUI can draw. Why not SwiftUI alone: `Image` cannot be made from bytes.
/// The platform piece adds the ImageIO branch in this file behind `#if canImport(ImageIO) && !LINUX_TYPECHECK`
/// (`CGImageSourceCreateThumbnailAtIndex`, so a large photo is never decoded at full size).
enum PlatformImage {
    /// Decodes `data` at no more than `maxPixel` on its long side. Nil when the bytes are no image (and always in the
    /// Linux type check).
    nonisolated static func decode(_ data: Data, maxPixel: Int) async -> Image? { nil }

    /// The pixel size of an image without decoding it. Nil when the bytes are no image.
    nonisolated static func pixelSize(of data: Data) -> (width: Int, height: Int)? { nil }

    /// Re-encodes an image as JPEG with its long side at most `maxPixel`. Nil when the bytes are no image.
    nonisolated static func jpeg(from data: Data, maxPixel: Int, quality: Double) async -> Data? { nil }
}
