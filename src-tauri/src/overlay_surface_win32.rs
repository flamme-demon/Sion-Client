//! Surface GDI BGRA commune aux overlays des curseurs et des mèmes.
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
pub(crate) struct Surface {
    pub(crate) dc: HDC,
    bitmap: HBITMAP,
    ancien: HGDIOBJ,
    pub(crate) pixels: *mut u8,
    pub(crate) largeur: i32,
    pub(crate) hauteur: i32,
}

impl Surface {
    /// Create a memory DC and top-down 32-bit DIB. Its stride is exactly width * 4.
    pub(crate) fn new(largeur: i32, hauteur: i32) -> Result<Self, String> {
        unsafe {
            let ecran = GetDC(None);
            let dc = CreateCompatibleDC(Some(ecran));
            ReleaseDC(None, ecran);
            if dc.is_invalid() {
                return Err("DC mémoire indisponible".into());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: largeur,
                    // Negative height selects top-down rows, matching tiny-skia.
                    biHeight: -hauteur,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut pixels, None, 0)
                .map_err(|err| err.to_string())?;
            let ancien = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                ancien,
                pixels: pixels.cast(),
                largeur,
                hauteur,
            })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.ancien);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
