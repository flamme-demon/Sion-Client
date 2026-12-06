#!/usr/bin/env python3
"""Contrôle la modale d'aperçu privé de la caméra (L2), FR et EN.

Aucune webcam réelle : le scénario `parity-camera` simule la capture, les
trames et la publication, et consigne chaque intention dans
`preview-camera.json`. Les gestes sont de vrais clics X sur la modale peinte.
Ce que le harnais prouve : ouverture par le bouton caméra sans publication,
Activer inerte pendant la préparation, sélecteur mémorisé, échec réseau
réessayable (modale ouverte, erreur affichée, second essai), fermeture
automatique au seul ACK de la tentative activée, une publication, zéro arrêt,
éditeur en direct refermé par ×/Échap sans footer « Terminer » et sans arrêter
la caméra, ACK rejoué qui ne referme pas une autre modale, Annuler/Échap
libèrent et largeur 460 px / petit écran. Le panneau d'effets
est mesuré : onglets et grilles de cartes de largeur et hauteur égales,
échantillons de 38 px pleine largeur, libellés réservés, Aurore et Sion
distinctes par les pixels, filtres tous différents (dont un noir et blanc
gris), et la même règle de tuiles à trois colonnes dans Paramètres → Caméra.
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
        """Trace stable : `record_bounds` est réécrit pendant la peinture."""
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
        """Une seule lecture contenant toutes les clés exigées.

        `record_bounds` sérialise la carte pendant la peinture : une clé
        absente d'une lecture peut être une frame partielle (le panneau est
        purgé puis réécrit clé par clé), pas un contrôle démonté. On exige
        donc les quatre onglets, le panneau et le contenu mesuré dans LA MÊME
        lecture, et on rend ce dictionnaire pour les mesures et les clics.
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
        """Clique au centre du rectangle lu dans le snapshot complet."""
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
        """Absence prouvée dans un snapshot qui a peint la suite du parent.

        `required` contient un contrôle peint APRÈS la surface testée (le
        pied de la modale, après le corps) : si ce contrôle est présent et la
        surface absente dans la même lecture, la frame a bien été peinte en
        entier et la surface n'est réellement plus montée.

        `absent` accepte des clés exactes et des préfixes terminés par `*`.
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
        """Rangées de cartes : largeur et hauteur identiques, échantillon de
        38 px pleine largeur, libellé avec réserve de hauteur."""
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
        """Deux lectures identiques : une frame de disposition bouge encore."""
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
        """Défile la rubrique des Paramètres jusqu'à ce que le contrôle soit
        entièrement visible dans son viewport, sans dormir pour maquiller.

        La position n'est acceptée que si elle est identique sur deux lectures
        complètes séparées : une frame de défilement en cours donne un
        rectangle qui bouge encore.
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
            # Une cible au-dessus du viewport (page ouverte en conservant le
            # défilement de la page précédente) exige la molette vers le haut.
            above = data is not None and data[name][1] < area[1] + 4
            f.xdo("click", "--repeat", 5, "--delay", 8, 4 if above else 5)
            time.sleep(.2)
        raise AssertionError(f"Contrôle inatteignable dans Paramètres : {name}")

    f.xdo("windowactivate", "--sync", window)
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(.4)

    # ── Ouverture : aucune publication, Activer inerte en préparation ──────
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

    # `camera-activate` est peint mais sans gestionnaire tant que la phase
    # n'est pas prête : le clic ne doit produire aucune activation.
    f.click("camera-activate")
    time.sleep(.25)
    assert camera()["activations"] == 0, (
        "Activer a publié une capture encore en préparation")
    assert not camera()["published"], "Publication avant la première image"

    # ── Aperçu privé, image réelle (fixture) et sélecteur ─────────────────
    wait_ready()
    shot = capture("ready")
    assert brightness(shot, box("camera-preview-frame")) > 60, (
        "L'aperçu privé ne peint aucune image")
    assert camera()["stops"] == 0, "L'aperçu a été arrêté sans geste"

    # ── Panneau d'effets L5 : quatre onglets, flou, réinitialisation ──────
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
    # Une seule lecture qui contient la modale, le panneau ET les quatre
    # onglets : une lecture antérieure au panneau ou au dernier onglet est une
    # frame partielle, pas un contrôle absent.
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    message="Le panneau d'effets est incomplet")
    dialog = data["camera-dialog"]
    assert abs(dialog[2] - 840) <= 2, f"Modale effets non élargie : {dialog}"
    # Les quatre onglets sont une grille régulière, pas des boutons de taille
    # intrinsèque : même largeur, même hauteur, même ligne.
    tab_boxes = [data[f"camera-effect-tab-{tab}"] for tab in effect_tabs]
    assert max(value[2] for value in tab_boxes) - min(value[2] for value in tab_boxes) <= 1, (
        f"Onglets d'effets de largeurs inégales : {tab_boxes}")
    assert max(value[3] for value in tab_boxes) - min(value[3] for value in tab_boxes) <= 1, (
        f"Onglets d'effets de hauteurs inégales : {tab_boxes}")
    assert max(value[1] for value in tab_boxes) - min(value[1] for value in tab_boxes) <= 1, (
        f"Onglets d'effets hors ligne : {tab_boxes}")

    # Fond : cinq colonnes strictement égales ; Aurore peinte (dégradé + visage)
    # et Sion distincte par les pixels, échantillons tous visibles.
    background_ids = ["none", "blur", "aurora", "sion", "image"]
    background_keys = tile_keys("camera-effect-background", background_ids)
    required = ("camera-dialog", "camera-effects-toggle", *panel_keys,
                *background_keys)
    data = snapshot(*required, message="Onglet Fond incomplet")
    pane = data["camera-effects-pane"]
    tile_geometry("camera-effect-background", background_ids, pane, 5, "Fond",
                  data=data)
    shot = capture("effects-background")
    # Les pixels viennent d'être pris : relit la trace APRÈS la capture et
    # n'accepte que le snapshot complet, pour que les rectangles de
    # l'échantillonnage soient ceux de l'état peint.
    painted = snapshot(*required, message="Onglet Fond incomplet après capture")
    assert all(painted[key] == data[key] for key in required), (
        "Géométrie du panneau Fond déplacée entre la mesure et la capture")
    none_sample = sample_pixels(shot, "camera-effect-background-none-sample", painted)
    aurora_sample = sample_pixels(shot, "camera-effect-background-aurora-sample", painted)
    sion_sample = sample_pixels(shot, "camera-effect-background-sion-sample", painted)
    # Le dégradé Aurore est décodé après le premier import de la fenêtre : sous
    # charge, une capture peut le lire uniforme. Trois lectures bornées, même
    # oracle de couleurs, jamais une tolérance élargie.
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

    # Onglet Filtre : même grille, et cinq aperçus réellement différents dont
    # un noir et blanc sans saturation.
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

    # Accessoires : une seule règle de grille (4 colonnes) et des vignettes
    # distinctes par visage.
    accessory_ids = ["none", "glasses", "moustache", "laugh"]
    accessory_keys = tile_keys("camera-effect-accessory", accessory_ids)
    click_snapshot("camera-effect-tab-accessory", *panel_keys)
    data = snapshot("camera-dialog", "camera-effects-toggle", *panel_keys,
                    *accessory_keys, message="Onglet Accessoire incomplet")
    pane = data["camera-effects-pane"]
    tile_geometry("camera-effect-accessory", accessory_ids, pane, 4,
                  "Accessoires", data=data)

    # Réglages : trois rangées pleine largeur, même hauteur.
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
    # `record_bounds` est un canvas `inset_0` : il mesure la boîte de padding,
    # sans la bordure de 1 px de chaque côté. La rangée est peinte à 44 px
    # (min_h 44) ; on rend la bordure avant de comparer au seuil produit.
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

    # ── Fond vidéo L6 : clic réel, conversion et validation backend ───────
    # Seul le sélecteur est remplacé par la fixture ; la conversion passe par
    # `camera_import`, le module natif et `validate_background`.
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
    # `camera-cancel` est peint après le corps : sa présence et l'absence de
    # tout contrôle d'effets dans la même lecture prouvent une frame complète
    # sans panneau, pas une frame partielle entre purge et repeint.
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
    # Le menu s'ouvre sur un item variablement sélectionné selon la frame :
    # trois essais bornés, l'oracle reste la préférence mémorisée.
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

    # ── Activer : échec réessayable puis fermeture auto au seul vrai ACK ───
    f.click("camera-activate")
    f.wait(lambda: camera()["phase"] == "ready" and camera()["open"],
           "L'échec de publication referme l'aperçu ou le laisse en attente")
    f.wait(lambda: "camera-error" in layout(),
           "L'erreur de publication n'est pas affichée")
    assert not camera()["published"] and not camera()["camera"], (
        "Un échec de publication est compté comme publié")
    assert camera()["stops"] == 0, "L'échec a arrêté la capture"
    shot = capture("publish-failed")
    # Ready + erreur réseau n'est pas un clic mort : le même bouton repart.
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

    # ── Second clic sur le bouton caméra : couper ─────────────────────────
    f.click("share-camera")
    f.wait(lambda: camera()["stops"] == 1, "Le second clic ne coupe pas la caméra")
    assert not camera()["published"] and not camera()["camera"], (
        "L'état publié survit à la coupure")

    # ── Annuler (bouton) puis Échap : libération complète ─────────────────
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

    # ── Paramètres → Caméra : sa rubrique, 3 colonnes ─────────────────────
    f.click("profile-settings")
    data = snapshot("settings-panel", message="Les Paramètres ne s'ouvrent pas")
    # L'entrée Audio → Caméra a disparu : Caméra est une rubrique.
    f.click("settings-nav-audio")
    f.wait(lambda: (f.status()["settings"] or {}).get("section") == "audio", "Rubrique Audio non ouverte")
    absent(("settings-nav-audio",), ("audio-camera",), "Le lien Audio → Caméra fait doublon avec la rubrique")
    # Défiler Audio avant d'ouvrir Caméra : la rubrique a son propre handle de
    # défilement (`settings-camera`) et doit s'ouvrir en haut.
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
    # La première rangée est déjà visible après le clic (handle propre à la
    # page Caméra) ; scroll_to reste l'oracle d'atteignabilité et les appels
    # suivants (filtres, réglages, reset) prouvent que la page défile encore.
    scroll_to("camera-settings-background-none")
    data = snapshot("settings-content", "camera-settings-pane",
                    *settings_background_keys, "camera-settings-import",
                    message="Grille Fond des Paramètres incomplète")
    panel = data["settings-content"]
    tile_geometry("camera-settings-background", background_ids, panel, 5,
                  "Paramètres/Fond", padding=0, data=data)
    # Le libellé d'import n'est plus l'ancien « image ou un GIF ».
    source = (ROOT / "sion-gpui/src/ui/settings.rs").read_text()
    assert "choose_an_image_or_gif" not in source, (
        "Libellé d'import obsolète (images/GIF) encore utilisé")
    assert "camera-settings-import" in data, "Bouton d'import absent des Paramètres"
    # Le fond Flou garde son réglage complet dans la rubrique.
    click_snapshot("camera-settings-background-blur",
                   "settings-panel", "camera-settings-pane",
                   *settings_background_keys)
    f.wait(lambda: camera()["cameraSettings"].get("background") == "blur",
           "Le fond flou n'est pas appliqué depuis les Paramètres")
    data = snapshot("settings-panel", "camera-settings-pane",
                    *settings_background_keys, "camera-settings-blur-value",
                    message="Réglage de flou absent des Paramètres")

    # Filtres : mêmes cartes, cinq par rangée comme les fonds, atteintes en
    # défilant la rubrique (pas de capture d'une rangée hors viewport).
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

    # Réglages : trois lignes à interrupteur dans un même groupe, les
    # interrupteurs alignés à droite, de même taille.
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

    # Réinitialisation toujours disponible depuis les Paramètres.
    data = scroll_to("camera-settings-reset")
    click_snapshot("camera-settings-reset",
                   "settings-panel", "camera-settings-pane", "camera-settings-reset")
    f.wait(lambda: camera()["cameraSettings"].get("filter") == "none"
           and camera()["cameraSettings"].get("background") == "none",
           "La réinitialisation des Paramètres ne revient pas aux défauts")
    f.click("close-settings")
    f.wait(lambda: "settings-panel" not in layout(), "La page Paramètres ne se ferme pas")

    # ── Petit écran : 760 px, modale contenue et pied visible ─────────────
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

    # ── Molette sur petit écran : le corps défile, le pied reste en place ──
    # La modale vient de s'ouvrir : attendre que l'aperçu soit prêt fige aussi
    # « Activer » (le libellé passe de l'état grisé au bouton plein, 2 px de
    # largeur en moins, ce qui décalerait le pied pendant la mesure).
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
    """Bande caméra L3 : noms, icône, mute/démutage, PiP sans contrôles."""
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

    # ── Deux caméras + un partage, sans panneau partage pour les caméras ──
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
    # ✦ sur la tuile locale publiée, et seulement sur elle.
    assert "camera-effects-local" in data, "L'entrée ✦ manque sur la tuile locale"
    # Aucune commande de son de partage sur une caméra.
    assert not any("camera:" in name and name.startswith("share-volume-")
                   for name in layout()), "Un curseur de volume de partage est peint sur une caméra"

    # ── Actions vidéo : glyphes blancs sur fond sombre, masqués au repos ──
    # Preuve en pixels, pas en géométrie : `Icon::new` résout sa teinte à la
    # construction, un `text_color`/`group_hover` posé sur le parent ne la
    # repeint pas. Les deux boutons sont hors survol opaques à zéro.
    buttons = (f"camera-meeting-{REMOTE}", f"camera-pip-{REMOTE}")

    def white_glyph(path, box):
        """Pixels quasi blancs à l'intérieur de la boîte (glyphe 16 px)."""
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

    # ── PiP caméra seule : ni son ni curseur de partage ──────────────────
    # Premier clic après le redimensionnement : il ne sert qu'à donner le
    # focus à la surface (même geste que dans les autres contrôles).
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
    # La tuile quitte la bande pendant que le PiP montre le flux.
    f.wait(lambda: f"camera-tile-{REMOTE}" not in layout(), "Tuile encore peinte derrière le PiP")
    command("pip-back")
    for _ in range(20):
        time.sleep(.1)
        if REMOTE not in command("status")["pips"]:
            break
    else:
        raise AssertionError("Retour du PiP impossible")
    f.wait(lambda: f"camera-tile-{REMOTE}" in layout(), "La tuile ne revient pas après le PiP")

    # ── Mute → image absente → frame tardive rejetée → démutage ──────────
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

    # ── Retrait de la caméra distante : partage intact ───────────────────
    command("remove")
    f.wait(lambda: f"camera-tile-{REMOTE}" not in layout(), "Le retrait ne retire pas la tuile")
    assert report()["share_keys"] == [SHARE], "Le partage dépend de la caméra"
    f.wait(lambda: f"share-volume-tab-{SHARE}" in layout(),
           "Le panneau du partage a disparu avec la caméra")

    # ── Piste locale : privée sans publication, tuile après publication ──
    command("local-stop")
    f.wait(lambda: f"camera-tile-{LOCAL}" not in layout(), "L'arrêt ne retire pas la tuile locale")
    command("local-late-frame")
    time.sleep(.35)
    assert f"camera-tile-{LOCAL}" not in layout(), (
        "L'aperçu privé non publié est entré dans la bande")
    command("local-publish")
    f.wait(lambda: f"camera-tile-{LOCAL}" in layout(), "La publication ne ramène pas la tuile locale")
    assert report()["names"][LOCAL] == ("You" if english else "Toi"), report()["names"]

    # ── 760×620 : bande contenue, nom et PiP atteignables ────────────────
    f.xdo("windowsize", "--sync", window, 760, 620)
    time.sleep(.5)
    strip = f.bounds("camera-strip")
    assert strip[2] <= 760 + 1, f"Bande plus large que la fenêtre : {strip}"
    tile = f.bounds(f"camera-tile-{LOCAL}")
    assert tile[0] >= 0 and tile[0] + tile[2] <= 760 + 1, f"Tuile locale rognée : {tile}"
    shot = captured("small")

    # ── ✦ de la tuile locale publiée : même panneau d'effets ─────────────
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(.4)

    def camera_report():
        return f.load("preview-camera.json")

    f.click("camera-effects-local")
    f.wait(lambda: camera_report()["effectsOpen"] is True,
           "La modale ouverte par ✦ n'a pas le panneau d'effets")
    # Même règle qu'en modale : une seule lecture portant le panneau, les
    # quatre onglets et le contenu de l'onglet Fond.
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
    # ACK rejoué de la publication déjà constatée : l'éditeur rouvert ne doit
    # pas se refermer sur un état qui ne correspond à aucun clic « Activer ».
    (f.profile / "preview-camera-command.json").write_text(
        json.dumps({"action": "replay-published"}))
    time.sleep(.5)
    assert camera_report()["open"] is True, (
        "Un ACK de publication rejoué a refermé l'éditeur en direct")
    # × referme l'éditeur : la caméra reste publiée, la tuile reste peinte.
    f.click("camera-close")
    f.wait(lambda: not camera_report()["open"],
           "La croix ne referme pas les effets ouverts par ✦")
    assert camera_report()["published"] and camera_report()["camera"], (
        "Fermer l'éditeur en direct a arrêté la caméra")
    assert camera_report()["stops"] == 0, (
        "Fermer l'éditeur en direct a envoyé un arrêt")
    # `preview_camera.json` est écrit dans le gestionnaire, avant la frame qui
    # repeint la bande : attendre le retour peint de la tuile, pas un dump
    # transitoire où elle n'est pas encore peinte.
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
    # Seul le sélecteur est remplacé : le bouton d'import reste un vrai clic et
    # la conversion/validation emprunte le backend réel.
    os.environ["SION_GPUI_PREVIEW_CAMERA_BACKGROUND"] = str(
        ROOT / "crates/sion-video/tests/fixtures/camera-background-asymmetric.mp4")
    # Première activation de la fixture en échec réseau réessayable : le second
    # clic publie. Le drapeau ne concerne pas les scénarios de bande.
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
