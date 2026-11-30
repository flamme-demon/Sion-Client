#!/usr/bin/env bash
# Sion GPUI - FFmpeg 9.0.2 "lite" STATIQUE, tiers compris (lot B du plan
# 2026-11-25-gpui-windows-ffmpeg-integre).
#
# Construit, depuis les sources officielles epinglees par SHA-256, un FFmpeg
# LGPL 9.0.2 **statique** (--enable-static --disable-shared) avec ses sept
# tiers eux aussi statiques (dav1d, libvpx, opus, libwebp + sharpyuv, SVT-AV1,
# aom, OpenH264) dans un prefixe prive :
#   ~/.cache/sion-gpui/ffmpeg-static/<target>/prefix
# Le prefixe ne contient que des archives `.a` : le module video
# (libsion_video.so / sion_video.dll) les lie, il n'y a donc plus aucune
# bibliotheque FFmpeg a livrer a cote du module. Linux n'exige plus que la
# glibc, libm, libpthread, libdl, libstdc++ et libgcc_s ; Windows n'importe que
# des DLL systeme.
#
# Usage :
#   build-scripts/build-ffmpeg-static.sh linux64
#   build-scripts/build-ffmpeg-static.sh win64      # cross MinGW depuis Linux
#   build-scripts/build-ffmpeg-static.sh linux64 --clean
#
# Les listes de composants sont celles de l'ancien build-ffmpeg-lite.sh,
# reprises a l'identique (voir plus bas) : seuls les composants reellement
# utilises par crates/sion-video sont compiles, `--disable-autodetect` coupe
# toute detection implicite et aucun composant GPL/nonfree n'entre.
#
# Sources epinglees (SHA-256 verifie avant extraction ; les valeurs marquees
# "releve" sont calculees sur l'archive telechargee en HTTPS depuis l'URL
# officielle, les autres sont publiees par l'editeur) :
#   FFmpeg   9.0.2       8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e (ffmpeg.org)
#   dav1d    1.5.5       ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e (VideoLAN)
#   libvpx   1.17.0      1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a (releve le 25/11/2026)
#   opus     1.6.1       6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1 (Xiph)
#   libwebp  1.6.0       e4ab7009bf0629fd11982d4c2aa83964cf244cffba7347ecd39019a9e38c4564 (releve le 25/11/2026)
#   SVT-AV1  v4.3.0      9223ce06e6172ad41357ed23b3b00f036e03794b86b0e20ea9ccb3f648b8955d (releve le 25/11/2026)
#   aom      3.15.3      12c01dc731ed7b5a999e28120b45bf58a002ba3435a4ba2cfbc1e084a27c9c04 (releve le 25/11/2026)
#   OpenH264 v2.7.0      5178775c8b440073e70920e97d195efff721c0e56d0a78cc82c919e95d54924d (releve le 25/11/2026)
#
# Variables documentees :
#   SION_FFMPEG_STATIC_CACHE   racine du cache (defaut ~/.cache/sion-gpui/ffmpeg-static)
#   SION_FFMPEG_STATIC_JOBS    parallelisme (defaut : nproc)
#   SION_FFMPEG_LITE_SOURCE    archive FFmpeg 9.0.2 deja telechargee (ancien cache lite)
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "$script_dir/.." && pwd)"

usage() {
  printf 'Usage : %s linux64|win64 [--clean]\n' "$(basename -- "$0")" >&2
}

target="${1:-}"
case "$target" in
  linux64 | win64) ;;
  *) usage; exit 2 ;;
esac
shift
clean=false
for argument in "$@"; do
  case "$argument" in
    --clean) clean=true ;;
    *) printf 'Option inconnue : %s\n' "$argument" >&2; usage; exit 2 ;;
  esac
done

ffmpeg_version="9.0.2"
ffmpeg_sha="8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e"
ffmpeg_url="https://ffmpeg.org/releases/ffmpeg-$ffmpeg_version.tar.xz"

cache="${SION_FFMPEG_STATIC_CACHE:-$HOME/.cache/sion-gpui/ffmpeg-static}"
jobs="${SION_FFMPEG_STATIC_JOBS:-$(nproc)}"
dl_dir="$cache/dl"
src_dir="$cache/src"
prefix="$cache/$target/prefix"
build_root="$cache/build/$target"
log_dir="$cache/logs"
mkdir -p "$dl_dir" "$src_dir" "$build_root" "$log_dir"

if [[ "$clean" == true ]]; then
  printf '[ffmpeg-static] nettoyage de %s et %s\n' "$prefix" "$build_root"
  rm -rf -- "$prefix" "$build_root"
  mkdir -p "$build_root"
fi

