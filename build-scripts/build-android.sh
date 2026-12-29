#!/usr/bin/env bash
# Android build.
#
# Same features as on a computer: Matrix core and voice in Rust (prebuilt
# libwebrtc for Android, Java classes in libwebrtc.jar).
#
# debug: development APK (com.sion.client.dev, installable next to the published
# version), installed and started when a phone is plugged in;
# build: release APK (signed when gen/android/keystore.properties exists);
# dev: `tauri android dev` (hot reload from Vite, same network).
set -euo pipefail
# A stop on error says where: otherwise `set -e` left silently (CI).
trap 'echo "[Sion] échec ligne $LINENO : $BASH_COMMAND" >&2' ERR

PROJECT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$PROJECT_DIR"
# vendor/ is not tracked: generated from crates.io + vendor-patches/ (fast when up to
# date).
python3 build-scripts/vendor-patches.py ensure

# rustc from rustup (Android targets installed), not that of the system.
export PATH="$HOME/.cargo/bin:$PATH"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export NDK_HOME="${NDK_HOME:-$ANDROID_HOME/ndk/30.0.16248370}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$NDK_HOME}"
# Gradle 9 / AGP 9 : JDK 17 minimum.
if [ -z "${JAVA_HOME:-}" ] && [ -d /usr/lib/jvm/java-17-openjdk ]; then
    export JAVA_HOME=/usr/lib/jvm/java-17-openjdk
fi

APP_DIR="src-tauri/gen/android/app"
APPLICATION_ID="com.sion.client"

# --- libwebrtc.jar ---
#
# Same version as the libwebrtc linked by webrtc-sys: its tag comes from the
# `webrtc-sys-build` crate of Cargo.lock. Taken from the archive already
# downloaded by a previous build, else downloaded.
preparer_libwebrtc_jar() {
    local version tag jar cache
    cargo fetch --manifest-path src-tauri/Cargo.toml --quiet
    version=$(grep -A1 '^name = "webrtc-sys-build"' src-tauri/Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')
    tag=$(grep -h 'pub const WEBRTC_TAG' "$HOME"/.cargo/registry/src/*/webrtc-sys-build-"$version"/src/lib.rs \
        | head -1 | sed -E 's/.*"(.*)".*/\1/')
    [ -n "$tag" ] || { echo "[Sion] tag libwebrtc introuvable (webrtc-sys-build $version)"; exit 1; }

    # `target` does not exist yet on a new machine (CI without a cache): `find`
    # fails there, which must not stop the script.
    jar=$(find src-tauri/target -path "*/livekit/android-arm64-release-$tag/android-arm64-release/libwebrtc.jar" \
        2>/dev/null | head -1 || true)
    if [ -z "$jar" ]; then
        cache="$HOME/.cache/sion/libwebrtc-android-$tag"
        jar="$cache/libwebrtc.jar"
        if [ ! -f "$jar" ]; then
            echo "[Sion] Téléchargement de libwebrtc Android ($tag)…"
            mkdir -p "$cache"
            curl -fL "https://github.com/livekit/rust-sdks/releases/download/$tag/webrtc-android-arm64-release.zip" \
                -o "$cache/webrtc.zip"
            unzip -o -j "$cache/webrtc.zip" '*/libwebrtc.jar' -d "$cache"
            rm -f "$cache/webrtc.zip"
        fi
    fi
    mkdir -p "$APP_DIR/libs"
    cp -f "$jar" "$APP_DIR/libs/libwebrtc.jar"
    echo "[Sion] libwebrtc.jar ($tag) prêt"
}

preparer_libwebrtc_jar

# --- versionCode ---
#
# Tauri computes major×1,000,000 + minor×1,000 + patch and ignores the
# pre-release: all the betas of a version would have the same code and would not
# install over each other. Here: major×10,000,000 + minor×100,000 + patch×1,000
# + rank of the pre-release (alpha.N → N, beta.N → 100+N, rc.N → 500+N, final →
# 999). 2.1.0-beta.1 → 20100101, 2.1.0 → 20100999.
version_code() {
    local version=$1 base pre rang ma mi pa
    base=${version%%-*}
    pre=${version#"$base"}
    IFS=. read -r ma mi pa <<<"$base"
    case "$pre" in
        "")         rang=999 ;;
        -alpha.*)   rang=${pre#-alpha.} ;;
        -beta.*)    rang=$((100 + ${pre#-beta.})) ;;
        -rc.*)      rang=$((500 + ${pre#-rc.})) ;;
        *)          echo "[Sion] pré-version inconnue : $version" >&2; exit 1 ;;
    esac
    echo $((ma * 10000000 + mi * 100000 + pa * 1000 + rang))
}
VERSION=$(sed -n 's/^  "version": "\(.*\)",/\1/p' package.json)
VERSION_CODE=$(version_code "$VERSION")
CONFIG_ANDROID="{\"bundle\":{\"android\":{\"versionCode\":$VERSION_CODE}}}"
echo "[Sion] $VERSION → versionCode $VERSION_CODE"

case "${1:-}" in
    debug)
        # With full debug information the development APK exceeded 1.3 GB; line
        # numbers are enough for crash traces.
        CARGO_PROFILE_DEV_DEBUG=line-tables-only \
            bun run tauri android build --debug --apk --target aarch64 --config "$CONFIG_ANDROID"
        APK=$(find "$APP_DIR/build/outputs/apk" -name "*debug*.apk" -newer "$APP_DIR/libs/libwebrtc.jar" | head -1)
        [ -n "$APK" ] || { echo "[Sion] APK de dev introuvable"; exit 1; }
        echo "[Sion] APK de dev : $APK ($(du -h "$APK" | cut -f1))"
        # The phone plugged in by USB (ANDROID_SERIAL, else the first USB
        # device), never a network device (TV…) that appeared in adb.
        SERIAL=${ANDROID_SERIAL:-$(adb devices | awk 'NR > 1 && $2 == "device" && $1 !~ /:/ { print $1; exit }')}
        if [ -n "$SERIAL" ]; then
            adb -s "$SERIAL" install -r "$APK"
            adb -s "$SERIAL" shell am start -n "$APPLICATION_ID.dev/$APPLICATION_ID.MainActivity"
        fi
        ;;
    build)
        bun run tauri android build --apk --target aarch64 --config "$CONFIG_ANDROID"
        BUILD_APPS_DIR="$PROJECT_DIR/build-apps"
        mkdir -p "$BUILD_APPS_DIR"
        APK=$(find "$APP_DIR/build/outputs/apk" -name "*release*.apk" | head -1)
        if [ -n "$APK" ]; then
            cp -f "$APK" "$BUILD_APPS_DIR/Sion_Client-${VERSION}-arm64.apk"
            echo "[Sion] APK : $BUILD_APPS_DIR/Sion_Client-${VERSION}-arm64.apk ($(du -h "$APK" | cut -f1))"
        else
            echo "[Sion] ATTENTION : APK de publication introuvable dans $APP_DIR/build/outputs/apk/"
            exit 1
        fi
        ;;
    dev)
        bun run tauri android dev
        ;;
    *)
        echo "Usage : $0 [debug|build|dev]"
        exit 1
        ;;
esac
