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
# --test s'exécute sans programme ffmpeg/ffprobe dans le PATH : la suite doit
# prouver que le client ne dépend que du module lié. Tous les autres outils du
# PATH sont conservés sous forme de liens (cargo, rustc, cc, python3…), seuls
# ffmpeg, ffprobe et ffplay sont omis. SION_TEST_WITH_FFMPEG=1 rétablit le PATH
# d'origine pour un diagnostic ponctuel.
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
# Le module video natif est construit a chaque build GPUI sur Linux.
# Mode par defaut : FFmpeg systeme (dev rapide, aucun telechargement). Pour
# l'archive, SION_VIDEO_FFMPEG=static lie le FFmpeg 9.0.2 STATIQUE de
# build-ffmpeg-static.sh (c'est ce que fait package-gpui.sh) ; `btbn` et
# `lite` sont d'anciens noms, acceptes comme alias. Le module reste isole :
# aucun symbole FFmpeg dans le binaire LiveKit.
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
# Garde des avertissements : `--check` et `--test` sont les modes de
# validation (boucle d'édition et CI), et **tout build release** est validé
# (paquet, `--build-only`, `--check`) : un avertissement ne doit jamais partir
# dans un binaire distribué. `SION_DENY_WARNINGS=1` l'étend à n'importe quel
# mode, ce que la CI pose sur le build de paquet. La sortie cargo y est relue
# par `check-gpui-warnings.py` : un `warning` dans sion-gpui, sion-matrix ou
# sion-video fait échouer la commande, pour qu'un avertissement classé ne
# revienne jamais. Le build de développement (sans option) et le lancement
# restent permissifs : un `unused` transitoire pendant une édition ne doit pas
# casser la compilation de l'utilisateur. SION_ALLOW_WARNINGS=1 rétablit le
# mode permissif en validation (jamais en CI).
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