log() { printf '[ffmpeg-static:%s] %s\n' "$target" "$*"; }
die() { printf '[ffmpeg-static:%s] ERREUR : %s\n' "$target" "$*" >&2; exit 1; }

# --- Outils de cross-compilation -------------------------------------------
cross_prefix=""
link_arch_flags=()
if [[ "$target" == win64 ]]; then
  cross_prefix="x86_64-w64-mingw32-"
  for tool in gcc g++ ar ranlib strip windres; do
    command -v "${cross_prefix}$tool" >/dev/null 2>&1 \
      || die "${cross_prefix}$tool absent : paquet mingw-w64-gcc requis."
  done
  command -v nasm >/dev/null 2>&1 || die "nasm absent (assembleur x86 requis par libvpx/dav1d/aom/SVT-AV1)."
else
  for tool in gcc g++ ar ranlib make; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool absent."
  done
  command -v nasm >/dev/null 2>&1 || die "nasm absent (yasm n'est plus accepte par les versions epinglees)."
fi
for tool in meson ninja cmake curl tar sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || die "$tool absent."
done

# `nice -n 15` sur tous les builds lourds : la machine reste utilisable.
build_nice() { nice -n 15 "$@"; }

# --- Telechargement verifie ------------------------------------------------
fetch() {
  local file_name="$1" url="$2" sha="$3" file="$dl_dir/$1"
  if [[ ! -f "$file" ]]; then
    log "telechargement $url"
    curl -fL --retry 3 --connect-timeout 20 -o "$file.part" "$url"
    mv -f "$file.part" "$file"
  fi
  if ! printf '%s  %s\n' "$sha" "$file" | sha256sum -c --quiet -; then
    rm -f -- "$file"
    die "SHA-256 invalide pour $file_name ($url) : archive supprimee, relancer."
  fi
}

# --- Sources tierces epinglees --------------------------------------------
# Les versions sont les dernieres stables des depots officiels ; les SHA-256
# sont verifies a chaque build, avant extraction (voir l'en-tete).
tier_names=(dav1d vpx opus webp svtav1 aom openh264)
tier_versions=(1.5.5 1.17.0 1.6.1 1.6.0 4.3.0 3.15.3 2.7.0)
# Noms d'archives locaux : les URL GitHub/GitLab ne portent pas toujours un nom
# exploitable (`v1.17.0.tar.gz`), on garde un nom par source.
tier_files=(
  "dav1d-1.5.5.tar.xz"
  "libvpx-1.17.0.tar.gz"
  "opus-1.6.1.tar.gz"
  "libwebp-1.6.0.tar.gz"
  "SVT-AV1-v4.3.0.tar.bz2"
  "libaom-3.15.3.tar.gz"
  "openh264-2.7.0.tar.gz"
)
tier_urls=(
  "https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz"
  "https://github.com/webmproject/libvpx/archive/refs/tags/v1.17.0.tar.gz"
  "https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz"
  "https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-1.6.0.tar.gz"
  "https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v4.3.0/SVT-AV1-v4.3.0.tar.bz2"
  "https://storage.googleapis.com/aom-releases/libaom-3.15.3.tar.gz"
  "https://github.com/cisco/openh264/archive/refs/tags/v2.7.0.tar.gz"
)
tier_shas=(
  "ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e"
  "1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a"
  "6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1"
  "e4ab7009bf0629fd11982d4c2aa83964cf244cffba7347ecd39019a9e38c4564"
  "9223ce06e6172ad41357ed23b3b00f036e03794b86b0e20ea9ccb3f648b8955d"
  "12c01dc731ed7b5a999e28120b45bf58a002ba3435a4ba2cfbc1e084a27c9c04"
  "5178775c8b440073e70920e97d195efff721c0e56d0a78cc82c919e95d54924d"
)
tier_dirs=(
  "dav1d-1.5.5"
  "libvpx-1.17.0"
  "opus-1.6.1"
  "libwebp-1.6.0"
  "SVT-AV1-v4.3.0"
  "libaom-3.15.3"
  "openh264-2.7.0"
)
tier_sha_notes=(
  "publie par VideoLAN (dav1d-1.5.5.tar.xz.sha256)"
  "releve le 25/11/2026 sur l'archive GitHub officielle"
  "publie par Xiph (SHA256SUMS.txt)"
  "releve le 25/11/2026 sur l'archive Google Storage officielle"
  "releve le 25/11/2026 sur l'archive GitLab officielle"
  "releve le 25/11/2026 sur l'archive Google Storage officielle"
  "releve le 25/11/2026 sur l'archive GitHub officielle"
)

