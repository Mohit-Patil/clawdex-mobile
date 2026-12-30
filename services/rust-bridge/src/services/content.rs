//! What a file holds, judged by its bytes and never by its name.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

/// So much of a file says whether it is text.
const HEAD_BYTES: u64 = 8 * 1024;

/// A photo has its size after about ten segments. Longer is not worth the time.
const JPEG_SEGMENTS: usize = 200;

#[derive(Debug, PartialEq, Eq)]
pub struct Content {
    /// `None` when nothing here knows such bytes.
    pub mime: Option<&'static str>,
    /// The head holds a zero byte or is not UTF-8.
    pub binary: bool,
    /// Width and height of a picture in pixels, as it is shown.
    pub size: Option<(u64, u64)>,
}

impl Content {
    pub fn of(file: &mut (impl Read + Seek)) -> io::Result<Self> {
        file.seek(SeekFrom::Start(0))?;
        let mut head = Vec::new();
        file.by_ref().take(HEAD_BYTES).read_to_end(&mut head)?;

        let more = head.len() as u64 == HEAD_BYTES;
        let binary = match std::str::from_utf8(&head) {
            Ok(text) => text.contains('\0'),
            // The end of the head can cut a letter in two.
            Err(error) => !more || error.error_len().is_some() || head.contains(&0),
        };
        let mime = match picture(&head) {
            None if head.starts_with(b"%PDF-") => Some("application/pdf"),
            None if !binary => Some("text/plain"),
            picture => picture,
        };
        let size = match mime {
            Some("image/png") => Some((big(&head, 16, 4), big(&head, 20, 4))),
            Some("image/gif") => Some((little(&head, 6, 2), little(&head, 8, 2))),
            Some("image/webp") => webp_size(&head),
            // A broken picture has no size, and that is all there is to say about it here.
            Some("image/jpeg") => jpeg_size(file).unwrap_or(None),
            _ => None,
        };
        Ok(Self {
            mime,
            binary,
            size: size.filter(|(width, height)| *width > 0 && *height > 0),
        })
    }
}

fn picture(head: &[u8]) -> Option<&'static str> {
    match head {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => match brand.get(..4)? {
            b"heic" | b"heix" | b"hevc" | b"hevx" => Some("image/heic"),
            b"mif1" | b"msf1" => Some("image/heif"),
            b"avif" | b"avis" => Some("image/avif"),
            _ => None,
        },
        _ => None,
    }
}

