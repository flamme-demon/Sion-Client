#!/usr/bin/env bash
# Ancien script « FFmpeg lite partage » (lot 10b), remplace par le FFmpeg
# 9.0.2 STATIQUE du lot B : les sept .so partages ne sont plus livres a cote
# du module. Ce fichier ne reste que pour les appels existants
# (`build-ffmpeg-lite.sh` sans argument = prefixe Linux) ; il delegue tout a
# build-ffmpeg-static.sh.
#
#   build-ffmpeg-lite.sh            -> build-ffmpeg-static.sh linux64
#   SION_FFMPEG_LITE_OUT=...        ignore (l'ancien prefixe partage n'est plus
#                                     produit ; le prefixe statique vit dans
#                                     ~/.cache/sion-gpui/ffmpeg-static/linux64)
set -euo pipefail
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
printf '[ffmpeg-lite] script obsolete : construction du prefixe FFmpeg STATIQUE (lot B).\n' >&2
printf '[ffmpeg-lite] les .so partages ne sont plus produits ni livres.\n' >&2
exec bash "$script_dir/build-ffmpeg-static.sh" "${1:-linux64}" "${@:2}"
