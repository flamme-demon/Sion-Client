#!/usr/bin/env python3
"""Module headers: full title, counter on the right, whole commands.

Two scenarios (FR and EN): soundboard + meme board stacked in a side column at
its minimum width (300 px), with large counters (225 sounds, 153 memes). The
title keeps its natural width (no ellipsis); the counter goes to the right of
the voice subtitle line; the layout menu and the close button stay whole and
inside the header, without overlapping.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-boards-stack", "parity-boards-stack-en")
PANELS = ("soundboard", "memeboard")
KEYS = ("panel-title-", "panel-count-", "panel-menu-", "panel-close-", "panel-natural-")


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    english = log.stem.endswith("-en")

    def snapshot():
        # The trace is rewritten several times per frame (purge of the volatile
        # keys, then each `record_bounds`): require all the rectangles in the
        # same reading before measuring.
        wanted = [f"panel-header-{panel}" for panel in PANELS]
        wanted += [f"{prefix}{panel}" for prefix in KEYS for panel in PANELS]
        wanted += [f"panel-subtitle-{panel}" for panel in PANELS]
        wanted += [f"panel-voice-{panel}" for panel in PANELS]
        wanted += list(PANELS)
        wanted += ["zone-right"]
        geometry = {}
        def complete():
            nonlocal geometry
            geometry = f.load("preview-layout.json")
            return all(name in geometry for name in wanted)
        f.wait(complete, "Rectangles d'en-tête absents : " + repr(sorted(set(wanted) - set(geometry))))
        return {name: geometry[name] for name in wanted}

    def contains(outer, inner, tolerance=1.0):
        return (outer[0] - tolerance <= inner[0]
                and outer[1] - tolerance <= inner[1]
                and inner[0] + inner[2] <= outer[0] + outer[2] + tolerance
                and inner[1] + inner[3] <= outer[1] + outer[3] + tolerance)

    measured = snapshot()
    zone = measured["zone-right"]
    assert 295. <= zone[2] <= 305., f"La colonne latérale n'est pas étroite : {zone}"

    # A zone column scrolls without a bar, and its maximum must not follow each
    # wheel notch when the content fits.
    def wheel_zone(clicks=5):
        # Rectangle read in the complete snapshot: a lone reading of the trace
        # may fall in the middle of a frame (file rewritten key by key).
        header = measured["panel-header-soundboard"]
        f.point(header[0] + header[2] / 2, header[1] + header[3] / 2)
        f.xdo("click", "--repeat", str(clicks), "--delay", "60", "5")
        time.sleep(.2)

    boards_before = {panel: measured[panel] for panel in PANELS}
    for _ in range(20):
        wheel_zone()
    time.sleep(.3)
    # Absence of a bar: the trace is rewritten key by key at each frame, so an
    # absence only counts over several consecutive readings.
    for _ in range(5):
        data = f.load("preview-layout.json")
        assert all(key in data for key in ("zone-right", "soundboard", "memeboard")), (
            "Tracé incomplet pendant le contrôle")
        assert "scroll-thumb-zone-cards-right" not in data, (
            "Barre de défilement peinte sur la colonne de zone")
        assert not any(key.startswith("scrollbar-zone-cards") for key in data), (
            "Élément de barre posé dans la colonne de zone")
        assert "scroll-total-zone-cards-right" not in data, (
            "La colonne est traitée comme une zone défilante à barre")
        for panel in PANELS:
            assert data[panel] == boards_before[panel], (
                f"La colonne a défilé alors que les deux modules tiennent : {panel} "
                f"{boards_before[panel]} -> {data[panel]}")
        time.sleep(.05)

    report = {"scenario": log.stem, "language": "en" if english else "fr", "zone": zone, "panels": {}}
    for panel in PANELS:
        header = measured[f"panel-header-{panel}"]
        title = measured[f"panel-title-{panel}"]
        natural = measured[f"panel-natural-{panel}"]
        count = measured[f"panel-count-{panel}"]
        subtitle = measured[f"panel-subtitle-{panel}"]
        voice = measured[f"panel-voice-{panel}"]
        menu = measured[f"panel-menu-{panel}"]
        close = measured[f"panel-close-{panel}"]
        card = f.bounds(panel)
        assert card[2] <= zone[2] + 1., f"Carte hors de la colonne : {card} / {zone}"
        assert card[2] >= 280., f"Carte écrasée : {card}"
        assert contains(header, title) and contains(header, menu) and contains(header, close), (
            panel, header, title, menu, close)
        # The title is complete: the visible rectangle is not narrower than the
        # natural measure of the same text. An ellipsis would shrink it.
        assert abs(title[2] - natural[2]) <= 1., (
            f"Titre ellipsé ({panel}) : visible {title[2]} px, naturel {natural[2]} px")
        # The counter is on the right of the subtitle line, not in the header.
        assert not contains(header, count), f"Le compteur est resté dans l'en-tête : {panel} {count}"
        assert contains(subtitle, count) and contains(subtitle, voice), (
            panel, subtitle, count, voice)
        assert voice[0] + voice[2] <= count[0] + .5, (
            f"Le sous-titre recouvre la pastille : {panel} {voice} {count}")
        assert count[0] + count[2] <= subtitle[0] + subtitle[2] + .5, (
            f"La pastille sort de sa ligne : {panel} {count} {subtitle}")
        assert subtitle[1] <= count[1] + .5 and count[1] + count[3] <= subtitle[1] + subtitle[3] + .5, (
            f"La pastille n'est pas sur la ligne du sous-titre : {panel} {count} {subtitle}")
        # The order stays title, menu, close button, without overlapping.
        assert title[0] + title[2] <= menu[0] + .5, f"Le titre recouvre le menu : {panel} {title} {menu}"
        assert menu[0] + menu[2] <= close[0] + .5, f"Le menu recouvre la croix : {panel} {menu} {close}"
        assert title[2] > 0. and count[2] > 0., f"Titre ou pastille vide : {panel} {title} {count}"
        # Neither command is compressed: 90 px for the layout, 26 px for the
        # close button (sizes asked by the code).
        assert abs(menu[2] - 90.) <= 2., f"Menu de disposition comprimé : {menu}"
        assert abs(close[2] - 26.) <= 2. and abs(close[3] - 26.) <= 2., f"Croix comprimée : {close}"
        assert count[2] >= 30., f"Pastille comprimée : {count}"
        report["panels"][panel] = {
            "header": header, "title": title, "natural": natural, "count": count,
            "subtitle": subtitle, "voice": voice, "menu": menu, "close": close,
            "card": card, "title_shortfall": natural[2] - title[2],
        }

    f.capture("boards-stack-en" if english else "boards-stack")
    # The capture and the measure must describe the same moment.
    after = snapshot()
    for panel in PANELS:
        assert after[f"panel-title-{panel}"] == measured[f"panel-title-{panel}"], \
            f"Géométrie instable pour {panel}"
    (destination / ("report-en.json" if english else "report.json")).write_text(
        json.dumps(report, indent=2) + "\n")
    print("OK en-têtes " + ("EN" if english else "FR")
          + " : titre entier, pastille à droite du sous-titre, menu et croix entiers en 300 px",
          flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    destination = ROOT / "sion-gpui/artifacts/panels"
    destination.mkdir(parents=True, exist_ok=True)
    for name in ("report.json", "report-en.json"):
        (destination / name).unlink(missing_ok=True)
    for scenario in SCENARIOS:
        feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
