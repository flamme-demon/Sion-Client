#!/usr/bin/env python3
"""Checks the private camera preview dialog, FR and EN.

No real webcam: the scenario `parity-camera` simulates the capture, the frames
and the publication, and records each intent in `preview-camera.json`. The
actions are real X clicks on the painted dialog. What the harness proves:
opening with the camera button without publishing, Enable inert during the
preparation, remembered selector, network failure that can be retried (dialog
open, error shown, second attempt), automatic closing on the ACK of the enabled
attempt only, one publication, no stop, live editor closed by ×/Escape without
stopping the camera, replayed ACK that does not close another dialog,
Cancel/Escape release the camera, 460 px width and small screen. The effects
panel is measured: tabs and card grids of equal width and height, full-width 38
px samples, reserved labels, Aurora and Sion told apart by their pixels, all
filters different (one of them in black and white), and the same tile rule in
Settings → Camera.
"""
import importlib.util
import json
import os
from pathlib import Path
import time
from itertools import combinations

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-camera", "parity-camera-en")
STRIP_SCENARIOS = ("parity-camera-strip", "parity-camera-strip-en")
REMOTE = "camera:@camille:sion.test:APPAREIL"
LOCAL = "camera:local-preview"
SHARE = "@alex:sion.test"


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def camera():
        return f.load("preview-camera.json")

    def layout():
        return f.load("preview-layout.json")

    def prefs():
        return f.load("preferences.json")

    def capture(name):
        return f.capture(f"camera-{name}")

    def wait_open():
        f.wait(lambda: camera()["open"], "La modale caméra ne s'ouvre pas")

    def wait_long(predicate, message, timeout=40):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                pass
            time.sleep(.1)
        raise AssertionError(message)

    def wait_ready():
        f.wait(lambda: camera()["phase"] == "ready", "L'aperçu ne devient pas prêt")

    def brightness(path, box):
        image = Image.open(path).convert("RGB")
        x, y, width, height = (round(v) for v in box)
        crop = image.crop((x + 8, y + 8, x + width - 8, y + height - 8))
        data = crop.tobytes()
        return max((data[i] + data[i + 1] + data[i + 2]) / 3
                   for i in range(0, len(data), 3))

    def box(name):
        f.wait(lambda: name in layout(), f"Contrôle absent : {name}")
        return f.bounds(name)

    def contained(box, width, height):
        return (box[0] >= 0 and box[1] >= 0
                and box[0] + box[2] <= width + 1
                and box[1] + box[3] <= height + 1)

    def inside(inner, outer):
        return (inner[0] >= outer[0] - 1 and inner[1] >= outer[1] - 1
                and inner[0] + inner[2] <= outer[0] + outer[2] + 1
                and inner[1] + inner[3] <= outer[1] + outer[3] + 1)

    def stable_layout():
        """Stable trace: `record_bounds` is rewritten during the paint."""
        previous = None
        for _ in range(60):
            try:
                data = f.load("preview-layout.json")
            except (FileNotFoundError, json.JSONDecodeError):
                data = None
            if data is not None and data == previous:
                return data
            previous = data
            time.sleep(.05)
        raise AssertionError("Trace de rectangles instable")

    def snapshot(*required, message="Trace de rectangles incomplète"):
        """A single reading that holds all the required keys.

        `record_bounds` serialises the map during the paint: a key missing from
        a reading may be a partial frame (the panel is purged then rewritten key
        by key), not a control taken away. The four tabs, the panel and the
        measured content are therefore required in THE SAME reading, and this
        dictionary is returned for the measures and the clicks.
        """
        deadline = time.monotonic() + 8
        data = None
        while time.monotonic() < deadline and process.poll() is None:
            try:
                data = f.load("preview-layout.json")
            except (FileNotFoundError, json.JSONDecodeError):
                data = None
            if data is not None and all(key in data for key in required):
                return data
            time.sleep(.04)
        raise AssertionError(
            f"{message} : {[key for key in required if key not in (data or {})]}")

    def click_snapshot(name, *required):
        """Clicks at the centre of the rectangle read in the complete snapshot."""
        data = snapshot(name, *required,
                        message=f"Contrôle absent du snapshot complet : {name}")
        target = data[name]
        f.point(target[0] + target[2] / 2, target[1] + target[3] / 2)
        again = snapshot(*required,
                         message=f"Trace instable avant le clic : {name}")
        assert again[name] == target, f"Contrôle déplacé avant le clic : {name}"
        f.xdo("click", 1)
        time.sleep(.18)

    def absent(required, absent, message):
        """Absence proved in a snapshot that painted what follows in the parent.

        `required` holds a control painted AFTER the tested surface (the footer
        of the dialog, after the body): when this control is present and the
        surface missing in the same reading, the frame was fully painted and the
        surface is really gone.

        `absent` accepts exact keys and prefixes ending with `*`.
        """
        def matches(key):
            return any(key == pattern or (pattern.endswith("*")
                                          and key.startswith(pattern[:-1]))
                       for pattern in absent)

        deadline = time.monotonic() + 8
        data = None
        while time.monotonic() < deadline and process.poll() is None:
            try:
                data = f.load("preview-layout.json")
            except (FileNotFoundError, json.JSONDecodeError):
                data = None
            if data is not None and all(key in data for key in required) \
                    and not any(matches(key) for key in data):
                return data
            time.sleep(.04)
        raise AssertionError(message)

    def rect(name, data=None):
        data = data if data is not None else stable_layout()
        assert name in data, f"Contrôle absent : {name}"
        return data[name]

    def tile_geometry(prefix, ids, panel, columns, message, padding=0, data=None):
        """Rows of cards: identical width and height, full-width 38 px sample,
        label with a reserved height.
        """
        widths = []
        heights = []
        for start in range(0, len(ids), columns):
            chunk = ids[start:start + columns]
            rects = [rect(f"{prefix}-{name}", data) for name in chunk]
            width, height = rects[0][2], rects[0][3]
            for name, tile in zip(chunk, rects):
                assert abs(tile[2] - width) <= 1, (
                    f"{message} : largeur de {name}={tile[2]} au lieu de {width}")
                assert abs(tile[3] - height) <= 1, (
                    f"{message} : hauteur de {name}={tile[3]} au lieu de {height}")
                assert tile[0] >= panel[0] + padding - 1 and (
                    tile[0] + tile[2] <= panel[0] + panel[2] - padding + 1), (
                    f"{message} : {name} hors bande {tile} / {panel}")
                sample = rect(f"{prefix}-{name}-sample", data)
                assert inside(sample, tile), f"{message} : échantillon hors carte {name}"
                assert abs(sample[3] - 38) <= 1, (
                    f"{message} : échantillon {name} haut de {sample[3]} px")
                assert abs(sample[2] - (tile[2] - 10)) <= 3, (
                    f"{message} : échantillon {name} non pleine largeur {sample} / {tile}")
                label = rect(f"{prefix}-{name}-label", data)
                assert inside(label, tile), f"{message} : libellé hors carte {name}"
                assert label[3] >= 29, (
                    f"{message} : libellé {name} sans réserve de hauteur {label}")
                widths.append(tile[2])
                heights.append(tile[3])
        assert max(widths) - min(widths) <= 1, f"{message} : largeurs inégales {widths}"
        assert max(heights) - min(heights) <= 1, f"{message} : hauteurs inégales {heights}"
        assert widths[0] >= 60, f"{message} : cartes trop étroites pour leurs libellés {widths[0]}"

    def sample_pixels(path, name, data=None):
        image = Image.open(path).convert("RGB")
        x, y, width, height = (round(v) for v in rect(name, data))
        return image.crop((x + 2, y + 2, x + width - 2, y + height - 2))

    def mean_rgb(image):
        data = image.tobytes()
        count = max(1, len(data) // 3)
        return tuple(sum(data[index::3]) / count for index in range(3))

    def mean_gap(first, second):
        a, b = mean_rgb(first), mean_rgb(second)
        return sum(abs(x - y) for x, y in zip(a, b)) / 3

    def saturation(image):
        data = image.tobytes()
        total = 0
        for index in range(0, len(data), 3):
            pixel = data[index:index + 3]
            total += max(pixel) - min(pixel)
        return total / max(1, len(data) // 3)

    def settled(*names, timeout=8.0):
        """Two identical readings: a layout frame still moves."""
        previous = None
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline and process.poll() is None:
            data = snapshot(*names, message="Trace caméra incomplète")
            current = tuple(tuple(data[name]) for name in names)
            if previous == current:
                return data
            previous = current
            time.sleep(.05)
        raise AssertionError(f"Géométrie instable : {list(names)}")

    def scroll_to(name):
        """Scrolls the Settings section until the control is fully visible in its
        viewport, without sleeping to hide anything.

        The position is only accepted when identical over two separate complete
        readings: a frame in the middle of a scroll gives a rectangle that still
        moves.
        """
        previous = None
        for _ in range(24):
            try:
                data = snapshot(name, "settings-scroll-area",
                                message=f"Contrôle inatteignable dans Paramètres : {name}")
            except AssertionError:
                data = None
            area = data["settings-scroll-area"] if data is not None else f.bounds("settings-scroll-area")
            if data is not None:
                value = data[name]
                if (area[1] + 4 <= value[1]
                        and value[1] + value[3] <= area[1] + area[3] - 4):
                    if previous == value:
                        return data
                    previous = value
                    time.sleep(.12)
                    continue
            previous = None
            f.point(area[0] + area[2] / 2, area[1] + area[3] - 30)
            # A target above the viewport (page opened while keeping the scroll
            # of the previous one) requires the wheel upwards.
            above = data is not None and data[name][1] < area[1] + 4
            f.xdo("click", "--repeat", 5, "--delay", 8, 4 if above else 5)
            time.sleep(.2)
        raise AssertionError(f"Contrôle inatteignable dans Paramètres : {name}")

    f.xdo("windowactivate", "--sync", window)
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(.4)

    # --- Opening: no publication, Enable inert during the preparation ---
    f.click("share-camera")
    wait_open()
    f.wait(lambda: "camera-dialog" in layout(), "Modale absente de la trace")
    shot = capture("preview-fr" if "en" not in str(destination) else "preview-en")
    dialog = box("camera-dialog")
    assert abs(dialog[2] - 460) <= 2, f"Largeur de modale inattendue : {dialog}"
    assert contained(dialog, 1440, 900), f"Modale hors fenêtre : {dialog}"
    title = box("camera-title")
    assert inside(title, dialog), f"Titre hors modale : {title} / {dialog}"
    preview = box("camera-preview-frame")
    assert inside(preview, dialog), "Aperçu hors modale"
    assert preview[2] >= dialog[2] - 60, f"Aperçu trop étroit : {preview}"

    # `camera-activate` is painted but without a handler until the phase is
    # ready: the click must not enable anything.
    f.click("camera-activate")
    time.sleep(.25)
    assert camera()["activations"] == 0, (
        "Activer a publié une capture encore en préparation")
    assert not camera()["published"], "Publication avant la première image"

    # --- Private preview, real picture (fixture) and selector ---
    wait_ready()
    shot = capture("ready")
    assert brightness(shot, box("camera-preview-frame")) > 60, (
        "L'aperçu privé ne peint aucune image")
    assert camera()["stops"] == 0, "L'aperçu a été arrêté sans geste"

    # --- Effects panel: four tabs, blur, reset ---
    effect_tabs = ("background", "filter", "adjustments", "accessory")
    panel_keys = ("camera-effects-pane",
                  *(f"camera-effect-tab-{tab}" for tab in effect_tabs))

    def tile_keys(prefix, ids):
        return tuple(key for name in ids for key in
                     (f"{prefix}-{name}", f"{prefix}-{name}-sample",
                      f"{prefix}-{name}-label"))

    data = snapshot("camera-dialog", "camera-effects-toggle",
                    message="Le bouton ✦ manque dans l'aperçu")
    click_snapshot("camera-effects-toggle", "camera-dialog", "camera-effects-toggle")
    # A single reading that holds the dialog, the panel AND the four tabs: a
    # reading from before the panel or the last tab is a partial frame, not a
    # missing control.
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    message="Le panneau d'effets est incomplet")
    dialog = data["camera-dialog"]
    assert abs(dialog[2] - 840) <= 2, f"Modale effets non élargie : {dialog}"
    # The four tabs form a regular grid, not buttons of intrinsic size: same
    # width, same height, same line.
    tab_boxes = [data[f"camera-effect-tab-{tab}"] for tab in effect_tabs]
    assert max(value[2] for value in tab_boxes) - min(value[2] for value in tab_boxes) <= 1, (
        f"Onglets d'effets de largeurs inégales : {tab_boxes}")
    assert max(value[3] for value in tab_boxes) - min(value[3] for value in tab_boxes) <= 1, (
        f"Onglets d'effets de hauteurs inégales : {tab_boxes}")
    assert max(value[1] for value in tab_boxes) - min(value[1] for value in tab_boxes) <= 1, (
        f"Onglets d'effets hors ligne : {tab_boxes}")

    # Background: five strictly equal columns; Aurora painted (gradient + face)
    # and Sion told apart by its pixels, all the samples visible.
    background_ids = ["none", "blur", "aurora", "sion", "image"]
    background_keys = tile_keys("camera-effect-background", background_ids)
    required = ("camera-dialog", "camera-effects-toggle", *panel_keys,
                *background_keys)
    data = snapshot(*required, message="Onglet Fond incomplet")
    pane = data["camera-effects-pane"]
    tile_geometry("camera-effect-background", background_ids, pane, 5, "Fond",
                  data=data)
    shot = capture("effects-background")
    # The pixels have just been taken: read the trace AFTER the capture and only
    # accept the complete snapshot, so that the sampled rectangles are those of
    # the painted state.
    painted = snapshot(*required, message="Onglet Fond incomplet après capture")
    assert all(painted[key] == data[key] for key in required), (
        "Géométrie du panneau Fond déplacée entre la mesure et la capture")
    none_sample = sample_pixels(shot, "camera-effect-background-none-sample", painted)
    aurora_sample = sample_pixels(shot, "camera-effect-background-aurora-sample", painted)
    sion_sample = sample_pixels(shot, "camera-effect-background-sion-sample", painted)
    # The Aurora gradient is decoded after the first import of the window: under
    # load a capture may read it as plain. Three bounded readings, same expected
    # colours, never a wider tolerance.
    for _ in range(2):
        if len(set(aurora_sample.getdata())) >= 12:
            break
        time.sleep(.4)
        shot = capture("effects-background")
        painted = snapshot(*required, message="Onglet Fond incomplet après capture")
        assert all(painted[key] == data[key] for key in required), (
            "Géométrie du panneau Fond déplacée entre la mesure et la capture")
        none_sample = sample_pixels(shot, "camera-effect-background-none-sample", painted)
        aurora_sample = sample_pixels(shot, "camera-effect-background-aurora-sample", painted)
        sion_sample = sample_pixels(shot, "camera-effect-background-sion-sample", painted)
    assert len(set(aurora_sample.getdata())) >= 12, (
        "La vignette Aurore est vide ou uniforme")
    assert mean_gap(aurora_sample, none_sample) > 15, (
        "La vignette Aurore n'est pas distincte de Aucun")
    assert mean_gap(sion_sample, aurora_sample) > 12, (
        "La vignette Sion n'est pas distincte d'Aurore")

    # Filter tab: same grid, and five really different previews, one of them
    # black and white without saturation.
    filter_ids = ["none", "mono", "cinema", "vhs", "pixel"]
    filter_keys = tile_keys("camera-effect-filter", filter_ids)
    required = ("camera-dialog", "camera-effects-toggle", *panel_keys,
                *filter_keys)
    click_snapshot("camera-effect-tab-filter", *panel_keys)
    data = snapshot(*required, message="Onglet Filtre incomplet")
    pane = data["camera-effects-pane"]
    tile_geometry("camera-effect-filter", filter_ids, pane, 5, "Filtres",
                  data=data)
    shot = capture("effects-filters")
    painted = snapshot(*required, message="Onglet Filtre incomplet après capture")
    assert all(painted[key] == data[key] for key in required), (
        "Géométrie du panneau Filtres déplacée entre la mesure et la capture")
    filter_samples = {
        name: sample_pixels(shot, f"camera-effect-filter-{name}-sample", painted)
        for name in filter_ids
    }
    assert saturation(filter_samples["mono"]) + 8 <= saturation(filter_samples["none"]), (
        "Le filtre Noir et blanc n'est pas gris : "
        f"{saturation(filter_samples['mono'])} / {saturation(filter_samples['none'])}")
    for first, second in combinations(filter_ids, 2):
        assert mean_gap(filter_samples[first], filter_samples[second]) > 8, (
            f"Les vignettes de filtre {first}/{second} sont identiques")
    click_snapshot("camera-effect-filter-mono", *panel_keys, *filter_keys)
    f.wait(lambda: camera()["cameraSettings"].get("filter") == "mono",
           "Le filtre choisi n'est pas persisté après succès")

    # Accessories: a single grid rule (4 columns) and distinct thumbnails per
    # face.
    accessory_ids = ["none", "glasses", "moustache", "laugh"]
    accessory_keys = tile_keys("camera-effect-accessory", accessory_ids)
    click_snapshot("camera-effect-tab-accessory", *panel_keys)
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    *accessory_keys, message="Onglet Accessoire incomplet")
    pane = data["camera-effects-pane"]
    tile_geometry("camera-effect-accessory", accessory_ids, pane, 4,
                  "Accessoires", data=data)

    # Settings: three full-width rows of the same height.
    toggle_keys = tuple(f"camera-effect-toggle-{key}"
                        for key in ("light", "autoFrame", "outline"))
    click_snapshot("camera-effect-tab-adjustments", *panel_keys)
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    *toggle_keys, message="Onglet Réglages incomplet")
    toggles = [data[key] for key in toggle_keys]
    assert max(value[2] for value in toggles) - min(value[2] for value in toggles) <= 1, (
        f"Bascules d'effets de largeurs inégales : {toggles}")
    assert max(value[3] for value in toggles) - min(value[3] for value in toggles) <= 1, (
        f"Bascules d'effets de hauteurs inégales : {toggles}")
    # `record_bounds` is an `inset_0` canvas: it measures the padding box,
    # without the 1 px border on each side. The row is painted at 44 px (min_h
    # 44); the border is added back before comparing.
    assert min(value[3] + 2 for value in toggles) >= 43, (
        f"Bascule d'effets trop basse : {toggles}")

    click_snapshot("camera-effect-tab-background", *panel_keys)
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    *background_keys, message="Onglet Fond incomplet")
    click_snapshot("camera-effect-background-blur",
                   *panel_keys, *background_keys)
    f.wait(lambda: camera()["cameraSettings"].get("background") == "blur",
           "Le fond flou n'est pas appliqué")
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    "camera-blur-value", "camera-blur-up",
                    message="Curseur de flou absent")
    before_blur = camera()["cameraSettings"]["blur"]
    click_snapshot("camera-blur-up", *panel_keys, "camera-blur-value",
                   "camera-blur-up")
    f.wait(lambda: camera()["effectsVersion"] >= 3, "Pas de nouvelle version d'effets")
    f.wait(lambda: camera()["cameraSettings"]["blur"] == before_blur + 2,
           "Le flou n'avance pas par 2")
    shot = capture("effects")
    click_snapshot("camera-effects-reset", *panel_keys, "camera-effects-reset")
    f.wait(lambda: camera()["cameraSettings"].get("filter") == "none"
           and camera()["cameraSettings"].get("background") == "none",
           "La réinitialisation ne revient pas aux effets par défaut")

    # --- Video background: real click, conversion and validation in the backend
    # ---
    #
    # Only the picker is replaced by the fixture; the conversion goes through
    # `camera_import`, the native module and `validate_background`.
    f.click("camera-effects-import")
    wait_long(lambda: camera()["effects"].get("backgroundPath"),
              "L'import vidéo n'écrit aucun chemin")
    wait_long(lambda: camera()["effectsReady"] is True,
              "Le fond vidéo importé n'est jamais confirmé par le moteur")
    background = str(camera()["effects"]["backgroundPath"])
    expected_name = "camera-background-asymmetric.mp4"
    assert camera()["effects"]["background"] == "image", camera()["effects"]
    assert camera()["effects"]["backgroundName"] == expected_name, camera()["effects"]
    assert camera()["backgroundImportPending"] is False, "L'import reste bloqué après l'ACK"
    wait_long(lambda: "camera-background-name" in layout(),
              "Le nom du fond n'est pas affiché")
    output = Path(background)
    assert output.is_file(), f"Fond importé absent : {background}"
    assert output.parent.name == "camera-backgrounds", output
    assert not list(output.parent.glob(".camera-import-*")), "Un temporaire survit"
    with Image.open(output) as gif:
        assert gif.size[0] <= 320 and gif.size[1] <= 320, gif.size
        assert gif.size == (160, 80), f"Aspect vidéo non conservé : {gif.size}"
        assert gif.n_frames == 60, f"Découpage 6 s/10 im/s absent : {gif.n_frames}"
        gif.seek(0)
        rgb = gif.convert("RGB")
        left = rgb.getpixel((20, 40))
        right = rgb.getpixel((140, 40))
        assert left[0] > 180 and left[1] < 90 and left[2] < 90, f"BGRA/stride gauche : {left}"
        assert right[2] > 180 and right[0] < 90 and right[1] < 90, f"BGRA/stride droite : {right}"
        gif.seek(0)
        delays = []
        for index in range(gif.n_frames):
            gif.seek(index)
            delays.append(gif.info.get("duration"))
        assert all(delay == 100 for delay in delays), f"Cadence GIF : {set(delays)}"
    wait_long(lambda: prefs()["camera_settings"].get("backgroundPath") == background,
              "Le fond confirmé n'est pas persisté")
    modified = output.stat().st_mtime_ns
    f.click("camera-effects-import")
    wait_long(lambda: camera()["effects"].get("backgroundPath") == background
              and camera()["effectsReady"] is True,
              "Le réimport du même fond échoue")
    assert output.stat().st_mtime_ns == modified, "Le fond validé a été réécrit"

    click_snapshot("camera-effects-toggle", "camera-dialog", "camera-effects-toggle")
    # `camera-cancel` is painted after the body: its presence and the absence of
    # any effect control in the same reading prove a complete frame without the
    # panel, not a partial frame between purge and repaint.
    data = absent(("camera-dialog", "camera-effects-toggle", "camera-cancel"),
                  ("camera-effects-pane", "camera-effect-tab-*",
                   "camera-effect-background-*", "camera-effect-filter-*",
                   "camera-effect-accessory-*", "camera-effect-toggle-*",
                   "camera-blur-*", "camera-effects-reset",
                   "camera-effects-import", "camera-effects-preparing",
                   "camera-effects-error"),
                  "Le panneau ne se referme pas")
    assert abs(data["camera-dialog"][2] - 460) <= 2, (
        f"Modale non revenue à 460 : {data['camera-dialog']}")

    f.click("camera-device")
    time.sleep(.6)
    # The menu opens on an item that varies with the frame: three bounded
    # attempts, the remembered preference stays the reference.
    for steps in (1, 2, 3):
        for _ in range(steps):
            f.key("Down")
            time.sleep(.1)
        f.key("Return")
        time.sleep(.35)
        try:
            if str(prefs()["camera_device"]).startswith("fixture-camera-"):
                break
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            pass
        f.click("camera-device")
        time.sleep(.6)
    f.wait(lambda: str(prefs()["camera_device"]).startswith("fixture-camera-"),
           "Le périphérique choisi n'est pas mémorisé")
    f.wait(lambda: camera()["previews"] >= 1, "Le changement de caméra est absent")
    wait_ready()
    assert camera()["attempt"] >= 2, "La nouvelle caméra n'a pas de jeton neuf"
    shot = capture("device")

    # --- Enable: failure that can be retried, then automatic closing on the
    # real ACK only ---
    f.click("camera-activate")
    f.wait(lambda: camera()["phase"] == "ready" and camera()["open"],
           "L'échec de publication referme l'aperçu ou le laisse en attente")
    f.wait(lambda: "camera-error" in layout(),
           "L'erreur de publication n'est pas affichée")
    assert not camera()["published"] and not camera()["camera"], (
        "Un échec de publication est compté comme publié")
    assert camera()["stops"] == 0, "L'échec a arrêté la capture"
    shot = capture("publish-failed")
    # Ready + network error is not a dead click: the same button starts again.
    f.click("camera-activate")
    f.wait(lambda: not camera()["open"],
           "La modale ne se ferme pas sur l'ACK de la tentative activée")
    assert camera()["published"] and camera()["camera"], (
        "Publication absente après l'ACK")
    assert camera()["activations"] == 2, "Le second essai n'a pas activé"
    assert camera()["stops"] == 0, "La fermeture automatique a envoyé un arrêt"
    assert "camera-done" not in layout(), (
        "Un pied « Terminer » survit à la fermeture automatique")
    shot = capture("published")
    time.sleep(.8)
    assert camera()["activations"] == 2, "Un second clic a republié"
    assert camera()["published"] and camera()["camera"], (
        "La caméra publiée s'est arrêtée après la fermeture")

    # --- Second click on the camera button: stop ---
    f.click("share-camera")
    f.wait(lambda: camera()["stops"] == 1, "Le second clic ne coupe pas la caméra")
    assert not camera()["published"] and not camera()["camera"], (
        "L'état publié survit à la coupure")

    # --- Cancel (button), then Escape: everything released ---
    f.click("share-camera")
    wait_open()
    wait_ready()
    f.click("camera-cancel")
    f.wait(lambda: not camera()["open"], "Annuler ne ferme pas la modale")
    f.wait(lambda: camera()["stops"] == 2, "Annuler n'arrête pas la capture")
    assert camera()["phase"] == "idle", "Annuler laisse une phase active"

    f.click("share-camera")
    wait_open()
    wait_ready()
    f.key("Escape")
    f.wait(lambda: not camera()["open"], "Échap ne ferme pas la modale")
    f.wait(lambda: camera()["stops"] == 3, "Échap n'arrête pas la capture")

    # --- Settings → Camera: its own section ---
    f.click("profile-settings")
    data = snapshot("settings-panel", message="Les Paramètres ne s'ouvrent pas")
    # The Audio → Camera entry is gone: Camera is a section.
    f.click("settings-nav-audio")
    f.wait(lambda: (f.status()["settings"] or {}).get("section") == "audio", "Rubrique Audio non ouverte")
    absent(("settings-nav-audio",), ("audio-camera",), "Le lien Audio → Caméra fait doublon avec la rubrique")
    # Scroll Audio before opening Camera: the section has its own scroll handle
    # (`settings-camera`) and must open at the top.
    area = f.bounds("settings-scroll-area")
    f.point(area[0] + area[2] / 2, area[1] + area[3] / 2)
    f.xdo("click", "--repeat", 10, "--delay", 8, 5)
    time.sleep(.3)
    f.click("settings-nav-camera")
    f.wait(lambda: (f.status()["settings"] or {}).get("section") == "camera", "Rubrique Caméra non ouverte")
    data = settled("settings-scroll-area", "camera-settings-pane")
    area = data["settings-scroll-area"]
    assert area[1] <= data["camera-settings-pane"][1] <= area[1] + 40, (
        "La rubrique Caméra hérite du défilement de la rubrique Audio : "
        f"contenu {data['camera-settings-pane']} sous la zone {area}")
    background_ids = ["none", "blur", "aurora", "sion", "image"]
    settings_background_keys = tile_keys("camera-settings-background", background_ids)
    # The first row is already visible after the click (handle of the Camera
    # page); scroll_to stays the proof that it can be reached, and the next
    # calls (filters, settings, reset) prove that the page still scrolls.
    scroll_to("camera-settings-background-none")
    data = snapshot("settings-content", "camera-settings-pane",
                    *settings_background_keys, "camera-settings-import",
                    message="Grille Fond des Paramètres incomplète")
    panel = data["settings-content"]
    tile_geometry("camera-settings-background", background_ids, panel, 5,
                  "Paramètres/Fond", padding=0, data=data)
    # The import label is no longer "a picture or a GIF".
    source = (ROOT / "sion-gpui/src/ui/settings.rs").read_text()
    assert "choose_an_image_or_gif" not in source, (
        "Libellé d'import obsolète (images/GIF) encore utilisé")
    assert "camera-settings-import" in data, "Bouton d'import absent des Paramètres"
    # The Blur background keeps its full setting in the section.
    click_snapshot("camera-settings-background-blur",
                   "settings-panel", "camera-settings-pane",
                   *settings_background_keys)
    f.wait(lambda: camera()["cameraSettings"].get("background") == "blur",
           "Le fond flou n'est pas appliqué depuis les Paramètres")
    data = snapshot("settings-panel", "camera-settings-pane",
                    *settings_background_keys, "camera-settings-blur-value",
                    message="Réglage de flou absent des Paramètres")

    # Filters: same cards, five per row like the backgrounds, reached by
    # scrolling the section (no capture of a row outside the viewport).
    filter_ids = ["none", "mono", "cinema", "vhs", "pixel"]
    settings_filter_keys = tile_keys("camera-settings-filter", filter_ids)
    data = scroll_to("camera-settings-filter-mono")
    data = snapshot("settings-content", "camera-settings-pane",
                    *settings_filter_keys,
                    message="Grille Filtres des Paramètres incomplète")
    panel = data["settings-content"]
    tile_geometry("camera-settings-filter", filter_ids,
                  panel, 5, "Paramètres/Filtres", padding=0, data=data)
    click_snapshot("camera-settings-filter-mono",
                   "settings-panel", *settings_filter_keys)
    f.wait(lambda: camera()["cameraSettings"].get("filter") == "mono",
           "Le filtre choisi dans les Paramètres n'est pas persisté")

    # Settings: three lines with a switch in one group, the switches aligned on
    # the right and of the same size.
    toggle_keys = tuple(f"camera-settings-toggle-{key}"
                        for key in ("light", "autoFrame", "outline"))
    data = scroll_to("camera-settings-toggle-outline")
    data = snapshot("settings-panel", "camera-settings-pane", "camera-settings-adjustments",
                    *toggle_keys, message="Bascules des Paramètres incomplètes")
    toggles = [data[key] for key in toggle_keys]
    group = data["camera-settings-adjustments"]
    for key, value in zip(toggle_keys, toggles):
        assert inside(value, group), f"{key} hors de son groupe : {value} / {group}"
        assert value[2:] == [36., 20.], f"Interrupteur {key} mal dimensionné : {value}"
    assert max(value[0] for value in toggles) - min(value[0] for value in toggles) <= 1, (
        f"Interrupteurs non alignés : {toggles}")
    tops = [value[1] for value in toggles]
    assert tops == sorted(tops) and min(b - a for a, b in zip(tops, tops[1:])) >= 40, (
        f"Lignes à interrupteur trop serrées : {toggles}")

    # Reset always available from the Settings.
    data = scroll_to("camera-settings-reset")
    click_snapshot("camera-settings-reset",
                   "settings-panel", "camera-settings-pane", "camera-settings-reset")
    f.wait(lambda: camera()["cameraSettings"].get("filter") == "none"
           and camera()["cameraSettings"].get("background") == "none",
           "La réinitialisation des Paramètres ne revient pas aux défauts")
    f.click("close-settings")
    f.wait(lambda: "settings-panel" not in layout(), "La page Paramètres ne se ferme pas")

    # --- Small screen: 760 px, dialog contained and footer visible ---
    f.xdo("windowsize", "--sync", window, 760, 620)
    time.sleep(.5)
    f.click("share-camera")
    wait_open()
    f.wait(lambda: "camera-dialog" in layout(), "Modale absente sur petit écran")
    dialog = box("camera-dialog")
    assert dialog[2] <= 760 - 32 + 1, f"Modale plus large que l'écran : {dialog}"
    assert contained(dialog, 760, 620), f"Modale rognée à 760x620 : {dialog}"
    footer = box("camera-cancel")
    assert contained(footer, 760, 620), "Pied de modale hors écran à 760x620"

    # --- Wheel on a small screen: the body scrolls, the footer stays in place
    # ---
    #
    # The dialog has just opened: waiting until the preview is ready also
    # settles "Enable" (the label goes from the greyed state to the solid
    # button, 2 px narrower, which would shift the footer during the measure).
    wait_ready()
    f.click("camera-effects-toggle")
    before = settled("camera-dialog", "camera-effects-toggle", "camera-effects-pane",
                     "camera-preview-frame", "camera-cancel", "camera-activate")
    dialog = before["camera-dialog"]
    assert contained(dialog, 760, 620), f"Modale élargie rognée à 760x620 : {dialog}"
    frame = before["camera-preview-frame"]
    f.point(frame[0] + frame[2] / 2, frame[1] + frame[3] / 2)
    for _ in range(5):
        f.xdo("click", 5)
        time.sleep(.07)
    after = settled("camera-dialog", "camera-preview-frame", "camera-cancel",
                    "camera-activate")
    assert after["camera-preview-frame"][1] <= frame[1] - 40, (
        "La molette ne défile pas le corps de la modale : aperçu "
        f"{frame} -> {after['camera-preview-frame']}")
    assert after["camera-cancel"] == before["camera-cancel"], (
        f"Le pied a bougé avec le défilement : {before['camera-cancel']} -> "
        f"{after['camera-cancel']}")
    assert inside(after["camera-cancel"], after["camera-dialog"]), "Pied sorti de la modale"
    assert contained(after["camera-cancel"], 760, 620), "Pied sorti de l'écran"
    capture("small-scroll")
    (destination / "camera-small-scroll.json").write_text(json.dumps({
        "window": [760, 620],
        "frame_y": [frame[1], after["camera-preview-frame"][1]],
        "cancel": after["camera-cancel"],
        "dialog": after["camera-dialog"],
    }, indent=2) + "\n")
    print(f"molette caméra 760x620 : aperçu y {frame[1]:.0f} -> "
          f"{after['camera-preview-frame'][1]:.0f}, pied {after['camera-cancel']} "
          f"dans {after['camera-dialog']}", flush=True)
    f.click("camera-effects-toggle")
    f.wait(lambda: "camera-effects-pane" not in layout(), "Le panneau ne se referme pas")
    shot = capture("small")
    f.key("Escape")
    f.wait(lambda: not camera()["open"], "Échap échoue sur petit écran")

    text = log.read_text()
    assert "could not find asset" not in text, "Icône absente de la modale caméra"
    assert "[panic]" not in text, "Panique pendant la modale caméra"
    print("OK caméra : ouverture privée, Activer inerte en préparation, "
          "sélecteur mémorisé, échec réseau réessayable puis fermeture auto "
          "sur ACK (une publication, zéro arrêt), second clic = couper, "
          "Annuler/Échap, 460 px et 760x620 ; "
          "grilles d'effets égales (5/4 colonnes), Aurore/Sion et filtres "
          "distincts, Paramètres → Caméra (rubrique) à 5 colonnes ; FR/EN", flush=True)


