#!/usr/bin/env bash
# Sion GPUI - compilation du module video natif (crates/sion-video).
#
# Le module est lie au FFmpeg 9.0.2 **statique** de build-ffmpeg-static.sh :
# `libsion_video.so` (linux64) ou `sion_video.dll` (win64, cross MinGW depuis
# Linux) embarque FFmpeg et ses tiers, donc `sion-gpui-libs/` ne contient plus
# que le module (plus les DLL ASR sous Linux, posees par le build GPUI).
#
# Modes :
#   --static (defaut) : prefixe statique ~/.cache/sion-gpui/ffmpeg-static/
#     <linux64|win64>/prefix, construit a la demande par
#     build-ffmpeg-static.sh. C'est le mode des paquets.
#   --system : developpement uniquement, lie le FFmpeg 9 du systeme via
#     pkg-config (aucun telechargement, aucun prefixe). Le module depend alors
#     des .so du systeme, comme avant le lot B.
#   --lite / --btbn : anciens modes partages, acceptes comme alias de --static
#     avec un avertissement (les .so BtbN/lite ne sont plus livres).
#
# Usage :
#   build-scripts/build-gpui-video.sh [linux64|win64] [target-dir] [profil] [jobs]
#   build-scripts/build-gpui-video.sh win64            # sion_video.dll, release
#   build-scripts/build-gpui-video.sh --system         # dev Linux, FFmpeg systeme
#
# Variables documentees :
#   SION_VIDEO_FFMPEG            static | system (equivalent des options)
#   SION_FFMPEG_STATIC_CACHE     cache du build statique
#   FFMPEG_DIR                   prefixe deja construit (saute la construction)
#   CARGO_TARGET_DIR             dossier de build
#   SION_WIN_TARGET              triple Rust Windows (defaut x86_64-pc-windows-gnu)
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "$script_dir/.." && pwd)"

video_kind="linux64"
video_mode="${SION_VIDEO_FFMPEG:-static}"
video_positional=()
for video_argument in "$@"; do
  case "$video_argument" in
    linux64 | win64) video_kind="$video_argument" ;;
    --alpha) video_kind=linux64 ;; # ancien nom du mode natif
    --system) video_mode=system ;;
    --static) video_mode=static ;;
    --lite | --btbn)
      printf '[gpui-video] %s : mode partage supprime, utilisation du FFmpeg statique.\n' \
        "$video_argument" >&2
      video_mode=static
      ;;
    *) video_positional+=("$video_argument") ;;
  esac
done
case "$video_mode" in
  static | system) ;;
  *) printf 'Mode FFmpeg inconnu : %s (attendu static ou system).\n' "$video_mode" >&2; exit 2 ;;
esac

video_target="${video_positional[0]:-${CARGO_TARGET_DIR:-$repo_dir/src-tauri/target}}"
video_profile="${video_positional[1]:-debug}"
video_jobs="${video_positional[2]:-4}"
if [[ ! "$video_jobs" =~ ^[1-9][0-9]*$ ]]; then
  printf 'Nombre de jobs invalide : %s\n' "$video_jobs" >&2
  exit 2
fi

rust_target=""
if [[ "$video_kind" == win64 ]]; then
  rust_target="${SION_WIN_TARGET:-x86_64-pc-windows-gnu}"
  if [[ "$rust_target" != x86_64-pc-windows-gnu && "$rust_target" != x86_64-pc-windows-msvc ]]; then
    printf 'Cible non prevue : %s (attendu x86_64-pc-windows-gnu/msvc).\n' "$rust_target" >&2
    exit 2
  fi
fi

video_args=(--locked --jobs "$video_jobs"
  --manifest-path "$repo_dir/crates/sion-video/Cargo.toml"
  --target-dir "$video_target")
[[ -n "$rust_target" ]] && video_args+=(--target "$rust_target")
if [[ "$video_profile" == release ]]; then video_args+=(--release); fi
video_args+=(--lib --example smoke)

if [[ "$video_kind" == win64 ]]; then
  video_profile_dir="$video_target/$rust_target/$video_profile"
  video_module="$video_profile_dir/sion_video.dll"
else
  video_profile_dir="$video_target/$video_profile"
  video_module="$video_profile_dir/libsion_video.so"
fi
video_libdir="$video_profile_dir/sion-gpui-libs"

