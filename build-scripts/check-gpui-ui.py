#!/usr/bin/env python3
"""Capture only the test process's X11 window, using an isolated preview profile.

Requires a development build, XWayland, xdotool and ImageMagick import.
Each process is closed before the next scenario. No desktop capture or
production account is used.
"""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import time


def run_scenario(binary, destination, scenario):
    environment = dict(os.environ, XDG_SESSION_TYPE="x11", RUST_LOG="warn")
    environment.pop("WAYLAND_DISPLAY", None)
    with (destination / f"{scenario}.log").open("w") as log:
        process = subprocess.Popen(
            ["nice", "-n", "15", str(binary), f"--preview={scenario}"],
            env=environment, stdout=log, stderr=log, start_new_session=True,
        )
        try:
            deadline = time.monotonic() + 20
            window = None
            while time.monotonic() < deadline and process.poll() is None:
                found = subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
                    capture_output=True, text=True, check=False,
                )
                if found.returncode == 0 and found.stdout.strip():
                    window = found.stdout.splitlines()[0]
                    break
                time.sleep(0.2)
            if not window:
                raise RuntimeError(f"Fenêtre absente : {scenario} ; consulter son journal")
            screenshot = destination / f"{scenario}.png"
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                time.sleep(0.5)
                if process.poll() is not None:
                    raise RuntimeError(f"Le processus s'est arrêté avant le rendu : {scenario}")
                subprocess.run(["import", "-window", window, str(screenshot)], check=True, timeout=10)
                if screenshot.stat().st_size >= 4096:
                    break
            else:
                raise RuntimeError(f"Capture vide après 15 secondes : {scenario}")
            # One idle development preview, without login or media. This is a
            # diagnostic snapshot, not a comparison with the production client.
            memory_file = Path(f"/proc/{process.pid}/smaps_rollup")
            if memory_file.exists():
                memory = {}
                for line in memory_file.read_text().splitlines():
                    key, separator, value = line.partition(":")
                    if separator and key in {"Rss", "Pss", "Swap", "Private_Clean", "Private_Dirty"}:
                        memory[key + "_kib"] = int(value.split()[0])
                (destination / f"{scenario}.memory.json").write_text(json.dumps({"scenario": scenario, "build": "development", "account": "isolated_preview", **memory}, indent=2) + "\n")
            # WM_DELETE_WINDOW works even when the compositor has declined
            # activation. Synthetic keyboard shortcuts depend on focus.
            subprocess.run(["xdotool", "windowquit", window], check=True, capture_output=True)
            process.wait(timeout=10)
            if process.returncode != 0:
                raise RuntimeError(f"Échec du processus : {scenario} ({process.returncode})")
            log.flush()
            if "panicked at" in (destination / f"{scenario}.log").read_text():
                raise RuntimeError(f"Panique dans un thread : {scenario} ; consulter son journal")
            print(f"OK {scenario} : {screenshot}", flush=True)
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()


def main():
    repository = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios", nargs="*", default=["workspace", "login", "settings", "audio", "camera", "models", "emoji", "notifications", "import-sound", "import-video", "admin"])
    parser.add_argument("--binary", type=Path, default=repository / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--destination", type=Path, default=repository / "sion-gpui/artifacts")
    args = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        parser.error("Une session X11 ou XWayland est nécessaire")
    if not args.binary.is_file():
        parser.error("Construire le binaire de développement avant ce contrôle")
    allowed = {"workspace", "login", "settings", "audio", "camera", "models", "emoji", "notifications", "import-sound", "import-video", "admin", "poll", "light", "members"}
    if set(args.scenarios) - allowed:
        parser.error("Scénario d'aperçu inconnu")
    args.destination.mkdir(parents=True, exist_ok=True)
    for scenario in args.scenarios:
        run_scenario(args.binary.resolve(), args.destination, scenario)


if __name__ == "__main__":
    main()
