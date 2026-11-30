#!/usr/bin/env python3
"""Aperçus de liens : carte rendue depuis un serveur OG local, et silence E2EE.

Le scénario positif sert une page OpenGraph sur la boucle locale (le mode
aperçu autorise explicitement les fixtures privées) et vérifie la carte :
titre, description, domaine, image réellement peinte. Le scénario chiffré,
avec le réglage par défaut « aperçus dans les salons chiffrés = non », ne doit
émettre **aucune** requête vers ce serveur et ne peindre aucune carte.
"""
import importlib.util
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import threading
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
ui_spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(ui_spec)
ui_spec.loader.exec_module(ui)

TITLE = "Tabulus × Bâtiments × Annohead"
DESCRIPTION = "Le bâtiment Tabulus expliqué, plan par plan."
SITE = "Annohead"
IMAGE_RGB = (214, 84, 72)

REQUESTS = []
SERVER = None


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        REQUESTS.append(self.path)
        if self.path == "/page":
            image = f"http://127.0.0.1:{SERVER.server_port}/image.png"
            body = f"""<!doctype html><html><head>
                <meta property="og:title" content="{TITLE}">
                <meta property="og:description" content="{DESCRIPTION}">
                <meta property="og:site_name" content="{SITE}">
                <meta property="og:image" content="{image}">
            </head><body>fixture</body></html>""".encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path == "/image.png":
            from io import BytesIO

            buffer = BytesIO()
            Image.new("RGB", (160, 160), IMAGE_RGB).save(buffer, "PNG")
            body = buffer.getvalue()
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path == "/empty":
            # Page sans OpenGraph ni <title> : le serveur ne sert aucun aperçu
            # exploitable, le client ne doit peindre aucune carte (Tauri :
            # `data.title || data.description`).
            body = b"<!doctype html><html><body>sans metadonnees</body></html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.end_headers()


def start_server():
    global SERVER
    SERVER = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=SERVER.serve_forever, daemon=True)
    thread.start()
    return SERVER.server_port


def profile_of(f):
    return f.profile


def positive(window, process, log, destination):
    import importlib.util as util
    spec = util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
    feedback = util.module_from_spec(spec)
    spec.loader.exec_module(feedback)
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "link-preview-card" in f.load("preview-layout.json"), "Carte d'aperçu absente")
    f.wait(
        lambda: (profile_of(f) / "preview-link.json").exists()
        and json.loads((profile_of(f) / "preview-link.json").read_text())["image"],
        "Charge d'aperçu absente",
    )
    data = json.loads((profile_of(f) / "preview-link.json").read_text())
    assert data["title"] == TITLE, f"titre inattendu : {data['title']!r}"
    assert DESCRIPTION in data["description"], f"description inattendue : {data['description']!r}"
    assert data["site"] == SITE, f"domaine inattendu : {data['site']!r}"
    assert data["image"] is True, "image de l'aperçu non retenue"
    card = f.bounds("link-preview-card")
    image = f.bounds("link-preview-image")
    assert 150 <= card[2] <= 400, f"largeur de carte inattendue : {card}"
    assert 78 <= card[3] <= 220, f"hauteur de carte inattendue : {card}"
    assert abs(image[2] - 80) < 1 and abs(image[3] - 80) < 1, f"vignette non carrée : {image}"
    assert card[0] <= image[0] and image[0] + image[2] <= card[0] + card[2], "image hors carte"
    path = f.capture("apercu")
    time.sleep(0.6)
    path = f.capture("apercu-image")
    with Image.open(path) as frame:
        pixel = frame.convert("RGB").getpixel(
            (round(image[0] + image[2] / 2), round(image[1] + image[3] / 2))
        )
    assert all(abs(pixel[i] - IMAGE_RGB[i]) <= 12 for i in range(3)), (
        f"l'image de l'aperçu n'est pas peinte : {pixel}"
    )
    assert "/page" in REQUESTS, f"page OG non demandée : {REQUESTS}"
    print(f"OK aperçu : « {TITLE} », {SITE}, image {image[2]}×{image[3]} peinte", flush=True)


def encrypted(window, process, log, destination):
    import importlib.util as util
    spec = util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
    feedback = util.module_from_spec(spec)
    spec.loader.exec_module(feedback)
    f = feedback.Fixture(window, process, log, destination)
    f.wait(
        lambda: "bubble-link-preview-0" in f.load("preview-layout.json"),
        "Message du salon chiffré absent",
    )
    before = len(REQUESTS)
    # Laisse le temps à une requête éventuelle (serveur ou appareil) de partir.
    for _ in range(20):
        assert "link-preview-card" not in f.load("preview-layout.json"), (
            "carte d'aperçu peinte dans un salon chiffré avec le réglage par défaut"
        )
        time.sleep(0.15)
    assert len(REQUESTS) == before, f"requêtes émises depuis un salon chiffré : {REQUESTS[before:]}"
    assert not (f.profile / "preview-link.json").exists(), "aperçu chargé malgré le réglage chiffré"
    f.capture("salon-chiffre")
    print("OK salon chiffré : aucune carte et aucune requête (défaut désactivé)", flush=True)


def empty_metadata(window, process, log, destination):
    import importlib.util as util
    spec = util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
    feedback = util.module_from_spec(spec)
    spec.loader.exec_module(feedback)
    f = feedback.Fixture(window, process, log, destination)
    f.wait(
        lambda: "bubble-link-preview-0" in f.load("preview-layout.json"),
        "Message du scénario vide absent",
    )
    # Une page sans métadonnées revient avec des champs vides : la carte ne doit
    # pas être peinte du tout (elle formait une capsule vide pleine largeur).
    for _ in range(20):
        assert "link-preview-card" not in f.load("preview-layout.json"), (
            "capsule d'aperçu vide peinte"
        )
        time.sleep(0.15)
    assert "/empty" in REQUESTS, f"page sans métadonnées non demandée : {REQUESTS}"
    f.capture("apercu-vide")
    print("OK aperçu vide : aucune capsule peinte pour une page sans OpenGraph", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    port = start_server()
    url = f"http://127.0.0.1:{port}/page"
    os.environ["SION_PREVIEW_LINK_URL"] = url
    os.environ["SION_GPUI_PREVIEW_LINK_FIXTURE"] = "1"
    destination = ROOT / "sion-gpui/artifacts/link-preview"
    destination.mkdir(parents=True, exist_ok=True)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    ui.run_scenario(binary, destination, "parity-chat-link-preview", exercise=positive)
    print(f"requêtes du scénario positif : {REQUESTS}", flush=True)
    REQUESTS.clear()
    ui.run_scenario(binary, destination, "parity-chat-link-preview-encrypted", exercise=encrypted)
    print(f"requêtes du scénario chiffré : {REQUESTS}", flush=True)
    REQUESTS.clear()
    os.environ["SION_PREVIEW_LINK_URL"] = f"http://127.0.0.1:{port}/empty"
    ui.run_scenario(binary, destination, "parity-chat-link-preview-empty", exercise=empty_metadata)
    print(f"requêtes du scénario sans métadonnées : {REQUESTS}", flush=True)
    for log in destination.glob("*.log"):
        assert "[panic]" not in log.read_text(errors="replace"), f"panique pendant {log.name}"
    print("OK aperçus de liens : client OG, carte et confidentialité E2EE", flush=True)
