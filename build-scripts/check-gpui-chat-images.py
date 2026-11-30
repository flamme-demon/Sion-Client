#!/usr/bin/env python3
"""Compact chat thumbnails, caption order and the media popup on private fixtures."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)

    def geometry():
        deadline = time.monotonic() + 8
        previous = None
        while time.monotonic() < deadline:
            assert process.poll() is None
            data = json.loads((profile / "preview-layout.json").read_text())
            if data == previous and any(k.startswith("message-compact-") for k in data):
                return data
            previous = data
            time.sleep(.15)
        raise AssertionError("Géométrie du chat non stabilisée")

    def capture(name):
        subprocess.run(["import", "-window", window, str(destination / f"{name}.png")], check=True, timeout=10)

    def verify():
        data = geometry()
        rows = {k: r for k, r in data.items() if k.startswith("message-compact-")}
        ordered = sorted(rows.values(), key=lambda r: r[1])
        for a, b in zip(ordered, ordered[1:]):
            assert a[1] + a[3] <= b[1] + 1, "Messages superposés"
        seen = set()
        for key, row in rows.items():
            number = int(key.rsplit("-", 1)[1])
            image = data.get(key.replace("message-", "attachment-"))
            if image is None:
                continue
            assert 0 < image[2] <= 300.5 and 0 < image[3] <= 200.5, f"Vignette disproportionnée : {image}"
            assert row[0] <= image[0] and image[0] + image[2] <= row[0] + row[2] + 1
            assert row[1] <= image[1] and image[1] + image[3] <= row[1] + row[3] + 1
            if number < 3:
                ratio = (4, .25, 2)[number]
                assert abs(image[2] / image[3] - ratio) < .03, "Proportions incorrectes"
            if number == 2:
                assert image[2:] == [120., 60.], "Petit original agrandi"
                captions = [r for k, r in data.items() if k.startswith("markdown-message-content-compact-2")]
                assert captions and all(r[1] >= image[1] + image[3] for r in captions), "Légende au-dessus du média"
            assert f"file-compact-{number}" not in data, "Cadre de fichier encore présent"
            seen.add(number)
        return seen

    xdo("windowactivate", "--sync", window)
    results = []
    for width, height in [(1440, 900), (950, 650)]:
        xdo("windowsize", "--sync", window, width, height)
        time.sleep(.3)
        data = geometry()
        chat = data["chat"]
        xdo("mousemove", "--window", window, round(chat[0] + chat[2]/2), round(chat[1] + 150))
        xdo("click", "--repeat", 35, "--delay", 15, 4)
        seen = set()
        for step in range(5):
            seen |= verify()
            if step in (0, 4):
                capture(f"images-{width}-{step}")
            xdo("click", "--repeat", 3, "--delay", 40, 5)
        assert seen == set(range(5)), f"Images non parcourues : {seen}"
        results.append({"window": [width, height], "images_checked": len(seen)})

    # The menu must preserve the precise clicked media target and event. The
    # first entry opens the existing full-image viewer with no download dialog.
    data = geometry()
    viewport = data["chat-message-list"]
    visible = [(k, r) for k, r in data.items() if k.startswith("attachment-compact-") and viewport[1] + 10 < r[1] < viewport[1] + viewport[3] - 30 and k.replace("attachment-", "message-") in data]
    assert visible, "Image visible absente pour le menu"
    key, rect = visible[-1]
    number = int(key.rsplit("-", 1)[1])
    xdo("mousemove", "--window", window, round(rect[0] + rect[2]/2), round(rect[1] + 15))
    xdo("click", 3)
    deadline = time.monotonic() + 5
    while not (profile / "preview-message-menu.json").exists() and time.monotonic() < deadline:
        time.sleep(.1)
    menu = json.loads((profile / "preview-message-menu.json").read_text())
    assert menu["event"] == f"$compact-{number}" and menu["image"] == f"compact-image-{number}", menu
    assert "Répondre" in menu["labels"] and "Réagir" in menu["labels"]
    # Ordre Tauri des trois actions média (`Message.tsx`), visibles dans la
    # trace : Ouvrir, Copier l'image, Enregistrer l'image.
    labels = menu["labels"]
    for label in ("Ouvrir", "Copier l'image", "Enregistrer l'image"):
        assert label in labels, (f"Entrée média absente : {label}", labels)
    opened, copied, saved = (labels.index(label) for label in (
        "Ouvrir", "Copier l'image", "Enregistrer l'image"))
    assert opened + 1 == copied and copied + 1 == saved, (
        "Les actions média ne sont pas contiguës dans l'ordre Ouvrir/Copier/Enregistrer",
        labels)
    time.sleep(.4)  # The builder trace precedes the popup's first painted frame.
    capture("image-menu")
    xdo("key", "--window", window, "Down", "Return")
    deadline = time.monotonic() + 5
    while "viewer-frame" not in geometry() and time.monotonic() < deadline:
        time.sleep(.1)
    assert "viewer-frame" in geometry(), "Le menu ne raccorde pas l'ouverture de l'image"
    capture("image-opened-from-menu")
    xdo("key", "--window", window, "Escape")
    results.append({"media_menu_event": menu["event"], "viewer_from_menu": True})
    (destination / "report.json").write_text(json.dumps(results, indent=2) + "\n")
    print("OK images : formats portrait/paysage/petit, métadonnées invalides, légendes, tailles, menu média et visionneuse", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/chat-images-nov9"
    destination.mkdir(parents=True, exist_ok=True)
    ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-chat-images", exercise=exercise)
