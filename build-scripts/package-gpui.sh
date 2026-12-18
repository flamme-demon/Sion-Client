#!/usr/bin/env bash
# Archive Linux autonome de Sion GPUI.
#
# Le module video `sion-gpui-libs/libsion_video.so` contient FFmpeg 9.0.2 lite
# en STATIQUE (tiers compris : dav1d, libvpx, opus, libwebp+sharpyuv, SVT-AV1,
# aom, OpenH264). `sion-gpui-libs/` ne porte donc plus aucune bibliotheque
# FFmpeg : uniquement le module, sa licence, la trace du build statique et les
# DLL ASR. Aucun programme ffmpeg/ffprobe n'est embarque : le client ne lance
# plus aucun outil externe.
#
# Le build se fait dans CARGO_TARGET_DIR (defaut sion-gpui/target-release).
# Le prefixe FFmpeg statique vient de build-scripts/build-ffmpeg-static.sh
# (construit a la demande par build-gpui-video.sh).
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
gpui_ffmpeg="${SION_GPUI_FFMPEG:-static}"
gpui_args=()
while (( $# > 0 )); do
  case "$1" in
    --ffmpeg) gpui_ffmpeg="${2:-}"; shift 2 ;;
    --ffmpeg=*) gpui_ffmpeg="${1#*=}"; shift ;;
    *) gpui_args+=("$1"); shift ;;
  esac
done
case "$gpui_ffmpeg" in
  static) ;;
  lite | btbn)
    printf 'Le mode FFmpeg « %s » (bibliotheques partagees) est supprime :\n' "$gpui_ffmpeg" >&2
    printf 'le paquet livre le FFmpeg 9.0.2 statique. Utiliser --ffmpeg static.\n' >&2
    exit 2
    ;;
  *)
    printf 'Mode FFmpeg de paquet inconnu : %s (attendu static).\n' "$gpui_ffmpeg" >&2
    exit 2
    ;;
esac
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo_dir/sion-gpui/target-release}"
export SION_VIDEO_FFMPEG="$gpui_ffmpeg"
printf '[package-gpui] FFmpeg du paquet : %s (module self-contained)\n' "$gpui_ffmpeg"
bash "$repo_dir/build-scripts/run-gpui.sh" --release --build-only "${gpui_args[@]}"
gpui_destination="$repo_dir/dist/gpui"
mkdir -p "$gpui_destination"
gpui_staging="$(mktemp -d "$gpui_destination/.package-XXXXXX")"
trap 'rm -rf -- "$gpui_staging"' EXIT
gpui_bundle="$gpui_staging/sion-gpui"
mkdir -p "$gpui_bundle"

gpui_libs="$CARGO_TARGET_DIR/release/sion-gpui-libs"
gpui_module="$gpui_libs/libsion_video.so"
gpui_missing=()
[[ -f "$gpui_module" ]] || gpui_missing+=("sion-gpui-libs/libsion_video.so")
[[ -f "$gpui_libs/FFMPEG-STATIC.txt" ]] || gpui_missing+=("sion-gpui-libs/FFMPEG-STATIC.txt")
[[ -f "$gpui_libs/FFMPEG-LICENSE.txt" ]] || gpui_missing+=("sion-gpui-libs/FFMPEG-LICENSE.txt")
# Un module non statique laisserait des .so FFmpeg a cote : le paquet doit le
# refuser (c'est exactement ce que le lot B supprime).
if [[ -d "$gpui_libs" ]]; then
  # Les DLL ASR (libtranscribe/libggml) restent legitimes : seuls les noms
  # FFmpeg signalent un module non statique.
  gpui_shared_libs="$(find "$gpui_libs" -maxdepth 1 \
    \( -name 'libav*' -o -name 'libsw*' -o -name 'av*-*.dll' -o -name 'sw*-*.dll' \) -print | sort)"
  if [[ -n "$gpui_shared_libs" ]]; then
    printf 'Bibliotheques partagees dans sion-gpui-libs (module non statique) :\n' >&2
    printf '  %s\n' $gpui_shared_libs >&2
    exit 1
  fi
