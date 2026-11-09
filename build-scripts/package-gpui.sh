#!/usr/bin/env bash
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_dir/sion-gpui/target-release}"
bash "$repo_dir/build-scripts/run-gpui.sh" --release --build-only
gpui_destination="$repo_dir/dist/gpui"
mkdir -p "$gpui_destination"
gpui_staging="$(mktemp -d "$gpui_destination/.package-XXXXXX")"
trap 'rm -rf -- "$gpui_staging"' EXIT
gpui_bundle="$gpui_staging/sion-gpui"
mkdir -p "$gpui_bundle"
cp "$CARGO_TARGET_DIR/release/sion-gpui" "$gpui_bundle/sion-gpui"
if command -v strip >/dev/null 2>&1; then strip --strip-unneeded "$gpui_bundle/sion-gpui"; fi
cp -a "$CARGO_TARGET_DIR/release/sion-gpui-libs" "$gpui_bundle/sion-gpui-libs"
cp "$repo_dir/docs/migration-gpui.md" "$gpui_bundle/LISEZ-MOI.md"
cp "$repo_dir/docs/video-gpui.md" "$gpui_bundle/LECTEUR-VIDEO.md"
cp "$repo_dir/docs/incident-gpu-gpui-2026-11-09.md" "$gpui_bundle/incident-gpu-gpui-2026-11-09.md"
cp "$repo_dir/sion-gpui/vendor/gpui/LICENSE-APACHE" "$gpui_bundle/GPUI-LICENSE-APACHE"
cp "$repo_dir/sion-gpui/assets/fonts/Outfit-OFL.txt" "$repo_dir/sion-gpui/assets/fonts/Roboto-OFL.txt" \
  "$repo_dir/sion-gpui/assets/fonts/NOTO-OFL.txt" "$repo_dir/sion-gpui/assets/fonts/NOTO-EMOJI-LICENSE.txt" "$gpui_bundle/"
cp "$repo_dir/sion-gpui/assets/EMOJIBASE-LICENSE" "$gpui_bundle/EMOJIBASE-LICENSE"
cp "$repo_dir/LICENSE-MIT" "$repo_dir/LICENSE-APACHE" "$gpui_bundle/"
# Linux distributions provide FFmpeg/ffprobe. Keep the default archive small;
# embedding the existing standalone FFmpeg is an explicit packaging choice.
if [[ "${SION_BUNDLE_FFMPEG:-0}" == 1 && -x "$repo_dir/src-tauri/resources/ffmpeg" ]]; then
  cp "$repo_dir/src-tauri/resources/ffmpeg" "$gpui_bundle/ffmpeg"
fi
cat > "$gpui_bundle/lancer.sh" <<'SH'
#!/usr/bin/env sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PATH="$here:$PATH" exec "$here/sion-gpui" "$@"
SH
chmod +x "$gpui_bundle/lancer.sh"
gpui_archive="$gpui_destination/sion-gpui-linux-$(uname -m).tar.gz"
nice -n 15 tar -C "$gpui_staging" -czf "$gpui_archive" sion-gpui
sha256sum "$gpui_archive" > "$gpui_archive.sha256"
printf 'Archive GPUI : %s\n' "$gpui_archive"
