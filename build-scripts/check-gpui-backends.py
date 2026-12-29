#!/usr/bin/env python3
"""Checks the Linux fallback of GPUI with a private Xvfb screen and two disposable profiles.

python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-backends.py

The first run must really display the sign-in screen through OpenGL. In the second one no
driver is available: explicit error, without a panic or a loop.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("ui", ROOT / "build-scripts/check-gpui-ui.py")
assert spec is not None and spec.loader is not None
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def gpu_events(profile):
    log = (profile / "logs/sion-gpui.log").read_text()
    assert "[panic]" not in log, log[-1600:]
    lines = [line for line in log.splitlines() if "[sion_gpui::gpu]" in line]
    assert sum("essai Vulkan + GL" in line for line in lines) == 1, lines
    return [line for line in lines if "Rendu :" in line]


def check(binary):
    # The launcher of the harness normally imposes Lavapipe through these two
    # names.
    os.environ.pop("ZED_DEVICE_ID", None)
    os.environ.update(VK_DRIVER_FILES=os.devnull, VK_ICD_FILENAMES=os.devnull)
    with tempfile.TemporaryDirectory(prefix="sion-gpui-ui-") as name:
        profile = Path(name)
        ui.run_scenario(binary, profile, "login", profile=name)
        events = gpu_events(profile)
        assert len(events) == 1 and "Native(Gl)" in events[0], events
        print("OK : connexion rendue avec OpenGL après un seul repli, fermeture normale")

    with tempfile.TemporaryDirectory(prefix="sion-gpui-ui-") as name:
        profile = Path(name)
        (profile / "preferences.json").write_text(json.dumps({
            "global_shortcuts": False, "shortcuts_revision": 1,
        }))
        env = dict(os.environ, SION_GPUI_DATA_DIR=name,
                   __EGL_VENDOR_LIBRARY_FILENAMES=os.devnull,
                   LIBGL_DRIVERS_PATH=str(profile / "aucun-pilote"))
        result = subprocess.run([str(binary)], env=env, capture_output=True, text=True, timeout=20)
        assert result.returncode == 1, (result.returncode, result.stderr[-1600:])
        assert not gpu_events(profile)
        assert "Impossible d’ouvrir la fenêtre Sion GPUI" in (profile / "logs/sion-gpui.log").read_text()
        print("OK : aucun pilote disponible, erreur explicite sans panique ni boucle")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    args = parser.parse_args()
    if os.environ.get("SION_GPUI_HEADLESS") != "1" or not os.environ.get("DISPLAY"):
        parser.error("Utiliser run-gpui-headless.py sur un affichage privé")
    check(args.binary.resolve(strict=True))
