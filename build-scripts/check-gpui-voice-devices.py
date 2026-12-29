#!/usr/bin/env python3
"""Several devices of one account in the voice roster.

`parity-voice-devices*` scenarios on fixtures, without network or real audio:

- `parity-voice-devices`: call connected on the room of the fixture. The account
  `@picsou` is present from its PC (`:PC`) and its phone (`:TEL`), Lou from a
  phone; the local one is `@apercu:sion.test:PC-LOCAL`. The unfolded list must
  show 4 unique lines (one per exact LiveKit identity), Picsou's phone with the
  microphone off + AFK, the PC speaking and carrying the sound badge, the phone
  icon on the mobile device only. The context menu acts on `@picsou:sion.test`,
  never on the suffixed identity.
- `parity-voice-devices-rail`: the same truth in the hover card of the rail.
- `parity-voice-devices-aggregate`: outside a call, the aggregated Matrix
  projection: one line per account, `mobileOnly` for Lou and no invented local
  line.

The pure oracles (historical identity without a suffix, homeserver neighbour,
departure of a single device, witness of the room, shared SFU) live in the tests
of `sion-gpui/src/ui/navigation.rs`: this script only proves the real rendering.
"""
import importlib.util
import json
import os
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
ui = feedback.ui

ROOM = "!preview-3:sion.test"
LOCAL = "@apercu:sion.test:PC-LOCAL"
PC = "@picsou:sion.test:PC"
TEL = "@picsou:sion.test:TEL"
LOU = "@lou:sion.test:MOBILE"
SUFFIXED = (LOCAL, PC, TEL, LOU)
# Exact case of the rail: the three devices of the local account.
RAIL_LOCAL = "@apercu:sion.test:PC-LOCAL"
RAIL_PC = "@apercu:sion.test:PC"
RAIL_TEL = "@apercu:sion.test:TEL"
RAIL_LOU = "@lou:sion.test:MOBILE"
RAIL_DEVICES = (RAIL_LOCAL, RAIL_PC, RAIL_TEL, RAIL_LOU)


def is_yellow(pixel):
    red, green, blue = pixel
    return red >= 140 and green >= 120 and blue <= 140 and green >= blue + 40 and red >= blue + 40


def yellow_pixels(path, rect):
    x, y, width, height = (round(value) for value in rect)
    with Image.open(path) as frame:
        image = frame.convert("RGB")
    total = 0
    for px in range(max(0, x), min(image.width, x + max(1, width))):
        for py in range(max(0, y), min(image.height, y + max(1, height))):
            if is_yellow(image.getpixel((px, py))[:3]):
                total += 1
    return total


def keys_with(layout, prefix):
    return {key for key in layout if key.startswith(prefix)}


