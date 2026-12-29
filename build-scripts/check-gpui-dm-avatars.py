#!/usr/bin/env python3
"""Avatars and coloured initials of the direct messages (compact and wide rail).

Fixture `parity-dm-avatars`: four direct rooms without a logo or avatar (the
initials must be round coloured badges, distinct and readable), one whose contact
has a local PNG avatar loaded by the picture cache, and one with an explicit logo
that must win over that avatar. The check reads the painted rectangles
(`record_bounds`) and the pixels of the capture.

The scenario touches no real account, remote profile or device.
"""
import importlib.util
import os
from collections import Counter
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent

spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

ui_spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(ui_spec)
ui_spec.loader.exec_module(ui)

SPACE = "!preview-space:sion.test"
CHANNEL = "!preview-0:sion.test"
INITIALS = [f"!preview-dm-{index}:sion.test" for index in range(4)]
INITIAL_USERS = {
    room: user
    for room, user in zip(
        INITIALS, ["@alice:sion.test", "@bruno:sion.test", "@chloe:sion.test", "@david:sion.test"]
    )
}
AVATAR_DM = "!preview-dm-4:sion.test"
LOGO_DM = "!preview-dm-5:sion.test"
# FNV-1a: @camille:sion.test = 0x7bdee71b (hue 3, green) and @eve:sion.test =
# 0x383436f8 (hue 0, red). The magenta logo seen cannot therefore be the
# fallback badge.
AVATAR_USER = "@camille:sion.test"
LOGO_USER = "@eve:sion.test"
AVATAR_RGB = (46, 160, 84)   # synthetic PNG of the contact, before decoding
LOGO_RGB = (196, 54, 148)    # logo explicite, doit gagner
# `initial_color` (components.rs): 32-bit FNV-1a of the identifier, then a hue
# of this palette, saturation 0.55 and lightness 0.42. The backgrounds must
# match this exact value: a loose comparison would let the fallback badge pass
# for a real avatar.
HUES = (0.0, 0.08, 0.15, 0.33, 0.47, 0.58, 0.72, 0.85)


def fnv1a(text):
    value = 0x811C9DC5
    for byte in text.encode():
        value = ((value ^ byte) * 0x01000193) & 0xFFFFFFFF
    return value


