#!/usr/bin/env bash
# Native chat appearance checks on fake profiles and a private software display.
set -euo pipefail
gpui_chat_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$gpui_chat_root"
if [[ $# -gt 1 || ( $# -eq 1 && "$1" != --images-only && "$1" != --albums-only && "$1" != --pins-only && "$1" != --autocomplete-only && "$1" != --composer-only && "$1" != --video-import-only && "$1" != --poll-only && "$1" != --spaces-only && "$1" != --panels-only && "$1" != --share-only && "$1" != --share-settings-only && "$1" != --share-stream-only && "$1" != --share-options-only && "$1" != --camera-only && "$1" != --account-only && "$1" != --cropper-only && "$1" != --disposition-only && "$1" != --admin-only && "$1" != --room-settings-only && "$1" != --modals-only && "$1" != --modal-links-only && "$1" != --link-preview-only && "$1" != --chat-grouping-only && "$1" != --colored-buttons-only && "$1" != --scroll-down-only && "$1" != --formatted-only && "$1" != --unread-only && "$1" != --voice-badges-only && "$1" != --voice-devices-only && "$1" != --meeting-only && "$1" != --meeting-suspended-only ) ]]; then
  echo 'Usage: verify-gpui-chat-appearance.sh [--images-only|--albums-only|--pins-only|--autocomplete-only|--composer-only|--video-import-only|--poll-only|--spaces-only|--panels-only|--share-only|--share-settings-only|--share-stream-only|--share-options-only|--camera-only|--account-only|--cropper-only|--disposition-only|--admin-only|--room-settings-only|--modals-only|--modal-links-only|--link-preview-only|--chat-grouping-only|--colored-buttons-only|--scroll-down-only|--formatted-only|--unread-only|--voice-badges-only|--voice-devices-only|--meeting-only|--meeting-suspended-only]' >&2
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
if [[ ${1:-} == --account-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-account.py
fi
if [[ ${1:-} == --cropper-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-image-cropper.py
fi
if [[ ${1:-} == --link-preview-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-link-preview.py
fi
if [[ ${1:-} == --chat-grouping-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-chat-grouping.py
fi
if [[ ${1:-} == --colored-buttons-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-colored-buttons.py
fi
if [[ ${1:-} == --scroll-down-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-scroll-down.py
fi
if [[ ${1:-} == --formatted-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-formatted.py
fi
if [[ ${1:-} == --unread-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-unread.py
fi
if [[ ${1:-} == --voice-badges-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-voice-badges.py
fi
if [[ ${1:-} == --voice-devices-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-voice-devices.py
fi
if [[ $# -eq 0 || "${1:-}" == --albums-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-albums.py
fi
if [[ $# -eq 0 || "${1:-}" == --pins-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-pins.py
fi
if [[ $# -eq 0 || "${1:-}" == --autocomplete-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-autocomplete.py
fi
if [[ $# -eq 0 || "${1:-}" == --composer-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-composer.py
fi
if [[ $# -eq 0 || "${1:-}" == --video-import-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-video-import.py
fi
if [[ $# -eq 0 || "${1:-}" == --poll-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-poll.py
fi
if [[ $# -eq 0 || "${1:-}" == --panels-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-panels.py
fi
if [[ $# -eq 0 || "${1:-}" == --spaces-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-spaces.py
  gpui_chat_gui python3 build-scripts/check-gpui-spaces.py --english
fi
if [[ $# -eq 0 || "${1:-}" == --room-settings-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-room-settings.py
  gpui_chat_gui python3 build-scripts/check-gpui-room-settings.py --english
fi
if [[ $# -eq 0 || "${1:-}" == --modals-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-modals.py
fi
if [[ ${1:-} == --modal-links-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-modal-links.py
fi
if [[ $# -eq 0 || "${1:-}" == --share-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-share-stream.py
  gpui_chat_gui python3 build-scripts/check-gpui-share-settings.py
  gpui_chat_gui python3 build-scripts/check-gpui-share-options.py
fi
if [[ ${1:-} == --camera-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-camera.py
fi
if [[ ${1:-} == --meeting-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-meeting.py
fi
if [[ ${1:-} == --meeting-suspended-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-meeting-suspended.py
fi
if [[ $# -eq 0 ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-camera.py
fi
if [[ ${1:-} == --share-stream-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-share-stream.py
fi
if [[ ${1:-} == --share-settings-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-share-settings.py
fi
if [[ ${1:-} == --share-options-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-share-options.py
fi
if [[ ${1:-} == --disposition-only ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-disposition.py
  gpui_chat_gui python3 build-scripts/check-gpui-layout.py layout-stack
fi
if [[ ${1:-} == --admin-only ]]; then
  bash build-scripts/verify-gpui-admin.sh
  exit 0
fi
if [[ $# -eq 0 ]]; then
  gpui_chat_gui python3 build-scripts/check-gpui-large-room.py parity-chat-attachments
  gpui_chat_gui python3 build-scripts/check-gpui-chat-media.py parity-chat-documents parity-history-scroll
  gpui_chat_gui python3 build-scripts/check-gpui-formatted.py
  gpui_chat_gui python3 build-scripts/check-gpui-inline-video.py --backend native
  gpui_chat_gui python3 build-scripts/check-gpui-chat.py
  gpui_chat_gui python3 build-scripts/check-gpui-scroll-down.py
  gpui_chat_gui python3 build-scripts/check-gpui-account.py
  gpui_chat_gui python3 build-scripts/check-gpui-autocomplete.py
  gpui_chat_gui python3 build-scripts/check-gpui-chat-media.py parity-viewer-portrait parity-viewer-landscape parity-viewer-small
  gpui_chat_gui python3 build-scripts/check-gpui-emoji.py parity-emoji-reaction parity-emoji-reaction-authors parity-emoji-reaction-authors-album
  gpui_chat_gui python3 build-scripts/check-gpui-link-preview.py
  gpui_chat_gui python3 build-scripts/check-gpui-colored-buttons.py
  gpui_chat_gui python3 build-scripts/check-gpui-voice-badges.py
  gpui_chat_gui python3 build-scripts/check-gpui-voice-devices.py
  bash build-scripts/run-gpui.sh --test
fi
python3 build-scripts/check-gpui-translations.py
