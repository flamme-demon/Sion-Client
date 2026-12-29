#!/usr/bin/env bash
# Sion GPUI - Linux -> Windows cross build of the native video module.
#
# Compiles crates/sion-video into `sion_video.dll` (x86_64-pc-windows-gnu) against the
# **static** FFmpeg 9.0.2 prefix of build-ffmpeg-static.sh win64, then puts the module alone in
# <target>/x86_64-pc-windows-gnu/release/sion-gpui-libs, where video_loader looks for it on
# Windows. The DLL only imports system DLLs of Windows: no av*/sw*.dll to ship.
#
# The Windows machine does not compile this module: it only builds sion-gpui.exe (MSVC) and
# packages the DLL produced here.
#
# Variables:
# SION_FFMPEG_STATIC_CACHE  cache of the static build (default
# ~/.cache/sion-gpui/ffmpeg-static)
#   FFMPEG_DIR                win64 prefix already built (skips its build)
#   CARGO_TARGET_DIR          build folder (default <repo>/target-win64)
#   SION_WIN_TARGET           Rust triple (default x86_64-pc-windows-gnu)
#   SION_WINE_PREFIX          Wine prefix of the smoke test
#
# Usage:
#   build-scripts/build-gpui-video-win.sh
#   build-scripts/build-gpui-video-win.sh --smoke   # + Wine smoke test, PATH without ffmpeg
#
# Requires: rustup target add x86_64-pc-windows-gnu, x86_64-w64-mingw32-gcc, nasm,
# clang/libclang (bindgen), wine only for --smoke.
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "$script_dir/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$repo_dir/target-win64}"
rust_target="${SION_WIN_TARGET:-x86_64-pc-windows-gnu}"
jobs="${SION_BUILD_JOBS:-4}"
smoke=false
show_help=false
for argument in "$@"; do
  case "$argument" in
    --smoke) smoke=true ;;
    -h | --help) show_help=true ;;
    *) printf 'Option inconnue : %s\n' "$argument" >&2; exit 2 ;;
  esac
done
if "$show_help"; then
  sed -n '2,26p' "$0"
  exit 0
fi

profile_dir="$target_dir/$rust_target/release"
libs_dir="$profile_dir/sion-gpui-libs"

printf '[win-video] target  = %s\n' "$rust_target"
printf '[win-video] sortie  = %s\n' "$libs_dir"

CARGO_TARGET_DIR="$target_dir" SION_BUILD_JOBS="$jobs" \
  bash "$script_dir/build-gpui-video.sh" win64 "$target_dir" release "$jobs"

module="$libs_dir/sion_video.dll"
[[ -f "$module" ]] || { printf 'sion_video.dll non produit : %s\n' "$module" >&2; exit 1; }

