#!/usr/bin/env bash
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
source "$repo_dir/build-scripts/gpui-environment.sh"
cd "$repo_dir/sion-gpui"
gpui_profile=debug
gpui_cargo_args=()
gpui_build_only=false
if [[ "${1:-}" == --release ]]; then
  gpui_profile=release
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_dir/sion-gpui/target-release}"
  gpui_cargo_args+=(--release)
  shift
fi
if [[ "${1:-}" == --build-only ]]; then gpui_build_only=true; shift; fi
if command -v nice >/dev/null 2>&1; then
  nice -n 15 cargo build --locked --jobs 1 --bin sion-gpui "${gpui_cargo_args[@]}"
else
  cargo build --locked --jobs 1 --bin sion-gpui "${gpui_cargo_args[@]}"
fi
gpui_binary="${CARGO_TARGET_DIR:-$repo_dir/src-tauri/target}/$gpui_profile/sion-gpui"
if "$gpui_build_only"; then
  printf '%s\n' "$gpui_binary"
else
  exec "$gpui_binary" "$@"
fi
