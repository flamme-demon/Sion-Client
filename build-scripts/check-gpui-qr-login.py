#!/usr/bin/env python3
"""Ordinateur connecté en scannant son QR code, de bout en bout et en local.

La vraie application (pas l'aperçu) affiche le QR code ; il est lu sur une
capture d'écran par jsQR, le décodeur du téléphone ; un téléphone de
remplacement (`examples/telephone_qr.rs`) l'autorise ; une fausse personne
accepte sur la page d'un Continuwuity jetable (Docker, 127.0.0.1).
Aucun compte réel, ni trousseau, ni serveur extérieur.

  python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-qr-login.py
"""
import importlib.util
import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import tempfile
import time
import urllib.request

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("entrees", ROOT / "build-scripts/check-entrees.py")
entrees = importlib.util.module_from_spec(spec)
spec.loader.exec_module(entrees)
SORTIE = ROOT / "sion-gpui/artifacts/entry/qr-reel"
# Bouton principal du thème sombre par défaut.
ACCENT = (0xA8, 0xC7, 0xFA)
JSQR = """const jsQR = require("jsqr"); const fs = require("fs"); const [l, h] = process.argv.slice(1).map(Number);
const lu = (jsQR.default ?? jsQR)(new Uint8ClampedArray(fs.readFileSync(0)), l, h, { inversionAttempts: "dontInvert" });
if (!lu) process.exit(3); process.stdout.write(Buffer.from(lu.binaryData).toString("hex") + " " + lu.data.length);"""


def xdo(*args):
    return subprocess.run(["xdotool", *map(str, args)], capture_output=True, text=True, timeout=10).stdout


def capture(fenetre, nom):
    chemin = SORTIE / f"{nom}.png"
    subprocess.run(["import", "-window", fenetre, str(chemin)], check=True, timeout=10)
    return Image.open(chemin).convert("RGB")


def bouton_principal(image):
    """Centre du plus haut bouton plein à la couleur d'accent, ou None."""
    largeur, hauteur = image.size
    points = image.load()
    proche = lambda c: all(abs(a - b) <= 6 for a, b in zip(c, ACCENT))
    for y in range(0, hauteur, 4):
        serie = [x for x in range(420, largeur, 4) if proche(points[x, y])]
        if len(serie) > 60:
            return (serie[0] + serie[-1]) // 2, y + 20
    return None


def lire_qr(image):
    rgba = image.convert("RGBA")
    lu = subprocess.run(["node", "-e", JSQR, *map(str, rgba.size)], input=rgba.tobytes(), capture_output=True, cwd=ROOT)
    return lu.stdout.decode().split() if lu.returncode == 0 else None


def jusqua(essai, delai, message):
    limite = time.monotonic() + delai
    while time.monotonic() < limite:
        if resultat := essai():
            return resultat
        time.sleep(.4)
    raise AssertionError(message)


