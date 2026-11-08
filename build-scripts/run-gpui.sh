#!/usr/bin/env bash
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
source "$repo_dir/build-scripts/gpui-environment.sh"
cd "$repo_dir/sion-gpui"
gpui_profile=debug
gpui_cargo_args=()
gpui_build_only=false
gpui_test=false
gpui_jobs="${SION_BUILD_JOBS:-4}"
if [[ ! "$gpui_jobs" =~ ^[1-9][0-9]*$ ]]; then
  printf 'SION_BUILD_JOBS doit être un entier positif.\n' >&2
  exit 2
fi
if [[ "${1:-}" == --release ]]; then
  gpui_profile=release
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_dir/sion-gpui/target-release}"
  gpui_cargo_args+=(--release)
  shift
fi
if [[ "${1:-}" == --build-only ]]; then gpui_build_only=true; shift; fi
if [[ "${1:-}" == --test ]]; then gpui_test=true; shift; fi
if "$gpui_test"; then
  # Capture-gate tests share process-wide native audio state.
  export RUST_TEST_THREADS="${RUST_TEST_THREADS:-1}"
  gpui_build=(cargo test --locked --jobs "$gpui_jobs" --bin sion-gpui "${gpui_cargo_args[@]}" "$@")
else
  gpui_build=(cargo build --locked --jobs "$gpui_jobs" --bin sion-gpui "${gpui_cargo_args[@]}")
fi
if command -v nice >/dev/null 2>&1; then gpui_build=(nice -n 15 "${gpui_build[@]}"); fi
if [[ "$(uname -s)" == Linux && "${SION_BUILD_LIMITS:-1}" != 0 ]] && command -v systemd-run >/dev/null 2>&1 && [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
  # Cargo's job limit alone does not bound LLVM/LTO or native build tools.
  # Limit the whole process tree and leave the desktop scheduling priority.
  systemd-run --user --scope --quiet --unit="sion-gpui-build-$$" \
    -p "CPUQuota=${SION_BUILD_CPU_QUOTA:-400%}" \
    -p "MemoryHigh=${SION_BUILD_MEMORY_HIGH:-6G}" \
    -p "MemoryMax=${SION_BUILD_MEMORY_MAX:-12G}" -p IOWeight=10 \
    "${gpui_build[@]}"
else
  "${gpui_build[@]}"
fi
if "$gpui_test"; then exit 0; fi
gpui_binary="${CARGO_TARGET_DIR:-$repo_dir/src-tauri/target}/$gpui_profile/sion-gpui"
if "$gpui_build_only"; then
  printf '%s\n' "$gpui_binary"
else
  exec "$gpui_binary" "$@"
fi
