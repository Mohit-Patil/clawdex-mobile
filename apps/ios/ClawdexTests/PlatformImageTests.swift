@testable import Clawdex
import ClawdexKit
import Foundation
import Testing
#if canImport(UIKit)
import UIKit
#endif

struct PlatformImageTests {
    #if canImport(UIKit)
    @Test func decodesAndReencodes() async throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let png = UIGraphicsImageRenderer(size: CGSize(width: 3000, height: 1500), format: format).pngData { context in
            UIColor.red.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 1500, height: 1500))
        }
        let size = try #require(PlatformImage.pixelSize(of: png))
        #expect(size.width == 3000 && size.height == 1500)
        #expect(await PlatformImage.decode(png, maxPixel: 200) != nil)
        let jpeg = try #require(await PlatformImage.jpeg(from: png, maxPixel: ImageRules.maxPixel, quality: ImageRules.quality))
        let small = try #require(PlatformImage.pixelSize(of: jpeg))
        #expect(small.width == 2048 && small.height == 1024 && jpeg.starts(with: [0xFF, 0xD8]))
    }
    #endif

    @Test func bytesThatAreNoImageAreNil() async {
        let text = Data("no image".utf8)
        #expect(PlatformImage.pixelSize(of: text) == nil)
        #expect(await PlatformImage.decode(text, maxPixel: 100) == nil)
        #expect(await PlatformImage.jpeg(from: text, maxPixel: 100, quality: 0.8) == nil)
    }
}
