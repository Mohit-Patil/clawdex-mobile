import CZlib
import ClawdexDomain
import Foundation

/// Unpacks the frames of one socket (docs/bridge-protocol.md, section 1.1). They are one raw DEFLATE stream, so every frame
/// has to go through here, in order.
struct Unpacker: ~Copyable {
    /// More than this is no frame of a bridge.
    static let maxFrame = 1_048_576

    private var stream = UnsafeMutablePointer<z_stream>.allocate(capacity: 1)
    private var isReady: Bool
    private var buffer = [UInt8](repeating: 0, count: 65_536)
    /// The first bytes of a character whose others have not arrived. On Linux a long frame comes in pieces.
    private var rest: [UInt8] = []

    init() {
        stream.initialize(to: z_stream())
        // Negative: the stream has no header.
        isReady = inflateInit2_(stream, -15, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK
    }

    deinit {
        inflateEnd(stream)
        stream.deinitialize(count: 1)
        stream.deallocate()
    }

    /// The text of the next frame. Throws `.invalid` when it cannot be read; nothing after it can be read then.
    mutating func text(of packed: Data) throws(BridgeError) -> String {
        guard isReady else { throw BridgeError(.invalid) }
        var input = [UInt8](packed), out = rest, isBroken = false
        let room = buffer.count
        input.withUnsafeMutableBufferPointer { input in
            stream.pointee.next_in = input.baseAddress
            stream.pointee.avail_in = UInt32(input.count)
            var isFull = true
            while isFull, !isBroken {
                let result = buffer.withUnsafeMutableBufferPointer { buffer in
                    stream.pointee.next_out = buffer.baseAddress
                    stream.pointee.avail_out = UInt32(room)
                    return inflate(stream, Z_SYNC_FLUSH)
                }
                let count = room - Int(stream.pointee.avail_out)
                out += buffer[..<count]
                // The buffer error says that nothing was left to do.
                isBroken = (result != Z_OK && result != Z_BUF_ERROR) || out.count > Unpacker.maxFrame
                isFull = count == room
            }
            isBroken = isBroken || stream.pointee.avail_in > 0
            stream.pointee.next_in = nil
        }
        guard !isBroken else {
            isReady = false
            throw BridgeError(.invalid)
        }
        rest = Array(out.suffix(Unpacker.unfinished(out)))
        return String(decoding: out.dropLast(rest.count), as: UTF8.self)
    }

    /// How many bytes at the end belong to a character that is not complete.
    private static func unfinished(_ bytes: [UInt8]) -> Int {
        for (index, byte) in bytes.suffix(3).reversed().enumerated() where byte & 0b1100_0000 != 0b1000_0000 {
            let length = byte >= 0b1111_0000 ? 4 : byte >= 0b1110_0000 ? 3 : byte >= 0b1100_0000 ? 2 : 1
            return length > index + 1 ? index + 1 : 0
        }
        return 0
    }
}
