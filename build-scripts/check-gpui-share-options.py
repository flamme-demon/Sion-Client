#!/usr/bin/env python3
"""Contrôle la fenêtre d'options de partage d'écran (modal Tauri) en GPUI.

Reproduit `ScreenShareOptionsModal.tsx` : ouverture par le bouton partage sans
démarrer, Annuler qui ne démarre rien (les réglages restent écrits, comme le
store Zustand de Tauri), réglages avancés repliés puis dépliés, « Démarrer le
partage », badge « Sans son », ⚙ d'édition puis « Appliquer », et l'entrée du
menu ⋯ pendant le partage. Deux scénarios, FR et EN.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-share-options", "parity-share-options-en")
DIALOG_KEYS = (
    "share-options-title",
    "share-options-auto-quality",
    "share-options-codec",
    # Le libellé du codec est relevé à part : c'est lui qui débordait du champ
    # quand il vivait dans un `flex_none` (bouton `Label`, sans largeur connue).
    "share-options-codec-label",
    "share-options-advanced",
    "share-options-hint",
    "share-options-cancel",
    "share-options-confirm",
    "setting-share-audio",
    "setting-share-cursor-overlay",
)
ADVANCED_KEYS = ("share-options-resolution-720", "share-options-resolution-1080",
                 "share-options-resolution-1440", "share-options-framerate-5",
                 "share-options-framerate-15", "share-options-framerate-30",
                 "share-options-framerate-60")


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def prefs():
        return f.load("preferences.json")

    def share():
        return f.status()["share_options"]

    def contains(outer, inner):
        return (outer[0] - 1 <= inner[0] and outer[1] - 1 <= inner[1]
                and inner[0] + inner[2] <= outer[0] + outer[2] + 1
                and inner[1] + inner[3] <= outer[1] + outer[3] + 1)

    def snapshot(*names, timeout=8.0):
        """Image cohérente de la trace : la purge des clés `share-` passe avant
        leur réécriture, une lecture isolée peut tomber entre les deux."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                data = layout()
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(.03)
                continue
            if all(name in data for name in names):
                return data
            time.sleep(.03)
        missing = [name for name in names if name not in layout()]
        raise AssertionError(f"Contrôles absents de la trace : {missing}")

    def assert_absent(names, message, duration=1.5):
        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            present = [name for name in names if name in layout()]
            if present:
                raise AssertionError(f"{message} : {present}")
            time.sleep(.05)

    def capture(name):
        return f.capture(f"share-options-{name}")

    f.xdo("windowactivate", "--sync", window)
    # Le salon de la fixture est en appel : le bouton partage est dans l'en-tête.
    f.wait(lambda: "share-screen" in layout(), "Bouton partage absent de l'en-tête")
    assert not share()["sharing"], "Le partage tourne déjà avant la fenêtre d'options"

    # ── Ouverture : le partage n'a pas démarré ─────────────────────────────
    f.click("share-screen")
    data = snapshot("share-options-dialog", *DIALOG_KEYS)
    dialog = data["share-options-dialog"]
    for key in DIALOG_KEYS:
        assert contains(dialog, data[key]), f"{key} hors de la fenêtre d'options"
    state = share()
    assert state["open"] and not state["editing"], state
    assert not state["sharing"] and not state["starting"], "Le partage démarre à l'ouverture"
    assert state["confirmed"] == 0, "Démarrer a été compté sans clic"
    assert_absent(ADVANCED_KEYS, "Les plafonds sont visibles sans déplier")
    # La fenêtre est centrée et plus étroite que le chat, comme la modale Tauri
    # (360 px, max 92 %).
    assert 320 <= dialog[2] <= 380, f"Largeur inattendue : {dialog}"

    # ── Le libellé du codec est coupé dans son champ, pas débordé ──────────
    # Même défaut que l'ancien select des Paramètres : un libellé posé en
    # `flex_none` (« Automatique — le meilleur pour tous (matériel d'abord) »)
    # sortait des deux côtés du champ. Ici le libellé a une largeur connue,
    # une vraie ellipse avant le chevron, et rien ne doit être peint hors du
    # champ.
    field = data["share-options-codec"]
    label = data["share-options-codec-label"]
    assert contains(field, label), f"Libellé du codec hors du champ : {label} dans {field}"
    assert label[0] >= field[0] + 6, f"Libellé collé au bord gauche : {label} dans {field}"
    assert label[0] + label[2] <= field[0] + field[2] - 28, \
        f"Libellé trop large, le chevron n'a plus sa place : {label} dans {field}"
    shot = Image.open(capture("codec")).convert("L")
    data = snapshot("share-options-codec", "share-options-codec-label")
    field = data["share-options-codec"]
    # Les marges de la carte, de part et d'autre du champ, restent unies :
    # aucun glyphe du libellé n'y est peint. C'est exactement là que le
    # débordement d'origine se voyait.
    top, bottom = round(field[1] + 3), round(field[1] + field[3] - 3)
    for x0, x1, side in ((field[0] - 9, field[0] - 2, "gauche"),
                         (field[0] + field[2] + 2, field[0] + field[2] + 9, "droite")):
        histogram = shot.crop((round(x0), top, round(x1), bottom)).histogram()
        used = [level for level, count in enumerate(histogram) if count]
        assert used and used[-1] - used[0] <= 8, (
            f"Le libellé du codec déborde à {side} du champ "
            f"({used[-1] - used[0]} niveaux d'écart)")
    capture("auto")

    # ── Qualité automatique -> personnalisée : les plafonds se déplient ────
    f.click("setting-share-auto-quality")
    f.wait(lambda: prefs()["share_quality_mode"] == "custom",
           "Le passage en qualité personnalisée n'est pas mémorisé")
    f.wait(lambda: share()["advanced"], "« Réglages avancés » ne se déplie pas en personnalisé")
    data = snapshot("share-options-dialog", *ADVANCED_KEYS)
    for key in ADVANCED_KEYS:
        assert contains(data["share-options-dialog"], data[key]), f"{key} hors de la fenêtre"
    f.click("share-options-resolution-720")
    f.wait(lambda: prefs()["share_resolution"] == 720, "Résolution 720p non mémorisée")
    f.click("share-options-framerate-30")
    f.wait(lambda: prefs()["share_framerate"] == 30, "Cadence 30 i/s non mémorisée")
    f.click("share-options-codec")
    # La liste s'ouvre à la frame suivante : la capture montre les cinq
    # libellés entiers (le champ, lui, n'en montre qu'un, ellipsé).
    time.sleep(.5)
    capture("codec-menu")
    for _ in range(3):
        f.key("Down")
    f.key("Return")
    f.wait(lambda: prefs()["share_codec"] == "h264", "Codec H.264 non mémorisé")
    time.sleep(.2)
    capture("advanced")

    # ── Fenêtre basse : la molette défile le corps, le pied ne bouge pas ───
    geometry = f.xdo("getwindowgeometry", "--shell", window)
    sizes = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
    restore = (int(sizes["WIDTH"]), int(sizes["HEIGHT"]))

    def stable(*names, timeout=8.0):
        """Deux lectures identiques : une frame de défilement bouge encore."""
        previous = None
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                data = layout()
            except (FileNotFoundError, json.JSONDecodeError):
                data = None
            if data is not None and all(name in data for name in names):
                current = {name: data[name] for name in names}
                if current == previous:
                    return data
                previous = current
            time.sleep(.05)
        raise AssertionError(f"Géométrie instable : {list(names)}")

    f.xdo("windowsize", "--sync", window, 760, 460)
    time.sleep(.5)
    before = stable("share-options-dialog", "share-options-title",
                    "share-options-cancel", "share-options-confirm",
                    "share-options-hint")
    dialog = before["share-options-dialog"]
    assert contains((0, 0, 760, 460), dialog), f"Fenêtre d'options rognée à 760x460 : {dialog}"
    assert contains(dialog, before["share-options-title"]), "Titre hors de la fenêtre basse"
    for key in ("share-options-cancel", "share-options-confirm"):
        assert contains(dialog, before[key]), f"{key} hors de la fenêtre basse"
        assert contains((0, 0, 760, 460), before[key]), f"{key} hors écran à 760x460"
    point_x = dialog[0] + dialog[2] / 2
    point_y = (before["share-options-title"][1] + before["share-options-cancel"][1]) / 2
    f.point(point_x, point_y)
    for _ in range(30):
        f.xdo("click", 5)
        time.sleep(.06)
    after = stable("share-options-dialog", "share-options-title",
                   "share-options-cancel", "share-options-confirm",
                   "share-options-hint")
    assert after["share-options-title"][1] <= before["share-options-title"][1] - 40, (
        "La molette ne défile pas le corps : titre "
        f"{before['share-options-title']} -> {after['share-options-title']}")
    assert contains(after["share-options-dialog"], after["share-options-hint"]), (
        f"Dernière ligne non atteinte : {after['share-options-hint']} "
        f"dans {after['share-options-dialog']}")
    for key in ("share-options-cancel", "share-options-confirm"):
        assert after[key] == before[key], (
            f"Le pied a bougé avec le défilement : {key} {before[key]} -> {after[key]}")
        assert contains(after["share-options-dialog"], after[key]), f"{key} sorti de la fenêtre"
        assert contains((0, 0, 760, 460), after[key]), f"{key} sorti de l'écran"
    capture("low-scroll")
    (destination / "share-options-low-scroll.json").write_text(json.dumps({
        "window": [760, 460],
        "title_y": [before["share-options-title"][1], after["share-options-title"][1]],
        "hint": after["share-options-hint"],
        "cancel": after["share-options-cancel"],
        "confirm": after["share-options-confirm"],
        "dialog": after["share-options-dialog"],
    }, indent=2) + "\n")
    print(f"molette 760x460 : titre y {before['share-options-title'][1]:.0f} -> "
          f"{after['share-options-title'][1]:.0f}, indice {after['share-options-hint']}, "
          f"pied {after['share-options-cancel']} dans {after['share-options-dialog']}",
          flush=True)
    # Retour en haut : les étapes suivantes retrouvent la fenêtre d'origine.
    for _ in range(30):
        f.xdo("click", 4)
        time.sleep(.06)
    top = stable("share-options-title")
    assert abs(top["share-options-title"][1] - before["share-options-title"][1]) <= 2, (
        f"Le corps ne revient pas en haut : {top['share-options-title']}")
    f.xdo("windowsize", "--sync", window, *restore)
    time.sleep(.6)

    # ── Annuler ne démarre rien et ne revient sur rien (parité Tauri) ──────
    f.click("share-options-cancel")
    f.wait(lambda: not share()["open"], "Annuler ne ferme pas la fenêtre")
    assert_absent(("share-options-dialog",), "La fenêtre reste dessinée après Annuler")
    state = share()
    assert state["confirmed"] == 0 and not state["sharing"], "Annuler démarre le partage"
    # Tauri écrit chaque contrôle dans le store (setters Zustand persistés) :
    # Annuler ne les annule pas. On reproduit ce comportement.
    assert prefs()["share_quality_mode"] == "custom", "Annuler défait la qualité choisie"
    assert prefs()["share_resolution"] == 720, "Annuler défait la résolution choisie"
    assert prefs()["share_codec"] == "h264", "Annuler défait le codec choisi"

    # ── Démarrer : le partage part, badge « Sans son » si le son échoue ────
    f.click("share-screen")
    f.wait(lambda: share()["open"] and not share()["editing"],
           "La fenêtre ne se rouvre pas par le bouton partage")
    f.wait(lambda: "setting-share-audio" in layout(), "Réglage du son absent")
    f.click("setting-share-audio")
    f.wait(lambda: prefs()["share_system_audio"] is False, "Le son du partage ne se coupe pas")
    f.click("share-options-confirm")
    f.wait(lambda: share()["confirmed"] == 1, "« Démarrer » n'est pas compté")
    f.wait(lambda: share()["sharing"], "Démarrer ne lance pas le partage")
    f.wait(lambda: "share-audio-warning" in layout(),
           "Badge « Sans son » absent alors que la piste audio a échoué")
    f.wait(lambda: "share-options-gear" in layout(), "⚙ d'édition absent pendant le partage")
    data = snapshot("header", "share-audio-warning", "share-options-gear")
    assert contains(data["header"], data["share-audio-warning"]), "Badge hors de l'en-tête"
    assert contains(data["header"], data["share-options-gear"]), "⚙ hors de l'en-tête"
    capture("badge")

    # ── ⚙ : la fenêtre se rouvre en édition, avec « Appliquer » ────────────
    f.click("share-options-gear")
    f.wait(lambda: share()["open"] and share()["editing"],
           "⚙ n'ouvre pas la fenêtre en mode Appliquer")
    assert share()["applied"] == 0, "Appliquer compté sans clic"
    f.wait(lambda: "share-options-confirm" in layout(), "Bouton Appliquer absent")
    data = snapshot("share-options-dialog", "share-options-confirm")
    assert contains(data["share-options-dialog"], data["share-options-confirm"]), \
        "Bouton Appliquer hors de la fenêtre"
    capture("editing")

    # ── Appliquer : le son revient sans relancer le partage ────────────────
    f.click("setting-share-audio")
    f.wait(lambda: prefs()["share_system_audio"] is True, "Le son du partage ne revient pas")
    f.click("share-options-confirm")
    f.wait(lambda: share()["applied"] == 1, "« Appliquer » n'est pas compté")
    f.wait(lambda: not share()["audio_missing"], "Le badge « Sans son » ne se retire pas")
    assert share()["sharing"], "Appliquer arrête le partage"
    assert_absent(("share-audio-warning",), "Le badge « Sans son » reste après le retour du son")
    assert share()["confirmed"] == 1, "Appliquer a relancé un démarrage"

    # ── Menu ⋯ : entrée « Options de partage d'écran » pendant le partage ──
    f.click("room-settings")
    time.sleep(.2)
    f.key("Down")
    f.key("Return")
    f.wait(lambda: share()["open"] and share()["editing"],
           "L'entrée du menu ⋯ n'ouvre pas la fenêtre d'options")
    # Échap ferme la fenêtre sans rien appliquer.
    f.key("Escape")
    f.wait(lambda: not share()["open"], "Échap ne ferme pas la fenêtre d'options")
    assert share()["applied"] == 1, "Échap a appliqué les réglages"
    assert share()["sharing"], "Échap a arrêté le partage"

    assert "could not find asset" not in log.read_text(), "Icône absente de la fenêtre d'options"
    print("OK fenêtre d'options de partage : ouverture sans démarrer, repli avancé, "
          "mode personnalisé, Annuler sans démarrage, Démarrer, badge « Sans son », "
          "⚙ + Appliquer sans relance, menu ⋯, Échap ; FR/EN", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py")
    for scenario in SCENARIOS:
        destination = ROOT / "sion-gpui/artifacts/share-options-nov14" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
            exercise=exercise)
