#!/usr/bin/env python3
"""Anneau jaune et pastille emoji des sons Soundboard/Memeboard (parité Tauri).

Scénarios `parity-voice-badges*` sur fixtures, sans réseau ni audio réel :

- `parity-voice-badges` : deux sons en cours (Camille 🎉 sur une identité
  suffixée d'un appareil, Alex 🎬), Camille parle — le jaune doit primer sur le
  vert — et Lou, micro coupé, garde son badge micro ;
- `parity-voice-badges-clear` : aucun son, Camille parle — anneau vert retrouvé ;
- `parity-voice-badges-rail` : mêmes badges dans le rail compact (12 px) puis
  carte de survol (36 px).

Le canal `preview-voice-command.json` éteint puis rallume les badges pour
prouver la disparition et le retour de l'anneau vert sur la même fenêtre. Le
cycle d'expiration lui-même est couvert par les tests purs de `voice.rs`.
"""
import importlib.util
import json
import os
import sys
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
ui = feedback.ui

ROOM = "!preview-3:sion.test"
CAMILLE = "@camille:sion.test"
ALEX = "@alex:sion.test"
LOU = "@lou:sion.test"
# En appel connecté, les probes suivent l'identité LiveKit exacte de la ligne
# (une par appareil) : Camille est jointe depuis son portable.
CAMILLE_ID = "@camille:sion.test:PORTABLE"

# `--color-yellow` (#e2c76a) / `--color-green` (#7ddc87) du thème sombre Sion.


def is_yellow(pixel):
    """Jaune du thème, y compris ses bords antialiasés sur fond sombre.
    Un rose/rouge de badge micro ne doit jamais passer pour du jaune."""
    red, green, blue = pixel
    return red >= 140 and green >= 120 and blue <= 140 and green >= blue + 40 and red >= blue + 40


def is_green(pixel):
    red, green, blue = pixel
    return green >= 150 and green >= red + 25 and green >= blue + 25


def count_color(image, rect, match):
    x, y, width, height = (round(value) for value in rect)
    total = 0
    for px in range(max(0, x), min(image.width, x + max(1, width))):
        for py in range(max(0, y), min(image.height, y + max(1, height))):
            if match(image.getpixel((px, py))[:3]):
                total += 1
    return total


def ring_bands(rect):
    """Quatre bandes de 2 px juste à l'extérieur de l'avatar (l'anneau)."""
    x, y, width, height = rect
    return [
        (x - 2, y + height / 2 - 1, 2, 3),
        (x + width, y + height / 2 - 1, 2, 3),
        (x + width / 2 - 1, y - 2, 3, 2),
        (x + width / 2 - 1, y + height, 3, 2),
    ]


def ring_colors(path, rect):
    with Image.open(path) as frame:
        image = frame.convert("RGB")
    return (
        sum(count_color(image, band, is_yellow) for band in ring_bands(rect)),
        sum(count_color(image, band, is_green) for band in ring_bands(rect)),
    )


def badge_yellow(path, rect):
    with Image.open(path) as frame:
        return count_color(frame.convert("RGB"), rect, is_yellow)


def path_color(path, rect, match):
    with Image.open(path) as frame:
        return count_color(frame.convert("RGB"), rect, match)


def is_red(pixel):
    """Rouge du glyphe micro/casque (badge d'erreur), jamais un jaune de son."""
    red, green, blue = pixel
    return red >= 100 and red >= green + 40 and red >= blue + 40


def luminance(pixel):
    red, green, blue = pixel
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue


def crop_pixels(path, rect):
    with Image.open(path) as frame:
        image = frame.convert("RGB")
        x, y, width, height = (round(value) for value in rect)
        left, top = max(0, x), max(0, y)
        right = min(image.width, x + max(1, width))
        bottom = min(image.height, y + max(1, height))
        return [
            image.getpixel((px, py))[:3]
            for px in range(left, right)
            for py in range(top, bottom)
        ]


