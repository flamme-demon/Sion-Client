#!/usr/bin/env bash
# AppImage de Sion Client 2.1 (client GPUI), faite à partir de l'archive de
# package-gpui.sh.
#
#   build-scripts/package-gpui-appimage.sh [archive.tar.gz] [sortie.AppImage]
#
# Le paquet est repris tel quel sous usr/lib/sion-gpui : le binaire y trouve
# sion-gpui-libs par son RUNPATH ($ORIGIN/sion-gpui-libs), AppRun pose le même
# environnement que lancer.sh. Le client se met à jour en remplaçant ce fichier
# à son emplacement (sion-gpui/src/updater.rs).
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
archive="${1:-$repo_dir/dist/gpui/sion-gpui-linux-x86_64.tar.gz}"
output="${2:-$repo_dir/dist/gpui/sion-gpui-x86_64.AppImage}"
tools="${CARGO_TARGET_DIR:-$repo_dir/sion-gpui/target-release}/appimage-tools"
[[ -f "$archive" ]] || { printf 'Archive absente : %s (lancer package-gpui.sh)\n' "$archive" >&2; exit 1; }

mkdir -p "$tools"
fetch() {
  local name="$1" url="$2"
  if [[ ! -s "$tools/$name" ]]; then
    printf '[appimage] téléchargement de %s\n' "$name"
    curl -fsSL --retry 3 -o "$tools/$name.part" "$url"
    mv "$tools/$name.part" "$tools/$name"
    chmod +x "$tools/$name"
  fi
}
fetch appimagetool-x86_64.AppImage \
  https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
fetch runtime-x86_64 \
  https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64

# AppImageLauncher (binfmt) intercepterait appimagetool et le contrôle final
# pour proposer son intégration, et attendrait un clic.
export APPIMAGELAUNCHER_DISABLE=1

staging="$(mktemp -d "${TMPDIR:-/tmp}/sion-gpui-appimage-XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
tar -xzf "$archive" -C "$staging"
appdir="$staging/Sion-GPUI.AppDir"
mkdir -p "$appdir/usr/lib" "$appdir/usr/share/applications" "$appdir/usr/share/icons/hicolor/256x256/apps"
mv "$staging/sion-gpui" "$appdir/usr/lib/sion-gpui"
# AppRun le remplace ; le garder laisserait croire à un dossier portable.
rm -f "$appdir/usr/lib/sion-gpui/lancer.sh"

cp "$repo_dir/src-tauri/icons/128x128@2x.png" "$appdir/sion-gpui.png"
cp "$repo_dir/src-tauri/icons/128x128@2x.png" "$appdir/usr/share/icons/hicolor/256x256/apps/sion-gpui.png"
ln -s sion-gpui.png "$appdir/.DirIcon"
# StartupWMClass = app_id de la fenêtre (main.rs) : l'icône du lanceur et
# celle de la fenêtre se regroupent.
cat > "$appdir/sion-gpui.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Sion Client
Comment=Voice and text chat on Matrix
Comment[fr]=Salons vocaux et discussions sur Matrix
Exec=sion-gpui %U
Icon=sion-gpui
Terminal=false
Categories=Network;Chat;InstantMessaging;
MimeType=x-scheme-handler/matrix;x-scheme-handler/sion;
StartupWMClass=com.sion.gpui
DESKTOP
cp "$appdir/sion-gpui.desktop" "$appdir/usr/share/applications/"
cat > "$appdir/AppRun" <<'APPRUN'
#!/bin/sh
# Même environnement que lancer.sh : les DLL ASR chargées par nom.
here=$(dirname "$(readlink -f "$0")")/usr/lib/sion-gpui
LD_LIBRARY_PATH="$here/sion-gpui-libs${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export LD_LIBRARY_PATH
PATH="$here:$PATH" exec "$here/sion-gpui" "$@"
APPRUN
chmod +x "$appdir/AppRun"

mkdir -p "$(dirname "$output")"
rm -f "$output"
# APPIMAGE_EXTRACT_AND_RUN : appimagetool est lui-même une AppImage, et les
# runners CI n'ont pas FUSE.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 nice -n 15 "$tools/appimagetool-x86_64.AppImage" \
  --no-appstream --comp zstd --runtime-file "$tools/runtime-x86_64" "$appdir" "$output"

# Contrôle : le contenu se relit et porte le binaire, son module vidéo et AppRun.
check="$staging/check"
mkdir -p "$check"
(cd "$check" && "$output" --appimage-extract >/dev/null)
for required in AppRun sion-gpui.desktop usr/lib/sion-gpui/sion-gpui \
  usr/lib/sion-gpui/sion-gpui-libs/libsion_video.so usr/lib/sion-gpui/sion-gpui-libs/FFMPEG-STATIC.txt; do
  [[ -e "$check/squashfs-root/$required" ]] || { printf 'AppImage incomplète : %s absent\n' "$required" >&2; exit 1; }
done
sha256sum "$output" > "$output.sha256"
printf 'AppImage Sion Client : %s (%s)\n' "$output" "$(du -h "$output" | cut -f1)"