if [[ "$video_mode" == system ]]; then
  if [[ "$video_kind" == win64 ]]; then
    printf 'Le mode --system ne vaut que pour Linux (cross Windows : --static).\n' >&2
    exit 2
  fi
  # Un FFMPEG_DIR herite d'un autre lot (statique, Windows) ferait lier les
  # mauvais en-tetes : en mode systeme, pkg-config decide seul.
  if [[ -n "${FFMPEG_DIR:-}" ]]; then
    printf '[gpui-video] FFMPEG_DIR ignore en mode systeme : %s\n' "$FFMPEG_DIR" >&2
    unset FFMPEG_DIR
  fi
  if ! command -v pkg-config >/dev/null 2>&1 || \
      ! pkg-config --exists libavformat libavcodec libavutil libavfilter libavdevice libswscale libswresample; then
    printf 'FFmpeg systeme introuvable via pkg-config : utiliser le mode statique (defaut).\n' >&2
    exit 1
  fi
  video_args+=(--features ffmpeg-next/device)
  printf '[gpui-video] FFmpeg = systeme (%s), developpement\n' "$(pkg-config --modversion libavcodec)"
else
  video_cache="${SION_FFMPEG_STATIC_CACHE:-$HOME/.cache/sion-gpui/ffmpeg-static}"
  video_prefix="${FFMPEG_DIR:-$video_cache/$video_kind/prefix}"
  if [[ ! -f "$video_prefix/FFMPEG-STATIC.txt" ]]; then
    if [[ -n "${FFMPEG_DIR:-}" ]]; then
      printf 'FFMPEG_DIR ne contient pas un prefixe FFmpeg statique (FFMPEG-STATIC.txt) : %s\n' \
        "$video_prefix" >&2
      exit 1
    fi
    printf '[gpui-video] prefixe statique absent, construction (%s) :\n' "$video_kind"
    bash "$script_dir/build-ffmpeg-static.sh" "$video_kind"
  fi
  for video_relative in include/libavcodec/avcodec.h lib/libavcodec.a; do
    [[ -f "$video_prefix/$video_relative" ]] || {
      printf 'Prefixe FFmpeg statique incomplet : %s\n' "$video_relative" >&2
      exit 1
    }
  done
  # ffmpeg-sys-next 9.0.1 + `static` + FFMPEG_DIR n'emet que les sept
  # -lav*/-lsw* ; crates/sion-video/build.rs lit lib/sion-ffmpeg-static.libs
  # pour les tiers et les bibliotheques systeme (voir son en-tete).
  export FFMPEG_DIR="$video_prefix"
  export SION_FFMPEG_STATIC_PREFIX="$video_prefix"
  # pkg-config isole : aucun .pc du systeme ne doit detourner la detection.
  export PKG_CONFIG_LIBDIR="$video_prefix/lib/pkgconfig"
  export PKG_CONFIG_PATH=
  [[ "$video_kind" == win64 ]] && export PKG_CONFIG_ALLOW_CROSS=1
  video_args+=(--features ffmpeg-next/device,static-ffmpeg)
  printf '[gpui-video] FFmpeg = %s (statique, %s)\n' "$video_prefix" "$video_kind"
fi

# En-tetes factices d3d11/d3d12 pour bindgen mingw : les d3d*.h de mingw
# incluent windows.h *avant* leur garde, donc les definir ne suffit pas (le
# wrapper de ffmpeg-sys-next le suppose) ; bindgen genere alors __tile1024i_str
# que rustc refuse (packed + align). Des stubs vides laissent le wrapper
# declarer ses types opaques, comme prevu pour les SDK absents.
if [[ "$rust_target" == x86_64-pc-windows-gnu ]]; then
  video_stubs="$video_target/d3d-stubs"
  mkdir -p "$video_stubs"
  for video_header in d3d11 d3d12 d3d12sdklayers d3d12video initguid; do
    video_guard="$(printf '%s' "$video_header" | tr '[:lower:]-' '[:upper:]_')"
    printf '#ifndef __SION_STUB_%s_H__\n#define __SION_STUB_%s_H__\n#endif\n' \
      "$video_guard" "$video_guard" > "$video_stubs/$video_header.h"
  done
  if [[ -d /usr/x86_64-w64-mingw32/include ]]; then
    video_bindgen_var="BINDGEN_EXTRA_CLANG_ARGS_${rust_target//-/_}"
    export "$video_bindgen_var=--target=x86_64-w64-mingw32 -I$video_stubs -I/usr/x86_64-w64-mingw32/include"
  fi
fi

# Shared libraries live beside this module: $ORIGIN (mode systeme, DLL ASR).
if [[ "$video_kind" == linux64 ]] && ! command -v patchelf >/dev/null 2>&1; then
  export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-rpath,\$ORIGIN"
fi

printf '[gpui-video] sortie = %s\n' "$video_libdir"
nice -n 15 cargo build "${video_args[@]}"

[[ -f "$video_module" ]] || { printf 'module non produit : %s\n' "$video_module" >&2; exit 1; }

