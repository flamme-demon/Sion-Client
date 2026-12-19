#!/usr/bin/env bash
# Assemble la page d'invitation join.sionchat.fr (web/join) dans un dossier :
# ses sources, le logo et les polices partagés avec le client.
#
#   build-scripts/build-join-page.sh <dossier> [--preview]
#
# --preview ajoute web/join/preview/sample.js (données d'exemple, sans
# réseau) : relecture locale uniquement, jamais déployé.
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
# App Links Android : le certificat des APK publiés (verifier-cle-android.sh)
# autorise Sion à ouvrir directement les liens de la page.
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

# /inscription : invitations à créer un compte (App Links Android). GitHub
# Pages sert inscription.html à cette adresse.
cp "$out/index.html" "$out/inscription.html"