# Proof of autonomy: the DLL only imports system DLLs of Windows (no
# libstdc++-6/libgcc_s_seh-1/libwinpthread-1, no av*/sw*), and only exports the
# versioned ABI sion_video_*.
objdump_tool="$(command -v "${rust_target}-objdump" || command -v x86_64-w64-mingw32-objdump || true)"
if [[ -n "$objdump_tool" ]]; then
  imports="$("$objdump_tool" -p "$module")"
  imports_file="$profile_dir/sion_video-imports.txt"
  printf '%s\n' "$imports" > "$imports_file"
  foreign="$(printf '%s\n' "$imports" | sed -n 's/^\s*DLL Name: \(.*\)$/\1/p' \
    | grep -Eiv '^(KERNEL32|KERNELBASE|USER32|GDI32|ADVAPI32|SHELL32|SHLWAPI|OLE32|OLEAUT32|UUID|BCRYPT|BCRYPTPRIMITIVES|CRYPT32|SECUR32|WS2_32|WSOCK32|PSAPI|VFW32|STRMIIDS|MSVCRT|NTDLL|USERENV|SETUPAPI|WINMM|AVICAP32|MF|MFPLAT|MFREADWRITE|COMDLG32|COMCTL32|DWMAPI|IMM32|MSIMG32|OLEACC|POWRPROF|UXTHEME|VERSION|WLDAP32|WININET|WINTRUST|IPHLPAPI|DNSAPI|NETAPI32|NORMALIZ|RPCRT4|api-ms-win-[a-z0-9-]+)\.dll$' || true)"
  if [[ -n "$foreign" ]]; then
    printf 'sion_video.dll importe des DLL non systeme :\n%s\n' "$foreign" >&2
    exit 1
  fi
  for export in sion_video_check_v1 sion_video_versions_v1 sion_video_info_v1 \
                sion_video_play_v1 sion_video_play_vfr_v1 sion_audio_play_v1 \
                sion_audio_decode_v1 sion_audio_encode_v1 sion_video_remux_v1 \
                sion_video_encoders_v1 sion_video_encode_v1 sion_video_meme_v1 \
                sion_video_cameras_v1 sion_video_camera_v1; do
    grep -q "$export" <<<"$imports" || { printf 'Export manquant : %s\n' "$export" >&2; exit 1; }
  done
  printf '[win-video] imports =\n'
  printf '%s\n' "$imports" | sed -n 's/^\s*DLL Name: /  /p' | sort -u
  printf '[win-video] exports sion_video_*/sion_audio_* : OK\n'
fi

bytes="$(find "$libs_dir" -maxdepth 1 -type f -printf '%s\n' | awk '{total += $1} END {print total + 0}')"
LC_ALL=C awk -v bytes="$bytes" -v dir="$libs_dir" 'BEGIN { printf "[win-video] %s (%.1f MiB)\n", dir, bytes/1048576 }'
ls -l "$libs_dir"

if "$smoke"; then
  command -v wine >/dev/null 2>&1 || { printf 'wine absent : test de fumee impossible.\n' >&2; exit 1; }
  run_dir="$profile_dir/smoke-run"
  rm -rf "$run_dir"
  mkdir -p "$run_dir/out"
  cp "$profile_dir/examples/smoke.exe" "$run_dir/"
  cp "$libs_dir/sion_video.dll" "$run_dir/"
  cp "$repo_dir/crates/sion-video/tests/fixtures/fixture-video-h264.mp4" "$run_dir/"
  export WINEPREFIX="${SION_WINE_PREFIX:-${SION_FFMPEG_STATIC_CACHE:-$HOME/.cache/sion-gpui/ffmpeg-static}/wineprefix}"
  export WINEDEBUG=-all
  # PATH without ffmpeg/ffprobe/ffplay: the smoke test cannot call any external
  # program. All the other tools stay reachable through links.
  smoke_path="$(mktemp -d "${TMPDIR:-/tmp}/sion-wine-path-XXXXXX")"
  trap 'rm -rf -- "$smoke_path"' EXIT
  IFS=':' read -r -a path_entries <<< "$PATH"
  for entry in "${path_entries[@]}"; do
    [[ -d "$entry" ]] || continue
    for file in "$entry"/*; do
      [[ -e "$file" || -L "$file" ]] || continue
      case "$(basename -- "$file")" in ffmpeg | ffprobe | ffplay) continue ;; esac
      ln -sf "$file" "$smoke_path/$(basename -- "$file")" 2>/dev/null || true
    done
  done
  if PATH="$smoke_path" command -v ffmpeg >/dev/null 2>&1; then
    printf 'PATH de fumee encore capable de trouver ffmpeg.\n' >&2
    exit 1
  fi
  printf '[win-video] fumee Wine, PATH sans ffmpeg (%s)\n' "$smoke_path"
  ( cd "$run_dir" && PATH="$smoke_path" wine smoke.exe sion_video.dll fixture-video-h264.mp4 out ) 2>&1 \
    | grep -v -e '^Svt\[' -e 'lsfg-vk'
fi
