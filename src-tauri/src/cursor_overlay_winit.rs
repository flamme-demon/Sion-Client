//! winit overlay host for desktop platforms other than Linux and Windows.
//! The native X11, Wayland and Win32 hosts avoid conflicting with the PIP's
//! single winit EventLoop. Shared state, drawing and pixel conversion live
//! in the parent module; this host owns the window and softbuffer presentation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use softbuffer::{Context, Surface};
use tiny_skia::{Color, Pixmap};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use super::{OverlayState, UserEvent};

/// Create the event loop on its owner thread and return only its Send proxy
/// through a one-shot channel; native event loops themselves may not be Send.
pub(super) fn start(
    state: Arc<Mutex<OverlayState>>,
    thread_alive: Arc<AtomicBool>,
) -> Option<EventLoopProxy<UserEvent>> {
    let (proxy_tx, proxy_rx) = std::sync::mpsc::channel::<Option<EventLoopProxy<UserEvent>>>();

    let state_clone = state.clone();
    let alive_clone = thread_alive.clone();
    thread::Builder::new()
        .name("sion-cursor-overlay".into())
        .spawn(move || {
            let mut builder = EventLoop::<UserEvent>::with_user_event();
            let event_loop = match builder.build() {
                Ok(el) => el,
                Err(err) => {
                    log::warn!("[Sion][CursorOverlay] winit EventLoop build failed: {err:?}");
                    let _ = proxy_tx.send(None);
                    alive_clone.store(false, Ordering::Release);
                    return;
                }
            };
            // Ship the proxy back before we give up control to run_app.
            let _ = proxy_tx.send(Some(event_loop.create_proxy()));

            let mut app = App::new(state_clone);
            if let Err(err) = event_loop.run_app(&mut app) {
                log::warn!("[Sion][CursorOverlay] event loop exited with error: {err:?}");
            }
            alive_clone.store(false, Ordering::Release);
            log::info!("[Sion][CursorOverlay] event loop thread stopped");
        })
        .ok()?;

    match proxy_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Some(p)) => Some(p),
        Ok(None) => {
            log::warn!("[Sion][CursorOverlay] event loop thread failed to initialise");
            None
        }
        Err(err) => {
            log::warn!("[Sion][CursorOverlay] timed out waiting for event-loop proxy: {err:?}");
            None
        }
    }
}

// winit presentation host.

struct App {
    state: Arc<Mutex<OverlayState>>,
    window: Option<Arc<Window>>,
    // softbuffer needs its Context bound to the window; keep both alive.
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    // Canvas-space pixmap, resized to match the window.
    pixmap: Option<Pixmap>,
    last_frame: Instant,
    frame_counter: u64,
    /// Accumulated redraw time for diagnostics.
    redraw_ms_total: u64,
    redraw_count: u64,
}

impl App {
    fn new(state: Arc<Mutex<OverlayState>>) -> Self {
        Self {
            state,
            window: None,
            surface: None,
            pixmap: None,
            last_frame: Instant::now(),
            frame_counter: 0,
            redraw_ms_total: 0,
            redraw_count: 0,
        }
    }

    /// Build the window targeting the primary monitor. Borderless, full
    /// monitor size, transparent, always on top, click-through.
    ///
    /// `primary_monitor()` returns None on Wayland (the concept is
    /// X11-specific — Wayland has no canonical "primary"), so we fall
    /// back to the first available monitor. As a last resort we use a
    /// reasonable default size so the window still appears even on
    /// headless/CI setups.
    fn build_window(&self, event_loop: &ActiveEventLoop) -> Option<Arc<Window>> {
        let mon = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next());
        let (size, pos) = if let Some(m) = mon {
            log::info!(
                "[Sion][CursorOverlay] using monitor {:?} size={:?} pos={:?}",
                m.name(),
                m.size(),
                m.position()
            );
            (
                winit::dpi::PhysicalSize::new(m.size().width, m.size().height),
                winit::dpi::PhysicalPosition::new(m.position().x, m.position().y),
            )
        } else {
            log::warn!("[Sion][CursorOverlay] no monitor reported by winit — falling back to 1920x1080 at (0,0)");
            (
                winit::dpi::PhysicalSize::new(1920u32, 1080u32),
                winit::dpi::PhysicalPosition::new(0i32, 0i32),
            )
        };