if [[ "$video_kind" == linux64 ]]; then
  # `$ORIGIN` reste utile en mode systeme (DLL ASR voisines) et ne coute rien
  # en statique.
  if command -v patchelf >/dev/null 2>&1; then
    patchelf --set-rpath '$ORIGIN' "$video_module"
  elif ! readelf -d "$video_module" | grep -q '\$ORIGIN'; then
    printf 'RUNPATH=$ORIGIN absent et patchelf introuvable.\n' >&2
    exit 1
  fi
fi

mkdir -p "$video_libdir"
video_temporary="$(mktemp "$video_libdir/.sion-video-XXXXXX")"
trap 'rm -f -- "$video_temporary"' EXIT
cp "$video_module" "$video_temporary"
chmod 755 "$video_temporary"
# L'artefact de build garde ses symboles (diagnostic) ; la copie livree est
# strippee : -3,6 Mo mesures sur le module statique linux64, pour rester sous
# le critere de 40 Mo sans perdre les exports sion_*.
video_strip="strip"
if [[ "$rust_target" == x86_64-pc-windows-gnu ]] && command -v x86_64-w64-mingw32-strip >/dev/null 2>&1; then
  video_strip=x86_64-w64-mingw32-strip
fi
if command -v "$video_strip" >/dev/null 2>&1; then
  "$video_strip" --strip-unneeded "$video_temporary" 2>/dev/null || true
fi
# Existing processes retain their mapping while a new launch gets this build.
mv -f "$video_temporary" "$video_libdir/$(basename -- "$video_module")"

if [[ "$video_mode" == static ]]; then
  # Plus aucune bibliotheque FFmpeg a copier : le module les contient. La
  # licence et la trace du build statique voyagent avec lui.
  if [[ -f "$video_prefix/FFMPEG-LICENSE.txt" ]]; then
    cp -f "$video_prefix/FFMPEG-LICENSE.txt" "$video_libdir/FFMPEG-LICENSE.txt"
  elif [[ -f "$repo_dir/COPYING.LGPLv3" ]]; then
    cp -f "$repo_dir/COPYING.LGPLv3" "$video_libdir/FFMPEG-LICENSE.txt"
  fi
  if [[ -f "$video_prefix/FFMPEG-STATIC.txt" ]]; then
    cp -f "$video_prefix/FFMPEG-STATIC.txt" "$video_libdir/FFMPEG-STATIC.txt"
  fi
  # Un dossier de sortie herite du mode lite contient encore les sept .so
  # FFmpeg, leurs tiers et FFMPEG-BUILD.txt : artefacts perimes, jamais livres
  # avec le module statique. Les DLL ASR (libtranscribe/libggml) sont conservees.
  for video_stale in "$video_libdir"/libav*.so* "$video_libdir"/libsw*.so* \
      "$video_libdir"/libdav1d.so* "$video_libdir"/libvpx.so* \
      "$video_libdir"/libaom.so* "$video_libdir"/libopus.so* \
      "$video_libdir"/libwebp.so* "$video_libdir"/libsharpyuv.so* \
      "$video_libdir"/libSvtAv1Enc.so* "$video_libdir"/libopenh264.so* \
      "$video_libdir"/av*-*.dll "$video_libdir"/sw*-*.dll; do
    [[ -e "$video_stale" ]] || continue
    printf '[gpui-video] artefact partage perime retire : %s\n' "$(basename -- "$video_stale")"
    rm -f -- "$video_stale"
  done
  rm -f -- "$video_libdir/FFMPEG-BUILD.txt"
  # Ce qui reste a livrer a cote du module : uniquement des DLL hors FFmpeg
  # (transcription posee par le build GPUI). Un .so/.dll av* ou sw* signale un
  # module partage qui n'aurait pas du etre produit.
  video_shared="$(find "$video_libdir" -maxdepth 1 \
    \( -name 'libav*' -o -name 'libsw*' -o -name 'av*-*.dll' -o -name 'sw*-*.dll' \) -print -quit)"
  if [[ -n "$video_shared" ]]; then
    printf 'Bibliotheque FFmpeg partagee dans %s : %s (le module doit etre statique).\n' \
      "$video_libdir" "$video_shared" >&2
    exit 1
  fi
fi

if [[ "$video_kind" == linux64 ]]; then
  video_missing="$(LD_LIBRARY_PATH= ldd "$video_libdir/libsion_video.so" 2>&1 | grep 'not found' || true)"
  if [[ -n "$video_missing" ]]; then
    printf '[gpui-video] dependances non resolues :\n%s\n' "$video_missing" >&2
    exit 1
  fi
fi
video_bytes="$(find "$video_libdir" -maxdepth 1 -type f -printf '%s\n' | awk '{total += $1} END {print total + 0}')"
LC_ALL=C awk -v bytes="$video_bytes" -v dir="$video_libdir" \
  'BEGIN { printf "[gpui-video] %s (%.1f MiB)\n", dir, bytes/1048576 }'
ls -l "$video_libdir"