def transmittance(before, after, rect):
    """Rapport médian après/avant du voile, sur les pixels non noirs."""
    values = []
    for old, new in zip(crop_pixels(before, rect), crop_pixels(after, rect)):
        value = luminance(old)
        if value >= 30:
            values.append(luminance(new) / value)
    values.sort()
    return values[len(values) // 2] if values else None


def inside(inner, outer, margin=0.0):
    return (
        inner[0] >= outer[0] - margin
        and inner[1] >= outer[1] - margin
        and inner[0] + inner[2] <= outer[0] + outer[2] + margin
        and inner[1] + inner[3] <= outer[1] + outer[3] + margin
    )


def overlaps(a, b):
    return not (
        a[0] + a[2] <= b[0]
        or b[0] + b[2] <= a[0]
        or a[1] + a[3] <= b[1]
        or b[1] + b[3] <= a[1]
    )


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = log.stem

    def layout():
        try:
            return f.load("preview-layout.json")
        except (FileNotFoundError, ValueError):
            return {}

    def complete(*keys):
        captured = {}

        def ready():
            nonlocal captured
            captured = layout()
            return all(key in captured for key in keys)

        f.wait(ready, "Trace incomplète : " + ", ".join(keys))
        return captured

    def command(value):
        (f.profile / "preview-voice-command.json").write_text(json.dumps(value))

    def wait_ring(rect, wanted, message, name):
        deadline = time.monotonic() + 8

        def observed():
            path = f.capture(name)
            yellow, green = ring_colors(path, rect)
            return wanted(yellow, green)

        while time.monotonic() < deadline and process.poll() is None:
            if observed():
                return f.capture(name)
            time.sleep(0.15)
        raise AssertionError(message)

    portable = f"voice-badge-{CAMILLE_ID}"

    if scenario == "parity-voice-badges":
        geometry = complete(
            f"voice-avatar-{CAMILLE_ID}",
            f"voice-avatar-{ALEX}",
            f"voice-avatar-{LOU}",
            portable,
            f"voice-badge-{ALEX}",
            f"voice-badge-{LOU}",
            f"voice-row-{ROOM}-{CAMILLE_ID}",
            f"voice-row-{ROOM}-{ALEX}",
            f"voice-row-{ROOM}-{LOU}",
        )
        camille = geometry[f"voice-avatar-{CAMILLE_ID}"]
        badge = geometry[portable]
        # 24 px d'avatar → pastille de 14 px, débordante d'un quart en bas à
        # droite (UserAvatar.tsx:31-34, `sm`).
        assert 13.5 <= badge[2] <= 14.5 and 13.5 <= badge[3] <= 14.5, (
            f"pastille {badge} hors de la taille Tauri (14 px pour un avatar 24)")
        assert badge[0] >= camille[0] + camille[2] / 2 and badge[1] >= camille[1] + camille[3] / 2, (
            f"pastille {badge} pas dans le coin bas-droit de {camille}")
        assert badge[0] + badge[2] <= camille[0] + camille[2] + 5 and badge[1] + badge[3] <= camille[1] + camille[3] + 5, (
            f"pastille {badge} trop loin de l'avatar {camille}")
        for person in (CAMILLE_ID, ALEX):
            row = geometry[f"voice-row-{ROOM}-{person}"]
            subject = geometry[f"voice-badge-{person}"]
            assert inside(subject, row, margin=0.5), (
                f"la pastille {subject} sort de sa rangée {row}")
        rows = sorted(
            (geometry[f"voice-row-{ROOM}-{person}"], person)
            for person in (CAMILLE_ID, ALEX, LOU)
        )
        for index in range(len(rows) - 1):
            assert not overlaps(rows[index][0], rows[index + 1][0]), (
                f"les rangées vocales se recouvrent : {rows[index][1]} / {rows[index + 1][1]}")

        # Camille parle ET joue un son : le jaune prime, le vert disparaît.
        shot = wait_ring(
            camille,
            lambda yellow, green: yellow >= 4 and green < 3,
            "anneau jaune absent chez Camille (parle + son en cours)",
            "deployed-badges",
        )
        assert badge_yellow(shot, geometry[portable]) >= 4, (
            "la pastille de son n'a pas son contour jaune")
        assert badge_yellow(shot, geometry[f"voice-badge-{LOU}"]) < 2, (
            "une pastille de son est peinte sur Lou, qui n'en joue aucun")
        # La pastille de Camille ne recouvre pas la rangée suivante.
        assert geometry[portable][1] + geometry[portable][3] <= rows[1][0][1] + 0.5, (
            "la pastille recouvre la rangée voisine")
        print(f"OK {scenario} : anneau jaune {camille}, pastille {badge}, badge micro de Lou intact",
              flush=True)

        # Extinction : l'anneau vert revient et les pastilles disparaissent.
        command({"action": "clear"})
        wait_ring(
            camille,
            lambda yellow, green: green >= 4 and yellow < 3,
            "l'anneau vert ne revient pas après extinction des badges",
            "deployed-badges-clear",
        )
        cleared = f.capture("deployed-badges-clear")
        assert badge_yellow(cleared, geometry[portable]) < 2, (
            "la pastille de Camille reste peinte après extinction")
        assert badge_yellow(cleared, geometry[f"voice-badge-{ALEX}"]) < 2, (
            "la pastille d'Alex reste peinte après extinction")
        # Retour d'un son : la pastille et l'anneau jaune reviennent.
        command({"action": "arm", "identity": "@alex:sion.test", "emoji": "🎬", "seconds": 120})
        wait_ring(
            geometry[f"voice-avatar-{ALEX}"],
            lambda yellow, green: yellow >= 4,
            "l'anneau jaune ne revient pas après un nouveau son",
            "deployed-badges-return",
        )
        returned = f.capture("deployed-badges-return")
        assert badge_yellow(returned, geometry[f"voice-badge-{ALEX}"]) >= 4, (
            "la pastille d'Alex ne revient pas avec son badge")
        print(f"OK {scenario} : extinction des badges, anneau vert de Camille, retour du 🎬 d'Alex",
              flush=True)
        return

    if scenario == "parity-voice-badges-clear":
        geometry = complete(
            f"voice-avatar-{CAMILLE_ID}",
            f"voice-avatar-{ALEX}",
            portable,
            f"voice-badge-{ALEX}",
        )
        camille = geometry[f"voice-avatar-{CAMILLE_ID}"]
        shot = wait_ring(
            camille,
            lambda yellow, green: green >= 4 and yellow < 3,
            "anneau vert absent chez Camille sans badge de son",
            "deployed-clear",
        )
        assert badge_yellow(shot, geometry[portable]) < 2, "pastille de son peinte sans son"
        assert badge_yellow(shot, geometry[f"voice-badge-{ALEX}"]) < 2, "pastille d'Alex peinte sans son"
        print(f"OK {scenario} : aucun badge, anneau vert de Camille {camille}", flush=True)
        return

    if scenario == "parity-voice-badges-rail":
        geometry = complete(
            f"voice-avatar-{CAMILLE_ID}",
            f"voice-avatar-{ALEX}",
            portable,
            f"voice-badge-{LOU}",
            f"voice-badge-{ALEX}",
            f"compact-people-{ROOM}",
            f"compact-room-{ROOM}",
        )
        badge = geometry[portable]
        # Rail compact : avatar 20 px → pastille 12 px (`ChannelItem.tsx:397-410`).
        assert 11.5 <= badge[2] <= 12.5 and 11.5 <= badge[3] <= 12.5, (
            f"pastille de rail {badge} hors de la taille Tauri (12 px)")
        button = geometry[f"compact-room-{ROOM}"]
        assert inside(badge, button, margin=0.5), (
            f"la pastille {badge} sort du bouton de salon {button}")
        rooms = sorted(
            (rect[1], key)
            for key, rect in geometry.items()
            if key.startswith("compact-room-")
        )
        below = [top for top, _ in rooms if top > button[1] + 1]
        if below:
            assert badge[1] + badge[3] <= below[0] + 0.5, (
                "la pastille du rail recouvre le salon suivant")
        shot = f.capture("rail-badges")
        assert badge_yellow(shot, badge) >= 4, "contour jaune absent de la pastille du rail"
        yellow, green = ring_colors(shot, geometry[f"voice-avatar-{CAMILLE_ID}"])
        assert yellow >= 4 and green < 3, (
            f"anneau du rail : jaune {yellow}, vert {green} (le jaune doit primer)")
        # La couche de badges est peinte après les avatars de la pile : la
        # pastille de Camille doit donc couvrir le coin de l'avatar d'Alex.
        alex = geometry[f"voice-avatar-{ALEX}"]
        overlap = (
            max(badge[0], alex[0]),
            max(badge[1], alex[1]),
            min(badge[0] + badge[2], alex[0] + alex[2]) - max(badge[0], alex[0]),
            min(badge[1] + badge[3], alex[1] + alex[3]) - max(badge[1], alex[1]),
        )
        assert overlap[2] > 1 and overlap[3] > 1, (
            f"la pastille {badge} ne chevauche pas l'avatar voisin {alex}")
        assert path_color(shot, overlap, is_yellow) >= 2, (
            "l'avatar voisin recouvre la pastille de Camille")

        # Carte de survol : le même avatar en 36 px (pastille 22 px).
        row = geometry[f"compact-room-{ROOM}"]
        f.point(row[0] + row[2] / 2, row[1] + row[3] / 2)
        card = complete(
            "voice-hover-card",
            f"hover-person-{CAMILLE_ID}",
            f"hover-badge-{CAMILLE_ID}",
        )["voice-hover-card"]
        hover_portable = f"hover-badge-{CAMILLE_ID}"

        def hover_badge():
            layout_now = f.load("preview-layout.json")
            return layout_now.get(hover_portable), layout_now

        subject = None
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline and process.poll() is None:
            badge_now, layout_now = hover_badge()
            if badge_now and "voice-hover-card" in layout_now and inside(badge_now, layout_now["voice-hover-card"]):
                subject = badge_now
                break
            time.sleep(0.05)
        assert subject is not None, "la pastille ne suit pas dans la carte de survol"
        assert 21.5 <= subject[2] <= 22.5, f"pastille de survol {subject} hors de 22 px"
        hovered = f.capture("rail-hover-badges")
        assert badge_yellow(hovered, subject) >= 4, "contour jaune absent dans la carte de survol"

        # Voile racine au-dessus du rail : les pastilles peintes dans l'arbre
        # ne doivent plus percer la visionneuse (0xe0, ~88 % de noir).
        chat = f.bounds("chat")
        f.point(chat[0] + chat[2] / 2, chat[1] + chat[3] / 2)
        f.wait(lambda: f.status().get("hover") is None, "la carte de survol reste ouverte")
        command({"action": "viewer"})
        covered = complete(
            "viewer-backdrop",
            "viewer-frame",
            portable,
            f"voice-badge-{LOU}",
            f"voice-avatar-{ALEX}",
        )
        backdrop = covered["viewer-backdrop"]
        assert abs(backdrop[0]) < 1 and abs(backdrop[1]) < 1, (
            f"le voile ne couvre pas la fenêtre : {backdrop}")
        assert inside(badge, backdrop, margin=1), (
            f"la pastille {badge} sort du voile {backdrop}")
        assert all(abs(a - b) <= 1 for a, b in zip(badge, covered[portable])), (
            "le voile déplace la pastille du rail", badge, covered[portable])
        covered_shot = f.capture("rail-badges-covered")
        lou_badge = covered[f"voice-badge-{LOU}"]
        red_before = path_color(shot, lou_badge, is_red)
        red_after = path_color(covered_shot, lou_badge, is_red)
        assert red_before >= 3, (
            f"le glyphe micro coupé de Lou n'est pas peint avant le voile : {red_before}")
        assert red_after == 0, (
            f"le glyphe micro rouge perce le voile : {red_after} pixels")
        assert badge_yellow(covered_shot, badge) < 2, (
            "le contour jaune de la pastille perce le voile")
        pixels = crop_pixels(covered_shot, badge)
        mean_after = sum(luminance(pixel) for pixel in pixels) / len(pixels)
        ratio = transmittance(shot, covered_shot, badge)
        assert mean_after <= 70, (
            f"la pastille n'est pas sous un voile sombre : luminance moyenne {mean_after:.1f}")
        assert ratio is not None and 0.04 <= ratio <= 0.55, (
            f"transmission du voile inattendue sur la pastille : {ratio}")
        print(f"OK {scenario} : voile 0xe0 sur la pastille (luminance {mean_after:.1f}, "
              f"transmission {ratio:.3f}), aucun rouge de micro", flush=True)
        print(f"OK {scenario} : pastille {badge} dans le rail, {subject} au survol, anneau jaune",
              flush=True)
        return

    raise AssertionError(f"Scénario inattendu : {scenario}")


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/voice-badges"
    destination.mkdir(parents=True, exist_ok=True)
    scenarios = sys.argv[1:] or [
        "parity-voice-badges",
        "parity-voice-badges-clear",
        "parity-voice-badges-rail",
    ]
    for scenario in scenarios:
        ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui",
            destination,
            scenario,
            exercise=exercise,
        )
