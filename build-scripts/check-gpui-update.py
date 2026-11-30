#!/usr/bin/env python3
"""Mise à jour en place de Sion GPUI, de bout en bout, sous Linux.

Un paquet installé (binaire courant, lanceur, sion-gpui-libs) trouve une
version 9.9.9 sur un flux local, la télécharge, vérifie sa signature (clé de
test jetable produite par `tauri signer`), remplace ses fichiers, se relance
et quitte ; la nouvelle instance attend sa fin puis efface les `*.sion-old`.

À lancer sous Xvfb privé :
    python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-update.py
Le profil est temporaire : aucun compte, aucun réseau hors 127.0.0.1.
"""
import argparse
import functools
import http.server
import json
import os
import shutil
import signal
import subprocess
import tarfile
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MARKER = "NOUVEAU.txt"


def wait(predicate, seconds, message):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.2)
    raise AssertionError(message)


def alive(pid):
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except FileNotFoundError:
        return False
    return not stat.rsplit(")", 1)[1].lstrip().startswith("Z")


def bundle(binary, libs, destination):
    destination.mkdir(parents=True)
    shutil.copy2(binary, destination / "sion-gpui")
    shutil.copytree(libs, destination / "sion-gpui-libs")
    static = destination / "sion-gpui-libs/FFMPEG-STATIC.txt"
    if not static.exists():
        static.write_text("essai de mise à jour\n")
    launcher = destination / "lancer.sh"
    launcher.write_text('#!/bin/sh\nexec "$(dirname "$0")/sion-gpui" "$@"\n')
    launcher.chmod(0o755)


def generate(key):
    subprocess.run(["bun", "run", "tauri", "signer", "generate", "-w", str(key), "-p", "", "--ci", "-f"],
                   cwd=ROOT, check=True, capture_output=True)
    return Path(f"{key}.pub").read_text().strip()


