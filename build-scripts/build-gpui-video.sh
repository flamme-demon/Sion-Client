#!/usr/bin/env bash
# Called within run-gpui.sh's resource scope, before the application build.
set -euo pipefail
video_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
video_target="$1"
video_profile="$2"
video_jobs="$3"
video_args=()
if [[ "$video_profile" == release ]]; then video_args+=(--release); fi
cargo build --locked --jobs "$video_jobs" --manifest-path "$video_root/crates/sion-video/Cargo.toml" \
  --target-dir "$video_target" "${video_args[@]}"
video_libdir="$video_target/$video_profile/sion-gpui-libs"
mkdir -p "$video_libdir"
video_temporary="$(mktemp "$video_libdir/.sion-video-XXXXXX")"
trap 'rm -f -- "$video_temporary"' EXIT
cp "$video_target/$video_profile/libsion_video.so" "$video_temporary"
chmod 755 "$video_temporary"
# Existing processes retain their mapping while a new launch gets this build.
mv -f "$video_temporary" "$video_libdir/libsion_video.so"
