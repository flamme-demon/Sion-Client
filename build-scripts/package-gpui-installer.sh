#!/usr/bin/env bash
# Windows installer of Sion Client 3.0 (GPUI client, NSIS), made from the .zip of
# package-gpui.ps1. Runs on Linux (makensis from the `nsis` package), as in the release job.
#
#   build-scripts/package-gpui-installer.sh <sion-gpui-windows-x64.zip> <version> [output.exe]
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
(( $# >= 2 )) || { printf 'Usage : %s <archive.zip> <version> [sortie.exe]\n' "$0" >&2; exit 2; }
archive="$1"
version="${2#v}"
output="${3:-$repo_dir/dist/gpui/Sion.Client_${version}_x64-setup.exe}"
command -v makensis >/dev/null || { printf 'makensis absent (paquet nsis)\n' >&2; exit 1; }
[[ -f "$archive" ]] || { printf 'Archive absente : %s\n' "$archive" >&2; exit 1; }

# VIProductVersion exige quatre nombres : 2.1.0-beta.3 -> 2.1.0.3.
if [[ "$version" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)(-[A-Za-z]+\.([0-9]+))?$ ]]; then
  version_num="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}.${BASH_REMATCH[5]:-0}"
else
  printf 'Version inattendue : %s\n' "$version" >&2
  exit 1
fi

staging="$(mktemp -d "${TMPDIR:-/tmp}/sion-gpui-installer-XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
# Extraction and NSIS lists: one `File` per file when installing, one `Delete`
# per file (then `RMDir` of the empty folders) when uninstalling.
python3 -I - "$archive" "$staging" <<'PY'
import sys, zipfile
from pathlib import Path, PurePosixPath

archive, staging = sys.argv[1], Path(sys.argv[2])
bundle = staging / "bundle"
files = []
with zipfile.ZipFile(archive) as source:
    for entry in source.infolist():
        # The zip files of PowerShell 5 use "\" as a separator.
        path = PurePosixPath(entry.filename.replace("\\", "/"))
        parts = path.parts
        if not parts or parts[0] != "sion-gpui" or any(p in ("..", "") for p in parts):
            raise SystemExit(f"entrée inattendue dans l'archive : {entry.filename}")
        relative = PurePosixPath(*parts[1:]) if len(parts) > 1 else None
        if relative is None or entry.is_dir():
            continue
        # The portable version was started by lancer.cmd; the installed one by
        # its shortcuts.
        if relative == PurePosixPath("lancer.cmd"):
            continue
        target = bundle / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(source.read(entry))
        files.append(relative)

for required in ("sion-gpui.exe", "sion-gpui-libs/sion_video.dll", "sion-gpui-libs/FFMPEG-STATIC.txt"):
    if PurePosixPath(required) not in files:
        raise SystemExit(f"paquet sans {required}")

def windows(path):
    text = str(path).replace("/", "\\")
    if any(c in text for c in '"$`'):
        raise SystemExit(f"nom de fichier non pris en charge : {text}")
    return text

install, uninstall = [], []
for folder in sorted({p.parent for p in files}, key=str):
    install.append(f'SetOutPath "$INSTDIR{"" if str(folder) == "." else chr(92) + windows(folder)}"')
    for path in sorted(p for p in files if p.parent == folder):
        install.append(f'File "{bundle / path}"')
for path in sorted(files, key=str):
    uninstall.append(f'Delete "$INSTDIR\\{windows(path)}"')
folders = {parent for p in files for parent in p.parents if str(parent) != "."}
for folder in sorted(folders, key=lambda f: len(f.parts), reverse=True):
    uninstall.append(f'RMDir "$INSTDIR\\{windows(folder)}"')
(staging / "install.nsh").write_text("\n".join(install) + "\n", encoding="utf-8")
(staging / "uninstall.nsh").write_text("\n".join(uninstall) + "\n", encoding="utf-8")
print(f"[installeur] {len(files)} fichiers")
PY

mkdir -p "$(dirname "$output")"
output="$(cd "$(dirname "$output")" && pwd)/$(basename "$output")"
nice -n 15 makensis -V2 -INPUTCHARSET UTF8 \
  "-DVERSION=$version" "-DVERSION_NUM=$version_num" "-DOUTFILE=$output" \
  "-DICON=$repo_dir/src-tauri/icons/icon.ico" \
  "-DINSTALL_LIST=$staging/install.nsh" "-DUNINSTALL_LIST=$staging/uninstall.nsh" \
  "$repo_dir/build-scripts/gpui-installer.nsi"
sha256sum "$output" > "$output.sha256"
printf 'Installeur Sion Client : %s (%s)\n' "$output" "$(du -h "$output" | cut -f1)"