# L'ancien cache « lite » contient deja l'archive FFmpeg 9.0.2 : on la
# reutilise (SHA-256 revalide) au lieu de la retelecharger.
if [[ ! -f "$dl_dir/ffmpeg-$ffmpeg_version.tar.xz" ]]; then
  for candidate in "${SION_FFMPEG_LITE_SOURCE:-}" \
      "$HOME/.cache/sion-gpui/ffmpeg-lite/ffmpeg-$ffmpeg_version.tar.xz"; do
    if [[ -n "$candidate" && -f "$candidate" ]]; then
      if printf '%s  %s\n' "$ffmpeg_sha" "$candidate" | sha256sum -c --quiet -; then
        log "reutilisation de l'archive FFmpeg locale : $candidate"
        cp -f -- "$candidate" "$dl_dir/ffmpeg-$ffmpeg_version.tar.xz"
        break
      fi
    fi
  done
fi
fetch "ffmpeg-$ffmpeg_version.tar.xz" "$ffmpeg_url" "$ffmpeg_sha"
for index in "${!tier_names[@]}"; do
  fetch "${tier_files[$index]}" "${tier_urls[$index]}" "${tier_shas[$index]}"
done

# --- Extraction -----------------------------------------------------------
extract() {
  local file_name="$1" directory="$2"
  if [[ ! -d "$src_dir/$directory" ]]; then
    log "extraction $file_name"
    tar -C "$src_dir" -xf "$dl_dir/$file_name"
  fi
}
extract "ffmpeg-$ffmpeg_version.tar.xz" "ffmpeg-$ffmpeg_version"
for index in "${!tier_names[@]}"; do
  extract "${tier_files[$index]}" "${tier_dirs[$index]}"
done

ffmpeg_source="$src_dir/ffmpeg-$ffmpeg_version"
[[ -x "$ffmpeg_source/configure" ]] || die "source FFmpeg incomplete : $ffmpeg_source"

# --- Egalite des chemins entre builds --------------------------------------
# Un prefixe deja peuple par une autre version de ce script est reutilise tel
# quel : chaque tier pose un jeton contenant sa version, et le configure de
# FFmpeg est rejoue des que sa ligne change (meme contrat que l'ancien cache
# lite).
tier_stamp() { printf '%s/%s-%s.done' "$build_root" "$1" "$2"; }
tier_done() { [[ -f "$(tier_stamp "$1" "$2")" && -f "$prefix/lib/lib$3.a" ]]; }
tier_mark() { printf '%s\n' "$2" > "$(tier_stamp "$1" "$2")"; }

# Autotools/libvpx refusent un build hors-arbre si la source porte encore la
# configuration d'un build en place (ancien script lite, ou premier essai) :
# on nettoie la source avant de configurer.
distclean_source() {
  local source="$1"
  [[ -f "$source/config.status" || -f "$source/config.mk" ]] || return 0
  log "nettoyage d'une configuration en place dans $(basename -- "$source")"
  if ! build_nice make -C "$source" distclean >/dev/null 2>&1; then
    rm -f -- "$source/config.status" "$source/config.mk"
  fi
}

# --- Outils CMake pour le cross --------------------------------------------
toolchain_file="$build_root/mingw-toolchain.cmake"
if [[ "$target" == win64 ]]; then
  cat > "$toolchain_file" <<'EOF'
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER x86_64-w64-mingw32-gcc)
set(CMAKE_CXX_COMPILER x86_64-w64-mingw32-g++)
set(CMAKE_RC_COMPILER x86_64-w64-mingw32-windres)
set(CMAKE_AR x86_64-w64-mingw32-ar)
set(CMAKE_RANLIB x86_64-w64-mingw32-ranlib)
set(CMAKE_FIND_ROOT_PATH /usr/x86_64-w64-mingw32)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
set(CMAKE_CROSSCOMPILING_EMULATOR wine)
EOF
fi

dav1d_cross_file="$build_root/dav1d-cross.txt"
if [[ "$target" == win64 ]]; then
  cat > "$dav1d_cross_file" <<'EOF'
[binaries]
c = 'x86_64-w64-mingw32-gcc'
cpp = 'x86_64-w64-mingw32-g++'
ar = 'x86_64-w64-mingw32-ar'
strip = 'x86_64-w64-mingw32-strip'
windres = 'x86_64-w64-mingw32-windres'
nasm = 'nasm'

