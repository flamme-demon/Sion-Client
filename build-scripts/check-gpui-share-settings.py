#!/usr/bin/env python3
"""Contrôle les réglages de partage d'écran dans Paramètres → Partage d'écran
(et les aperçus de liens dans Paramètres → Liens et GIF).

Reproduit l'ordre, les libellés partagés et la visibilité conditionnelle du
modal Tauri (`ScreenShareOptionsModal.tsx`) : qualité automatique, codec,
résolution/cadence seulement en mode personnalisé, son du partage, curseurs
des spectateurs. Deux scénarios, FR et EN, capturent la carte.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-settings", "parity-settings-en")
SHARE_KEYS = (
    "setting-share-auto-quality",
    "settings-share-codec",
    "settings-share-codec-label",
)
DURING_KEYS = ("setting-share-audio", "setting-share-cursor-overlay")
DOCK_KEYS = ("share-dock-inline", "share-dock-floating",
             "share-height-minus", "share-height-plus")
ADVANCED_KEYS = ("share-resolution-720", "share-resolution-1080",
                 "share-resolution-1440", "share-framerate-5",
                 "share-framerate-15", "share-framerate-30", "share-framerate-60")


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def prefs():
        return f.load("preferences.json")

    def contains(outer, inner):
        return (outer[0] - 1 <= inner[0] and outer[1] - 1 <= inner[1]
                and inner[0] + inner[2] <= outer[0] + outer[2] + 1
                and inner[1] + inner[3] <= outer[1] + outer[3] + 1)

    def snapshot(*names, timeout=8.0):
        """Lit une image cohérente de la trace avec toutes les clés demandées.

        `preview-layout.json` est réécrit plusieurs fois par image : la purge
        des clés volatiles passe d'abord, puis `record_bounds` les réinscrit au
        fil de la peinture. Une lecture peut donc tomber entre les deux et
        paraître incomplète (constaté : 2 lectures sur 50 sans la carte) : on
        relit jusqu'à obtenir un instant où toutes les clés sont là.
        """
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
        """Absence prouvée sur plusieurs lectures : même raison de bruit."""
        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            present = [name for name in names if name in layout()]
            if present:
                raise AssertionError(f"{message} : {present}")
            time.sleep(.05)

    def show(name):
        for _ in range(60):
            data = snapshot(name, "settings-scroll-area")
            b, p = data[name], data["settings-scroll-area"]
            if b[1] >= p[1] + 4 and b[1] + b[3] <= p[1] + p[3] - 4:
                # La trace est publiée à la peinture : après le dernier cran de
                # molette, il faut une image de plus pour que le rect se pose,
                # sinon le clic part à côté (mesuré : 63 px trop bas).
                time.sleep(.25)
                if snapshot(name, "settings-scroll-area")[name] == b:
                    return b
                continue
            f.point(p[0] + p[2] / 2, p[1] + p[3] - 40)
            f.xdo("click", 5 if b[1] > p[1] + 4 else 4)
            time.sleep(.08)
        raise AssertionError(f"Contrôle hors du défilement : {name} {layout().get(name)}")

    def click(name):
        show(name)
        f.click(name)

    def choose(name, steps, expected=None):
        # Même précaution que le check des paramètres : un clic synthétique
        # peut partir avant l'image d'ouverture du menu, trois essais bornés.
        for attempt in range(3):
            click(name)
            time.sleep(.6)
            # Le menu de GPUI Kit peut s'ouvrir sous le pointeur (recalé dans
            # la fenêtre) : son survol déplacerait la sélection clavier.
            panel = f.bounds("settings-panel")
            f.point(panel[0] + panel[2] / 2, panel[1] + 60)
            for _ in range(steps):
                f.key("Down")
                time.sleep(.08)
            f.key("Return")
            if expected is None:
                time.sleep(.3)
                return
            deadline = time.monotonic() + 2.5
            while time.monotonic() < deadline:
                try:
                    if expected():
                        time.sleep(.15)
                        return
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    pass
                time.sleep(.05)
        raise AssertionError(f"Choix non mémorisé après 3 essais : {name}")

    def ensure(name, predicate, message):
        for _ in range(3):
            click(name)
            deadline = time.monotonic() + 2.5
            while time.monotonic() < deadline:
                try:
                    if predicate():
                        time.sleep(.12)
                        return
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    pass
                time.sleep(.05)
        raise AssertionError(message)

    def capture(name):
        time.sleep(.2)
        path = destination / f"share-settings-{name}.png"
        subprocess.run(["import", "-window", window, str(path)], check=True, timeout=10)
        return path

    def top():
        p = f.bounds("settings-scroll-area")
        f.point(p[0] + p[2] / 2, p[1] + p[3] / 2)
        f.xdo("click", "--repeat", 30, "--delay", 8, 4)
        time.sleep(.2)

    def go(section):
        for _ in range(3):
            f.click("settings-nav-" + section)
            try:
                f.wait(lambda: (f.status()["settings"] or {}).get("section") == section, "")
                time.sleep(.3)
                top()
                return
            except AssertionError:
                pass
        raise AssertionError(f"Rubrique non ouverte : {section}")

    f.xdo("windowactivate", "--sync", window)
    go("links")
    # Aperçus de liens : mêmes contrôles et mêmes défauts en FR et EN.
    assert prefs()["link_previews"] is True, "Aperçus désactivés par défaut"
    assert prefs()["preview_source"] == "server_then_client", "Source d'aperçu par défaut inattendue"
    assert prefs()["previews_in_encrypted_rooms"] is False, "Aperçus chiffrés actifs par défaut"
    show("setting-link-previews")
    show("settings-link-previews-source")
    show("setting-link-previews-encrypted")
    capture("link-previews")
    go("share")
    show("share-settings-card")
    data = snapshot("share-settings-card", *SHARE_KEYS)
    card = data["share-settings-card"]
    for key in SHARE_KEYS:
        assert contains(card, data[key]), f"{key} hors de la carte Partage d'écran"
    show("share-during-card")
    during = snapshot("share-during-card", *DURING_KEYS)
    for key in DURING_KEYS:
        assert contains(during["share-during-card"], during[key]), f"{key} hors du groupe « Pendant le partage »"
    # Le libellé du codec est coupé par une ellipse à l'intérieur du champ, et
    # aligné à gauche : la boîte du texte n'occupe pas toute la largeur.
    field, label = data["settings-share-codec"], data["settings-share-codec-label"]
    assert contains(field, label), "Libellé du codec hors de son champ"
    assert label[0] <= field[0] + 14, f"Libellé du codec non aligné à gauche : {label} vs {field}"
    assert label[2] <= field[2] - 20, f"Libellé du codec non tronqué : {label} dans {field}"
    assert_absent(ADVANCED_KEYS, "Plafonds visibles en qualité automatique")
    assert prefs()["share_quality_mode"] == "auto", "Qualité de partage non automatique"
    assert prefs()["share_codec"] == "auto", "Codec de partage non automatique"
    assert prefs()["share_resolution"] == 1080, "Résolution par défaut inattendue"
    assert prefs()["share_framerate"] == 15, "Cadence par défaut inattendue"
    assert prefs()["share_system_audio"] is True, "Son du partage coupé par défaut"
    assert prefs()["share_cursor_overlay"] is False, "Overlay des curseurs actif par défaut"
    show("share-settings-card")
    capture("auto")

    ensure("setting-share-auto-quality",
           lambda: prefs()["share_quality_mode"] == "custom",
           "Qualité personnalisée non mémorisée")
    data = snapshot("share-settings-card", *ADVANCED_KEYS)
    card = data["share-settings-card"]
    for key in ADVANCED_KEYS:
        assert contains(card, data[key]), f"{key} hors de la carte en personnalisé"
    ensure("share-resolution-720", lambda: prefs()["share_resolution"] == 720,
           "Résolution 720p non mémorisée")
    ensure("share-framerate-30", lambda: prefs()["share_framerate"] == 30,
           "Cadence 30 i/s non mémorisée")
    choose("settings-share-codec",3,lambda:prefs()["share_codec"]=="h264")
    f.wait(lambda: prefs()["share_codec"] == "h264", "Codec H.264 non mémorisé")
    ensure("setting-share-audio", lambda: prefs()["share_system_audio"] is False,
           "Son du partage non coupé")
    ensure("setting-share-cursor-overlay", lambda: prefs()["share_cursor_overlay"] is True,
           "Curseurs des spectateurs non activés")
    capture("custom")

    ensure("setting-share-auto-quality", lambda: prefs()["share_quality_mode"] == "auto",
           "Retour en automatique impossible")
    assert_absent(ADVANCED_KEYS, "Les plafonds restent affichés en automatique", duration=3)

    # Mode d'affichage et hauteur du partage (ex-page Disposition) : la
    # rubrique « Partage d'écran » les porte.
    show("share-dock-floating")
    ensure("share-dock-floating", lambda: prefs()["layout"]["share_floating"] is True,
           "Carte flottante non choisie")
    ensure("share-dock-inline", lambda: prefs()["layout"]["share_floating"] is False,
           "Retour en ligne absent")
    height = prefs()["layout"]["share_height_vh"]
    ensure("share-height-plus", lambda: prefs()["layout"]["share_height_vh"] == height + 5,
           "Hauteur du partage non modifiée")
    assert "share-dock-floating" in layout() and "share-dock-inline" in layout(), \
        "Contrôles du mode de partage absents de la rubrique"
    # Les deux segments tiennent dans le groupe sans se chevaucher, et rien ne
    # dépasse de la colonne de contenu. Le groupe est amené entièrement dans
    # le viewport avant de comparer.
    show("share-dock-card")
    data = snapshot("share-dock-card", "settings-content", *DOCK_KEYS)
    dock, panel = data["share-dock-card"], data["settings-content"]
    assert contains(panel, dock), f"Carte Affichage du partage hors de la colonne : {dock}"
    for key in DOCK_KEYS:
        assert contains(dock, data[key]), f"{key} hors de la carte Affichage du partage : {data[key]} vs {dock}"
    inline, floating = data["share-dock-inline"], data["share-dock-floating"]
    assert (inline[1] + inline[3] <= floating[1] or floating[1] + floating[3] <= inline[1]
            or inline[0] + inline[2] <= floating[0] or floating[0] + floating[2] <= inline[0]), \
        f"Les options du partage se chevauchent : {inline} / {floating}"
    capture("dock")
    top()
    capture("auto-retour")
    assert "could not find asset" not in log.read_text(), "Icône absente des réglages de partage"
    print("OK réglages de partage : défauts, mode personnalisé, plafonds conditionnels, "
          "codec, son et overlay, mode/hauteur du partage, captures FR/EN", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py")
    for scenario in SCENARIOS:
        destination = ROOT / "sion-gpui/artifacts/share-settings-nov14" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
            exercise=exercise)