def glyph_metrics(path, rect, padding=2):
    """Measures the pictogram painted in a `*-mobile-*` probe.

    The smartphone is a hollow vertical rectangle (height/width ratio 1.57 at 11
    px) whose top edge covers the whole width; the handset is wide and its top
    only has a short stroke on the left. The real shape is therefore measured,
    not the name of the probe.
    """
    x, y, width, height = (round(value) for value in rect)
    with Image.open(path) as frame:
        image = frame.convert("RGB")
        left, top = max(0, x - padding), max(0, y - padding)
        right = min(image.width, x + max(1, width) + padding)
        bottom = min(image.height, y + max(1, height) + padding)
        crop = image.crop((left, top, right, bottom))
    pixels = crop.load()
    assert pixels is not None

    def luminance(pixel):
        return 0.299 * pixel[0] + 0.587 * pixel[1] + 0.114 * pixel[2]

    corners = [
        pixels[0, 0],
        pixels[crop.width - 1, 0],
        pixels[0, crop.height - 1],
        pixels[crop.width - 1, crop.height - 1],
    ]
    background = sorted(luminance(pixel) for pixel in corners)[len(corners) // 2]
    ink = [
        [abs(luminance(pixels[px, py]) - background) > 24 for px in range(crop.width)]
        for py in range(crop.height)
    ]
    ys = [py for py in range(crop.height) if any(ink[py])]
    xs = [px for px in range(crop.width) if any(ink[py][px] for py in range(crop.height))]
    assert ys and xs, "aucun pictogramme peint dans la sonde mobile"
    y0, y1, x0, x1 = min(ys), max(ys), min(xs), max(xs)
    glyph_width, glyph_height = x1 - x0 + 1, y1 - y0 + 1
    # Longest run of ink pixels on the top line of the drawing.
    top_run = run = 0
    for px in range(x0, x1 + 1):
        run = run + 1 if ink[y0][px] else 0
        top_run = max(top_run, run)
    hollow = sum(
        not ink[min(y1, y0 + offset)][(x0 + x1) // 2] for offset in (2, 4, 6)
    )
    return {
        "width": glyph_width,
        "height": glyph_height,
        "ratio": glyph_height / glyph_width,
        "top_run": top_run,
        "hollow": hollow,
    }


def assert_smartphone_glyph(path, rect, label):
    metrics = glyph_metrics(path, rect)
    assert metrics["height"] >= 8 and metrics["width"] >= 5, (
        f"pictogramme trop petit pour être mesuré ({label}) : {metrics}")
    assert metrics["height"] >= metrics["width"] * 1.30, (
        f"le pictogramme de {label} n'est pas vertical (combiné ?) : {metrics}")
    assert metrics["top_run"] >= max(4, round(metrics["width"] * 0.7)), (
        f"le sommet du pictogramme de {label} n'est pas un bord de rectangle : {metrics}")
    assert metrics["hollow"] >= 2, (
        f"le pictogramme de {label} n'est pas un contour creux : {metrics}")
    print(
        f"OK glyphe smartphone {label} : {metrics['width']}x{metrics['height']}, "
        f"ratio {metrics['ratio']:.2f}, sommet {metrics['top_run']} px, "
        f"creux {metrics['hollow']}/3",
        flush=True,
    )


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = log.stem
    f.xdo("windowactivate", "--sync", window)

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

    if scenario == "parity-voice-devices":
        geometry = complete(
            f"voice-roster-{ROOM}",
            *[f"voice-row-{ROOM}-{identity}" for identity in SUFFIXED],
        )
        rows = keys_with(geometry, f"voice-row-{ROOM}-")
        assert rows == {f"voice-row-{ROOM}-{identity}" for identity in SUFFIXED}, (
            f"le roster ne montre pas une ligne par identité exacte : {sorted(rows)}")
        # The order of the peers follows the SFU; the local line is added at the
        # end (the `participants` of GPUI only list the peers).
        remotes = (PC, TEL, LOU)
        order = [identity for _, identity in sorted(
            (geometry[f"voice-row-{ROOM}-{identity}"], identity) for identity in remotes)]
        assert order == list(remotes), (
            f"ordre des lignes différent du SFU : {order}")

        mobiles = keys_with(geometry, "voice-mobile-")
        assert mobiles == {f"voice-mobile-{TEL}", f"voice-mobile-{LOU}"}, (
            f"l'icône téléphone n'est pas sur le seul appareil mobile : {sorted(mobiles)}")
        muted = keys_with(geometry, "voice-muted-")
        assert muted == {f"voice-muted-{TEL}"}, (
            f"le micro coupé du téléphone de Picsou n'est pas le sien : {sorted(muted)}")
        afk = keys_with(geometry, "voice-afk-")
        assert afk == {f"voice-afk-{LOU}"}, (
            f"l'AFK n'est pas attaché au bon appareil : {sorted(afk)}")
        # A single, exact local one: the identity without a suffix must not
        # exist.
        assert f"voice-row-{ROOM}-@apercu:sion.test" not in geometry, (
            "une seconde ligne locale non suffixée est peinte")
        assert geometry[f"voice-row-{ROOM}-{LOCAL}"][3] > 0

        shot = f.capture("deployed-devices")
        (f.destination / f"{scenario}.geometry.json").write_text(
            json.dumps(geometry, sort_keys=True))
        for identity in (TEL, LOU):
            assert_smartphone_glyph(shot, geometry[f"voice-mobile-{identity}"], identity)
        assert yellow_pixels(shot, geometry[f"voice-badge-{PC}"]) >= 4, (
            "le badge de son du PC de Picsou n'est pas peint")
        assert yellow_pixels(shot, geometry[f"voice-badge-{TEL}"]) < 2, (
            "le badge de son du PC fuit sur la ligne du téléphone")

        # Context menu: the action targets the Matrix account, not the device.
        row = geometry[f"voice-row-{ROOM}-{TEL}"]
        f.point(row[0] + row[2] / 2, row[1] + row[3] / 2)
        f.xdo("click", 3)
        f.wait(
            lambda: f.status().get("member_menu") == {"user": "@picsou:sion.test", "room": ROOM},
            "le menu du téléphone ne cible pas le compte @picsou:sion.test",
        )
        f.click("member-direct-message")
        f.wait(
            lambda: (f.profile / "preview-member-action.json").exists(),
            "le MP du participant n'est pas reçu",
        )
        action = f.load("preview-member-action.json")
        assert action == {"user": "@picsou:sion.test", "room": ROOM}, (
            f"le MP part vers l'identité suffixée : {action}")
        print(f"OK {scenario} : 4 lignes exactes, mobile/mute/AFK par appareil, "
              f"menu Matrix", flush=True)
        return

    if scenario == "parity-voice-devices-rail":
        button = complete(f"compact-room-{ROOM}")[f"compact-room-{ROOM}"]
        f.point(button[0] + button[2] / 2, button[1] + button[3] / 2)
        f.wait(lambda: f.status().get("hover") == ROOM, "la carte de survol ne s'ouvre pas")
        geometry = complete(
            "voice-hover-card",
            *[f"hover-person-{identity}" for identity in RAIL_DEVICES],
            # The badge probes are painted in the badge layer of the stack (tree
            # order, without `deferred`): wait for their rectangle, or the frame
            # read is one where only the lines exist.
            f"hover-badge-{RAIL_PC}",
            f"hover-muted-{RAIL_TEL}",
            f"hover-afk-{RAIL_LOU}",
        )
        rows = keys_with(geometry, "hover-person-")
        assert rows == {f"hover-person-{identity}" for identity in RAIL_DEVICES}, (
            "le cas utilisateur (3 appareils du compte local + 1 autre) "
            f"n'est pas rendu : {sorted(rows)}")
        mobiles = keys_with(geometry, "hover-mobile-")
        assert mobiles == {f"hover-mobile-{RAIL_TEL}", f"hover-mobile-{RAIL_LOU}"}, (
            f"téléphone absent ou mal attaché dans le survol : {sorted(mobiles)}")
        # Probes of the hover only: the compact stack already records
        # `voice-muted-*`/`voice-badge-*` at its own coordinates.
        muted = keys_with(geometry, "hover-muted-")
        assert muted == {f"hover-muted-{RAIL_TEL}"}, (
            f"micro coupé mal attaché dans le survol : {sorted(muted)}")
        afk = keys_with(geometry, "hover-afk-")
        assert afk == {f"hover-afk-{RAIL_LOU}"}, (
            f"AFK mal attaché dans le survol : {sorted(afk)}")
        shot = f.capture("rail-devices")
        (f.destination / f"{scenario}.geometry.json").write_text(
            json.dumps(geometry, sort_keys=True))
        for identity in (RAIL_TEL, RAIL_LOU):
            assert_smartphone_glyph(shot, geometry[f"hover-mobile-{identity}"], identity)
        badge_pc = geometry[f"hover-badge-{RAIL_PC}"]
        badge_tel = geometry[f"hover-badge-{RAIL_TEL}"]
        assert yellow_pixels(shot, badge_pc) >= 4, (
            "badge de son absent sur le PC du compte local dans le survol")
        assert yellow_pixels(shot, badge_tel) < 2, (
            "badge de son du PC peint sur le téléphone dans le survol")
        # No badge may cover the avatar of the hovered line: the central pixel
        # of the PC avatar stays that of the avatar.
        avatar = geometry[f"voice-avatar-{RAIL_PC}"]
        if avatar[2] >= 8 and avatar[3] >= 8:
            with Image.open(shot) as frame:
                image = frame.convert("RGB")
                centre = image.getpixel((
                    round(avatar[0] + avatar[2] / 2),
                    round(avatar[1] + avatar[3] / 2),
                ))
            assert not is_yellow(centre), (
                "une pastille compacte recouvre le centre de l'avatar du survol")
        print(f"OK {scenario} : 3 appareils du compte local + 1 autre au survol, "
              f"téléphone, mute, AFK et badge par ligne", flush=True)
        return

    if scenario == "parity-voice-devices-aggregate":
        geometry = complete(
            f"voice-row-{ROOM}-@picsou:sion.test",
            f"voice-row-{ROOM}-@lou:sion.test",
        )
        rows = keys_with(geometry, f"voice-row-{ROOM}-")
        assert rows == {
            f"voice-row-{ROOM}-@picsou:sion.test",
            f"voice-row-{ROOM}-@lou:sion.test",
        }, f"hors appel, la projection Matrix doit rester agrégée : {sorted(rows)}"
        assert keys_with(geometry, "voice-mobile-") == {
            "voice-mobile-@lou:sion.test"
        }, "le badge du compte mobileOnly doit suivre la ligne agrégée"
        assert keys_with(geometry, "voice-muted-") == set(), (
            "aucun micro coupé hors appel : l'agrégat du compte est ouvert")
        assert keys_with(geometry, "voice-afk-") == {
            "voice-afk-@lou:sion.test"
        }, "l'AFK du compte Lou manque hors appel"
        assert f"voice-row-{ROOM}-{LOCAL}" not in geometry, (
            "hors appel, aucune ligne locale ne doit être inventée")
        print(f"OK {scenario} : hors appel, une ligne par compte et mobileOnly", flush=True)
        return

    raise AssertionError(f"Scénario inattendu : {scenario}")


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/voice-devices"
    destination.mkdir(parents=True, exist_ok=True)
    scenarios = sys.argv[1:] or [
        "parity-voice-devices",
        "parity-voice-devices-rail",
        "parity-voice-devices-aggregate",
    ]
    for scenario in scenarios:
        ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui",
            destination,
            scenario,
            exercise=exercise,
        )