[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'

[properties]
needs_exe_wrapper = true
EOF
fi

# --- dav1d -----------------------------------------------------------------
build_dav1d() {
  local version="1.5.5" build="$build_root/dav1d" source="$src_dir/dav1d-1.5.5"
  tier_done dav1d "$version" dav1d && { log "dav1d $version deja construit"; return; }
  log "dav1d $version ($target)"
  rm -rf -- "$build"
  local arguments=(
    --prefix="$prefix" --libdir=lib --default-library=static --buildtype=release
    -Denable_tools=false -Denable_tests=false -Denable_examples=false
    -Denable_docs=false
  )
  if [[ "$target" == win64 ]]; then
    arguments+=(--cross-file "$dav1d_cross_file")
  fi
  ( cd "$source" && build_nice meson setup "$build" "${arguments[@]}" \
      > "$log_dir/$target-dav1d.log" 2>&1 ) || die "meson setup dav1d (voir $log_dir/$target-dav1d.log)"
  build_nice ninja -C "$build" >> "$log_dir/$target-dav1d.log" 2>&1 || die "ninja dav1d"
  build_nice ninja -C "$build" install >> "$log_dir/$target-dav1d.log" 2>&1 || die "install dav1d"
  tier_mark dav1d "$version"
}

# --- libvpx ---------------------------------------------------------------
build_vpx() {
  local version="1.17.0" build="$build_root/vpx" source="$src_dir/libvpx-1.17.0"
  tier_done vpx "$version" vpx && { log "libvpx $version deja construit"; return; }
  log "libvpx $version ($target)"
  rm -rf -- "$build"
  mkdir -p "$build"
  local vpx_target="x86_64-linux-gcc"
  [[ "$target" == win64 ]] && vpx_target="x86_64-win64-gcc"
  distclean_source "$source"
  ( cd "$build" && CROSS="${cross_prefix}" build_nice "$source/configure" \
      --target="$vpx_target" --prefix="$prefix" \
      --disable-shared --enable-static --disable-examples --disable-tools \
      --disable-docs --disable-unit-tests --disable-webm-io --disable-libyuv \
      --enable-vp8 --enable-vp9 --enable-vp9-highbitdepth --enable-pic \
      --disable-debug --as=nasm \
      > "$log_dir/$target-vpx.log" 2>&1 ) || die "configure libvpx (voir $log_dir/$target-vpx.log)"
  build_nice make -C "$build" -j"$jobs" >> "$log_dir/$target-vpx.log" 2>&1 || die "make libvpx"
  build_nice make -C "$build" install >> "$log_dir/$target-vpx.log" 2>&1 || die "install libvpx"
  tier_mark vpx "$version"
}

# --- opus -----------------------------------------------------------------
build_opus() {
  local version="1.6.1" build="$build_root/opus" source="$src_dir/opus-1.6.1"
  tier_done opus "$version" opus && { log "opus $version deja construit"; return; }
  log "opus $version ($target)"
  rm -rf -- "$build"
  mkdir -p "$build"
  local arguments=(--prefix="$prefix" --disable-shared --enable-static
    --disable-doc --disable-extra-programs --disable-deep-learning)
  # libopus ne compile pas PIC par defaut : indispensable pour lier l'archive
  # dans libsion_video.so (sinon R_X86_64_PC32 sur stderr).
  [[ "$target" == linux64 ]] && arguments+=(CFLAGS="-O2 -fPIC")
  if [[ "$target" == win64 ]]; then
    arguments+=(--host=x86_64-w64-mingw32
      CC="${cross_prefix}gcc" CXX="${cross_prefix}g++" AR="${cross_prefix}ar"
      RANLIB="${cross_prefix}ranlib" STRIP="${cross_prefix}strip")
  fi
  distclean_source "$source"
  ( cd "$build" && build_nice "$source/configure" "${arguments[@]}" \
      > "$log_dir/$target-opus.log" 2>&1 ) || die "configure opus (voir $log_dir/$target-opus.log)"
  build_nice make -C "$build" -j"$jobs" >> "$log_dir/$target-opus.log" 2>&1 || die "make opus"
  build_nice make -C "$build" install >> "$log_dir/$target-opus.log" 2>&1 || die "install opus"
  tier_mark opus "$version"
}

# --- libwebp (+ sharpyuv) --------------------------------------------------
build_webp() {
  local version="1.6.0" build="$build_root/webp" source="$src_dir/libwebp-1.6.0"
  tier_done webp "$version" webp && tier_done webp "$version" sharpyuv \
    && { log "libwebp $version deja construit"; return; }
  log "libwebp $version ($target)"
  rm -rf -- "$build"
  mkdir -p "$build"
  local arguments=(--prefix="$prefix" --disable-shared --enable-static
    --disable-libwebpmux --disable-libwebpdemux --disable-gl --disable-sdl
    --disable-png --disable-jpeg --disable-tiff --disable-gif)
  # Meme raison que libopus : -fPIC explicite pour lier l'archive dans le .so.
  [[ "$target" == linux64 ]] && arguments+=(CFLAGS="-O2 -fPIC")
  if [[ "$target" == win64 ]]; then
    arguments+=(--host=x86_64-w64-mingw32
      CC="${cross_prefix}gcc" CXX="${cross_prefix}g++" AR="${cross_prefix}ar"
      RANLIB="${cross_prefix}ranlib" STRIP="${cross_prefix}strip")
  fi
  distclean_source "$source"
  ( cd "$build" && build_nice "$source/configure" "${arguments[@]}" \
      > "$log_dir/$target-webp.log" 2>&1 ) || die "configure libwebp (voir $log_dir/$target-webp.log)"
  build_nice make -C "$build" -j"$jobs" >> "$log_dir/$target-webp.log" 2>&1 || die "make libwebp"
  build_nice make -C "$build" install >> "$log_dir/$target-webp.log" 2>&1 || die "install libwebp"
  tier_mark webp "$version"
}

# --- SVT-AV1 --------------------------------------------------------------
build_svtav1() {
  local version="4.3.0" build="$build_root/svtav1" source="$src_dir/SVT-AV1-v4.3.0"
  tier_done svtav1 "$version" SvtAv1Enc && { log "SVT-AV1 $version deja construit"; return; }
  log "SVT-AV1 $version ($target)"
  rm -rf -- "$build"
  local arguments=(
    -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_BUILD_TYPE=Release
    -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_TESTING=OFF
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DEXCLUDE_HASH=ON
    # LTO GCC = bitcode GIMPLE : ld.lld (utilise par rustc) ne sait pas le
    # lire et laisse `svt_av1_enc_deinit` indefini dans le .so, ce qui ne casse
    # qu'a l'execution (dlopen). Le build reste optimise par -O3 sans LTO.
    -DSVT_AV1_LTO=OFF
  )
  [[ "$target" == win64 ]] && arguments+=(-DCMAKE_TOOLCHAIN_FILE="$toolchain_file")
  build_nice cmake -S "$source" -B "$build" "${arguments[@]}" \
    > "$log_dir/$target-svtav1.log" 2>&1 || die "cmake SVT-AV1 (voir $log_dir/$target-svtav1.log)"
  build_nice cmake --build "$build" -j "$jobs" >> "$log_dir/$target-svtav1.log" 2>&1 || die "build SVT-AV1"
  build_nice cmake --install "$build" >> "$log_dir/$target-svtav1.log" 2>&1 || die "install SVT-AV1"
  tier_mark svtav1 "$version"
}

# --- aom ------------------------------------------------------------------
build_aom() {
  local version="3.15.3" build="$build_root/aom" source="$src_dir/libaom-3.15.3"
  tier_done aom "$version" aom && { log "aom $version deja construit"; return; }
  log "aom $version ($target)"
  rm -rf -- "$build"
  local arguments=(
    -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_BUILD_TYPE=Release
    -DBUILD_SHARED_LIBS=0 -DCONFIG_AV1_ENCODER=1 -DCONFIG_AV1_DECODER=1
    -DENABLE_APPS=0 -DENABLE_EXAMPLES=0 -DENABLE_TESTS=0 -DENABLE_TOOLS=0
    -DENABLE_DOCS=0 -DCONFIG_LIBYUV=0 -DCMAKE_POSITION_INDEPENDENT_CODE=ON
    -DAOM_TARGET_CPU=x86_64
  )
  [[ "$target" == win64 ]] && arguments+=(-DCMAKE_TOOLCHAIN_FILE="$toolchain_file")
  build_nice cmake -S "$source" -B "$build" "${arguments[@]}" \
    > "$log_dir/$target-aom.log" 2>&1 || die "cmake aom (voir $log_dir/$target-aom.log)"
  build_nice cmake --build "$build" -j "$jobs" >> "$log_dir/$target-aom.log" 2>&1 || die "build aom"
  build_nice cmake --install "$build" >> "$log_dir/$target-aom.log" 2>&1 || die "install aom"
  tier_mark aom "$version"
}

# --- OpenH264 -------------------------------------------------------------
build_openh264() {
  local version="2.7.0" build="$build_root/openh264" source="$src_dir/openh264-2.7.0"
  tier_done openh264 "$version" openh264 && { log "OpenH264 $version deja construit"; return; }
  log "OpenH264 $version ($target)"
  rm -rf -- "$build"
  mkdir -p "$build"
  # OpenH264 ne compile qu'en place : un `make clean` est obligatoire, sinon
  # les objets d'une autre cible (linux64 puis win64) seraient reutilises.
  build_nice make -C "$source" clean > "$log_dir/$target-openh264.log" 2>&1 || true
  rm -f -- "$source/libopenh264.a"
  local arguments=(BUILDTYPE=Release PREFIX="$prefix")
  if [[ "$target" == win64 ]]; then
    # Recette officielle MinGW d'OpenH264 (README) : OS=mingw_nt.
    arguments+=(OS=mingw_nt ARCH=x86_64
      CC="${cross_prefix}gcc" CXX="${cross_prefix}g++" AR="${cross_prefix}ar")
  else
    arguments+=(ENABLEPIC=Yes)
  fi
  # install-static ne compile que libopenh264.a (pas les binaires h264enc/dec)
  # et installe en-tetes + openh264.pc avec les dependances privees.
  ( cd "$source" && build_nice make -C "$source" -j"$jobs" "${arguments[@]}" install-static \
      > "$log_dir/$target-openh264.log" 2>&1 ) || die "build OpenH264 (voir $log_dir/$target-openh264.log)"
  tier_mark openh264 "$version"
}

build_dav1d
build_vpx
build_opus
build_webp
build_svtav1
build_aom
build_openh264

# --- FFmpeg ---------------------------------------------------------------
# Listes reprises a l'identique de l'ancien build-ffmpeg-lite.sh (lot 10b),
# elles-memes relevees dans le code de crates/sion-video.
decoders="h264,hevc,av1,libdav1d,vp8,vp9,libvpx_vp8,libvpx_vp9,mpeg4,mjpeg,gif,webp,rawvideo,ffv1,aac,opus,libopus,vorbis,mp3,flac,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s32le,pcm_f32le,pcm_u8,pcm_alaw,pcm_mulaw"
encoders="libsvtav1,libaom_av1,libopenh264,mpeg4,aac,libopus,gif,libwebp,mjpeg"
parsers="h264,hevc,av1,vp8,vp9,mpeg4video,mjpeg,gif,aac,opus,vorbis,mp3,flac"
bsfs="h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,vp9_superframe"
demuxers="mov,matroska,ogg,wav,avi,flv,mpegts,gif,image_webp_pipe,mp3,flac,aac"
muxers="mp4,matroska,ogg,gif"
filters="buffer,buffersink,abuffer,abuffersink,setpts,asetpts,trim,atrim,fps,scale,format,pad,gblur,transpose,hflip,vflip,aformat,aresample,split,palettegen,paletteuse,null,anull"
protocols="file"

indev="v4l2"
extra_cflags="-O2 -fPIC"
if [[ "$target" == win64 ]]; then
  indev="dshow"
  # Pas de -fPIC pour PE/COFF ; le defaut MinGW convient.
  extra_cflags="-O2"
fi

configure_args=(
  --prefix="$prefix"
  --enable-static --disable-shared
  --pkg-config-flags=--static
  --enable-version3 --disable-gpl --disable-nonfree
  --disable-programs --disable-doc --disable-htmlpages --disable-manpages
  --disable-podpages --disable-txtpages
  --disable-network --disable-autodetect
  --disable-everything
  --enable-avcodec --enable-avformat --enable-avfilter --enable-avdevice
  --enable-swscale --enable-swresample
  --enable-decoder="$decoders" --enable-encoder="$encoders"
  --enable-parser="$parsers" --enable-bsf="$bsfs"
  --enable-demuxer="$demuxers" --enable-muxer="$muxers"
  --enable-filter="$filters" --enable-protocol="$protocols"
  --enable-indev="$indev"
  --enable-libdav1d --enable-libvpx --enable-libopus --enable-libwebp
  --enable-libsvtav1 --enable-libaom --enable-libopenh264
  --enable-pic --disable-debug
  --extra-cflags="$extra_cflags"
)
if [[ "$target" == win64 ]]; then
  configure_args+=(
    --target-os=mingw32 --arch=x86_64 --cross-prefix="$cross_prefix"
    --enable-cross-compile
    # En cross-compilation, configure cherche x86_64-w64-mingw32-pkg-config et
    # desactive pkg-config s'il ne le trouve pas (`pkg_config=false`, d'ou
    # « aom >= 2.0.0 not found »). Le pkg-config natif est utilise ici, et
    # PKG_CONFIG_LIBDIR l'isole au prefixe : aucun .pc du systeme.
    --pkg-config=pkg-config
  )
fi

ffmpeg_build="$build_root/ffmpeg"
mkdir -p "$ffmpeg_build"
# Cache revalide sur la ligne de configure : changer un composant, une version
# de tier ou la cible force une reconfiguration propre (config.mak perime).
configure_stamp="$ffmpeg_build/.sion-configure-static"
if [[ ! -f "$ffmpeg_build/ffbuild/config.mak" || \
      "$(cat "$configure_stamp" 2>/dev/null || true)" != "${configure_args[*]} ${tier_versions[*]}" ]]; then
  log "configure FFmpeg $ffmpeg_version"
  rm -rf -- "$ffmpeg_build"
  mkdir -p "$ffmpeg_build"
  ( cd "$ffmpeg_build" && \
      PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig" PKG_CONFIG_PATH= \
      build_nice "$ffmpeg_source/configure" "${configure_args[@]}" \
      > "$log_dir/$target-ffmpeg-configure.log" 2>&1 ) \
    || die "configure FFmpeg (voir $log_dir/$target-ffmpeg-configure.log)"
  printf '%s' "${configure_args[*]} ${tier_versions[*]}" > "$configure_stamp"
fi
build_nice make -C "$ffmpeg_build" -j"$jobs" \
  > "$log_dir/$target-ffmpeg-build.log" 2>&1 || die "make FFmpeg (voir $log_dir/$target-ffmpeg-build.log)"
build_nice make -C "$ffmpeg_build" install \
  >> "$log_dir/$target-ffmpeg-build.log" 2>&1 || die "make install FFmpeg"

# --- Verification des archives -------------------------------------------
# Sept bibliotheques FFmpeg + les huit tiers, en statique uniquement : la
# presence d'un .so/.dll dans le prefixe signalerait un build partage.
required_archives=(
  libavcodec.a libavdevice.a libavfilter.a libavformat.a libavutil.a
  libswresample.a libswscale.a
  libdav1d.a libvpx.a libopus.a libwebp.a libsharpyuv.a
  libSvtAv1Enc.a libaom.a libopenh264.a
)
missing=()
for archive in "${required_archives[@]}"; do
  [[ -f "$prefix/lib/$archive" ]] || missing+=("$archive")
done
(( ${#missing[@]} == 0 )) || die "archives statiques manquantes : ${missing[*]}"
shared="$(find "$prefix/lib" -maxdepth 1 \( -name '*.so*' -o -name '*.dll' -o -name '*.dylib' \) -print -quit)"
[[ -z "$shared" ]] || die "bibliotheque partagee dans le prefixe (build non statique) : $shared"

# Une archive dont les objets portent des sections `.gnu.lto_*` est du bitcode
# GIMPLE : ld.lld (le linker de rustc) ne sait pas le lire et laisse des
# symboles indefinis dans le module — panne invisible au link, fatale au
# dlopen (« undefined symbol: svt_av1_enc_deinit »). On refuse tot.
for archive in "$prefix"/lib/*.a; do
  member="$(ar t "$archive" | head -1)"
  [[ -n "$member" ]] || continue
  lto_dir="$(mktemp -d)"
  if ( cd "$lto_dir" && ar x "$archive" "$member" 2>/dev/null \
        && readelf -SW "$member" 2>/dev/null | grep -q '\.gnu\.lto_' ); then
    rm -rf -- "$lto_dir"
    die "objets LTO (bitcode GCC) dans $(basename -- "$archive") : desactiver le LTO de ce tier"
  fi
  rm -rf -- "$lto_dir"
done

# --- Fichier de liens consomme par crates/sion-video/build.rs -------------
# ffmpeg-sys-next (feature `static` + FFMPEG_DIR) n'emet que les sept
# -lav*/-lsw* ; les tiers et les bibliotheques systeme viennent de
# ffbuild/config.mak (EXTRALIBS), c'est-a-dire exactement ce que le
# configure a retenu. Une entree par ligne :
#   static <nom>   archive presente dans <prefixe>/lib
#   dylib <nom>    bibliotheque systeme (glibc, stdc++, DLL Windows...)
#   arg <drapeau>  drapeau brut (-pthread, -l:foo.a...)
link_file="$prefix/lib/sion-ffmpeg-static.libs"
: > "$link_file"
declare -A seen_libs=()
while IFS= read -r flag; do
  [[ -n "$flag" ]] || continue
  case "$flag" in
    -l:*) printf 'arg %s\n' "$flag" >> "$link_file"; continue ;;
    -l*)
      name="${flag#-l}"
      [[ -n "${seen_libs[$name]:-}" ]] && continue
      seen_libs[$name]=1
      if [[ -f "$prefix/lib/lib$name.a" ]]; then
        printf 'static %s\n' "$name" >> "$link_file"
      else
        printf 'dylib %s\n' "$name" >> "$link_file"
      fi
      ;;
    -*)
      printf 'arg %s\n' "$flag" >> "$link_file"
      ;;
    *) : ;;
  esac
done < <(awk -F= '/^EXTRALIBS/ { for (i = 2; i <= NF; i++) print $i }' \
           "$ffmpeg_build/ffbuild/config.mak" | tr ' ' '\n' | awk 'NF')

# `-latomic` n'est retenu par configure que si le compilateur sait compiler les
# builtins atomiques ; sur x86_64 aucune archive du prefixe ne reference
# `__atomic_*`. L'emis quand meme ferait entrer `libatomic.so.1` dans les
# NEEDED du module, hors de la liste blanche (glibc, libm, libpthread, libdl,
# librt, libstdc++, libgcc_s) : on ne le garde que s'il sert vraiment.
if grep -qx 'dylib atomic' "$link_file" && \
    ! nm -u "$prefix"/lib/lib*.a 2>/dev/null | grep -q '__atomic_'; then
  sed -i '/^dylib atomic$/d' "$link_file"
  printf '# dylib atomic retire : aucune archive du prefixe ne reference __atomic_*\n' >> "$link_file"
fi

# --- Trace du build -------------------------------------------------------
# Licence : le texte LGPL v3 de la source + la mention demandee par le plan
# (FFmpeg 9.0.2 lie statiquement, sources et script de build).
if [[ -f "$ffmpeg_source/COPYING.LGPLv3" ]]; then
  cat "$ffmpeg_source/COPYING.LGPLv3" > "$prefix/FFMPEG-LICENSE.txt"
  cat >> "$prefix/FFMPEG-LICENSE.txt" <<EOF

--------------------------------------------------------------------------
FFmpeg $ffmpeg_version est lie statiquement dans ce module ; sources et script
de build : build-scripts/build-ffmpeg-static.sh (LGPL version 3 or later,
--enable-version3 --disable-gpl --disable-nonfree, aucun composant GPL ou
nonfree). Les tiers (dav1d, libvpx, opus, libwebp, SVT-AV1, aom, OpenH264)
sont egalement lies en statique ; leurs versions et SHA-256 sont dans
FFMPEG-STATIC.txt.
EOF
fi

ffmpeg_configure_line="$(sed -n 's/^#define FFMPEG_CONFIGURATION "\(.*\)"$/\1/p' "$ffmpeg_build/config.h" 2>/dev/null || true)"
[[ -n "$ffmpeg_configure_line" ]] || ffmpeg_configure_line="${configure_args[*]}"
{
  printf 'FFmpeg %s LGPL version 3 or later, STATIQUE (lot B GPUI Windows/FFmpeg integre)\n' "$ffmpeg_version"
  printf 'cible: %s (%s)\n' "$target" "$( [[ "$target" == win64 ]] && printf 'cross MinGW %s' "$cross_prefix" || printf 'native' )"
  printf 'archive: %s\n' "$ffmpeg_url"
  printf 'sha256: %s\n' "$ffmpeg_sha"
  printf 'configure: %s\n' "$ffmpeg_configure_line"
  printf 'prefix: %s\n' "$prefix"
  printf 'tiers statiques:\n'
  for index in "${!tier_names[@]}"; do
    printf '  %-9s %-8s sha256=%s (%s)\n' "${tier_names[$index]}" "${tier_versions[$index]}" \
      "${tier_shas[$index]}" "${tier_sha_notes[$index]}"
  done
  printf 'decodeurs: %s\n' "$decoders"
  printf 'encodeurs: %s\n' "$encoders"
  printf 'demuxeurs: %s ; muxeurs: %s\n' "$demuxers" "$muxers"
  printf 'filtres: %s\n' "$filters"
  printf 'protocoles: %s ; indevs: %s\n' "$protocols" "$indev"
  printf 'liens (sion-ffmpeg-static.libs):\n'
  sed 's/^/  /' "$link_file"
} > "$prefix/FFMPEG-STATIC.txt"

# Aucun programme dans le prefixe : seul son `lib/*.a` est utilise. Un outil
# installe par un tier (aomdec/aomenc de libaom) n'a rien a faire la.
rm -rf -- "$prefix/bin"

archives_bytes="$(find "$prefix/lib" -maxdepth 1 -name '*.a' -printf '%s\n' | awk '{total += $1} END {print total + 0}')"
printf '\n[ffmpeg-static:%s] prefixe = %s\n' "$target" "$prefix"
LC_ALL=C awk -v bytes="$archives_bytes" \
  'BEGIN { printf "[ffmpeg-static] archives .a : %.1f MiB (%d octets)\n", bytes/1048576, bytes }'
ls -l "$prefix/lib"/*.a
printf '[ffmpeg-static:%s] trace : %s\n' "$target" "$prefix/FFMPEG-STATIC.txt"
