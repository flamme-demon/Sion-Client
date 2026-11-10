#!/usr/bin/env python3
"""Exercise Sion pin cards and request-scoped previews on a private display."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def command(**value):
        temporary = f.profile / "pin-command.tmp"
        temporary.write_text(json.dumps(value))
        temporary.replace(f.profile / "preview-pin-command.json")
        f.wait(lambda: not (f.profile / "preview-pin-command.json").exists(), "Commande non traitée")

    def preview():
        return f.status()["message_preview"]

    def ready():
        return preview() and preview()["ready"]

    def reply(**overrides):
        command(op="reply", **overrides)

    def request():
        return f.load("preview-message-request.json")

    def close():
        f.key("Escape")
        f.wait(lambda: preview() is None, "L'aperçu ne se ferme pas")

    def click_pin(event):
        key = "pinned-" + event
        geometry = {}
        def available():
            nonlocal geometry
            geometry = f.load("preview-layout.json")
            return key in geometry and "pins-body" in geometry
        f.wait(available, "Épinglé absent : " + event)
        row, body = geometry[key], geometry["pins-body"]
        assert body[1] <= row[1] + row[3]/2 < body[1] + body[3], (key, row, body)
        f.point(row[0] + row[2]/2, row[1] + row[3]/2)
        f.xdo("click", 1)
        time.sleep(.18)
        if event.startswith("$old-"):
            f.wait(lambda: preview() and preview()["event"] == event and preview()["request"] is not None,
                   "Le clic n'ouvre pas l'ancien épinglé : " + event)

    def message_menu(label):
        geometry = {}
        def drawn():
            nonlocal geometry
            geometry = f.load("preview-layout.json")
            rect, dialog = geometry.get("bubble-old-text"), geometry.get("message-preview-dialog")
            return rect and dialog and rect[3] < 400 and rect[1] >= dialog[1] + 40 and rect[1] + 20 < dialog[1] + dialog[3]
        f.wait(drawn, "Le message court n'a pas fini son dessin")
        rect = geometry["bubble-old-text"]
        f.point(rect[0] + 30, rect[1] + 20)
        f.xdo("click", 3)
        f.wait(lambda: f.load("preview-message-menu.json")["event"] == "$old-text" and label in f.load("preview-message-menu.json")["labels"], "Commande absente : " + label)
        menu = f.load("preview-message-menu.json")
        assert menu["event"] == "$old-text"
        f.xdo("key", "--window", window, *(["Down"]*(menu["labels"].index(label)+1)), "Return")

    def verify(name):
        f.wait(lambda: any(k.startswith("pinned-") for k in f.load("preview-layout.json")), "Liste absente")
        time.sleep(.25)
        data = f.load("preview-layout.json")
        panel = data["pins-body"]
        rows = {k: r for k, r in data.items() if k.startswith("pinned-")}
        assert rows and len(rows) < 32, f"Lignes hors écran construites : {len(rows)}"
        for key, rect in rows.items():
            assert rect[3] <= 79 and rect[2] > 180, (key, rect)
            image = data.get(key.replace("pinned-", "pin-media-"))
            if image:
                assert 23 <= image[2] <= 57 and abs(image[2] - image[3]) < 1
                assert rect[1] <= image[1] and image[1] + image[3] <= rect[1] + rect[3] + 1
            text = data.get(key.replace("pinned-", "pin-text-"))
            if text:
                assert text[3] <= 57 and text[0] + text[2] <= rect[0] + rect[2] + 1
        f.capture(name)
        return data, panel, len(rows)

    f.xdo("windowactivate", "--sync", window)
    f.wait(lambda: f.status()["pin_count"] in (6, 512), "Les épinglés ne sont pas chargés")
    initial, panel, count = verify("pins-wide")
    scenario = log.stem
    result = {"scenario": scenario, "rendered_rows": count, "total_pins": f.status()["pin_count"]}
    if scenario.endswith("-large"):
        f.point(panel[0] + panel[2]/2, panel[1] + 120)
        f.xdo("click", "--repeat", 15, "--delay", 35, 5)
        f.wait(lambda: any(k.startswith("pinned-$old-extra-") for k in f.load("preview-layout.json")), "La grande liste ne défile pas")
        verify("pins-large-scrolled")
        result["virtualized"] = True
    elif scenario.endswith(("-top", "-bottom")):
        before = f.load("preview-layout.json").get("pinned-$old-error")
        f.point(panel[0] + panel[2]/2, panel[1] + panel[3]/2)
        f.xdo("click", "--repeat", 8, "--delay", 50, 5)
        f.wait(lambda: f.load("preview-layout.json").get("pinned-$old-error") != before, "Molette horizontale inactive")
        verify("pins-horizontal-scrolled")
        for width, height in [(950, 650), (800, 650)]:
            f.xdo("windowsize", "--sync", window, width, height)
            verify(f"pins-{width}")
        result["horizontal_wheel"] = True
    elif scenario.endswith("-en"):
        f.capture("pins-english")
        result["english"] = True
    else:
        current = next(k for k in initial if k.startswith("pinned-$preview-"))
        click_pin(current.removeprefix("pinned-"))
        event = current.removeprefix("pinned-")
        f.wait(lambda: f.status()["highlight"] == event, "Message chargé non retrouvé")
        assert preview() is None
        f.click("pin-menu-$old-text")
        assert preview() is None, "Le bouton de menu déclenche aussi la carte"
        f.capture("pin-menu")
        f.key("Down")
        f.key("Return")
        f.wait(lambda: preview() and preview()["event"] == "$old-text", "Ancien épinglé non ouvert")
        first = request()
        reply(request=first["request"] + 50)
        assert not ready(), "Réponse d'une autre requête acceptée"
        reply(room="!wrong:sion.test")
        assert not ready(), "Réponse d'un autre salon acceptée"
        reply()
        f.wait(ready, "Message ancien non rendu")
        f.wait(lambda: any(k.startswith("markdown-message-content-old-text") for k in f.load("preview-layout.json")), "Markdown absent")
        dialog, message = f.bounds("message-preview-dialog"), f.bounds("message-old-text")
        assert dialog[3] <= message[3] + 90, ("L'aperçu court garde une grande zone vide", dialog, message)
        action = f.bounds("emoji-reaction-$old-text")
        assert action[1] + action[3] <= dialog[1] + dialog[3] - 19, ("Actions coupées", dialog, action)
        f.capture("old-message")
        for width, height in [(950, 650), (800, 650)]:
            f.xdo("windowsize", "--sync", window, width, height)
            f.wait(lambda: f.bounds("message-preview-dialog")[2] <= width - 30, "Aperçu trop large")
            f.capture(f"old-message-{width}")
        close()
        f.xdo("windowsize", "--sync", window, 1440, 900)
        f.wait(lambda: f.bounds("pins-body")[0] > 1000, "La disposition large n'est pas revenue")
        click_pin("$old-text")
        reply(long=True)
        f.wait(ready, "Message long absent")
        f.wait(lambda: f.bounds("message-preview-dialog")[3] > 600, "Message long tronqué sans zone défilante")
        dialog, initial_y = f.bounds("message-preview-dialog"), f.bounds("message-old-text")[1]
        assert dialog[3] <= 900*.85 + 1
        f.point(dialog[0] + 120, dialog[1] + 180)
        f.xdo("click", "--repeat", 8, "--delay", 40, 5)
        f.wait(lambda: f.bounds("message-old-text")[1] < initial_y - 50, "Le message long ne défile pas")
        screenshot = f.capture("old-message-long-scrolled")
        geometry = f.load("preview-layout.json")
        # Measure the actual visible message region. Individual child canvases
        # can retain a different scroll-frame offset from the captured pixels;
        # an odd AST index also ceases to identify a paragraph after edits.
        bubble = geometry["bubble-old-text"]
        with feedback.Image.open(screenshot) as frame:
            crop = frame.convert("RGB").crop((round(bubble[0]+16),round(dialog[1]+60),
                                               round(bubble[0]+bubble[2]-16),round(dialog[1]+dialog[3]-25)))
            wide_rows = []
            for y in range(crop.height):
                columns = [x for x in range(crop.width) if min(crop.getpixel((x,y))) > 140]
                if columns and max(columns)-min(columns)>150: wide_rows.append(y)
            groups = sum(i==0 or y>wide_rows[i-1]+1 for i,y in enumerate(wide_rows))
            assert groups>=3, "Les paragraphes peints sont comprimés en une colonne"
        close()
        click_pin("$old-text")
        reply()
        f.wait(ready, "Message à citer absent")
        message_menu("Répondre")
        f.wait(lambda: preview() is None and f.status()["reply"] == "$old-text", "Réponse à l'ancien message inactive")
        assert f.status()["composer_target"][2].startswith("Camille")
        assert "##" not in f.status()["composer_target"][2]
        f.capture("old-message-reply")
        f.click("cancel-reply")
        f.wait(lambda: f.status()["reply"] is None and f.status()["composer_target"] is None, "Citation non annulée")
        click_pin("$old-text")
        reply(own=True)
        f.wait(ready, "Ancien message personnel absent")
        message_menu("Modifier le message")
        f.wait(lambda: preview() is None and f.status()["edit"] == "$old-text", "Édition ancienne inactive")
        assert f.status()["composer"].startswith("## Installer Sion")
        f.capture("old-message-edit")
        f.click("cancel-reply")
        f.key("ctrl+a")
        f.key("BackSpace")
        click_pin("$old-image")
        reply()
        f.wait(ready, "Image ancienne absente")
        f.click("attachment-old-image")
        f.wait(lambda: f.status()["image_viewer"] is not None, "Visionneuse absente depuis l'aperçu")
        f.capture("old-image-viewer")
        f.key("Escape")
        f.wait(ready, "La visionneuse ne rend pas le message")
        close()
        click_pin("$old-video")
        reply()
        f.wait(ready, "Vidéo ancienne absente")
        f.click("video-image-$old-video")
        command(op="video")
        f.wait(lambda: f.status()["inline"] and f.status()["inline"]["frame"], "Vidéo non lue dans l'ancien message")
        assert f.status()["inline"]["event"] == "$old-video"
        f.capture("old-video-playing")
        close()
        f.wait(lambda: f.status()["inline"] is None, "La fermeture garde le lecteur de l'aperçu")
        click_pin("$old-missing")
        command(op="missing")
        f.wait(lambda: preview() and preview()["error"], "Message manquant sans explication")
        f.capture("old-message-missing")
        f.click("message-preview-retry")
        f.wait(lambda: preview() and preview()["request"] is not None, "Réessayer ne relance pas")
        close()
        click_pin("$old-error")
        command(op="error")
        f.wait(lambda: preview() and preview()["error"], "Erreur de lecture absente")
        f.click("message-preview-retry")
        reply()
        f.wait(ready, "Erreur non récupérée")
        close()
        click_pin("$old-text")
        old = request()
        close()
        reply(**old)
        assert preview() is None, "Réponse qui rouvre l'aperçu fermé"
        click_pin("$old-text")
        old = request()
        command(op="scope")
        reply(**old)
        assert preview() is None, "Réponse qui rouvre l'ancien salon"
        command(op="scope", room="!preview-0:sion.test")
        command(op="pins-error")
        f.wait(lambda: "pins-retry" in f.load("preview-layout.json"), "Erreur de liste invisible")
        f.click("pins-retry")
        f.wait(lambda: (f.profile/"preview-pins-retry").exists(), "Réessayer les épinglés inactif")
        command(op="pins")
        verify("pins-recovered")
        command(op="pins", count=0)
        f.capture("pins-empty")
        result.update({"current_jump": True, "old_message": True, "old_image": True, "old_video": True,
                       "request_and_room_scope": True, "cancelled_result_ignored": True, "missing_retry_error": True,
                       "long_message_scroll": True, "reply_old_message": True, "edit_own_old_message": True, "pin_menu": True})
    (destination/"report.json").write_text(json.dumps(result, indent=2) + "\n")
    print("OK " + scenario + " : " + json.dumps(result, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    cases = ["parity-pins", "parity-pins-top", "parity-pins-bottom", "parity-pins-large", "parity-pins-en"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios", nargs="*", choices=cases, default=cases)
    args = parser.parse_args()
    destination = ROOT/"sion-gpui/artifacts/pins-nov9"
    destination.mkdir(parents=True, exist_ok=True)
    video = destination/"silent.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-threads", "1", "-filter_threads", "1",
                    "-f", "lavfi", "-i", "testsrc2=size=256x128:rate=12", "-t", "4", "-an",
                    "-c:v", "ffv1", "-threads", "1", "-y", str(video)], check=True, timeout=30)
    os.environ["SION_GPUI_TEST_VIDEO"] = str(video)
    for scenario in args.scenarios:
        selected = destination/scenario
        selected.mkdir(parents=True, exist_ok=True)
        (selected/"report.json").unlink(missing_ok=True)
        feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui", selected, scenario, exercise=exercise)