fi
# NEEDED du module : uniquement les bibliotheques de base du systeme. Un
# libav*/libsw* ici prouverait un lien partage ; libatomic/libz/libX* aussi.
gpui_allowed_needed='^(lib(m|c|dl|pthread|rt|gcc_s|stdc\+\+|mvec)\.so|ld-linux|linux-vdso)'
if [[ -f "$gpui_module" ]]; then
  while IFS= read -r gpui_needed; do
    [[ -n "$gpui_needed" ]] || continue
    printf '%s\n' "$gpui_needed" | grep -Eq "$gpui_allowed_needed" && continue
    gpui_missing+=("sion-gpui-libs/libsion_video.so exige $gpui_needed (hors bibliotheques de base)")
  done < <(readelf -d "$gpui_module" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
  # Seuls les symboles sion_video_* doivent sortir du module : un av_* exporte
  # entrerait en conflit avec ceux de LiveKit (RTLD_DEEPBIND ne suffit pas).
  gpui_foreign="$(nm -D --defined-only "$gpui_module" 2>/dev/null | awk '{print $3}' | grep -Ev '^sion_(video|audio)_' || true)"
  if [[ -n "$gpui_foreign" ]]; then
    printf 'Symboles exportes hors ABI sion_* dans le module :\n%s\n' "$gpui_foreign" >&2
    exit 1
  fi
fi
if (( ${#gpui_missing[@]} > 0 )); then
  printf 'Paquet incomplet, lancer build-gpui-video.sh --static :\n' >&2
  printf '  %s\n' "${gpui_missing[@]}" >&2
  exit 1
fi

cp "$CARGO_TARGET_DIR/release/sion-gpui" "$gpui_bundle/sion-gpui"
if command -v strip >/dev/null 2>&1; then strip --strip-unneeded "$gpui_bundle/sion-gpui"; fi
# Le dossier complet est copie : module + licence + trace du build statique
# (+ DLL ASR sous Linux).
cp -a "$gpui_libs" "$gpui_bundle/sion-gpui-libs"
cp "$repo_dir/docs/migration-gpui.md" "$gpui_bundle/LISEZ-MOI.md"
cp "$repo_dir/docs/video-gpui.md" "$gpui_bundle/LECTEUR-VIDEO.md"
cp "$repo_dir/docs/incident-gpu-gpui-2026-11-09.md" "$gpui_bundle/incident-gpu-gpui-2026-11-09.md"
cp "$repo_dir/sion-gpui/vendor/gpui-pre/LICENSE-APACHE" "$gpui_bundle/GPUI-LICENSE-APACHE"
cp "$repo_dir/sion-gpui/assets/fonts/Outfit-OFL.txt" "$repo_dir/sion-gpui/assets/fonts/Roboto-OFL.txt" \
  "$repo_dir/sion-gpui/assets/fonts/NOTO-OFL.txt" "$repo_dir/sion-gpui/assets/fonts/NOTO-EMOJI-LICENSE.txt" "$gpui_bundle/"
cp "$repo_dir/sion-gpui/assets/EMOJIBASE-LICENSE" "$gpui_bundle/EMOJIBASE-LICENSE"
cp "$repo_dir/LICENSE-MIT" "$repo_dir/LICENSE-APACHE" "$gpui_bundle/"
# Modèles embarqués dans le binaire (Silero VAD, détection caméra) : leurs
# notices voyagent avec lui, comme le faisait l'AppImage du Tauri bureau.
cp "$repo_dir/src-tauri/resources/transcription-NOTICES.txt" \
  "$repo_dir/src-tauri/resources/camera-NOTICES.txt" "$gpui_bundle/"
cat > "$gpui_bundle/lancer.sh" <<'SH'
#!/usr/bin/env sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# Le module video est autonome (FFmpeg statique) ; LD_LIBRARY_PATH ne sert
# qu'aux DLL ASR posees a cote du binaire.
LD_LIBRARY_PATH="$here/sion-gpui-libs${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export LD_LIBRARY_PATH
PATH="$here:$PATH" exec "$here/sion-gpui" "$@"
SH
chmod +x "$gpui_bundle/lancer.sh"

# Un programme ffmpeg dans l'archive rendrait le critere « machine sans
# ffmpeg » invérifiable : le paquet doit le refuser.
gpui_program="$(find "$gpui_bundle" -type f \( -name ffmpeg -o -name ffprobe -o -name ffplay \) -print -quit)"
if [[ -n "$gpui_program" ]]; then
  printf 'Programme FFmpeg present dans le paquet : %s\n' "$gpui_program" >&2
  exit 1
fi

gpui_archive="$gpui_destination/sion-gpui-linux-$(uname -m).tar.gz"
nice -n 15 tar -C "$gpui_staging" -czf "$gpui_archive" sion-gpui
sha256sum "$gpui_archive" > "$gpui_archive.sha256"
gpui_installed="$(find "$gpui_bundle" -type f -printf '%s\n' | awk '{total += $1} END {print total + 0}')"
gpui_archive_bytes="$(stat -c %s "$gpui_archive")"
gpui_module_bytes="$(stat -c %s "$gpui_module")"
LC_ALL=C awk -v installed="$gpui_installed" -v archive="$gpui_archive_bytes" -v module="$gpui_module_bytes" \
  'BEGIN { printf "Module vidéo : %.1f MiB ; installé : %.1f MiB ; archive : %.1f MiB\n", module/1048576, installed/1048576, archive/1048576 }'
printf 'Archive GPUI : %s\n' "$gpui_archive"