        let attrs = WindowAttributes::default()
            .with_title("Sion cursor overlay")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(size)
            .with_position(pos);

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                log::warn!("[Sion][CursorOverlay] create_window failed: {err:?}");
                return None;
            }
        };

        // Click-through: the OS forwards mouse events under the window.
        // winit 0.30 exposes this directly.
        if let Err(err) = window.set_cursor_hittest(false) {
            log::warn!("[Sion][CursorOverlay] set_cursor_hittest(false) failed: {err:?}");
        }

        Some(window)
    }

    fn redraw(&mut self) {
        let (Some(window), Some(surface), Some(pixmap)) = (
            self.window.as_ref(),
            self.surface.as_mut(),
            self.pixmap.as_mut(),
        ) else {
            log::warn!("[Sion][CursorOverlay] redraw skipped — window/surface/pixmap not ready");
            return;
        };

        // Sweep expired entries. Positions are already sampled at ~60 Hz and
        // are painted as received, avoiding another 30–70 ms before capture.
        let now = Instant::now();
        let (cursor_count, click_count) = {
            let mut state = match self.state.lock() {
                Ok(s) => s,
                Err(poisoned) => poisoned.into_inner(),
            };
            state.cursors.retain(|_, c| c.expires_at > now);
            state.clicks.retain(|c| c.expires_at > now);
            (state.cursors.len(), state.clicks.len())
        };

        // Log every ~60 frames (~1s @ 60Hz) when we have something to draw,
        // so the user can see the redraw loop is alive in the log.
        self.frame_counter = self.frame_counter.wrapping_add(1);
        if (cursor_count > 0 || click_count > 0) && self.frame_counter % 60 == 0 {
            log::info!(
                "[Sion][CursorOverlay] frame #{} cursors={} clicks={}",
                self.frame_counter,
                cursor_count,
                click_count,
            );
        }

        // Clear the pixmap (fully transparent).
        pixmap.fill(Color::TRANSPARENT);

        let (ww, wh) = {
            let size = window.inner_size();
            (size.width as f32, size.height as f32)
        };

        super::draw::draw(pixmap, ww, wh, &self.state.lock().unwrap(), now);

        // Blit into the softbuffer surface.
        if let Ok(mut buffer) = surface.buffer_mut() {
            // Repack tiny-skia premultiplied RGBA into softbuffer pixels in parallel;
            // scalar conversion of large surfaces cannot keep up with cursor updates.
            super::repack_rgba_to_bgra_parallel(&mut buffer, pixmap.data());
            let _ = buffer.present();
        }

        self.last_frame = now;
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        // winit 0.30 requires window creation in `resumed`. We don't
        // actually create the window until the first `Show` user event —
        // no point running a window when there's nothing to paint.
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            // Pushes reuse Show as a redraw kick; one sent just after
            // `cursor_overlay_close` must not recreate the window.
            UserEvent::Show if !super::cursor_overlay_is_open() => {}
            UserEvent::Show => {
                if self.window.is_some() {
                    if let Some(w) = &self.window {
                        w.set_visible(true);
                        w.request_redraw();
                    }
                    return;
                }
                let Some(window) = self.build_window(event_loop) else {
                    return;
                };
                // softbuffer context/surface are bound to the window.
                let context = match Context::new(window.clone()) {
                    Ok(c) => c,
                    Err(err) => {
                        log::warn!("[Sion][CursorOverlay] softbuffer context failed: {err:?}");
                        return;
                    }
                };
                let mut surface = match Surface::new(&context, window.clone()) {
                    Ok(s) => s,
                    Err(err) => {
                        log::warn!("[Sion][CursorOverlay] softbuffer surface failed: {err:?}");
                        return;
                    }
                };
                let size = window.inner_size();
                if let (Ok(w), Ok(h)) = (
                    std::num::NonZeroU32::try_from(size.width),
                    std::num::NonZeroU32::try_from(size.height),
                ) {
                    let _ = surface.resize(w, h);
                }
                let pixmap = Pixmap::new(size.width, size.height);
                self.window = Some(window.clone());
                self.surface = Some(surface);
                self.pixmap = pixmap;
                window.request_redraw();
                let pos = window.outer_position().ok();
                log::info!(
                    "[Sion][CursorOverlay] window created size={}x{} pos={:?} pixmap={}",
                    size.width,
                    size.height,
                    pos,
                    if self.pixmap.is_some() {
                        "ok"
                    } else {
                        "ALLOC FAILED"
                    },
                );
            }
            UserEvent::Hide => {
                if let Some(w) = self.window.take() {
                    w.set_visible(false);
                    // Drop the window so the compositor truly releases it.
                    drop(w);
                }
                self.surface = None;
                self.pixmap = None;
                log::info!("[Sion][CursorOverlay] window hidden");
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                // User closed the window (shouldn't happen since it's
                // undecorated, but belt-and-suspenders): hide rather than
                // exit so the loop can reopen it.
                if let Some(w) = &self.window {
                    w.set_visible(false);
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            WindowEvent::RedrawRequested => {
                // Measure redraw cost to diagnose full-screen software rendering overhead.
                let t_redraw = Instant::now();
                self.redraw();
                self.redraw_ms_total += t_redraw.elapsed().as_millis() as u64;
                self.redraw_count += 1;
                if self.redraw_count % 300 == 0 {
                    log::info!(
                        "[Sion][CursorOverlay] redraw {}ms en moyenne ({} frames)",
                        self.redraw_ms_total / self.redraw_count.max(1),
                        self.redraw_count
                    );
                    self.redraw_ms_total = 0;
                    self.redraw_count = 0;
                }
                // Redraw while click ripples animate; otherwise wake only at expiry.
                // Continuous full-screen painting competes with capture and encoding.
                let (animate, wake_at) = {
                    let s = self.state.lock().unwrap();
                    let clicks = !s.clicks.is_empty();
                    let mut wake: Option<Instant> = None;
                    for c in s.cursors.values() {
                        wake = Some(wake.map_or(c.expires_at, |t| t.min(c.expires_at)));
                    }
                    for c in &s.clicks {
                        wake = Some(wake.map_or(c.expires_at, |t| t.min(c.expires_at)));
                    }
                    (clicks, wake)
                };
                // Limit click animation to roughly 30 Hz to bound capture-side CPU usage.
                if animate {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(
                        Instant::now() + Duration::from_millis(33),
                    ));
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                } else if let Some(t) = wake_at {
                    // Queue one redraw for the expiry deadline; it is serviced when the loop wakes.
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(t));
                } else {
                    event_loop.set_control_flow(ControlFlow::Wait);
                }
            }
            WindowEvent::Resized(size) => {
                if let (Some(surface), Ok(w), Ok(h)) = (
                    self.surface.as_mut(),
                    std::num::NonZeroU32::try_from(size.width),
                    std::num::NonZeroU32::try_from(size.height),
                ) {
                    let _ = surface.resize(w, h);
                }
                self.pixmap = Pixmap::new(size.width, size.height);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}