def exercise_strip(window, process, log, destination):
    """Camera band: names, icon, mute/unmute, PiP without controls."""
    f = feedback.Fixture(window, process, log, destination)
    english = destination.name.endswith("-en")
    reports = []

    def report():
        return f.load("preview-camera-strip-report.json")

    def command(action):
        sequence = len(reports)
        path = f.profile / "preview-camera-strip-command.json"
        temp = path.with_suffix(".tmp")
        temp.write_text(json.dumps({"action": action, "id": sequence}))
        temp.replace(path)
        f.wait(lambda: report()["id"] == sequence, f"Commande caméra échouée : {action}")
        value = report()
        reports.append(value)
        (destination / "camera-strip-report.json").write_text(
            json.dumps(reports, indent=2) + "\n")
        return value

    def layout():
        return f.load("preview-layout.json")

    def snapshot(*required, message="Trace de rectangles incomplète"):
        deadline = time.monotonic() + 8
        data = None
        while time.monotonic() < deadline and process.poll() is None:
            try:
                data = f.load("preview-layout.json")
            except (FileNotFoundError, json.JSONDecodeError):
                data = None
            if data is not None and all(key in data for key in required):
                return data
            time.sleep(.04)
        raise AssertionError(
            f"{message} : {[key for key in required if key not in (data or {})]}")

    def captured(name):
        return f.capture(f"strip-{name}")

    f.xdo("windowactivate", "--sync", window)
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(.5)

    # --- Two cameras + one share, without a share panel for the cameras ---
    initial = command("status")
    assert initial["camera_keys"] == [LOCAL, REMOTE], initial["camera_keys"]
    assert initial["share_keys"] == [SHARE], initial["share_keys"]
    names = initial["names"]
    assert names[LOCAL] == ("You" if english else "Toi"), names
    assert names[REMOTE] == "Camille", names
    f.wait(lambda: "camera-strip" in layout() and f"camera-tile-{REMOTE}" in layout(),
           "Bande caméra absente")
    strip = f.bounds("camera-strip")
    f.wait(lambda: "chat-message-list" in layout(), "Liste du chat absente")
    chat = f.bounds("chat-message-list")
    assert strip[1] + strip[3] <= chat[1] + 1, (
        f"La bande n'est pas au-dessus du chat : {strip} / {chat}")
    control_keys = tuple(
        f"camera-{name}-{key}"
        for key in (LOCAL, REMOTE)
        for name in ("tile", "enlarge", "pip")
    )
    data = snapshot(*control_keys, message="Contrôles de tuile caméra incomplets")
    for key, label in ((LOCAL, "local"), (REMOTE, "remote")):
        tile = data[f"camera-tile-{key}"]
        assert abs(tile[2] - 200) <= 2, f"Tuile {label} non 200 px : {tile}"
        assert f"camera-enlarge-{key}" in data, f"Agrandissement absent : {label}"
        assert f"camera-pip-{key}" in data, f"PiP absent : {label}"
    # ✦ on the published local tile, and only on it.
    assert "camera-effects-local" in data, "L'entrée ✦ manque sur la tuile locale"
    # No share sound command on a camera.
    assert not any("camera:" in name and name.startswith("share-volume-")
                   for name in layout()), "Un curseur de volume de partage est peint sur une caméra"

    # --- Video actions: white glyphs on a dark background, hidden at rest ---
    #
    # Proved by pixels, not by geometry: `Icon::new` resolves its tint when
    # built, and a `text_color`/`group_hover` set on the parent does not repaint
    # it. Without a hover both buttons have zero opacity.
    buttons = (f"camera-meeting-{REMOTE}", f"camera-pip-{REMOTE}")

    def white_glyph(path, box):
        """Almost white pixels inside the box (16 px glyph)."""
        image = Image.open(path).convert("RGB")
        x, y, width, height = (round(v) for v in box)
        data = image.crop((x + 4, y + 4, x + width - 4, y + height - 4)).tobytes()
        return sum(1 for index in range(0, len(data), 3)
                   if min(data[index], data[index + 1], data[index + 2]) >= 200)

    f.point(10, 300)
    time.sleep(.25)
    data = snapshot("camera-strip", f"camera-tile-{REMOTE}", *buttons,
                    message="Boutons vidéo absents de la trace")
    rest = captured("actions-rest")
    painted = snapshot("camera-strip", f"camera-tile-{REMOTE}", *buttons,
                       message="Boutons vidéo disparus pendant la capture")
    assert all(painted[key] == data[key] for key in buttons), (
        "Boutons vidéo déplacés entre la mesure et la capture")
    hidden = {key: white_glyph(rest, painted[key]) for key in buttons}
    assert max(hidden.values()) <= 2, (
        f"Boutons vidéo encore visibles hors survol : {hidden}")
    tile = painted[f"camera-tile-{REMOTE}"]
    f.point(tile[0] + tile[2] / 2, tile[1] + 30)
    time.sleep(.25)
    data = snapshot("camera-strip", f"camera-tile-{REMOTE}", *buttons,
                    message="Boutons vidéo absents au survol")
    hover = captured("actions-hover")
    painted = snapshot("camera-strip", f"camera-tile-{REMOTE}", *buttons,
                       message="Boutons vidéo disparus pendant la capture")
    assert all(painted[key] == data[key] for key in buttons), (
        "Boutons vidéo déplacés entre la mesure et la capture")
    shown = {key: white_glyph(hover, painted[key]) for key in buttons}
    assert min(shown.values()) >= 20, (
        f"Glyphes d'action illisibles au survol (blancs sur fond sombre) : {shown}")
    shot = captured("initial")

    # --- PiP of a camera alone: neither sound nor share cursor ---
    #
    # First click after the resize: it only gives the focus to the surface.
    f.click(f"camera-name-{LOCAL}")
    time.sleep(.2)
    f.click(f"camera-pip-{REMOTE}")
    time.sleep(.35)
    status = command("status")
    assert REMOTE in status["pips"], f"Le PiP caméra ne s'ouvre pas : {status['pips']}"
    pip = status["pips"][REMOTE]
    assert pip["focus"] == REMOTE, pip
    assert pip["share_controls"] is False, f"Contrôles de partage sur une caméra : {pip}"
    shot = captured("pip")
    # The tile leaves the band while the PiP shows the stream.
    f.wait(lambda: f"camera-tile-{REMOTE}" not in layout(), "Tuile encore peinte derrière le PiP")
    command("pip-back")
    for _ in range(20):
        time.sleep(.1)
        if REMOTE not in command("status")["pips"]:
            break
    else:
        raise AssertionError("Retour du PiP impossible")
    f.wait(lambda: f"camera-tile-{REMOTE}" in layout(), "La tuile ne revient pas après le PiP")

    # --- Mute → no picture → late frame rejected → unmute ---
    command("mute")
    f.wait(lambda: f"camera-tile-{REMOTE}" not in layout(), "Le mute ne retire pas la tuile")
    assert not report()["videos"]["remote"], "L'image distante survit au mute"
    f.click(f"camera-enlarge-{LOCAL}")
    f.wait(lambda: "camera-expanded" in layout(), "L'agrandissement local ne s'ouvre pas")
    expanded = f.bounds("camera-expanded")
    assert expanded[2] <= 1440 and expanded[3] <= 900, expanded
    f.wait(lambda: "camera-expanded-pip" in layout()
           and "camera-expanded-close" in layout(),
           "L'agrandissement caméra n'a pas ses contrôles PiP/fermer")
    assert not any(name.startswith("share-volume-") and "camera" in name
                   for name in layout()), "Volume de partage dans l'agrandissement caméra"
    shot = captured("expanded")
    f.key("Escape")
    f.wait(lambda: "camera-expanded" not in layout(), "Échap ne referme pas l'agrandissement")
    command("late-frame")
    time.sleep(.35)
    assert f"camera-tile-{REMOTE}" not in layout(), (
        "Une frame arrivée après le mute a repeint l'ancienne image")
    assert not report()["videos"]["remote"], "La frame tardive est entrée dans videos"
    command("unmute")
    f.wait(lambda: f"camera-tile-{REMOTE}" in layout(), "Le démutage ne ramène pas la tuile")
    f.wait(lambda: report()["videos"]["remote"], "Aucune nouvelle image après le démutage")
    assert report()["names"][REMOTE] == "Camille", report()["names"]
    shot = captured("unmuted")

    # --- Remote camera removed: share intact ---
    command("remove")
    f.wait(lambda: f"camera-tile-{REMOTE}" not in layout(), "Le retrait ne retire pas la tuile")
    assert report()["share_keys"] == [SHARE], "Le partage dépend de la caméra"
    f.wait(lambda: f"share-volume-tab-{SHARE}" in layout(),
           "Le panneau du partage a disparu avec la caméra")

    # --- Local track: private without a publication, tile after publishing ---
    command("local-stop")
    f.wait(lambda: f"camera-tile-{LOCAL}" not in layout(), "L'arrêt ne retire pas la tuile locale")
    command("local-late-frame")
    time.sleep(.35)
    assert f"camera-tile-{LOCAL}" not in layout(), (
        "L'aperçu privé non publié est entré dans la bande")
    command("local-publish")
    f.wait(lambda: f"camera-tile-{LOCAL}" in layout(), "La publication ne ramène pas la tuile locale")
    assert report()["names"][LOCAL] == ("You" if english else "Toi"), report()["names"]

    # --- 760×620: band contained, name and PiP reachable ---
    f.xdo("windowsize", "--sync", window, 760, 620)
    time.sleep(.5)
    strip = f.bounds("camera-strip")
    assert strip[2] <= 760 + 1, f"Bande plus large que la fenêtre : {strip}"
    tile = f.bounds(f"camera-tile-{LOCAL}")
    assert tile[0] >= 0 and tile[0] + tile[2] <= 760 + 1, f"Tuile locale rognée : {tile}"
    shot = captured("small")

    # --- ✦ of the published local tile: same effects panel ---
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(.4)

    def camera_report():
        return f.load("preview-camera.json")

    f.click("camera-effects-local")
    f.wait(lambda: camera_report()["effectsOpen"] is True,
           "La modale ouverte par ✦ n'a pas le panneau d'effets")
    # Same rule as in the dialog: a single reading with the panel, the four tabs
    # and the content of the Background tab.
    data = snapshot("camera-dialog", "camera-effects-pane",
                    *(f"camera-effect-tab-{tab}" for tab in
                      ("background", "filter", "adjustments", "accessory")),
                    "camera-effect-background-aurora",
                    message="Le panneau d'effets de ✦ est incomplet")
    assert "camera-effect-tab-background" in data, (
        "Les onglets d'effets manquent après ✦")
    assert "camera-effect-background-aurora" in data, (
        "Les tuiles de fond manquent après ✦")
    assert "camera-done" not in layout(), (
        "Le pied « Terminer » est encore peint dans l'éditeur en direct")
    shot = captured("effects")
    # Replayed ACK of the publication already seen: the reopened editor must not
    # close on a state that matches no click on "Enable".
    (f.profile / "preview-camera-command.json").write_text(
        json.dumps({"action": "replay-published"}))
    time.sleep(.5)
    assert camera_report()["open"] is True, (
        "Un ACK de publication rejoué a refermé l'éditeur en direct")
    # × closes the editor: the camera stays published, the tile stays painted.
    f.click("camera-close")
    f.wait(lambda: not camera_report()["open"],
           "La croix ne referme pas les effets ouverts par ✦")
    assert camera_report()["published"] and camera_report()["camera"], (
        "Fermer l'éditeur en direct a arrêté la caméra")
    assert camera_report()["stops"] == 0, (
        "Fermer l'éditeur en direct a envoyé un arrêt")
    # `preview_camera.json` is written in the handler, before the frame that
    # repaints the band: wait for the painted return of the tile, not a
    # transient dump.
    f.wait(lambda: f"camera-tile-{LOCAL}" in layout(),
           "La tuile locale a disparu à la fermeture de l'éditeur")

    text = log.read_text()
    assert "[panic]" not in text, "Panique pendant la bande caméra"
    assert "could not find asset" not in text, "Icône caméra absente des assets"
    print("OK caméra L5 : panneau d'effets 840 px (4 onglets, flou pas de 2, "
          "reset), ✦ sur la tuile locale → éditeur en direct sans « Terminer », "
          "ACK rejoué inerte, × sans arrêt ni perte de tuile, « Toi »/nom du "
          "membre, glyphes d'action blancs au survol et masqués au repos, "
          "mute → tuile absente (frame tardive rejetée) → démutage, retrait, "
          "PiP sans son/curseur, agrandissement refermé par Échap, aperçu "
          "privé jamais publié, partage intact ; FR/EN", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py")
    # Only the picker is replaced: the import button stays a real click and the
    # conversion/validation goes through the real backend.
    os.environ["SION_GPUI_PREVIEW_CAMERA_BACKGROUND"] = str(
        ROOT / "crates/sion-video/tests/fixtures/camera-background-asymmetric.mp4")
    # The first activation of the fixture fails on the network and can be
    # retried: the second click publishes. The flag does not concern the band
    # scenarios.
    os.environ["SION_GPUI_PREVIEW_CAMERA_FAIL_FIRST"] = "1"
    for scenario in SCENARIOS:
        destination = ROOT / "sion-gpui/artifacts/camera-l6" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
            exercise=exercise)
    del os.environ["SION_GPUI_PREVIEW_CAMERA_FAIL_FIRST"]
    for scenario in STRIP_SCENARIOS:
        destination = ROOT / "sion-gpui/artifacts/camera-l6" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
            exercise=exercise_strip)
