#!/usr/bin/env python3
"""Mise à jour en place de Sion Client 2.1 (GPUI), de bout en bout, sous Linux (AppImage).

Une AppImage faite par package-gpui-appimage.sh, lancée pour de vrai (montage
FUSE), trouve une version 9.9.9 sur un flux local, la télécharge à côté
d'elle, vérifie sa signature (clé de test jetable produite par `tauri
signer`), se remplace d'un renommage, relance la nouvelle et quitte ; la
nouvelle attend sa fin. Un paquet signé par une autre clé est refusé sans
toucher au fichier.

À lancer sous Xvfb privé, après package-gpui.sh :
    python3 build-scripts/run-gpui-headless.py -- python3 build-scripts/check-gpui-update.py
Le profil est temporaire : aucun compte, aucun réseau hors 127.0.0.1.
"""
import argparse
import functools
import hashlib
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


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def appimage(archive, output):
    subprocess.run(["bash", str(ROOT / "build-scripts/package-gpui-appimage.sh"), str(archive), str(output)],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    Path(f"{output}.sha256").unlink()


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


def ours(data):
    """Processus sion-gpui de cet essai (jamais un Sion ouvert sur le bureau)."""
    marker = f"SION_GPUI_DATA_DIR={data}".encode()
    found = []
    for proc in Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        try:
            if Path(os.readlink(proc / "exe")).name != "sion-gpui":
                continue
            if marker in (proc / "environ").read_bytes().split(b"\0") and alive(int(proc.name)):
                found.append(int(proc.name))
        except OSError:
            continue
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", type=Path, default=ROOT / "dist/gpui/sion-gpui-linux-x86_64.tar.gz",
                        help="archive de package-gpui.sh")
    parser.add_argument("--captures", type=Path, help="dossier des captures (bannière proposée et refusée)")
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS"), "lancer via run-gpui-headless.py (Xvfb privé)"
    assert args.package.is_file(), f"archive absente : {args.package} (lancer package-gpui.sh)"

    with tempfile.TemporaryDirectory(prefix="sion-gpui-update-") as temporary:
        work = Path(temporary)
        applications, serve, data = work / "Applications", work / "serve", work / "data"
        applications.mkdir()
        serve.mkdir()
        installed = applications / "Sion_Client.AppImage"
        appimage(args.package, installed)
        original = digest(installed)

        # Nouvelle version : même paquet, un fichier en plus.
        staging = work / "staging"
        with tarfile.open(args.package) as archive:
            archive.extractall(staging, filter="tar")
        (staging / "sion-gpui" / MARKER).write_text("9.9.9\n")
        newer = work / "newer.tar.gz"
        with tarfile.open(newer, "w:gz", compresslevel=1) as archive:
            archive.add(staging / "sion-gpui", arcname="sion-gpui")
        shutil.rmtree(staging)
        name = "Sion_Client-9.9.9-x86_64.AppImage"
        package = serve / name
        appimage(newer, package)
        expected = digest(package)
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
                           SION_GPUI_UPDATE_AUTOINSTALL="1",
                           # AppImageLauncher (binfmt) ouvrirait sa fenêtre
                           # d'intégration à chaque lancement et à la relance.
                           APPIMAGELAUNCHER_DISABLE="1")
        environment.pop("WAYLAND_DISPLAY", None)
        for inherited in ("APPIMAGE", "APPDIR", "ARGV0", "OWD"):
            environment.pop(inherited, None)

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

        def running(seconds, message, exclude=()):
            """PID du sion-gpui de l'essai : le processus lancé est le runtime
            AppImage, qui sert le montage FUSE pendant que son fils exécute AppRun."""
            found = []
            wait(lambda: found.extend(p for p in ours(data) if p not in exclude) or found, seconds, message)
            return found[0]

        def stop(*pids):
            for pid in pids:
                if pid and alive(pid):
                    os.kill(pid, signal.SIGTERM)
            deadline = time.monotonic() + 10
            while any(pid and alive(pid) for pid in pids) and time.monotonic() < deadline:
                time.sleep(0.2)
            for pid in pids:
                if pid and alive(pid):
                    os.kill(pid, signal.SIGKILL)

        try:
            # Sans installation automatique : la pastille des téléchargements
            # signale la version (carte dans le panneau).
            if args.captures:
                shown = subprocess.Popen([str(installed)],
                                         env={k: v for k, v in environment.items() if k != "SION_GPUI_UPDATE_AUTOINSTALL"},
                                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                try:
                    wait(lambda: "proposée=9.9.9" in logs(), 60, "la version 9.9.9 n'a pas été proposée")
                    time.sleep(2)
                    capture("update-banner-available", running(10, "sion-gpui introuvable"))
                finally:
                    stop(shown.pid, *ours(data))
                    shown.wait()

            # Paquet signé par une autre clé : refusé, l'AppImage ne bouge pas.
            foreign = subprocess.Popen([str(installed)],
                                       env=dict(environment, SION_GPUI_UPDATE_KEY=generate(work / "other.key")),
                                       stdout=(work / "foreign.log").open("w"), stderr=subprocess.STDOUT)
            try:
                wait(lambda: any(text in logs() for text in ("Signature invalide", "Invalid signature")),
                     120, "le paquet signé par une autre clé n'a pas été refusé")
                time.sleep(1)
                client = running(10, "le client a quitté malgré une signature refusée")
                capture("update-banner-refused", client)
                assert digest(installed) == original, "l'AppImage a changé malgré la signature refusée"
                left = sorted(p.name for p in applications.iterdir() if p != installed)
                assert not left, f"fichiers laissés à côté de l'AppImage (refusé) : {left}"
            finally:
                stop(foreign.pid, *ours(data))
                foreign.wait()

            log = (work / "first.log").open("w")
            subprocess.Popen([str(installed)], env=environment, stdout=log, stderr=log)
            first = running(30, "l'AppImage installée n'a pas démarré")
            # Recherche 1 s après le démarrage, puis téléchargement et relance.
            wait(lambda: not alive(first), 240, "l'ancienne version n'a pas quitté après l'installation")
            assert digest(installed) == expected, "l'AppImage n'a pas été remplacée par la 9.9.9"
            assert os.access(installed, os.X_OK), "l'AppImage remplacée n'est pas exécutable"
            left = sorted(p.name for p in applications.iterdir() if p != installed)
            assert not left, f"fichiers laissés à côté de l'AppImage (après installation) : {left}"
            pid = running(30, "la nouvelle version n'a pas été lancée", exclude=(first,))
            exe = Path(os.readlink(f"/proc/{pid}/exe"))
            assert (exe.parent / MARKER).read_text() == "9.9.9\n", f"la relance ne vient pas de la 9.9.9 ({exe})"
            time.sleep(3)
            assert alive(pid), "la nouvelle version s'est arrêtée"
            assert "remplacée, relance" in logs(), "journal d'installation absent"
            print(f"OK mise à jour AppImage : paquet {package.stat().st_size // 1_000_000} Mo vérifié, "
                  f"fichier remplacé, relance PID {first} → {pid} depuis {exe.parent}")
        finally:
            stop(*ours(data))
            server.shutdown()


if __name__ == "__main__":
    main()
