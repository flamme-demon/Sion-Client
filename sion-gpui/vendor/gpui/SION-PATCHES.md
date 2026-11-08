# Sion GPUI patch

Source: crates.io `gpui` **0.2.2**, Apache-2.0. Sources and examples retained;
the application and gpui-component use this same version via Cargo patch.

Only three upstream files differ:

- `src/platform.rs`: optional `PlatformAtlas::update`, default unsupported.
- `src/platform/blade/blade_atlas.rs`: overwrite a matching BGRA image tile
  through the existing upload belt; keep its allocation and reference count.
- `src/window.rs`: public `reuse_image(previous, next) -> bool` for single-frame
  streaming images, same dimensions. Success transfers the atlas key identity.

The caller must not drop the old atlas key after success, and must eventually
drop the last image when closing the stream. Resize, first paint, other renderers
and shared immutable next frames retain the normal image replacement path.
No FFmpeg dependency, shader or graphics backend is added to GPUI.
