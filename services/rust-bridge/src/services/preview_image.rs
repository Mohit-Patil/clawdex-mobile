//! Pictures with fewer pixels, for a chat on a phone. A screenshot has megabytes, and a row of a chat
//! shows it a few hundred points wide.

use super::content::Content;
use image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::FilterType,
    metadata::Orientation,
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits,
};
use std::{
    fs,
    io::{BufReader, Seek, SeekFrom},
    sync::Mutex,
};

/// A picture that is this small is sent as it is.
const SMALL_BYTES: u64 = 96 * 1024;
/// A photo of a phone has 48 million.
const MAX_PIXELS: u64 = 64_000_000;
/// What a picture may take of the memory while it is read.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;
const QUALITY: u8 = 82;

/// One at a time: each can take hundreds of megabytes for a moment.
static ONE: Mutex<()> = Mutex::new(());

pub(super) struct Scaled {
    pub mime: &'static str,
    pub size: (u64, u64),
    pub bytes: Vec<u8>,
}

/// `None` when the file is sent as it is: it is small enough, it moves, or nothing here reads it.
pub(super) fn scaled(
    file: &fs::File,
    content: &Content,
    bytes: u64,
    max_pixel: u32,
) -> Option<Scaled> {
    let format = match content.mime? {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::WebP,
        _ => return None,
    };
    let (width, height) = content.size?;
    if bytes <= SMALL_BYTES || width * height > MAX_PIXELS {
        return None;
    }
    let _one = ONE.lock().unwrap_or_else(|broken| broken.into_inner());
    let picture = read(file, format)?;
    let picture = if picture.width().max(picture.height()) > max_pixel {
        picture.resize(max_pixel, max_pixel, FilterType::Triangle)
    } else {
        picture
    };
    let size = (u64::from(picture.width()), u64::from(picture.height()));
    let (mime, scaled) = write(&picture)?;
    (scaled.len() as u64 <= bytes / 10 * 9).then_some(Scaled {
        mime,
        size,
        bytes: scaled,
    })
}

fn read(mut file: &fs::File, format: ImageFormat) -> Option<DynamicImage> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut reader = ImageReader::with_format(BufReader::new(file), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    Some(picture)
}

/// As a JPEG, unless something of it is transparent.
fn write(picture: &DynamicImage) -> Option<(&'static str, Vec<u8>)> {
    let mut bytes = Vec::new();
    let is_clear = picture.color().has_alpha()
        && picture
            .to_rgba8()
            .pixels()
            .any(|pixel| pixel.0[3] < u8::MAX);
    if is_clear {
        let picture = DynamicImage::ImageRgba8(picture.to_rgba8());
        picture
            .write_with_encoder(PngEncoder::new(&mut bytes))
            .ok()?;
        return Some(("image/png", bytes));
    }
    let encoder = JpegEncoder::new_with_quality(&mut bytes, QUALITY);
    let picture = DynamicImage::ImageRgb8(picture.to_rgb8());
    picture.write_with_encoder(encoder).ok()?;
    Some(("image/jpeg", bytes))
}