def main():
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Lancer par run-gpui-headless.py"
    SORTIE.mkdir(parents=True, exist_ok=True)
    env_cargo = {**os.environ, "PATH": f"{Path.home()}/.cargo/bin:{os.environ['PATH']}"}
    subprocess.run(["cargo", "build", "-q", "-p", "sion-matrix", "--example", "telephone_qr"], cwd=ROOT / "src-tauri", env=env_cargo, check=True)
    jeton, nom, mdp = f"banc-{secrets.token_hex(6)}", f"trinity{os.getpid()}", secrets.token_hex(8)
    serveur = f"http://127.0.0.1:{entrees.PORTS['cw']}"
    telephone = application = None
    with tempfile.TemporaryDirectory(prefix="sion-gpui-ui-") as temporaire:
        try:
            entrees.lancer_continuwuity(jeton)
            entrees.attendre(entrees.PORTS["cw"])
            entrees.premier_compte()
            telephone = subprocess.Popen(
                [str(ROOT / "src-tauri/target/debug/examples/telephone_qr"), serveur, jeton, nom, mdp],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env={**os.environ, "TMPDIR": temporaire})
            ligne = lambda: telephone.stdout.readline().strip()
            assert ligne() == "PRET"

            profil = Path(temporaire, "profil")
            profil.mkdir()
            (profil / "preferences.json").write_text(json.dumps({
                "server": serveur, "global_shortcuts": False, "shortcuts_revision": 1, "language": "fr",
                # Laissés par le compte précédent de cet ordinateur.
                "account": "@ancien:cw.test", "default_channel": "!vocal:cw.test", "auto_join_voice": True,
                "drafts": {"!vocal:cw.test": "brouillon"}}))
            env = {**os.environ, "SION_GPUI_DATA_DIR": str(profil), "SION_TAURI_DATA_DIR": f"{temporaire}/t", "SION_TAURI_WEBVIEW_DIR": f"{temporaire}/w",
                   "PULSE_SERVER": "/nonexistent", "PIPEWIRE_REMOTE": "none", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/nonexistent", "XDG_SESSION_TYPE": "x11"}
            env.pop("WAYLAND_DISPLAY", None)
            with (SORTIE / "application.log").open("w") as journal:
                application = subprocess.Popen(["nice", "-n", "15", str(ROOT / "src-tauri/target/debug/sion-gpui")], env=env, stdout=journal, stderr=journal, start_new_session=True)
            fenetre = jusqua(lambda: xdo("search", "--onlyvisible", "--pid", application.pid).split(), 30, "Fenêtre absente")[0]
            xdo("windowfocus", "--sync", fenetre)
            # Le bouton descend quand le serveur répond : deux captures d'accord.
            places = [None]

            def bouton_pose():
                places.append(bouton_principal(capture(fenetre, "1-connexion")))
                return places[-1] if places[-1] and places[-1] == places[-2] else None

            x, y = jusqua(bouton_pose, 30, "Bouton « Se connecter avec ton téléphone » absent")
            xdo("mousemove", "--window", fenetre, x, y, "click", 1)
            octets, longueur_texte = jusqua(lambda: lire_qr(capture(fenetre, "2-qr")), 30, "QR code illisible par le décodeur du téléphone")
            print(f"QR lu à l'écran : {len(octets) // 2} octets, texte de {longueur_texte} caractères", flush=True)
            telephone.stdin.write(octets + "\n")
            telephone.stdin.flush()
            code = ligne()
            assert code.startswith("CODE "), code
            time.sleep(4)
            capture(fenetre, "3-code")
            for chiffre in code[5:]:
                xdo("key", "--window", fenetre, chiffre)
            time.sleep(.5)
            xdo("key", "--window", fenetre, "Return")
            page = ligne()
            assert page.startswith("PAGE "), page
            time.sleep(1)
            capture(fenetre, "4-autoriser")
            entrees.naviguer(page[5:], {"identifier": nom, "username": nom, "password": mdp})
            fin = ligne()
            assert fin == "FIN Ok(Ok(()))", fin
            jusqua(lambda: (profil / "matrix").exists() and any(profil.rglob("session.json")), 20, "Session non enregistrée")
            time.sleep(2)
            image = capture(fenetre, "5-arrivee")
            assert bouton_principal(image), "Écran d'arrivée absent"
            reglages = json.loads((profil / "preferences.json").read_text())
            assert reglages["account"] == f"@{nom}:cw.test", reglages["account"]
            assert not (reglages["default_channel"] or reglages["auto_join_voice"] or reglages["drafts"]), "réglages de l'ancien compte gardés"
            assert reglages["language"] == "fr", "réglage de l'ordinateur perdu"
            print("OK : QR affiché, scanné, code, autorisation, ordinateur connecté ; rien de l'ancien compte", flush=True)
            return 0
        finally:
            if application and application.poll() is None:
                os.killpg(application.pid, signal.SIGTERM)
                application.wait(timeout=10)
            if telephone and telephone.poll() is None:
                telephone.kill()
            subprocess.run(["docker", "rm", "-f", entrees.conteneur("cw")], capture_output=True)


if __name__ == "__main__":
    sys.exit(main())
