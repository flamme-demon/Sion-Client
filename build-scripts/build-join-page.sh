#!/usr/bin/env bash
# Assembles the invitation page join.sionchat.fr (web/join) in a folder: its
# sources, the logo and the fonts shared with the client.
#
# build-scripts/build-join-page.sh <dossier> [--preview]
#
# --preview adds web/join/preview/sample.js (sample data, no network): local
# review only, never deployed.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:?dossier de sortie}
preview=${2:-}

mkdir -p "$out/fonts"
cp "$root"/web/join/{index.html,style.css,app.js} "$out/"
cp "$root"/public/branding/{logo.webp,favicon.png} "$out/"
for font in outfit-latin outfit-latin-ext roboto-latin roboto-latin-ext; do
  cp "$root/public/fonts/$font.woff2" "$out/fonts/"
done
cp "$root"/public/fonts/{Outfit,Roboto}-OFL.txt "$out/fonts/"
# Android App Links: the certificate of the published APKs
# (verifier-cle-android.sh) lets Sion open the links of the page directly.
mkdir -p "$out/.well-known"
cp "$root/web/join/.well-known/assetlinks.json" "$out/.well-known/"

if [ "$preview" = "--preview" ]; then
  cp "$root/web/join/preview/sample.js" "$out/"
  sed -i 's|<script src="app.js"></script>|<script src="sample.js"></script>\n<script src="app.js"></script>|' "$out/index.html"
elif [ -n "$preview" ]; then
  echo "option inconnue : $preview" >&2
  exit 2
else
  rm -f "$out/sample.js"
fi

# /inscription: invitations to create an account (Android App Links). GitHub
# Pages serves inscription.html at this address.
cp "$out/index.html" "$out/inscription.html"
