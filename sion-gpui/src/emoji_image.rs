//! Color glyphs come from the bundled Noto bitmap strike. Rendering them as
//! images avoids platform text backends substituting monochrome/missing glyphs.
use std::sync::Arc;

pub fn render(value: &str) -> Option<Arc<gpui::RenderImage>> {
    let face =
        rustybuzz::Face::from_slice(include_bytes!("../assets/fonts/noto-color-emoji.ttf"), 0)?;
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(value);
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(&face, &[], buffer);
    if shaped.glyph_infos().len() != 1 {
        return None;
    }
    let glyph = rustybuzz::ttf_parser::GlyphId(shaped.glyph_infos()[0].glyph_id.try_into().ok()?);
    let bitmap = face.glyph_raster_image(glyph, 128)?;
    if bitmap.format != rustybuzz::ttf_parser::RasterImageFormat::PNG {
        return None;
    }
    crate::media::decode_image(bitmap.data.to_vec(), 128).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn color_emoji_include_skin_tones_zwj_flags_and_variation_selectors() {
        for value in ["🤣", "👍🏽", "👩‍💻", "🇫🇷", "❤️"] {
            assert!(super::render(value).is_some(), "missing {value}");
        }
        assert!(super::render("not an emoji").is_none());
    }
}
