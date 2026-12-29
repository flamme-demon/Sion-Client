//! Pictures put upright when they are decoded.
//!
//! A phone always writes its photos the way its sensor lies, with an EXIF tag
//! that tells how to turn them. The `image` crate reads the tag but does not
//! apply it: every decoding of a picture chosen or received by the user goes
//! through here, otherwise a photo taken upright shows lying on its side.

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageReader, ImageResult, Limits};
use std::io::{BufRead, Cursor, Seek};

/// Picture as it is stored, and the turn left to apply: a caller that reduces
/// it first then turns far fewer pixels.
pub fn decode<R: BufRead + Seek>(
    mut reader: ImageReader<R>,
    mut limits: Limits,
) -> ImageResult<(DynamicImage, Orientation)> {
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    // Same guard as `ImageReader::decode`: refused before the allocation.
    limits.reserve(decoder.total_bytes())?;
    // A damaged tag must not hide a readable picture.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((DynamicImage::from_decoder(decoder)?, orientation))
}

/// `image::load_from_memory`, upright.
pub fn load(bytes: &[u8]) -> ImageResult<DynamicImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let (mut image, orientation) = decode(reader, Limits::default())?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// Size of the picture once upright, without decoding its pixels.
pub fn dimensions<R: BufRead + Seek>(reader: ImageReader<R>) -> ImageResult<(u32, u32)> {
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    Ok(match decoder.orientation() {
        Ok(
            Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH,
        ) => (height, width),
        _ => (width, height),
    })
}

/// JPEG of `width`×`height` as stored, red on its left half and blue on its
/// right half, with an EXIF orientation tag.
#[cfg(test)]
pub fn tagged_jpeg(width: u32, height: u32, orientation: u8) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(width, height, |x, _| {
        image::Rgb(if x < width / 2 { [220, 20, 20] } else { [20, 20, 220] })
    });
    let mut plain = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut plain, 95)
        .encode_image(&picture)
        .unwrap();
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend((exif.len() as u16 + 2).to_be_bytes());
    jpeg.extend(exif);
    jpeg.extend(&plain[2..]);
    jpeg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_red(image: &image::RgbaImage, x: u32, y: u32) -> bool {
        let pixel = image.get_pixel(x, y).0;
        pixel[0] > 150 && pixel[2] < 100
    }

    #[test]
    fn une_photo_de_telephone_est_remise_droite() {
        // (tag, size, a point of the red half, a point of the blue half)
        for (tag, size, red, blue) in [
            (1, (80, 40), (5, 20), (75, 20)),
            (2, (80, 40), (75, 20), (5, 20)),
            (3, (80, 40), (75, 20), (5, 20)),
            (6, (40, 80), (20, 5), (20, 75)),
            (8, (40, 80), (20, 75), (20, 5)),
        ] {
            let jpeg = tagged_jpeg(80, 40, tag);
            let image = load(&jpeg).unwrap().to_rgba8();
            assert_eq!(image.dimensions(), size, "tag {tag}");
            assert!(is_red(&image, red.0, red.1), "tag {tag}");
            assert!(!is_red(&image, blue.0, blue.1), "tag {tag}");
            let reader = ImageReader::new(Cursor::new(&jpeg)).with_guessed_format().unwrap();
            assert_eq!(dimensions(reader).unwrap(), size, "tag {tag}");
        }
    }

    #[test]
    fn la_limite_de_memoire_reste_verifiee_avant_le_decodage() {
        let jpeg = tagged_jpeg(80, 40, 6);
        let reader = ImageReader::new(Cursor::new(&jpeg)).with_guessed_format().unwrap();
        let mut limits = Limits::default();
        limits.max_alloc = Some(1000);
        assert!(decode(reader, limits).is_err());
    }
}
