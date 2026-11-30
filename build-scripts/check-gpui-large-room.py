#!/usr/bin/env python3
"""Large membership, empty history and delayed chat photos, in local fixtures."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import threading
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
RELEASE_IMAGES = threading.Event()
DATA = (ROOT / "public/branding/demarrage-desktop.webp").read_bytes()


class Images(BaseHTTPRequestHandler):
    def do_GET(self):
        RELEASE_IMAGES.wait(25)
        self.send_response(200)
        self.send_header("Content-Type", "image/webp")
        self.send_header("Content-Length", str(len(DATA)))
        self.end_headers()
        try:
            self.wfile.write(DATA)
        except (BrokenPipeError, ConnectionResetError):
            pass  # A failed fixture may close its pending image requests.

    def log_message(self, *args):
        pass


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def geometry():
        for _ in range(50):
            try:
                return json.loads((profile / "preview-layout.json").read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(0.02)
        raise AssertionError("Géométrie absente")

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)

    def capture(name):
        subprocess.run(["import", "-window", window, str(destination / f"large-room-{name}.png")], check=True, timeout=10)

    def resize(width, height):
        started = time.monotonic()
        xdo("windowsize", window, width, height)
        while time.monotonic() - started < 2:
            if abs(geometry()["workspace"][2] - width) < 4:
                return round(1000 * (time.monotonic() - started))
            time.sleep(0.02)
        raise AssertionError("Interface bloquée pendant le redimensionnement")

    xdo("windowactivate", "--sync", window)
    if log.stem == "parity-empty-history":
        assert "history-loading" in geometry(), "Le cache vide empêche encore la demande d’historique"
        print("OK historique demandé pour un salon dont le cache est vide", flush=True)
        return
    if log.stem == "parity-large-members":
        bounds = geometry()
        rows = [key for key in bounds if key.startswith("member-@member-")]
        assert 3 < len(rows) < 40, f"Les 1500 membres sont construits à la fois : {len(rows)}"
        readers = [rect for key, rect in bounds.items() if key.startswith("readers-")]
        assert readers and all(rect[3] < 45 for rect in readers), "La liste des 1500 lecteurs envahit le chat"
        # « +N » doit être couvert par l'infobulle du groupe : survoler le
        # compteur suffit à déclencher le constructeur (sonde préview).
        more = next((key for key in bounds if key.startswith("readers-more-")), None)
        assert more, "Compteur +N des lecteurs absent"
        rect = bounds[more]
        assert rect[2] < 80, f"Compteur +N trop large : {rect[2]} px"
        trace = profile / "preview-tooltip.json"
        trace.unlink(missing_ok=True)
        xdo("mousemove", "--window", window, round(rect[0] + rect[2] / 2), round(rect[1] + rect[3] / 2))
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline and not trace.exists():
            time.sleep(.05)
        assert trace.exists(), "Le survol du +N n’ouvre pas l’infobulle « Vu par »"
        payload = json.loads(trace.read_text())
        assert payload["id"] == more.removeprefix("readers-more-"), "Infobulle sur un autre message"
        assert payload["text"].startswith("Vu par ") and "Lecteur 1499" in payload["text"], "Infobulle des lecteurs incomplète"
        panel = bounds["members"]
        xdo("mousemove", "--window", window, round(panel[0] + 100), round(panel[1] + 250))
        xdo("click", "--repeat", 15, "--delay", 40, 5)
        time.sleep(0.5)
        assert any(key.startswith("member-@member-") and int(key.split("@member-")[1].split(":")[0]) > 12 for key in geometry()), "Les membres suivants ne s’affichent pas"
        response = resize(1100, 740)
        capture("members")
        search = geometry()["members-search"]
        xdo("mousemove", "--window", window, round(search[0]+search[2]/2), round(search[1]+search[3]/2))
        time.sleep(0.12)
        xdo("click", 1)
        xdo("type", "--window", window, "--clearmodifiers", "@member-1499:")
        deadline = time.monotonic()+3
        while time.monotonic() < deadline:
            visible = {key for key in geometry() if key.startswith("member-@member-")}
            if visible == {"member-@member-1499:sion.test"}:
                break
            time.sleep(0.05)
        else:
            capture("members-search-failed")
            raise AssertionError(f"Recherche incorrecte : {visible}")
        capture("members-search")
        (destination / "members-checks.json").write_text(json.dumps({"members":1500,"initial_rendered_rows":len(rows),"resize_response_ms":response,"search_last_member":True,"tooltip_on_plus":True}, indent=2) + "\n")
        print(f"OK 1500 membres : {len(rows)} lignes initiales, défilement, recherche, redimensionnement {response} ms", flush=True)
        return

    checks = []

    def verify(label):
        # `preview-layout.json` est réécrit pendant la peinture : un instantané
        # pris entre la purge des clés volatiles et leur `record_bounds` peut
        # être complet en JSON mais sans aucune ligne. Attendre une frame qui
        # porte les deux messages au lieu d'échouer sur cet instantané.
        deadline = time.monotonic() + 6
        while True:
            time.sleep(0.4)
            bounds = geometry()
            rows = {key: rect for key, rect in bounds.items() if key.startswith("message-attachmentcase-")}
            if len(rows) >= 2 or time.monotonic() >= deadline:
                break
        assert len(rows) >= 2
        for key, rect in bounds.items():
            if key.startswith("bubble-attachmentcase-"):
                owner = rows.get(key.replace("bubble-", "message-"))
                if owner is not None:
                    assert rect[1] >= owner[1] and rect[1]+rect[3] <= owner[1]+owner[3]+1, f"{label}: bulle débordant de son message : {key}"
        for key, rect in bounds.items():
            if not key.startswith("attachment-attachmentcase-"):
                continue
            owner = rows.get(key.replace("attachment-attachmentcase-", "message-attachmentcase-"))
            if owner is None:
                continue
            assert rect[2] <= 300.5 and rect[3] <= 200.5, f"{label}: vignette trop grande"
            assert abs(rect[2]/rect[3] - 1280/720) < .02, f"{label}: proportions de la vignette incorrectes"
            assert rect[1] >= owner[1] and rect[1] + rect[3] <= owner[1] + owner[3] + 1, f"{label}: image hors de son message"
        ordered = sorted(rows.values(), key=lambda r: r[1])
        for previous, current in zip(ordered, ordered[1:]):
            assert previous[1] + previous[3] <= current[1] + 1, f"{label}: messages superposés"
        checks.append(label)
        capture(label)
        return rows

    before = verify("before-images-without-voice")
    RELEASE_IMAGES.set()
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            if json.loads((profile / "preview-images.json").read_text()).get("loaded", 0) >= 1:
                break
        except (FileNotFoundError, json.JSONDecodeError):
            pass
        time.sleep(0.1)
    else:
        raise AssertionError("Les images locales n’arrivent pas")
    after = verify("after-images-without-voice")
    for key in before.keys() & after.keys():
        assert abs(before[key][3] - after[key][3]) < 1, "Le décodage change encore la hauteur du message"
    bounds = geometry()
    chat = bounds["chat"]
    xdo("mousemove", "--window", window, round(chat[0] + chat[2]/2), round(chat[1] + 200))
    xdo("click", "--repeat", 10, "--delay", 50, 4)
    verify("scrolled")
    for width, height in [(950, 650), (1440, 900)]:
        resize(width, height)
        verify(f"resized-{width}")
    row = geometry()["channel-row-!preview-0:sion.test"]
    xdo("mousemove", "--window", window, round(row[0]+70), round(row[1]+row[3]/2))
    xdo("click", "--repeat", 2, "--delay", 80, 1)
    verify("after-local-voice-join")
    (destination / "attachment-checks.json").write_text(json.dumps({"checks":checks,"delayed_image_height_stable":True,"real_voice_connection":False}, indent=2) + "\n")
    print("OK pièces jointes : avant/après décodage, défilement, tailles et entrée vocale simulée sans chevauchement", flush=True)


if __name__ == "__main__":
    scenarios = ["parity-large-members", "parity-empty-history", "parity-chat-attachments"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios", nargs="*", choices=scenarios, default=scenarios)
    args = parser.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", 0), Images)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    os.environ["SION_GPUI_TEST_IMAGE_ORIGIN"] = f"http://127.0.0.1:{server.server_port}"
    destination = ROOT / "sion-gpui/artifacts/regressions"
    destination.mkdir(parents=True, exist_ok=True)
    try:
        for scenario in args.scenarios:
            ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
    finally:
        RELEASE_IMAGES.set()
        server.shutdown()
        server.server_close()
