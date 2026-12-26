#!/usr/bin/env bash
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
source "$repo_dir/build-scripts/gpui-environment.sh"
cd "$repo_dir/sion-gpui"
gpui_profile=debug
gpui_cargo_args=()
gpui_build_only=false
gpui_test=false
gpui_check=false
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
# Type-check every target (including the inline `#[cfg(test)]` modules) without
# codegen or linking: the fast validation loop between edits.
if [[ "${1:-}" == --check ]]; then gpui_check=true; shift; fi
if "$gpui_test"; then
  # Capture-gate tests share process-wide native audio state.
  export RUST_TEST_THREADS="${RUST_TEST_THREADS:-1}"
  gpui_build=(cargo test --locked --jobs "$gpui_jobs" --bin sion-gpui "${gpui_cargo_args[@]}" "$@")
elif "$gpui_check"; then
  gpui_build=(cargo check --locked --jobs "$gpui_jobs" --bin sion-gpui --all-targets "${gpui_cargo_args[@]}" "$@")
else
  gpui_build=(cargo build --locked --jobs "$gpui_jobs" --bin sion-gpui "${gpui_cargo_args[@]}")
fi
if command -v nice >/dev/null 2>&1; then gpui_build=(nice -n 15 "${gpui_build[@]}"); fi
# --test runs without an ffmpeg/ffprobe program in the PATH: the suite must
# prove that the client only depends on the linked module. All the other tools
# of the PATH are kept as links (cargo, rustc, cc, python3…), only ffmpeg,
# ffprobe and ffplay are left out. SION_TEST_WITH_FFMPEG=1 gives the original
# PATH back for a one-off diagnosis.
if "$gpui_test" && [[ "${SION_TEST_WITH_FFMPEG:-0}" != 1 ]]; then
  gpui_test_path="$(mktemp -d "${TMPDIR:-/tmp}/sion-gpui-path-XXXXXX")"
  trap 'rm -rf -- "$gpui_test_path"' EXIT
  IFS=':' read -r -a gpui_path_entries <<< "$PATH"
  for gpui_path_entry in "${gpui_path_entries[@]}"; do
    [[ -d "$gpui_path_entry" ]] || continue
    for gpui_path_file in "$gpui_path_entry"/*; do
      [[ -e "$gpui_path_file" || -L "$gpui_path_file" ]] || continue
      case "$(basename -- "$gpui_path_file")" in ffmpeg|ffprobe|ffplay) continue ;; esac
      ln -sf "$gpui_path_file" "$gpui_test_path/$(basename -- "$gpui_path_file")" 2>/dev/null || true
    done
  done
  export PATH="$gpui_test_path"
  if command -v ffmpeg >/dev/null 2>&1 || command -v ffprobe >/dev/null 2>&1; then
    printf 'PATH de test encore capable de trouver ffmpeg/ffprobe.\n' >&2
    exit 1
  fi
  printf '[run-gpui] tests sans ffmpeg/ffprobe dans le PATH\n'
fi
gpui_limited_build() {
  local gpui_stage="$1"
  shift
  if [[ "$(uname -s)" == Linux && "${SION_BUILD_LIMITS:-1}" != 0 ]] && command -v systemd-run >/dev/null 2>&1 && [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
  # Cargo's job limit alone does not bound LLVM/LTO or native build tools.
  # Limit the whole process tree and leave the desktop scheduling priority.
  systemd-run --user --scope --quiet --unit="sion-gpui-build-$$-$gpui_stage" \
    -p "CPUQuota=${SION_BUILD_CPU_QUOTA:-400%}" \
    -p "MemoryHigh=${SION_BUILD_MEMORY_HIGH:-6G}" \
    -p "MemoryMax=${SION_BUILD_MEMORY_MAX:-12G}" -p IOWeight=10 \
    "$@"
  else
    "$@"
  fi
}
# The native video module is built with each GPUI build on Linux. Default mode:
# FFmpeg of the system (fast development, no download). For the archive,
# SION_VIDEO_FFMPEG=static links the STATIC FFmpeg 9.0.2 of
# build-ffmpeg-static.sh (that is what package-gpui.sh does); `btbn` and `lite`
# are former names, accepted as aliases. The module stays isolated: no FFmpeg
# symbol in the LiveKit binary.
gpui_video_mode="${SION_VIDEO_FFMPEG:-system}"
if [[ "$(uname -s)" == Linux && -z "${CARGO_BUILD_TARGET:-}" && "${SION_BUILD_NATIVE_VIDEO:-1}" != 0 ]] && \
    { [[ "$gpui_video_mode" == static || "$gpui_video_mode" == btbn || "$gpui_video_mode" == lite ]] || \
      { command -v pkg-config >/dev/null 2>&1 && pkg-config --exists libavformat libavcodec libavutil libavfilter libavdevice libswscale libswresample; }; }; then
  gpui_video_args=()
  case "$gpui_video_mode" in
    static | btbn | lite) gpui_video_args+=(--static) ;;
    *) gpui_video_args+=(--system) ;;
  esac
  gpui_limited_build video nice -n 15 bash "$repo_dir/build-scripts/build-gpui-video.sh" \
    "${gpui_video_args[@]}" "${CARGO_TARGET_DIR:-$repo_dir/src-tauri/target}" "$gpui_profile" "$gpui_jobs"
fi
# Guard of the warnings: `--check` and `--test` are the validation modes
# (editing loop and CI), and **every release build** is validated (package,
# `--build-only`, `--check`): a warning must never leave in a distributed
# binary. `SION_DENY_WARNINGS=1` extends it to any mode, which the CI sets on
# the package build. The cargo output is read there by `check-gpui-warnings.py`:
# a `warning` in sion-gpui, sion-matrix or sion-video makes the command fail, so
# that a warning once settled never comes back. The development build (without
# an option) and the start stay permissive: a passing `unused` during an edit
# must not break the compilation. SION_ALLOW_WARNINGS=1 gives the permissive
# mode back in validation (never in CI).
gpui_warning_log=""
gpui_warn_guard=false
if "$gpui_check" || "$gpui_test" || [[ "$gpui_profile" == release ]] || [[ "${SION_DENY_WARNINGS:-0}" == 1 ]]; then
  gpui_warn_guard=true
fi
if "$gpui_warn_guard" && [[ "${SION_ALLOW_WARNINGS:-0}" != 1 ]] && command -v python3 >/dev/null 2>&1; then
  gpui_warning_log="$(mktemp "${TMPDIR:-/tmp}/sion-gpui-warnings-XXXXXX")"
fi
if [[ -n "$gpui_warning_log" ]]; then
  set +e
  gpui_limited_build app "${gpui_build[@]}" 2>&1 | tee "$gpui_warning_log"
  gpui_build_status=${PIPESTATUS[0]}
  set -e
  if [[ "$gpui_build_status" -ne 0 ]]; then
    rm -f -- "$gpui_warning_log"
    exit "$gpui_build_status"
  fi
  if ! python3 "$repo_dir/build-scripts/check-gpui-warnings.py" --log "$gpui_warning_log"; then
    rm -f -- "$gpui_warning_log"
    exit 1
  fi
  rm -f -- "$gpui_warning_log"
else
  gpui_limited_build app "${gpui_build[@]}"
fi
if "$gpui_check" || "$gpui_test"; then exit 0; fi
gpui_binary="${CARGO_TARGET_DIR:-$repo_dir/src-tauri/target}/$gpui_profile/sion-gpui"
if "$gpui_build_only"; then
  printf '%s\n' "$gpui_binary"
else
  exec "$gpui_binary" "$@"
fi
