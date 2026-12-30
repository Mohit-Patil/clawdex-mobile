#if canImport(UIKit)
@testable import Clawdex
import ClawdexKit
import SwiftUI
import Testing
import UIKit

/// A table in a row of the thread, measured as the list measures its cells.
@MainActor struct TableTests {
    /// The text of a cell ends in its row: nothing of the table is drawn above or below it.
    @Test(arguments: [2, 40, 120]) func aTableStaysInItsRow(words: Int) async throws {
        let long = [InlineRun((0..<words).map { "word\($0)" }.joined(separator: " "))]
        let table = TableBlock(header: [[InlineRun("Name")], [InlineRun("What it does")]], rows: [[[InlineRun("one")], long], [long, [InlineRun("two")]]])
        let row = UIHostingConfiguration { table }.margins(.all, 0).makeContentView()
        let height = row.systemLayoutSizeFitting(CGSize(width: 370, height: 0), withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel).height

        let space = 200.0
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 370, height: height + 2 * space))
        // Without a scene nothing of a window is drawn.
        window.windowScene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        window.overrideUserInterfaceStyle = .light
        window.backgroundColor = .white
        row.frame = CGRect(x: 0, y: space, width: 370, height: height)
        window.addSubview(row)
        window.isHidden = false
        window.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(200))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let picture = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }

        #expect(try ink(picture, from: 0, to: space - 2) == 0)
        #expect(try ink(picture, from: space + height + 2, to: height + 2 * space) == 0)
        #expect(try ink(picture, from: space, to: space + height) > 100)
        #expect(height > Double(words) * 3, "\(words) words in \(height) points")
    }

    /// How many points between these heights are not white.
    private func ink(_ picture: UIImage, from top: Double, to bottom: Double) throws -> Int {
        let part = try #require(picture.cgImage?.cropping(to: CGRect(x: 0, y: top, width: picture.size.width, height: bottom - top)))
        var pixels = [UInt8](repeating: 0, count: part.width * part.height * 4)
        let canvas = try #require(CGContext(data: &pixels, width: part.width, height: part.height, bitsPerComponent: 8, bytesPerRow: part.width * 4,
                                            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        canvas.draw(part, in: CGRect(x: 0, y: 0, width: part.width, height: part.height))
        return (0..<part.width * part.height).count { pixel in (0..<3).contains { pixels[pixel * 4 + $0] < 235 } }
    }
}
#endif
