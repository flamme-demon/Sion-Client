#!/usr/bin/env bash
# One entry point for the administration lot. Never uses a logged-in profile.
set -euo pipefail
gpui_admin_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$gpui_admin_root"
bash build-scripts/run-gpui.sh --build-only
gpui_admin_gui() {
  systemd-run --user --scope --quiet \
    -p CPUQuota=400% -p MemoryHigh=6G -p MemoryMax=12G -p IOWeight=10 \
    nice -n 15 python3 build-scripts/run-gpui-headless.py -- "$@"
}
gpui_admin_gui python3 build-scripts/check-gpui-admin.py
gpui_admin_gui python3 build-scripts/check-gpui-remainder.py admin member
gpui_admin_gui python3 build-scripts/check-gpui-inline-video.py --backend native
bash build-scripts/run-gpui.sh --test
python3 build-scripts/check-gpui-translations.py
