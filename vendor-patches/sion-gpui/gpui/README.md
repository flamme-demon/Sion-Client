# Sion GPUI patch

Source: crates.io `gpui` **0.2.2**, Apache-2.0. Sources and examples retained;
the application and gpui-component use this same version via Cargo patch.

Only three upstream files differ:

- `src/platform.rs`: optional `PlatformAtlas::update`, default unsupported;
  development-only counters for the isolated backpressure regression probe.
- `src/platform/blade/blade_atlas.rs`: overwrite a matching BGRA image tile
  through the existing upload belt; keep its allocation and reference count.
  Keep only the latest CPU pixels per pending tile. Allocate staging buffers
  inside `before_frame`, immediately before submission, so an occluded Wayland
  window cannot accumulate GPU uploads while video decoding keeps running.
  Removing a tile cancels its pending transfer and, when freeing the texture,
  its pending initialization.
- `src/window.rs`: public `reuse_image(previous, next) -> bool` for single-frame
  streaming images, same dimensions. Success transfers the atlas key identity.
  Development builds also expose the pending-transfer counters to the probe.

The caller must not drop the old atlas key after success, and must eventually
drop the last image when closing the stream. Resize, first paint, other renderers
and shared immutable next frames retain the normal image replacement path.
No FFmpeg dependency, shader or graphics backend is added to GPUI.

Regression: `build-scripts/check-gpui-atlas-stall.py`, under the private
Xvfb/Lavapipe runner. The old implementation retains 64 transfers / 225 MiB
for 64 images at 1280×720 without a draw. The corrected implementation retains
one transfer / 3.52 MiB across 2,000 updates, cancels it on image removal, and
resumes painting the latest pixels. Three batches pass. See
`docs/incident-gpu-gpui-2026-11-09.md` for the incident and remaining limits.