def sign(work, package):
    key = work / "test.key"
    generate(key)
    subprocess.run(["bun", "run", "tauri", "signer", "sign", "--private-key-path", str(key), "-p", "", str(package)],
                   cwd=ROOT, check=True, capture_output=True,
                   env=dict(os.environ, TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""))
    return (work / "test.key.pub").read_text().strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--captures", type=Path, help="dossier des captures (bannière proposée et refusée)")
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS"), "lancer via run-gpui-headless.py (Xvfb privé)"
    libs = args.binary.parent / "sion-gpui-libs"
    assert args.binary.is_file() and libs.is_dir(), f"binaire ou sion-gpui-libs absent près de {args.binary}"

    with tempfile.TemporaryDirectory(prefix="sion-gpui-update-") as temporary:
        work = Path(temporary)
        installed, serve, data = work / "install", work / "serve", work / "data"
        bundle(args.binary, libs, installed)

        # Nouvelle version : mêmes fichiers, lanceur modifié, un fichier en plus.
        staging = work / "staging/sion-gpui"
        shutil.copytree(installed, staging)
        (staging / MARKER).write_text("9.9.9\n")
        with (staging / "lancer.sh").open("a") as launcher:
            launcher.write("# 9.9.9\n")
        serve.mkdir()
        name = "Sion-GPUI-9.9.9-linux-x86_64.tar.gz"
        package = serve / name
        with tarfile.open(package, "w:gz", compresslevel=1) as archive:
            archive.add(staging, arcname="sion-gpui")
        public_key = sign(work, package)

        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=serve)
        handler.log_message = lambda *_: None
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{server.server_address[1]}"
        (serve / "releases.json").write_text(json.dumps([{
            "tag_name": "v9.9.9", "prerelease": False, "draft": False,
            "html_url": f"{base}/release",
            "assets": [
                {"name": name, "size": package.stat().st_size, "browser_download_url": f"{base}/{name}"},
                {"name": f"{name}.sig", "browser_download_url": f"{base}/{name}.sig"},
            ],
        }]))

        # Profil Tauri vide : l'essai ne doit jamais reprendre la vraie session.
        (work / "tauri-data").mkdir()
        (work / "tauri-webview").mkdir()
        environment = dict(os.environ, XDG_SESSION_TYPE="x11", RUST_LOG="info",
                           SION_GPUI_DATA_DIR=str(data),
                           SION_TAURI_DATA_DIR=str(work / "tauri-data"),
                           SION_TAURI_WEBVIEW_DIR=str(work / "tauri-webview"),
                           SION_GPUI_UPDATE_FEED=f"{base}/releases.json",
                           SION_GPUI_UPDATE_KEY=public_key,
                           SION_GPUI_UPDATE_AUTOINSTALL="1")
        environment.pop("WAYLAND_DISPLAY", None)

        def capture(name, pid):
            if args.captures:
                args.captures.mkdir(parents=True, exist_ok=True)
                window = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
                                        capture_output=True, text=True, timeout=10).stdout.split()[-1]
                # Sans gestionnaire de fenêtres, forcer un nouveau rendu (cf. check-gpui-ui.py).
                values = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", window],
                                                 text=True, timeout=5)
                geometry = dict(line.split("=", 1) for line in values.splitlines() if "=" in line)
                width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
                subprocess.run(["xdotool", "windowfocus", "--sync", window], capture_output=True, timeout=5)
                for size in ((width + 1, height + 1), (width, height)):
                    subprocess.run(["xdotool", "windowsize", "--sync", window, *map(str, size)],
                                   check=True, capture_output=True, timeout=5)
                time.sleep(1.5)
                subprocess.run(["import", "-window", window, str(args.captures / f"{name}.png")],
                               check=True, timeout=10)

        def logs():
            return "".join(p.read_text(errors="replace") for p in data.rglob("*.log"))

        # Sans installation automatique : la bannière propose la version.
        if args.captures:
            shown = subprocess.Popen([str(installed / "sion-gpui")],
                                     env={k: v for k, v in environment.items() if k != "SION_GPUI_UPDATE_AUTOINSTALL"},
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                wait(lambda: "proposée=9.9.9" in logs(), 60, "la version 9.9.9 n'a pas été proposée")
                time.sleep(2)
                capture("update-banner-available", shown.pid)
            finally:
                shown.kill()
                shown.wait()

        # Paquet signé par une autre clé : refusé, rien ne bouge.
        before = sorted(str(p.relative_to(installed)) for p in installed.rglob("*"))
        foreign = subprocess.Popen([str(installed / "sion-gpui")],
                                   env=dict(environment, SION_GPUI_UPDATE_KEY=generate(work / "other.key")),
                                   stdout=(work / "foreign.log").open("w"), stderr=subprocess.STDOUT)
        try:
            wait(lambda: any(text in logs() for text in ("signature invalide", "invalid signature")),
                 120, "le paquet signé par une autre clé n'a pas été refusé")
            time.sleep(1)
            capture("update-banner-refused", foreign.pid)
            assert foreign.poll() is None, "le client a quitté malgré une signature refusée"
            after = sorted(str(p.relative_to(installed)) for p in installed.rglob("*") if ".sion-update" not in p.parts)
            assert after == before and not (installed / MARKER).exists(), "le dossier installé a changé"
        finally:
            foreign.kill()
            foreign.wait()
        log = (work / "first.log").open("w")
        first = subprocess.Popen([str(installed / "sion-gpui")], env=environment, stdout=log, stderr=log)
        relaunched = None
        try:
            # Recherche 1 s après le démarrage, puis téléchargement et relance.
            wait(lambda: first.poll() is not None, 240, "l'ancienne version n'a pas quitté après l'installation")
            assert (installed / MARKER).read_text() == "9.9.9\n", "fichier ajouté par la mise à jour absent"
            assert (installed / "lancer.sh").read_text().endswith("# 9.9.9\n"), "lanceur non remplacé"

            def find():
                nonlocal relaunched
                pids = subprocess.run(["pgrep", "-f", str(installed / "sion-gpui")],
                                      capture_output=True, text=True).stdout.split()
                relaunched = next((int(pid) for pid in pids if int(pid) != first.pid), None)
                return relaunched is not None
            wait(find, 20, "la nouvelle version n'a pas été lancée")
            wait(lambda: not any(installed.rglob("*.sion-old*")) and not (installed / ".sion-update").exists(),
                 40, "la nouvelle version n'a pas effacé les fichiers remplacés")
            time.sleep(3)
            assert alive(relaunched), "la nouvelle version s'est arrêtée"
            logs = "\n".join(path.read_text(errors="replace") for path in data.rglob("*.log"))
            assert "installée dans" in logs, "journal d'installation absent"
            print(f"OK mise à jour en place : paquet {package.stat().st_size // 1_000_000} Mo vérifié, "
                  f"fichiers remplacés, relance PID {first.pid} → {relaunched}, anciens fichiers effacés")
        finally:
            for pid in (first.pid, relaunched):
                if pid and alive(pid):
                    os.kill(pid, signal.SIGTERM)
            time.sleep(1)
            for pid in (first.pid, relaunched):
                if pid and alive(pid):
                    os.kill(pid, signal.SIGKILL)
            server.shutdown()


if __name__ == "__main__":
    main()