def fallback_rgb(user):
    """Colour of the initial badge, quantised like `patch`."""
    c = (1 - abs(2 * 0.42 - 1)) * 0.55
    x = c * (1 - abs((HUES[fnv1a(user) % 8] * 6) % 2 - 1))
    m = 0.42 - c / 2
    cm, xm = c + m, x + m
    rgb = (
        (cm, xm, m), (xm, cm, m), (m, cm, xm),
        (m, xm, cm), (xm, m, cm), (cm, m, xm),
    )[min(int(HUES[fnv1a(user) % 8] * 6), 5)]
    return tuple(round(channel * 255) // 8 * 8 for channel in rgb)


def distance(a, b):
    return sum((a[index] - b[index]) ** 2 for index in range(3)) ** 0.5


def dominant(image, box, fraction=0.5):
    """Dominant colour at the centre of a rectangle (quantised in steps of 8)."""
    x, y, width, height = box
    center_x, center_y = x + width / 2, y + height / 2
    half_w = max(1, round(width * fraction / 2))
    half_h = max(1, round(height * fraction / 2))
    area = image.crop(
        (
            round(center_x - half_w),
            round(center_y - half_h),
            round(center_x + half_w),
            round(center_y + half_h),
        )
    )
    pixels = list(area.getdata())
    assert pixels, f"crop vide : {box}"
    return Counter((r // 8 * 8, g // 8 * 8, b // 8 * 8) for r, g, b in pixels).most_common(1)[0][0]


def patch(image, box, fx, fy, side=4):
    """Colour of a small square at a relative position of the rectangle.

    The initials are painted at the centre: a high band is sampled to read the
    background of the badge, not the white glyph.
    """
    x, y, width, height = box
    left = round(x + width * fx - side / 2)
    top = round(y + height * fy - side / 2)
    area = image.crop((left, top, left + side, top + side))
    pixels = list(area.getdata())
    assert pixels, f"crop vide : {box}"
    return Counter((r // 8 * 8, g // 8 * 8, b // 8 * 8) for r, g, b in pixels).most_common(1)[0][0]


def vivid(color):
    return max(color) - min(color) >= 35


def white_pixels(image, box, threshold=185):
    x, y, width, height = box
    inset_x, inset_y = width * 0.2, height * 0.2
    area = image.crop(
        (
            round(x + inset_x),
            round(y + inset_y),
            round(x + width - inset_x),
            round(y + height - inset_y),
        )
    )
    return sum(1 for pixel in area.getdata() if min(pixel) >= threshold)


def check(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = log.stem
    layout = lambda: f.load("preview-layout.json")
    state = lambda: f.load("preferences.json")

    def rows_present():
        return all(f"channel-row-{room}" in layout() for room in INITIALS + [AVATAR_DM, LOGO_DM])

    def tiles_present():
        return all(f"dm-tile-list-{room}" in layout() for room in INITIALS + [AVATAR_DM, LOGO_DM])

    def images_loaded():
        # `Event::Image` publishes this file after the real local PNG decoding.
        return f.load("preview-images.json").get("loaded", 0) >= 2

    # The scenario starts on the space: the direct messages are opened with the
    # real button (not the injected state), then both PNGs are awaited.
    f.click("direct-messages")
    f.wait(lambda: state()["active_space"] == "@dm", "Messages personnels n'ouvre pas les MP")
    f.wait(rows_present, "Les conversations personnelles ne sont pas listées")
    f.wait(tiles_present, "Les tuiles MP n'exposent pas leur rectangle")
    f.wait(images_loaded, "Les avatars PNG ne passent pas par le décodeur d'images")
    large = f.capture(f"{scenario}-large")
    with Image.open(large) as frame:
        image = frame.convert("RGB")
        bounds = layout()
        colors = {}
        for room in INITIALS:
            box = bounds[f"dm-tile-list-{room}"]
            assert abs(box[2] - 18) <= 1 and abs(box[3] - 18) <= 1, (
                f"dimension de pastille large inattendue : {box}"
            )
            color = patch(image, box, 0.5, 0.18)
            colors[room] = color
            expected = fallback_rgb(INITIAL_USERS[room])
            assert distance(color, expected) <= 8, (
                f"initiale large inattendue ({room}) : {color}, FNV attendu {expected}"
            )
            assert vivid(color), f"initiale non colorée en liste large ({room}) : {color}"
            assert white_pixels(image, box) >= 2, f"initiale illisible (pas de glyphe blanc) : {room}"
        distinct = {color for color in colors.values()}
        assert len(distinct) >= 2, f"initiales de MP indistinguables : {colors}"

        avatar = dominant(image, bounds[f"dm-tile-list-{AVATAR_DM}"])
        assert distance(avatar, AVATAR_RGB) <= 16, (
            f"l'avatar du correspondant n'est pas le PNG décodé : {avatar}, attendu {AVATAR_RGB}"
        )
        assert distance(avatar, fallback_rgb(AVATAR_USER)) >= 24, (
            f"l'avatar large est la pastille de repli de {AVATAR_USER} : {avatar}"
        )
        logo = dominant(image, bounds[f"dm-tile-list-{LOGO_DM}"])
        assert distance(logo, LOGO_RGB) <= 16, (
            f"le logo explicite n'est pas le PNG décodé : {logo}, attendu {LOGO_RGB}"
        )
        assert distance(logo, fallback_rgb(LOGO_USER)) >= 40, (
            f"le logo large est la pastille de repli de {LOGO_USER} : {logo}"
        )
        assert distance(avatar, logo) >= 100, "avatar et logo peignent la même image"
        print(f"OK large : initiales {sorted(distinct)} ; avatar {avatar} ; logo {logo}", flush=True)

    # Compact rail: same badges, same size (20 px), round.
    f.key("ctrl+b")
    f.wait(lambda: state()["layout"]["sidebar_mode"] == "rail", "Ctrl+B n'a pas réduit le rail")

    def compact_present():
        return all(f"compact-icon-{room}" in layout() for room in INITIALS + [AVATAR_DM, LOGO_DM])

    def compact_tiles():
        bounds = layout()
        for room in INITIALS + [AVATAR_DM, LOGO_DM]:
            key = f"dm-tile-rail-{room}"
            if key not in bounds or abs(bounds[key][2] - 20) > 1:
                return False
        return True

    f.wait(compact_present, "Les MP ne sont pas peints dans le rail compact")
    f.wait(compact_tiles, "Les tuiles MP ne sont pas repeintes à 20 px dans le rail")
    compact = f.capture(f"{scenario}-compact")
    with Image.open(compact) as frame:
        image = frame.convert("RGB")
        bounds = layout()
        positions = []
        for room in INITIALS:
            box = bounds[f"dm-tile-rail-{room}"]
            assert abs(box[2] - 20) <= 1 and abs(box[3] - 20) <= 1, (
                f"dimension de pastille compacte inattendue : {box}"
            )
            color = patch(image, box, 0.5, 0.18)
            assert color == colors[room] or distance(color, colors[room]) <= 12, (
                f"la teinte compacte de {room} diffère de la liste large : {color} vs {colors[room]}"
            )
            corner = image.getpixel((round(box[0] + 2), round(box[1] + 2)))
            assert distance(corner, color) >= 25, (
                f"la pastille compacte de {room} n'est pas ronde (coin {corner} = teinte {color})"
            )
            assert white_pixels(image, box, 170) >= 2, f"initiale compacte illisible : {room}"
            positions.append((round(box[0], 1), round(box[1], 1)))
        assert len({x for x, _ in positions}) == 1, f"pastilles compactes désalignées : {positions}"

        avatar = dominant(image, bounds[f"dm-tile-rail-{AVATAR_DM}"], 0.4)
        assert distance(avatar, AVATAR_RGB) <= 16, (
            f"avatar compact non décodé : {avatar}, attendu {AVATAR_RGB}"
        )
        assert distance(avatar, fallback_rgb(AVATAR_USER)) >= 24, (
            f"avatar compact = pastille de repli de {AVATAR_USER} : {avatar}"
        )
        logo = dominant(image, bounds[f"dm-tile-rail-{LOGO_DM}"], 0.4)
        assert distance(logo, LOGO_RGB) <= 16, (
            f"logo compact non décodé : {logo}, attendu {LOGO_RGB}"
        )
        assert distance(logo, fallback_rgb(LOGO_USER)) >= 40, (
            f"logo compact = pastille de repli de {LOGO_USER} : {logo}"
        )
        assert distance(avatar, logo) >= 100, "avatar et logo compacts peignent la même image"
        print(f"OK compact : 20 px, teintes identiques, avatar {avatar} et logo {logo} chargés", flush=True)

    # No regression for rooms: the rail keeps its coloured square pills with
    # their initial (the 20 px container is the same, the 22 px pill overflows
    # by one pixel on each side).
    f.click(f"space-{SPACE}")
    f.wait(lambda: state()["active_space"] == SPACE, "L'espace n'a pas remplacé les MP")
    f.wait(lambda: f"compact-icon-{CHANNEL}" in layout(), "Les salons ne sont pas listés dans le rail")
    channels = f.capture(f"{scenario}-channels")
    with Image.open(channels) as frame:
        image = frame.convert("RGB")
        box = layout()[f"compact-icon-{CHANNEL}"]
        color = patch(image, box, 0.5, 0.18)
        assert abs(box[2] - 20) <= 1 and abs(box[3] - 20) <= 1, f"tuile de salon déplacée : {box}"
        assert vivid(color), f"pilule de salon décolorée : {color}"
        assert white_pixels(image, box, 170) >= 2, "initiale de salon perdue"
        corner = image.getpixel((round(box[0] + 2), round(box[1] + 2)))
        assert distance(corner, color) <= 30, (
            f"la pilule de salon a perdu son coin carré (coin {corner} vs teinte {color})"
        )
    print("OK salons : pilule colorée à initiale inchangée dans le rail", flush=True)

    # The click stays a navigation: back to the direct messages, then the first
    # one opens from the compact rail.
    f.click("direct-messages")
    f.wait(lambda: state()["active_space"] == "@dm", "Retour aux MP impossible")
    f.wait(compact_present, "Les MP ont disparu après le retour")
    first = INITIALS[0]
    f.click(f"compact-room-{first}")
    f.wait(lambda: state()["active_room"] == first, "Le clic sur un MP du rail ne l'ouvre pas")
    print(f"OK navigation : {first} ouvert depuis le rail", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder la capture hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/dm-avatars"
    destination.mkdir(parents=True, exist_ok=True)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    for scenario in ("parity-dm-avatars", "parity-dm-avatars-en"):
        ui.run_scenario(binary, destination, scenario, exercise=check)
    for log in destination.glob("*.log"):
        assert "[panic]" not in log.read_text(errors="replace"), f"panique pendant {log.name}"
    print("OK messages personnels : avatars et initiales colorées, compact et large", flush=True)
