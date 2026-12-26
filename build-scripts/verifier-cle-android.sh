#!/usr/bin/env bash
# Checks the signing key of the Android APKs, without building anything:
# 1. the password opens the keystore;
# 2. the alias exists (the only private key of the keystore when not given);
# 3. the key unlocks (signature of a test file);
# 4. it is the key of the published APKs, otherwise Android would refuse to
#    install the new version over the old one.
#
# Locally (the missing passwords are asked for, without an echo):
#   ./build-scripts/verifier-cle-android.sh [sion-release.keystore]
# In CI:
#   SION_KEYSTORE_FILE, SION_KEYSTORE_PASSWORD, SION_KEY_ALIAS, SION_KEY_PASSWORD (optional: that of the keystore by default).
set -euo pipefail

ATTENDU="${SION_CERTIFICAT_ATTENDU:-1b43b5f11f07ba1560ffc6929c325c8909ebe4ec25bd7859fb20cbec503fce1e}"
FICHIER="${1:-${SION_KEYSTORE_FILE:-sion-release.keystore}}"

echec() { echo "✗ $*" >&2; [ -n "${GITHUB_ACTIONS:-}" ] && echo "::error::$*"; exit 1; }

[ -s "$FICHIER" ] || echec "keystore introuvable ou vide : $FICHIER"
if [ -z "${SION_KEYSTORE_PASSWORD:-}" ]; then
    [ -t 0 ] || echec "SION_KEYSTORE_PASSWORD absent"
    read -rsp "Mot de passe du keystore : " SION_KEYSTORE_PASSWORD; echo
fi
export SION_KEYSTORE_PASSWORD

# 1. The keystore opens.
LISTE=$(keytool -list -keystore "$FICHIER" -storepass:env SION_KEYSTORE_PASSWORD 2>&1) \
    || echec "le keystore ne s'ouvre pas : mot de passe faux, ou fichier abîmé (base64 mal copié ?)"
echo "✓ mot de passe du keystore"

# 2. The alias: the given one, otherwise the only private key.
if [ -z "${SION_KEY_ALIAS:-}" ]; then
    mapfile -t CLES < <(printf '%s\n' "$LISTE" | grep -i "PrivateKeyEntry" | cut -d, -f1)
    [ "${#CLES[@]}" -eq 1 ] || echec "préciser SION_KEY_ALIAS parmi : ${CLES[*]:-aucune clé privée}"
    SION_KEY_ALIAS="${CLES[0]}"
fi
keytool -list -keystore "$FICHIER" -storepass:env SION_KEYSTORE_PASSWORD -alias "$SION_KEY_ALIAS" >/dev/null 2>&1 \
    || echec "alias « $SION_KEY_ALIAS » absent du keystore"
echo "✓ alias : $SION_KEY_ALIAS"
# In CI: the alias (not a secret) for the next steps.
[ -n "${GITHUB_ENV:-}" ] && echo "SION_KEY_ALIAS=$SION_KEY_ALIAS" >> "$GITHUB_ENV"

# 3. The key unlocks: sign a test file.
export SION_KEY_PASSWORD="${SION_KEY_PASSWORD:-$SION_KEYSTORE_PASSWORD}"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
echo essai > "$TMP/essai.txt"
(cd "$TMP" && jar cf essai.jar essai.txt)
jarsigner -keystore "$FICHIER" -storepass:env SION_KEYSTORE_PASSWORD -keypass:env SION_KEY_PASSWORD \
    -signedjar "$TMP/signe.jar" "$TMP/essai.jar" "$SION_KEY_ALIAS" >/dev/null 2>&1 \
    || echec "la clé ne se déverrouille pas : mot de passe de la clé (SION_KEY_PASSWORD) faux"
echo "✓ mot de passe de la clé (signature d'essai)"

# 4. The certificate is that of the published APKs (1.x included).
CERT=$(keytool -exportcert -rfc -keystore "$FICHIER" -storepass:env SION_KEYSTORE_PASSWORD -alias "$SION_KEY_ALIAS" 2>/dev/null \
    | openssl x509 -noout -fingerprint -sha256 | sed 's/.*=//; s/://g' | tr 'A-F' 'a-f')
[ "$CERT" = "$ATTENDU" ] || echec "autre clé que celle des APK publiés : $CERT (attendu $ATTENDU)"
echo "✓ certificat des APK publiés (${CERT:0:8}…${CERT: -8})"
echo "Clé de signature valide."
