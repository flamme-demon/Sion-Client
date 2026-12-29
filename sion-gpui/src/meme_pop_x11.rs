//! Window of a meme on X11: the fallback when the compositor does not offer
//! layer-shell (pure X11 session, GNOME on Wayland through XWayland).
//!
//! An ARGB window in `override_redirect`: the window manager does not handle
//! it, so it neither decorates it, nor focuses it, nor pushes it under another
//! one. The input region is emptied by the SHAPE extension: the click goes
//! through, as for the cursor overlay.
//!
//! Known limit: under XWayland, an X11 window does not go above a native
//! Wayland game in full screen. Only the layer-shell host can.

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, ColormapAlloc, ConnectionExt as _, CreateGCAux, CreateWindowAux, ImageFormat,
    PropMode, VisualClass, Window, WindowClass,
};
use crate::cursor_overlay::x11_host::primary_monitor;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub(super) struct FenetreX11 {
    conn: RustConnection,
    fenetre: Window,
    gc: u32,
    palette: u32,
    largeur: u16,
    hauteur: u16,
}

impl FenetreX11 {
    pub(super) fn ouvrir(
        largeur: u32,
        hauteur: u32,
        placer: &mut dyn FnMut(u32, u32) -> (i32, i32),
    ) -> Result<Self, String> {
        let erreur = |e: &dyn std::fmt::Display| format!("X11 : {e}");
        let (conn, ecran_n) = RustConnection::connect(None).map_err(|e| erreur(&e))?;
        let ecran = &conn.setup().roots[ecran_n];
        let racine = ecran.root;
        let (visuel, profondeur) = ecran
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .find_map(|d| {
                d.visuals
                    .iter()
                    .find(|v| v.class == VisualClass::TRUE_COLOR)
                    .map(|v| (v.visual_id, d.depth))
            })
            .ok_or("aucun visuel ARGB 32 bits")?;
        // The main screen, like the cursor overlay; the whole screen when RANDR
        // does not answer.
        let (mx, my, ml, mh) = primary_monitor(&conn, racine)
            .unwrap_or((0, 0, ecran.width_in_pixels, ecran.height_in_pixels));
        let (x, y) = placer(ml as u32, mh as u32);
        let (largeur, hauteur) = (largeur.min(u16::MAX as u32) as u16, hauteur.min(u16::MAX as u32) as u16);

        let fenetre = conn.generate_id().map_err(|e| erreur(&e))?;
        let gc = conn.generate_id().map_err(|e| erreur(&e))?;
        let palette = conn.generate_id().map_err(|e| erreur(&e))?;
        conn.create_colormap(ColormapAlloc::NONE, palette, racine, visuel)
            .map_err(|e| erreur(&e))?;
        conn.create_window(
            profondeur,
            fenetre,
            racine,
            (mx as i32 + x).clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            (my as i32 + y).clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            largeur,
            hauteur,
            0,
            WindowClass::INPUT_OUTPUT,
            visuel,
            &CreateWindowAux::new()
                .background_pixel(0)
                .border_pixel(0)
                .colormap(palette)
                .override_redirect(1),
        )
        .map_err(|e| erreur(&e))?;
        conn.create_gc(gc, fenetre, &CreateGCAux::new())
            .map_err(|e| erreur(&e))?;
        conn.change_property8(PropMode::REPLACE, fenetre, AtomEnum::WM_NAME, AtomEnum::STRING, b"Sion meme")
            .map_err(|e| erreur(&e))?;
        let pid_atom = conn.intern_atom(false, b"_NET_WM_PID")
            .map_err(|e| erreur(&e))?.reply().map_err(|e| erreur(&e))?.atom;
        conn.change_property32(PropMode::REPLACE, fenetre, pid_atom, AtomEnum::CARDINAL, &[std::process::id()])
            .map_err(|e| erreur(&e))?;
        if conn
            .extension_information(shape::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some()
        {
            conn.shape_rectangles(
                shape::SO::SET,
                shape::SK::INPUT,
                ClipOrdering::UNSORTED,
                fenetre,
                0,
                0,
                &[],
            )
            .map_err(|e| erreur(&e))?;
        }
        conn.map_window(fenetre).map_err(|e| erreur(&e))?;
        conn.flush().map_err(|e| erreur(&e))?;
        Ok(Self {
            conn,
            fenetre,
            gc,
            palette,
            largeur,
            hauteur,
        })
    }

    /// `bgra`: in little-endian, it is the 32-bit ARGB of the visual.
    pub(super) fn presenter(&mut self, bgra: &[u8]) -> Result<(), String> {
        self.conn
            .put_image(
                ImageFormat::Z_PIXMAP,
                self.fenetre,
                self.gc,
                self.largeur,
                self.hauteur,
                0,
                0,
                0,
                32,
                bgra,
            )
            .map_err(|e| format!("X11 : {e}"))?;
        self.conn.flush().map_err(|e| format!("X11 : {e}"))
    }
}

impl Drop for FenetreX11 {
    fn drop(&mut self) {
        let _ = self.conn.free_gc(self.gc);
        let _ = self.conn.destroy_window(self.fenetre);
        let _ = self.conn.free_colormap(self.palette);
        let _ = self.conn.flush();
    }
}
