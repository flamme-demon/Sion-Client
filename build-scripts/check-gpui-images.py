#!/usr/bin/env python3
"""A large board must render visible rows, fetch once, and scroll responsively."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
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
DATA = (ROOT / "public/branding/demarrage-desktop.webp").read_bytes()
requests = []
ENTRY_COUNT = 1600


class Images(BaseHTTPRequestHandler):
    def do_GET(self):
        requests.append(self.path)
        self.send_response(200)
        self.send_header("Content-Type", "image/webp")
        self.send_header("Content-Length", str(len(DATA)))
        self.end_headers()
        self.wfile.write(DATA)

    def log_message(self, *args):
        pass


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")
    deadline = time.monotonic() + 25
    stable_since = time.monotonic()
    last = -1
    while time.monotonic() < deadline:
        if len(requests) != last:
            last = len(requests)
            stable_since = time.monotonic()
        try:
            cache = json.loads((profile / "preview-images.json").read_text())
            if last >= 5 and cache.get("loaded") == last and time.monotonic() - stable_since >= 2:
                break
        except (FileNotFoundError, json.JSONDecodeError):
            pass
        assert process.poll() is None
        time.sleep(0.2)
    assert 5 <= len(requests) <= 24, f"Images hors écran chargées ou cache en boucle : {len(requests)} requêtes"
    assert len(set(requests)) == len(requests), "La même image a été rechargée"
    geometry = json.loads((profile / "preview-layout.json").read_text())
    cards = [key for key in geometry if key.startswith("board-card-$load-")]
    assert 4 <= len(cards) <= 20, f"Cartes hors écran construites : {len(cards)}"
    for key in cards:
        rect = geometry[key]
        assert rect[3] <= rect[2] + 53, f"Carte disproportionnée pour un titre long : {key} {rect}"
    # Account for every native thread; a render/fetch loop must not hide on
    # the worker pool. /proc stat's comm can contain spaces.
    def ticks():
        fields = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12])
    before = ticks()
    started = time.monotonic()
    count = len(requests)
    time.sleep(2)
    cpu = 100 * (ticks() - before) / os.sysconf("SC_CLK_TCK") / (time.monotonic() - started)
    assert len(requests) == count, "Les images continuent à tourner après stabilisation"
    assert cpu < 30, f"La bibliothèque au repos utilise {cpu:.1f}% CPU"
    subprocess.run(["import", "-window", window, str(destination / "images-loaded.png")], check=True, timeout=10)
    def xdo(*arguments):
        subprocess.run(["xdotool", *map(str, arguments)], check=True, capture_output=True, timeout=5)
    xdo("windowactivate", "--sync", window)
    panel = geometry["memeboard"]
    xdo("mousemove", "--window", window, round(panel[0] + panel[2]/2), round(panel[1] + 300))
    xdo("click", "--repeat", 12, "--delay", 60, 5)
    time.sleep(2)
    geometry = json.loads((profile / "preview-layout.json").read_text())
    assert any(key.startswith("board-card-$load-") and int(key.rsplit("-",1)[1]) >= 8 for key in geometry), "Le défilement n'affiche pas les cartes suivantes"
    assert count < len(requests) < 60, "Le défilement charge toute la bibliothèque"
    xdo("click", "--repeat", 24, "--delay", 40, 4)
    time.sleep(2)
    assert len(set(requests)) == len(requests), "Les images sont rechargées au retour en haut"
    # The new dimensions must reach the canvas promptly even with 1600 entries.
    started = time.monotonic()
    xdo("windowsize", window, 1200, 780)
    deadline = started + 2
    while time.monotonic() < deadline:
        try:
            if json.loads((profile / "preview-layout.json").read_text())["workspace"][2] < 1250:
                break
        except json.JSONDecodeError:
            pass
        time.sleep(0.02)
    else:
        raise AssertionError("Le redimensionnement reste bloqué sur la grande bibliothèque")
    resize_ms = round(1000 * (time.monotonic() - started))
    result = {"board_entries":ENTRY_COUNT,"initial_rendered_cards":len(cards),"initial_requests":count,"unique_requests_after_scroll":len(set(requests)),"idle_cpu_percent":round(cpu,2),"resize_response_ms":resize_ms}
    (destination / "image-checks.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"OK images : {len(cards)} cartes construites pour {ENTRY_COUNT} entrées, {count} chargements initiaux, CPU au repos {cpu:.1f}%, redimensionnement {resize_ms} ms", flush=True)


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Images)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    os.environ["SION_GPUI_TEST_IMAGE_ORIGIN"] = f"http://127.0.0.1:{server.server_port}"
    # Les images viennent de la boucle locale : la garde des médias http(s)
    # ne l'autorise qu'en aperçu de fixture (`link_fixture_allows_private`).
    os.environ["SION_GPUI_PREVIEW_LINK_FIXTURE"] = "1"
    os.environ["SION_GPUI_TEST_BOARD_ENTRIES"] = str(ENTRY_COUNT)
    destination = ROOT / "sion-gpui/artifacts/regressions"
    destination.mkdir(parents=True, exist_ok=True)
    try:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-image-load", exercise=exercise)
    finally:
        server.shutdown()
        server.server_close()
