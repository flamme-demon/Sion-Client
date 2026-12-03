#!/usr/bin/env bash
# Source this file from the native launcher/build scripts.
# vendor/ is not tracked: generate it from crates.io + vendor-patches/ before
# cargo reads the [patch] paths (a no-op that reads stamps when up to date).
python3 "$repo_dir/build-scripts/vendor-patches.py" ensure
# Reuse the exact LiveKit artifact required by webrtc-sys 0.3.55 when another
# Cargo profile already downloaded it. LK_CUSTOM_WEBRTC remains available for
# an explicitly selected WebRTC build. The hash is webrtc-sys-build 0.3.21's
# WEBRTC_TAG (webrtc-a545de4); bump it together with webrtc-sys.
if [[ -z "${LK_CUSTOM_WEBRTC:-}" && "$(uname -s)" == Linux && -z "${CARGO_BUILD_TARGET:-}" ]]; then
  case "$(uname -m)" in
    x86_64) gpui_webrtc_arch=x64 ;;
    aarch64) gpui_webrtc_arch=arm64 ;;
    *) gpui_webrtc_arch= ;;
  esac
  if [[ -n "$gpui_webrtc_arch" ]]; then
    gpui_webrtc_triple="linux-${gpui_webrtc_arch}-release"
    for gpui_cached_webrtc in "$repo_dir"/src-tauri/target/{debug,release}/build/scratch-*/out/livekit_webrtc/livekit/"${gpui_webrtc_triple}-webrtc-a545de4"/"$gpui_webrtc_triple"; do
      if [[ -f "$gpui_cached_webrtc/lib/libwebrtc.a" && -f "$gpui_cached_webrtc/include/third_party/libc++/src/include/span" ]]; then
        export LK_CUSTOM_WEBRTC="$gpui_cached_webrtc"
        break
      fi
    done
  fi
fi
