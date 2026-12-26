#!/usr/bin/env python3
"""Download centre of GPUI: badge, panel and real saving.

`downloads` and `downloads-en`: panel open on the offered update and one example of each
state (running, done, failed, missing file). Escape closes it, the badge opens it again, the
filters sort the lines.

`update-announce` (and `-en`, `-left`, `-top`, `-right`, `-bottom`): an offered version
opens the announcement bubble by itself next to the button, without the panel. It does not
overlap the bar of the spaces, is aligned with the button in the four positions, keeps its
place under the release notes; its close button or the opening of the panel closes it for
the session, the dot stays.

`parity-chat-attachments`: a chat picture, served locally, opened then "Save" twice. Both
files arrive in the imposed folder (`SION_GPUI_DOWNLOAD_DIR`), the second without
overwriting the first, the badge becomes a tick and the panel lists both finished lines.

To run under a private Xvfb: python3 build-scripts/run-gpui-headless.py python3
build-scripts/check-gpui-downloads.py
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
DATA = (ROOT / "public/branding/demarrage-desktop.webp").read_bytes()
BINARY = ROOT / "src-tauri/target/debug/sion-gpui"


class Images(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "image/webp")
        self.send_header("Content-Length", str(len(DATA)))
        self.end_headers()
        try:
            self.wfile.write(DATA)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *args):
        pass


def harness(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ")
                        for line in log.read_text().splitlines()
                        if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def layout():
        for _ in range(50):
            try:
                return json.loads((profile / "preview-layout.json").read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(0.02)
        raise AssertionError("Géométrie absente")

    def wait(predicate, message, seconds=10):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    return
            except (KeyError, TypeError, StopIteration):
                pass
            time.sleep(0.08)
        raise AssertionError(message)

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)

    def click(name):
        rect = layout()[name]
        xdo("mousemove", "--window", window, round(rect[0] + rect[2] / 2), round(rect[1] + rect[3] / 2))
        time.sleep(0.15)
        xdo("click", 1)

    def key(value):
        xdo("key", "--window", window, "--clearmodifiers", value)

    def capture(name):
        time.sleep(0.3)
        subprocess.run(["import", "-window", window, str(destination / f"{name}.png")], check=True, timeout=10)

    def entries(state=None):
        return {key for key in layout()
                if key.startswith("download-entry-") and (state is None or key.endswith(f"-{state}"))}

    return profile, layout, wait, click, key, capture, entries


def fixture(window, process, log, destination):
    """Preview panel: states, closing, reopening and filters."""
    scenario = destination.name
    profile, layout, wait, click, key, capture, entries = harness(window, process, log, destination)
    wait(lambda: "downloads-panel" in layout() and len(entries()) == 7, "panneau ou lignes absents")
    data = layout()
    for state in ("running", "done", "failed", "missing"):
        assert entries(state), f"aucune ligne « {state} »"
    assert len(entries("running")) == 2 and len(entries("done")) == 3, sorted(entries())
    assert "downloads-update" in data, "carte de mise à jour absente"
    assert "downloads-update-install" in data and "downloads-update-later" in data
    assert "downloads-badge-running" in data, "la pastille ne compte pas le travail en cours"
    panel, rail = data["downloads-panel"], data["espaces"]
    apart = (panel[0] >= rail[0] + rail[2] or rail[0] >= panel[0] + panel[2]
             or panel[1] >= rail[1] + rail[3] or rail[1] >= panel[1] + panel[3])
    assert apart, ("panneau posé sur la barre des espaces", panel, rail)
    update, first = data["downloads-update"], min(data[k][1] for k in entries())
    assert update[1] < first, "la mise à jour n'est pas épinglée en tête"
    capture(f"{scenario}-open")

    key("Escape")
    wait(lambda: "downloads-panel" not in layout() and not entries(), "Échap ne ferme pas le panneau")
    click("downloads-button")
    wait(lambda: "downloads-panel" in layout() and len(entries()) == 7, "la pastille ne rouvre pas le panneau")

    click("downloads-filter-images")
    wait(lambda: len(entries()) == 2, "le filtre Images garde d'autres lignes")
    click("downloads-filter-videos")
    wait(lambda: len(entries()) == 2, "le filtre Vidéos garde d'autres lignes")
    click("downloads-filter-all")
    wait(lambda: len(entries()) == 7, "Tout ne rend pas toutes les lignes")

    # Removing a failed line: it disappears, the others stay.
    failed = next(iter(entries("failed"))).removeprefix("download-entry-").removesuffix("-failed")
    click(f"download-{failed}-remove")
    wait(lambda: len(entries()) == 6 and not entries("failed"), "la ligne en échec n'est pas retirée")
    capture(f"{scenario}-after")
    print(f"OK {scenario} : états, Échap, réouverture, filtres et retrait", flush=True)


def announce(window, process, log, destination):
    """Announcement bubble: alone, anchored to the button, closed for the session."""
    scenario = destination.name
    profile, layout, wait, click, key, capture, entries = harness(window, process, log, destination)
    wait(lambda: "update-bubble" in layout(), "la bulle d'annonce n'apparaît pas")
    data = layout()
    for name in ("update-bubble-install", "update-bubble-notes", "update-bubble-close", "downloads-badge-update"):
        assert name in data, f"{name} absent"
    assert "downloads-panel" not in data, "le panneau s'ouvre avec la bulle"
    assert "update-bubble-later" not in data, "« Plus tard » est réservé au panneau"
    bubble, rail, button = data["update-bubble"], data["espaces"], data["downloads-button"]
    apart = (bubble[0] >= rail[0] + rail[2] or rail[0] >= bubble[0] + bubble[2]
             or bubble[1] >= rail[1] + rail[3] or rail[1] >= bubble[1] + bubble[3])
    assert apart, ("bulle posée sur la barre des espaces", bubble, rail)
    if rail[2] > rail[3]:
        # Horizontal bar: the bubble overflows under (or over) the button.
        assert bubble[0] < button[0] + button[2] and button[0] < bubble[0] + bubble[2], (bubble, button)
        gap = bubble[1] - (rail[1] + rail[3]) if bubble[1] > rail[1] else rail[1] - (bubble[1] + bubble[3])
    else:
        # Vertical bar: bottom edge aligned with that of the button.
        assert abs(bubble[1] + bubble[3] - (button[1] + button[3])) <= 1, (bubble, button)
        gap = bubble[0] - (rail[0] + rail[2]) if bubble[0] > rail[0] else rail[0] - (bubble[0] + bubble[2])
    assert 4 <= gap <= 12, ("bulle décollée de la barre", gap, bubble, rail)
    capture(scenario)

    if scenario == "update-announce":
        click("update-bubble-notes")
        wait(lambda: "update-notes-card" in layout(), "« Voir les nouveautés » n'ouvre pas les notes")
        key("Escape")
        wait(lambda: "update-notes-card" not in layout(), "Échap ne ferme pas les notes")
        assert "update-bubble" in layout(), "la bulle disparaît après les nouveautés"
        click("update-bubble-close")
        wait(lambda: "update-bubble" not in layout(), "la croix ne ferme pas la bulle")
        assert "downloads-badge-update" in layout(), "la croix éteint aussi le point"
        capture(f"{scenario}-closed")
        print(f"OK {scenario} : bulle ancrée, nouveautés, croix, point conservé", flush=True)
    elif scenario == "update-announce-en":
        click("downloads-button")
        wait(lambda: "downloads-panel" in layout() and "update-bubble" not in layout(),
             "le panneau ne remplace pas la bulle")
        assert "downloads-update" in layout(), "carte de mise à jour absente du panneau"
        key("Escape")
        wait(lambda: "downloads-panel" not in layout(), "Échap ne ferme pas le panneau")
        time.sleep(0.5)
        assert "update-bubble" not in layout(), "la bulle revient après le panneau"
        assert "downloads-badge-update" in layout(), "le point s'éteint sans « Plus tard »"
        print(f"OK {scenario} : le panneau ouvert vaut annonce, le point reste", flush=True)
    else:
        print(f"OK {scenario} : bulle ancrée au bouton", flush=True)


def save(window, process, log, destination):
    """Saves a chat picture twice in the imposed folder."""
    profile, layout, wait, click, key, capture, entries = harness(window, process, log, destination)
    folder = Path(os.environ["SION_GPUI_DOWNLOAD_DIR"])
    wait(lambda: any(k.startswith("attachment-") for k in layout()), "aucune image dans le fil", 20)
    image = sorted(k for k in layout() if k.startswith("attachment-"))[0]
    assert "downloads-badge-idle" in layout(), "la pastille n'est pas au repos au départ"
    click(image)
    wait(lambda: "viewer-save" in layout(), "la visionneuse ne propose pas Enregistrer", 15)
    click("viewer-save")
    wait(lambda: len(list(folder.iterdir())) == 1, "le premier fichier n'arrive pas", 15)
    wait(lambda: "downloads-badge-done" in layout(), "la pastille ne montre pas la coche")
    click("viewer-save")
    wait(lambda: len(list(folder.iterdir())) == 2, "le second fichier n'arrive pas", 15)
    files = sorted(folder.iterdir())
    assert [f.name for f in files] == ["image (1).png", "image.png"], [f.name for f in files]
    for file in files:
        assert file.read_bytes() == DATA, f"contenu différent : {file.name}"
    key("Escape")
    time.sleep(0.4)
    click("downloads-button")
    wait(lambda: len(entries("done")) == 2, "le panneau ne liste pas les deux fichiers")
    capture("downloads-saved")
    history = json.loads((profile / "downloads.json").read_text())
    assert sorted(entry["name"] for entry in history) == ["image (1).png", "image.png"], history
    print("OK enregistrement : deux fichiers sans écrasement, coche, panneau et historique", flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS"), "lancer via run-gpui-headless.py (Xvfb privé)"
    destination = ROOT / "sion-gpui/artifacts/downloads"
    destination.mkdir(parents=True, exist_ok=True)
    announces = ["update-announce", "update-announce-en", "update-announce-left",
                 "update-announce-top", "update-announce-right", "update-announce-bottom"]
    wanted = sys.argv[1:] or ["downloads", "downloads-en", *announces, "save"]
    for scenario in ("downloads", "downloads-en"):
        if scenario in wanted:
            target = destination / scenario
            target.mkdir(exist_ok=True)
            ui.run_scenario(BINARY, target, scenario, exercise=fixture)
    for scenario in announces:
        if scenario in wanted:
            target = destination / scenario
            target.mkdir(exist_ok=True)
            ui.run_scenario(BINARY, target, scenario, exercise=announce)
    if "save" in wanted:
        server = ThreadingHTTPServer(("127.0.0.1", 0), Images)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        os.environ["SION_GPUI_TEST_IMAGE_ORIGIN"] = f"http://127.0.0.1:{server.server_port}"
        os.environ["SION_GPUI_PREVIEW_LINK_FIXTURE"] = "1"
        try:
            with tempfile.TemporaryDirectory(prefix="sion-gpui-downloads-") as folder:
                os.environ["SION_GPUI_DOWNLOAD_DIR"] = folder
                target = destination / "save"
                target.mkdir(exist_ok=True)
                ui.run_scenario(BINARY, target, "parity-chat-attachments", exercise=save)
        finally:
            server.shutdown()
            server.server_close()
