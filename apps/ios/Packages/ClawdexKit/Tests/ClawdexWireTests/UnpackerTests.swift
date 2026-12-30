import ClawdexDomain
@testable import ClawdexWire
import Foundation
import Testing

/// Frames as the bridge packs them: one DEFLATE stream for the socket, brought to a whole byte after every frame.
struct UnpackerTests {
    // Made with zlib. The second frame holds little more than a reference to the first.
    private let first = Data(base64Encoded: "qlZKVLJSci86vOfw/FQdhSc7pj2f2qPwYf7MJqVaAAAAAP//")!, second = Data(base64Encoded: "qsYtp6OUpGRlWAsAAAD//w==")!

    @Test func framesFollowEachOther() throws {
        var unpacker = Unpacker()
        #expect(try unpacker.text(of: first) == #"{"a":"Grüße, 世界 🙂"}"#)
        #expect(try unpacker.text(of: second) == #"{"a":"Grüße, 世界 🙂","b":1}"#)
    }

    /// A message longer than a frame is cut anywhere, also inside a letter.
    @Test func aFrameInPiecesLosesNoLetter() throws {
        for cut in 1..<first.count {
            var unpacker = Unpacker()
            let text = try unpacker.text(of: Data(first[..<cut])) + unpacker.text(of: Data(first[cut...]))
            #expect(text == #"{"a":"Grüße, 世界 🙂"}"#, "\(cut)")
        }
    }

    @Test func damageIsAnError() throws {
        var unpacker = Unpacker()
        #expect(throws: BridgeError.self) { try unpacker.text(of: Data([0xff, 0xff, 0xff, 0xff])) }
        // The second frame alone points at a first one that never came.
        var late = Unpacker()
        #expect(throws: BridgeError.self) { try late.text(of: second) }
    }
}
