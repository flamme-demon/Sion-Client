#!/usr/bin/env python3
"""Capture only the test process's X11 window, using an isolated preview profile.

Requires XWayland, xdotool and ImageMagick import. Development builds
provide the fixture scenarios; --release-login uses an empty temporary profile.
Each process is closed before the next scenario. No desktop capture or
production account is used.
"""
import argparse
from contextlib import nullcontext
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time


def run_scenario(binary, destination, scenario, profile=None, exercise=None):
    environment = dict(os.environ, XDG_SESSION_TYPE="x11", RUST_LOG="warn")
    environment.pop("WAYLAND_DISPLAY", None)
    arguments = [] if profile else [f"--preview={scenario}"]
    if profile:
        # A release-login fixture must not request real desktop shortcuts.
        # Only accept the empty temporary profile owned by this harness.
        selected_profile = Path(profile)
        if not selected_profile.name.startswith("sion-gpui-ui-"):
            raise ValueError("Le contrôle release exige son propre profil temporaire")
        preferences = selected_profile / "preferences.json"
        if preferences.exists():
            raise ValueError("Le profil de contrôle release doit être vide")
        preferences.write_text(json.dumps({"global_shortcuts": False, "shortcuts_revision": 1}))
        environment["SION_GPUI_DATA_DIR"] = profile
    with (destination / f"{scenario}.log").open("w") as log:
        process = subprocess.Popen(
            ["nice", "-n", "15", str(binary), *arguments],
            env=environment, stdout=log, stderr=log, start_new_session=True,
        )
        try:
            deadline = time.monotonic() + 20
            window = None
            while time.monotonic() < deadline and process.poll() is None:
                # A lost XWayland connection can make upstream GPUI log in a
                # tight loop. Stop only this fixture before it fills the disk.
                log_path = destination / f"{scenario}.log"
                if log_path.stat().st_size > 4 * 1024 * 1024:
                    raise RuntimeError(f"Journal graphique en boucle : {scenario} ; arrêt du test")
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
            if environment.get("SION_GPUI_HEADLESS")=="1":
                subprocess.run(["xdotool","windowfocus","--sync",window],check=True,capture_output=True,timeout=5)
            screenshot = destination / f"{scenario}.png"
            deadline = time.monotonic() + 15
            refreshed = False
            while time.monotonic() < deadline:
                time.sleep(0.5)
                if process.poll() is not None:
                    raise RuntimeError(f"Le processus s'est arrêté avant le rendu : {scenario} ({process.returncode})")
                if (destination / f"{scenario}.log").stat().st_size > 4 * 1024 * 1024:
                    raise RuntimeError(f"Journal graphique en boucle : {scenario} ; arrêt du test")
                subprocess.run(["import", "-window", window, str(screenshot)], check=True, timeout=10)
                if screenshot.stat().st_size >= 4096:
                    break
                if environment.get("SION_GPUI_HEADLESS") == "1" and not refreshed:
                    # With no window manager, the first expose can arrive while
                    # the software Vulkan pipelines are still initializing.
                    # Ask only this private window for a fresh configure/expose.
                    values = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", window], text=True, timeout=5)
                    geometry = dict(line.split("=", 1) for line in values.splitlines() if "=" in line)
                    width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
                    subprocess.run(["xdotool", "windowsize", "--sync", window, str(width+1), str(height+1)], check=True, capture_output=True, timeout=5)
                    subprocess.run(["xdotool", "windowsize", "--sync", window, str(width), str(height)], check=True, capture_output=True, timeout=5)
                    refreshed = True
            else:
                raise RuntimeError(f"Capture vide après 15 secondes : {scenario}")
            if not profile:
                lines = (destination / f"{scenario}.log").read_text().splitlines()
                selected = next((line.removeprefix("sion-preview-profile: ") for line in lines if line.startswith("sion-preview-profile: ")), None)
                if selected and Path(selected).name.startswith("sion-gpui-preview-"):
                    geometry = Path(selected) / "preview-layout.json"
                    if geometry.is_file():
                        (destination / f"{scenario}.layout.json").write_text(geometry.read_text())
            if exercise:
                exercise(window, process, destination / f"{scenario}.log", destination)
            # One idle development preview, without login or media. This is a
            # diagnostic snapshot, not a comparison with the production client.
            memory_file = Path(f"/proc/{process.pid}/smaps_rollup")
            if memory_file.exists():
                memory = {}
                for line in memory_file.read_text().splitlines():
                    key, separator, value = line.partition(":")
                    if separator and key in {"Rss", "Pss", "Swap", "Private_Clean", "Private_Dirty"}:
                        memory[key + "_kib"] = int(value.split()[0])
                (destination / f"{scenario}.memory.json").write_text(json.dumps({"scenario": scenario, "build": "release" if profile else "development", "account": "isolated_empty_profile" if profile else "isolated_preview", **memory}, indent=2) + "\n")
            if environment.get("SION_GPUI_HEADLESS") == "1":
                # Xvfb has no window manager to deliver WM_DELETE_WINDOW.
                # Focus and quit only our fixture on its private display.
                subprocess.run(["xdotool", "windowfocus", "--sync", window], check=True, capture_output=True, timeout=5)
                if environment.get("SION_GPUI_QUIT") == "window":
                    subprocess.run(["xdotool", "windowquit", window], check=True, capture_output=True, timeout=5)
                else:
                    # Ctrl+Q can destroy the window before xdotool sends key-up.
                    # Its process exit below is authoritative, even on BadWindow.
                    subprocess.run(["xdotool", "key", "--window", window, "--clearmodifiers", "ctrl+q"], check=False, capture_output=True, timeout=5)
            else:
                # WM_DELETE_WINDOW does not depend on compositor activation.
                subprocess.run(["xdotool", "windowquit", window], check=True, capture_output=True, timeout=5)
            process.wait(timeout=10)
            if environment.get("SION_GPUI_HEADLESS") == "1":
                # BadWindow can interrupt xdotool's release events after
                # Ctrl+Q. Reset those keys on the private Xvfb display so a
                # held quit shortcut cannot reach the next fixture.
                subprocess.run(["xdotool", "keyup", "Control_L", "Control_R", "q"], check=False, capture_output=True, timeout=5)
            if process.returncode != 0:
                raise RuntimeError(f"Échec du processus : {scenario} ({process.returncode})")
            log.flush()
            if "panicked at" in (destination / f"{scenario}.log").read_text():
                raise RuntimeError(f"Panique dans un thread : {scenario} ; consulter son journal")
            print(f"OK {scenario} : {screenshot}", flush=True)
        except BaseException:
            if window and process.poll() is None:
                subprocess.run(["import","-window",window,str(destination/f"{scenario}-failed.png")],check=False,timeout=10)
            raise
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
    parser.add_argument("--release-login", action="store_true", help="Ouvrir uniquement la connexion, avec un profil temporaire vide")
    args = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        parser.error("Une session X11 ou XWayland est nécessaire")
    if not args.binary.is_file():
        parser.error("Construire le binaire avant ce contrôle")
    if args.release_login:
        args.scenarios = ["login"]
    allowed = {"workspace", "login", "settings", "audio", "camera", "models", "emoji", "notifications", "import-sound", "import-video", "admin", "poll", "light", "members", "nav-left", "nav-right", "nav-top", "nav-bottom", "layout-many", "rail", "hidden", "amoled", "background", "share", "share-floating", "parity-memeboard", "parity-memeboard-bottom", "parity-soundboard", "parity-soundboard-bottom", "parity-boards-stack", "parity-boards-stack-en", "parity-shell", "parity-rail", "parity-hidden", "parity-sidebar-right", "parity-nav-left", "parity-nav-top", "parity-nav-right"}
    allowed.update({"parity-settings","parity-audio","parity-shortcuts","parity-edit-sound","parity-edit-meme"})
    allowed.update({"parity-import-meme", "parity-import-sound"})
    allowed.add("parity-chat-overflow")
    allowed.add("parity-voice-roster")
    allowed.update({"parity-voice-badges", "parity-voice-badges-clear", "parity-voice-badges-rail"})
    allowed.add("parity-member-menu-admin")
    allowed.update({"parity-members-band-top", "parity-members-band-bottom", "parity-members-band-large"})
    allowed.update({"parity-background-focus","parity-wave"})
    allowed.add("parity-image-load")
    allowed.update({"parity-emoji-composer","parity-emoji-reaction","parity-emoji-edges"})
    allowed.update({"parity-large-members", "parity-empty-history", "parity-chat-attachments"})
    allowed.update({"parity-chat-documents", "parity-history-scroll", "parity-viewer-portrait", "parity-viewer-landscape", "parity-viewer-small"})
    allowed.update({"parity-chat-formatted", "parity-chat-formatted-en"})
    if set(args.scenarios) - allowed:
        parser.error("Scénario d'aperçu inconnu")
    args.destination.mkdir(parents=True, exist_ok=True)
    with (tempfile.TemporaryDirectory(prefix="sion-gpui-ui-") if args.release_login else nullcontext(None)) as profile:
        for scenario in args.scenarios:
            run_scenario(args.binary.resolve(), args.destination, scenario, profile)


if __name__ == "__main__":
    main()
