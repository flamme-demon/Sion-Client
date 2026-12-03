#!/bin/bash
# Lancement dev : fenêtre WRY (WebKitGTK) + voix Rust, seul moteur vocal.
# - La webview n'embarque aucun LiveKit JS ; `native-voice` est une feature
#   par défaut.
# - Salon chiffré couvert par le pont E2EE MatrixRTC → Rust.
#
# Usage: ./build-scripts/run-native.sh [-- <args cargo>]
#        ./build-scripts/run-native.sh --no-build [<args application>]
# --no-build lance le binaire déjà compilé, sans attendre un build Android.
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$PROJECT_DIR"
# vendor/ n'est pas suivi : généré depuis crates.io + vendor-patches/ (rapide si à jour).
python3 build-scripts/vendor-patches.py ensure

# Serveur Vite en arrière-plan
bun run dev &
VITE_PID=$!

echo "⏳ Démarrage du serveur Vite..."
while ! curl -s http://localhost:5173 > /dev/null 2>&1; do
    sleep 0.3
done
echo "✅ Serveur Vite prêt"

cleanup() {
    kill "$VITE_PID" 2>/dev/null
    wait "$VITE_PID" 2>/dev/null
}
trap cleanup EXIT INT TERM

# Application avec la fenêtre WRY + voix native (feature par défaut).
# RUST_BACKTRACE=1 : la panique tokio "Cannot start a runtime from within a
# runtime" tue l'app sans stack sinon — intraçable (crash du 08/09 18h51).
cd "$PROJECT_DIR/src-tauri"
if [ "${1:-}" = "--no-build" ]; then
    shift
    RUST_BACKTRACE=1 ./target/debug/sion-client "$@"
else
    RUST_BACKTRACE=1 cargo run -j4 "$@"
fi