/// A number whose first byte is the highest. 0 when the bytes end before it does.
fn big(bytes: &[u8], at: usize, length: usize) -> u64 {
    let number = bytes.get(at..at + length).unwrap_or_default();
    number
        .iter()
        .fold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

/// A number whose first byte is the lowest.
fn little(bytes: &[u8], at: usize, length: usize) -> u64 {
    let number = bytes.get(at..at + length).unwrap_or_default();
    number
        .iter()
        .rfold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

fn webp_size(head: &[u8]) -> Option<(u64, u64)> {
    let head = head.get(..30)?;
    match &head[12..16] {
        b"VP8X" => Some((little(head, 24, 3) + 1, little(head, 27, 3) + 1)),
        b"VP8L" => {
            let sizes = little(head, 21, 4);
            Some(((sizes & 0x3fff) + 1, (sizes >> 14 & 0x3fff) + 1))
        }
        b"VP8 " => Some((little(head, 26, 2) & 0x3fff, little(head, 28, 2) & 0x3fff)),
        _ => None,
    }
}

/// A JPEG is a row of segments. One of them has the size, and one before it can say that the
/// picture lies on its side.
fn jpeg_size(file: &mut (impl Read + Seek)) -> io::Result<Option<(u64, u64)>> {
    file.seek(SeekFrom::Start(2))?;
    let mut file = BufReader::new(file);
    let mut on_its_side = false;
    for _ in 0..JPEG_SEGMENTS {
        let mut start = [0; 4];
        file.read_exact(&mut start)?;
        let [0xff, kind, ..] = start else {
            return Ok(None);
        };
        let length = big(&start, 2, 2).saturating_sub(2);
        match kind {
            0xc0..=0xcf if !matches!(kind, 0xc4 | 0xc8 | 0xcc) => {
                let mut frame = [0; 5];
                file.read_exact(&mut frame)?;
                let (height, width) = (big(&frame, 1, 2), big(&frame, 3, 2));
                return Ok(Some(if on_its_side {
                    (height, width)
                } else {
                    (width, height)
                }));
            }
            0xe1 => {
                let mut exif = vec![0; length as usize];
                file.read_exact(&mut exif)?;
                on_its_side |= lies_on_its_side(&exif).unwrap_or(false);
            }
            // Here the picture itself begins, or this is no JPEG.
            0x00..=0xbf | 0xd0..=0xda => return Ok(None),
            _ => file.seek_relative(length as i64)?,
        }
    }
    Ok(None)
}

/// Phones store a photo as the sensor saw it, with a note on how to turn it.
fn lies_on_its_side(exif: &[u8]) -> Option<bool> {
    let tiff = exif.strip_prefix(b"Exif\0\0")?;
    let number = match tiff.get(..2)? {
        b"II" => little,
        b"MM" => big,
        _ => return None,
    };
    let notes = tiff.get(number(tiff, 4, 4) as usize..)?;
    let count = number(notes, 0, 2) as usize;
    let mut notes = notes.get(2..)?.as_chunks::<12>().0.iter().take(count);
    let orientation = notes.find(|note| number(*note, 0, 2) == 0x0112)?;
    Some((5..=8).contains(&number(orientation, 8, 2)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn content(bytes: &[u8]) -> Content {
        Content::of(&mut Cursor::new(bytes)).unwrap()
    }

    fn size(bytes: &[u8]) -> Option<(u64, u64)> {
        content(bytes).size
    }

    /// Two bytes, the highest first.
    fn two(number: usize) -> [u8; 2] {
        (number as u16).to_be_bytes()
    }

    fn segment(kind: u8, content: &[u8]) -> Vec<u8> {
        [&[0xff, kind], &two(content.len() + 2)[..], content].concat()
    }

    /// The segment with the size of a picture.
    fn frame(kind: u8, width: usize, height: usize) -> Vec<u8> {
        segment(
            kind,
            &[&[8], &two(height)[..], &two(width), &[3; 10]].concat(),
        )
    }

    fn jpeg(segments: &[Vec<u8>]) -> Vec<u8> {
        [
            vec![0xff, 0xd8],
            segments.concat(),
            vec![0xff, 0xda, 0, 2, 1, 2, 3],
        ]
        .concat()
    }

    /// Exif data with an unimportant note and the orientation.
    fn exif(orientation: u8) -> [Vec<u8>; 2] {
        let little = [
            b"Exif\0\0II*\0\x08\0\0\0\x02\0".as_slice(),
            b"\x0f\x01\x02\0\x01\0\0\0A\0\0\0",
            b"\x12\x01\x03\0\x01\0\0\0",
            &[orientation, 0, 0, 0],
        ];
        let big = [
            b"Exif\0\0MM\0*\0\0\0\x08\0\x02".as_slice(),
            b"\x01\x0f\0\x02\0\0\0\x01A\0\0\0",
            b"\x01\x12\0\x03\0\0\0\x01",
            &[0, orientation, 0, 0],
        ];
        [
            segment(0xe1, &little.concat()),
            segment(0xe1, &big.concat()),
        ]
    }

    #[test]
    fn text_is_told_from_other_bytes() {
        let plain = |mime, binary| Content {
            mime,
            binary,
            size: None,
        };
        assert_eq!(content(b""), plain(Some("text/plain"), false));
        assert_eq!(
            content("fn main() { \"grüße\" }".as_bytes()),
            plain(Some("text/plain"), false)
        );
        assert_eq!(
            content(b"<svg xmlns=\"\"/>"),
            plain(Some("text/plain"), false)
        );
        assert_eq!(content(b"zero \0 byte"), plain(None, true));
        assert_eq!(content(b"latin gr\xfc\xdfe"), plain(None, true));
        assert_eq!(
            content(b"%PDF-1.7 ..."),
            plain(Some("application/pdf"), false)
        );
        assert_eq!(
            content(b"\0\0\0\x18ftypheic\0"),
            plain(Some("image/heic"), true)
        );
    }

    #[test]
    fn a_letter_on_the_edge_of_the_head_does_not_make_a_file_binary() {
        for before in 8_185..8_195 {
            let text = "x".repeat(before) + "€ and more";
            assert!(!content(text.as_bytes()).binary, "{before}");
        }
        // At the end of a file half a letter is an error.
        assert!(content(&"x€".as_bytes()[..3]).binary);
        let late = ["x".repeat(8_192).as_bytes(), b"\0"].concat();
        assert!(!content(&late).binary);
    }

    #[test]
    fn a_picture_is_measured() {
        let png = [
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
            &[0, 0, 4, 0x92, 0, 0, 9, 0xe4],
        ];
        assert_eq!(size(&png.concat()), Some((1170, 2532)));
        assert_eq!(size(b"GIF89a\x20\x03\x58\x02\0"), Some((800, 600)));
        let webp = |chunk: &[u8]| [b"RIFF\0\0\0\0WEBP", chunk, &[0; 8]].concat();
        let lossy = webp(b"VP8 \0\0\0\0\x30\x01\0\x9d\x01\x2a\x20\x43\x58\x02");
        assert_eq!(size(&lossy), Some((800, 600)));
        let lossless = webp(b"VP8L\0\0\0\0\x2f\x1f\xc3\x95\0");
        assert_eq!(size(&lossless), Some((800, 600)));
        let extended = webp(b"VP8X\x0a\0\0\0\x10\0\0\0\x1f\x03\0\x57\x02\0");
        assert_eq!(size(&extended), Some((800, 600)));

        // The size comes after tables and thumbnails, which hold sizes of their own.
        let thumbnail = segment(0xe0, &frame(0xc0, 160, 120));
        let big = segment(0xe2, &[0; 65_533]);
        let tables = segment(0xc4, &[1; 200]);
        for kind in [0xc0, 0xc2] {
            let photo = [
                thumbnail.clone(),
                big.clone(),
                big.clone(),
                tables.clone(),
                frame(kind, 800, 600),
            ];
            assert_eq!(size(&jpeg(&photo)), Some((800, 600)));
        }
    }

    #[test]
    fn a_photo_that_is_shown_turned_has_the_size_it_is_shown_in() {
        for (orientation, shown) in [
            (1, (800, 600)),
            (3, (800, 600)),
            (6, (600, 800)),
            (8, (600, 800)),
        ] {
            for exif in exif(orientation) {
                let photo = jpeg(&[exif, frame(0xc0, 800, 600)]);
                assert_eq!(size(&photo), Some(shown), "orientation {orientation}");
            }
        }
    }

    #[test]
    fn a_broken_picture_has_no_size_and_is_still_a_picture() {
        let whole = jpeg(&[exif(6)[0].clone(), frame(0xc0, 800, 600)]);
        for end in 3..whole.len() {
            let content = content(&whole[..end]);
            assert_eq!(content.mime, Some("image/jpeg"));
            // The size is the last thing in the first 55 bytes.
            assert_eq!(content.size.is_some(), end >= 55, "{end}");
        }
        let endless = segment(0xe5, &[]).repeat(100_000);
        for broken in [
            [b"\xff\xd8".to_vec(), endless].concat(),
            jpeg(&[frame(0xc0, 0, 600)]),
            jpeg(&[]),
            b"\xff\xd8\xff\xff\xff\xff\xff\xff".to_vec(),
            b"\xff\xd8\xff\xe1\0\0Exif\0\0II".to_vec(),
            jpeg(&[segment(0xe1, b"Exif\0\0II*\0\xff\xff\xff\xff")]),
        ] {
            assert_eq!(size(&broken), None);
            assert_eq!(content(&broken).mime, Some("image/jpeg"));
        }
        assert_eq!(size(b"\x89PNG\r\n\x1a\n\0\0"), None);
        assert_eq!(size(b"RIFF\0\0\0\0WEBPVP8X"), None);
    }
}
