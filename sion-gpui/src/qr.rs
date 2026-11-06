use anyhow::Result;
use std::sync::Arc;

pub fn image(payload: &[u8]) -> Result<Arc<gpui::RenderImage>> {
    anyhow::ensure!(payload.len() <= 4096, "Données QR trop longues");
    let code = qrcode::QrCode::new(payload)?;
    let size = (code.width() + 8) * 6;
    let mut pixels = image::RgbaImage::from_pixel(size as u32, size as u32, image::Rgba([255; 4]));
    for y in 0..code.width() {
        for x in 0..code.width() {
            if code[(x, y)] == qrcode::Color::Dark {
                for py in (y + 4) * 6..(y + 5) * 6 {
                    for px in (x + 4) * 6..(x + 5) * 6 {
                        pixels.put_pixel(px as u32, py as u32, image::Rgba([0, 0, 0, 255]));
                    }
                }
            }
        }
    }
    Ok(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
        pixels,
    )])))
}
