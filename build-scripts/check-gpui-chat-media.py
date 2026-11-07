#!/usr/bin/env python3
"""Check document/code bubbles, colored reactions, image fit/zoom and history."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def geometry():
        for _ in range(30):
            try:
                return json.loads((profile / "preview-layout.json").read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(0.02)
        raise AssertionError("Géométrie absente")

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)
        if args[0] == "mousemove":
            # Let GPUI update its hover hitboxes before synthesizing a click.
            time.sleep(0.12)

    def capture(name):
        path = destination / f"media-{name}.png"
        subprocess.run(["import", "-window", window, str(path)], check=True, timeout=10)
        return path

    xdo("windowactivate", "--sync", window)
    time.sleep(0.5)
    if log.stem.startswith("parity-viewer-"):
        natural = json.loads((profile / "preview-viewer.json").read_text())
        def fitted(label):
            time.sleep(0.4)
            bounds = geometry()
            frame, picture = bounds["viewer-frame"], bounds["viewer-picture"]
            assert picture[2] <= frame[2]+1 and picture[3] <= frame[3]+1, f"{label}: image coupée"
            assert abs(picture[0]+picture[2]/2-frame[0]-frame[2]/2) < 2, f"{label}: image décentrée horizontalement"
            assert abs(picture[1]+picture[3]/2-frame[1]-frame[3]/2) < 2, f"{label}: image décentrée verticalement"
            assert abs(picture[2]/picture[3]-natural["width"]/natural["height"]) < 0.02
            dialog = bounds["dialog"]
            assert frame[1]+frame[3] < dialog[1]+dialog[3]-20, "Image sous le pied de fenêtre"
            capture(label)
            return frame, picture
        frame, picture = fitted(log.stem)
        xdo("mousemove", "--window", window, round(picture[0]+picture[2]/2), round(picture[1]+picture[3]/2))
        xdo("click", 1)
        time.sleep(0.5)
        expanded = geometry()["viewer-picture"]
        assert abs(expanded[2]-natural["width"]) < 1 and abs(expanded[3]-natural["height"]) < 1, f"Zoom non appliqué : {expanded}, attendu {natural}"
        if natural["height"] > frame[3]:
            xdo("click", "--repeat", 3, "--delay", 40, 5)
            time.sleep(0.3)
            capture(log.stem+"-zoom-scroll")
            assert geometry()["viewer-picture"][1] < expanded[1], "Le zoom vertical ne défile pas"
        # Click the visible part of the image to return to fitted mode.
        xdo("mousemove", "--window", window, round(frame[0]+frame[2]/2), round(frame[1]+frame[3]/2))
        xdo("click", 1)
        fitted(log.stem+"-after-zoom")
        xdo("windowsize", window, 950, 650)
        fitted(log.stem+"-narrow")
        print(f"OK {log.stem}: centrage, proportions, zoom et fenêtre étroite", flush=True)
        return

    if log.stem == "parity-history-scroll":
        bounds = geometry(); chat = bounds["chat"]
        xdo("mousemove", "--window", window, round(chat[0]+chat[2]/2), round(chat[1]+250))
        xdo("click", "--repeat", 8, "--delay", 40, 4)
        time.sleep(0.5)
        before = geometry()
        rows = {k:r for k,r in before.items() if k.startswith("message-documents-") and 100 < r[1] < 500}
        assert rows, "Ancre visible absente"
        anchor = min(rows, key=lambda k: abs(rows[k][1]-300))
        started = time.monotonic()
        xdo("key", "--window", window, "F6")
        time.sleep(0.4)
        assert (profile / "preview-history-count").read_text() == "100", "La pagination de test n’a pas été exécutée"
        assert anchor in geometry() and abs(geometry()[anchor][1]-rows[anchor][1]) < 3, "L’historique déplace l’ancre visible"
        prepend_ms = round(1000*(time.monotonic()-started))
        time.sleep(0.5)
        frames = int((profile / "preview-frame-count").read_text())
        xdo("key", "--window", window, "F7")
        deadline = time.monotonic()+8
        while not (profile / "preview-background-done").exists() and time.monotonic() < deadline:
            time.sleep(0.1)
        assert (profile / "preview-background-done").exists()
        delta = int((profile / "preview-frame-count").read_text())-frames
        assert delta < 8, f"Les 100 mises à jour d’un salon masqué redessinent l’écran : {delta}"
        result = {"anchor_preserved":True,"prepend_observation_delay_ms":prepend_ms,"background_updates":100,"main_renders_during_background_updates":delta}
        (destination / "history-performance.json").write_text(json.dumps(result, indent=2)+"\n")
        print(f"OK historique : ancre conservée, {delta} rendus pour 100 mises à jour d’un autre salon", flush=True)
        return

    colored = False
    def verify(label):
        nonlocal colored
        time.sleep(0.4)
        bounds = geometry()
        rows = {k:r for k,r in bounds.items() if k.startswith("message-documents-")}
        assert rows
        for key, rect in bounds.items():
            if key.startswith("bubble-documents-"):
                owner = rows.get(key.replace("bubble-", "message-"))
                if owner:
                    assert rect[1]+rect[3] <= owner[1]+owner[3]+1, f"{label}: bulle hors du message {key}"
            if key.startswith("file-documents-") and key.replace("file-", "message-") in rows:
                assert rect[2] >= 180 and rect[3] <= 70, f"{label}: métadonnées verticales {key} {rect}"
            if key.startswith("markdown-message-content-documents-") and key.endswith("-0"):
                number = int(key.split("documents-")[1].split("-")[0])
                if number % 4 in (1,2) and f"message-documents-{number}" in rows:
                    assert rect[2] >= 120 and rect[3] < 400, f"{label}: bloc de code rétréci {key} {rect}"
        screenshot = Image.open(capture(label)).convert("RGB")
        for key, rect in bounds.items():
            if key.startswith("reaction-documents-") and 0 <= rect[1] < screenshot.height-25:
                pixels = screenshot.crop((round(rect[0]),round(rect[1]),round(rect[0]+rect[2]),round(rect[1]+rect[3]))).tobytes()
                colored |= sum(pixels[i] > 150 and pixels[i+1] > 90 and pixels[i+2] < 100 for i in range(0, len(pixels), 3)) >= 8
    verify("documents-wide")
    for width,height in [(950,650),(1440,900)]:
        xdo("windowsize",window,width,height); time.sleep(0.3)
        verify(f"documents-{width}")
        chat = geometry()["chat"]
        xdo("mousemove", "--window", window, round(chat[0]+chat[2]/2), round(chat[1]+250))
        for step in range(3):
            xdo("click", "--repeat", 4, "--delay", 50, 4)
            verify(f"documents-{width}-scroll-{step}")
    assert colored, "La réaction emoji reste monochrome"
    print("OK fichiers/code : dimensions, défilement, tailles ; réaction emoji en couleur", flush=True)


if __name__ == "__main__":
    import sys
    scenarios = sys.argv[1:] or ["parity-chat-documents", "parity-history-scroll", "parity-viewer-portrait", "parity-viewer-landscape", "parity-viewer-small"]
    destination = ROOT / "sion-gpui/artifacts/regressions"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in scenarios:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
