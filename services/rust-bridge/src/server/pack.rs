//! Frames for an app that accepts `deflate` (docs/bridge-protocol.md, section 1.1).

use flate2::{Compress, Compression, FlushCompress};

/// Packs the frames of one socket. They are one raw DEFLATE stream, so what an earlier frame said
/// costs next to nothing when a later one says it again. After each frame the stream is flushed.
pub struct Packer(Compress);

impl Packer {
    pub fn new() -> Self {
        Self(Compress::new(Compression::default(), false))
    }

    pub fn pack(&mut self, frame: &str) -> Result<Vec<u8>, String> {
        let mut rest = frame.as_bytes();
        let mut packed = Vec::with_capacity(rest.len() / 4 + 64);
        loop {
            let before = self.0.total_in();
            let done = self.0.compress_vec(rest, &mut packed, FlushCompress::Sync);
            done.map_err(|error| error.to_string())?;
            rest = &rest[(self.0.total_in() - before) as usize..];
            // With room left there is nothing more to come.
            if rest.is_empty() && packed.len() < packed.capacity() {
                return Ok(packed);
            }
            packed.reserve(packed.capacity().max(64));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::{Decompress, FlushDecompress};

    /// The other end.
    pub(crate) struct Unpacker(Decompress);

    impl Unpacker {
        pub(crate) fn new() -> Self {
            Self(Decompress::new(false))
        }

        pub(crate) fn unpack(&mut self, packed: &[u8]) -> String {
            let mut text = Vec::with_capacity(1_048_576);
            let done = self
                .0
                .decompress_vec(packed, &mut text, FlushDecompress::Sync);
            done.unwrap();
            String::from_utf8(text).unwrap()
        }
    }

    #[test]
    fn each_frame_can_be_read_when_it_is_there() {
        let mut packer = Packer::new();
        let mut unpacker = Unpacker::new();
        // Not repetitive, so that it takes more room than was guessed.
        let mut seed = 7_u32;
        let noise = (0..200_000).map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            char::from(b' ' + (seed >> 16) as u8 % 90)
        });
        let frames = [
            "{}".to_string(),
            noise.collect(),
            String::new(),
            "ä".repeat(100_000),
        ];
        for frame in &frames {
            let packed = packer.pack(frame).unwrap();
            assert_eq!(&unpacker.unpack(&packed), frame);
        }
    }

    #[test]
    fn what_was_said_before_costs_little() {
        let frame =
            r#"{"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"codex:1"}}"#;
        let mut packer = Packer::new();
        let first = packer.pack(frame).unwrap().len();
        let second = packer.pack(frame).unwrap().len();
        assert!(second < 24 && second < first / 3, "{first}, then {second}");
    }
}
