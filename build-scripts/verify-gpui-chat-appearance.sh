#!/usr/bin/env bash
# Native chat appearance checks on fake profiles and a private software display.
set -euo pipefail
gpui_chat_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$gpui_chat_root"
if [[ $# -gt 1 || ( $# -eq 1 && "$1" != --images-only && "$1" != --albums-only && "$1" != --pins-only && "$1" != --composer-only && "$1" != --video-import-only ) ]]; then
  echo 'Usage: verify-gpui-chat-appearance.sh [--images-only|--albums-only|--pins-only|--composer-only|--video-import-only]' >&2
  exit 2
fi
bash build-scripts/run-gpui.sh --build-only
gpui_chat_gui() {
  systemd-run --user --scope --quiet \
    -p CPUQuota=400% -p MemoryHigh=6G -p MemoryMax=12G -p IOWeight=10 \
    nice -n 15 python3 build-scripts/run-gpui-headless.py -- "$@"
}
if [[ $# -eq 0 || "${1:-}" == --images-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-chat-images.py
fi
if [[ $# -eq 0 || "${1:-}" == --albums-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-albums.py
fi
if [[ $# -eq 0 || "${1:-}" == --pins-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-pins.py
fi
if [[ $# -eq 0 || "${1:-}" == --composer-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-composer.py
fi
if [[ $# -eq 0 || "${1:-}" == --video-import-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-video-import.py
fi
if [[ $# -eq 0 ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-large-room.py parity-chat-attachments
  gpui_chat_gui python3 build-scripts/check-gpui-chat-media.py parity-chat-documents parity-history-scroll
  gpui_chat_gui python3 build-scripts/check-gpui-inline-video.py --backend native
  gpui_chat_gui python3 build-scripts/check-gpui-chat.py
  gpui_chat_gui python3 build-scripts/check-gpui-chat-media.py parity-viewer-portrait parity-viewer-landscape parity-viewer-small
  gpui_chat_gui python3 build-scripts/check-gpui-emoji.py parity-emoji-reaction
  bash build-scripts/run-gpui.sh --test
fi
python3 build-scripts/check-gpui-translations.py
