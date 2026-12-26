#!/usr/bin/env python3
"""Exercise the members module: compact band, four columns and side list.

Proves the real wheel, the painted thumb and a real thumb drag, in addition to
the search-in-header and in-call Settings checks that already existed. The
search is run last: it opens the last member and must not be mistaken for the
scroll test.
"""
import importlib.util
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)

BAND = {"parity-members-band-top", "parity-members-band-bottom", "parity-members-band-mixed"}
BAND_LARGE = {"parity-members-band-large", "parity-members-band-large-bottom"}
COLUMNS = {"parity-members-columns-large"}
SIDE = {"parity-large-members"}


def exercise(window, process, log, destination):
    scenario = log.stem
    profile = Path(next(line.split(": ", 1)[1] for line in log.read_text().splitlines()
                        if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def geometry():
        return json.loads((profile / "preview-layout.json").read_text())

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)
        if args[0] == "mousemove":
            time.sleep(0.12)

    def wait(predicate, message, timeout=8):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                pass
            time.sleep(0.05)
        raise AssertionError(message)

    def rect(key):
        return geometry()[key]

    def cards():
        return {k: v for k, v in geometry().items() if k.startswith("member-@")}

    def in_panel(value):
        panel = rect("members")
        return (value[0] >= panel[0] - 1 and value[0] + value[2] <= panel[0] + panel[2] + 1
                and value[1] >= panel[1] and value[1] + value[3] <= panel[1] + panel[3] + 1)

    def visible_cards():
        return {k: v for k, v in cards().items() if in_panel(v)}

    def axis_len(value, horizontal):
        return value[2] if horizontal else value[3]

    def strip(key):
        layout = geometry()
        # Bands and columns probe `<axe>-strip-<groupe>`; the side list probes
        # `<clé>-strip`. Both conventions are accepted.
        prefix, _, group = key.rpartition("-")
        for name in (f"{key}-strip", f"{prefix}-strip-{group}"):
            if name in layout:
                return layout[name]
        raise KeyError(f"{key}-strip")

    def list_area(key):
        layout = geometry()
        prefix, _, group = key.rpartition("-")
        for name in (f"{key}-list", f"{prefix}-list-{group}"):
            if name in layout:
                return layout[name]
        raise KeyError(f"{key}-list")

    def total(key, horizontal):
        return axis_len(rect(f"{key}-total"), horizontal)

    def travelled(key, horizontal):
        return axis_len(rect(f"{key}-offset"), horizontal)

    def thumb_center(key, horizontal):
        """Centre of the thumb, with the formula of gpui-component/scrollbar.rs."""
        area = strip(key)
        container = axis_len(area, horizontal)
        content = total(key, horizontal)
        if content <= container:
            return None, content, container
        length = min(max(container / content * container, 48.0), container)
        start = travelled(key, horizontal) / (content - container) * (container - length)
        origin = area[0] if horizontal else area[1]
        return origin + start + length / 2.0, content, container

    def assert_bounded(key, horizontal):
        area = strip(key)
        container = axis_len(area, horizontal)
        content = total(key, horizontal)
        assert 0 <= travelled(key, horizontal) <= max(content - container, 0) + 2, (
            f"{key}: offset hors bornes, contenu {content:.0f}, fenêtre {container:.0f}, "
            f"parcouru {travelled(key, horizontal):.0f}")

    def wheel_over(value, notches=5):
        xdo("mousemove", "--window", window,
            round(value[0] + value[2] / 2), round(value[1] + value[3] / 2))
        for _ in range(notches):
            xdo("click", 5)

    def drag_thumb(key, horizontal, delta, message):
        """Drags the real thumb: the rectangle is derived from the painted probes."""
        wait(lambda: thumb_center(key, horizontal)[0] is not None,
             f"{message} : aucune barre peinte (contenu {total(key, horizontal):.0f}, "
             f"fenêtre {axis_len(strip(key), horizontal):.0f})")
        before = travelled(key, horizontal)
        center, _, _ = thumb_center(key, horizontal)
        assert center is not None
        area = strip(key)
        # GPUI Kit 0.12: 6 px thumb (8 px when active) at 4 px from the edge. At
        # 2 px from the edge, the press fell on the track and did not grab the
        # thumb.
        if horizontal:
            x = round(center)
            y = round(area[1] + area[3] - 7)
        else:
            x = round(area[0] + area[2] - 7)
            y = round(center)
        xdo("mousemove", "--window", window, x, y)
        xdo("mousedown", 1)
        for step in (1, 2, 3, 4):
            if horizontal:
                xdo("mousemove", "--window", window, x + round(delta * step / 4), y)
            else:
                xdo("mousemove", "--window", window, x, y + round(delta * step / 4))
        xdo("mouseup", 1)
        wait(lambda: abs(travelled(key, horizontal) - before) > 4,
             f"{message} : le glissement du pouce ne change pas l’offset "
             f"({before:.0f} → {travelled(key, horizontal):.0f})")
        assert_bounded(key, horizontal)

    def large_offline(key):
        try:
            index = int(key.split("member-@member-")[1].split(":")[0])
        except (IndexError, ValueError):
            return False
        return index % 3 != 0

    def offline_card(candidate):
        if "member-@member-" in candidate:
            return large_offline(candidate)
        return "member-@offline-" in candidate

    def card_inside(key):
        area = list_area(key)
        own = cards()
        for name, value in sorted(own.items(), key=lambda item: (item[1][1], item[1][0])):
            if not in_panel(value):
                continue
            if (value[0] >= area[0] - 1 and value[0] + value[2] <= area[0] + area[2] + 1
                    and value[1] >= area[1] - 1
                    and value[1] + value[3] <= area[1] + area[3] + 1):
                return name, value
        raise AssertionError(f"Aucune carte cliquable dans {key}: {own} / {area}")

    xdo("windowactivate", "--sync", window)
    wait(lambda: len(visible_cards()) >= 2, "Le module Membres n’affiche pas ses membres")

    if scenario in BAND | BAND_LARGE:
        panel = rect("members")
        assert abs(panel[3] - 98) < 2, panel
        for group in range(4):
            assert f"member-band-strip-{group}" in geometry(), (
                f"La bande {group} n'a pas de barre")
        search = rect("members-search")
        assert search[1] < panel[1] + 10 and search[2] <= 242, (
            "La recherche consomme encore une seconde ligne")
        assert all(abs(value[3] - 34) < 1 for value in visible_cards().values()), (
            "Les cartes ne sont pas compactes")

    if scenario in BAND_LARGE or scenario == "parity-members-band-mixed":
        if scenario in BAND_LARGE:
            assert len(visible_cards()) < 30, "La grande liste n’est pas virtualisée"
        assert "member-band-strip-3" in geometry(), "La bande Hors ligne n’a pas de barre"
        area = strip("member-band-3")
        assert "member-band-list-3" in geometry(), "La bande n’expose pas sa géométrie"
        target_name, target = card_inside("member-band-3")
        assert offline_card(target_name), target_name
        before_set = dict(visible_cards())
        before_offset = travelled("member-band-3", True)
        wheel_over(target)
        wait(lambda: travelled("member-band-3", True) > before_offset + 4,
             "La molette verticale ne fait pas défiler la bande Hors ligne")
        assert total("member-band-3", True) > axis_len(area, True), (
            "La bande Hors ligne ne déborde pas, le test ne prouve rien")
        moved = visible_cards()
        assert any(key in moved and abs(moved[key][0] - value[0]) > 20
                   for key, value in before_set.items()), (
            "La bande a bougé mais aucune carte ne s’est déplacée")
        assert all(abs(value[3] - 34) < 1 for value in moved.values()), (
            "La bande a changé de hauteur de carte en défilant")
        assert_bounded("member-band-3", True)
        drag_thumb("member-band-3", True, 160, "Bande Hors ligne")
        if scenario == "parity-members-band-mixed":
            for group in (0, 1, 2):
                key = f"member-band-{group}"
                content = total(key, True)
                container = axis_len(strip(key), True)
                assert content <= container + 1, (
                    f"{key} tient mais montre une barre (contenu {content:.0f}, "
                    f"fenêtre {container:.0f})")
        if scenario in BAND_LARGE:
            # The search stays in the header and starts from the top again.
            click_search = rect("members-search")
            xdo("mousemove", "--window", window,
                round(click_search[0] + click_search[2] / 2),
                round(click_search[1] + click_search[3] / 2))
            xdo("click", 1)
            xdo("type", "--window", window, "--clearmodifiers", "@member-1499:")
            wait(lambda: set(visible_cards()) == {"member-@member-1499:sion.test"},
                 "Le dernier membre n’est pas trouvé dans le bandeau")
            assert travelled("member-band-3", True) < 2, (
                "Le nouveau filtre ne repart pas du début de la bande")
    elif scenario in COLUMNS:
        panel = rect("members")
        assert panel[3] > 250, panel
        for group in range(4):
            assert f"member-column-strip-{group}" in geometry(), (
                f"La colonne {group} n'a pas de barre")
            assert f"member-column-list-{group}" in geometry(), (
                f"La colonne {group} n'expose pas sa géométrie")
        assert "member-column-strip-3" in geometry(), "La colonne Hors ligne n’a pas de barre"
        assert "member-column-list-3" in geometry(), "La colonne n’expose pas sa géométrie"
        target_name, target = card_inside("member-column-3")
        assert offline_card(target_name), target_name
        before_offset = travelled("member-column-3", False)
        wheel_over(target)
        wait(lambda: travelled("member-column-3", False) > before_offset + 4,
             "La molette verticale ne fait pas défiler la colonne Hors ligne")
        assert_bounded("member-column-3", False)
        drag_thumb("member-column-3", False, 120, "Colonne Hors ligne")
    elif scenario in SIDE:
        assert "member-vertical-strip" in geometry(), "La liste latérale n’a pas de barre"
        assert "member-vertical-list" in geometry(), "La liste latérale n’expose pas sa géométrie"
        _, target = card_inside("member-vertical")
        before_offset = travelled("member-vertical", False)
        wheel_over(target)
        wait(lambda: travelled("member-vertical", False) > before_offset + 4,
             "La molette verticale ne fait pas défiler la liste latérale")
        assert_bounded("member-vertical", False)
        drag_thumb("member-vertical", False, 120, "Liste latérale")

    subprocess.run(["import", "-window", window, str(destination / f"{scenario}-checked.png")],
                   check=True, timeout=8)

    # Fixture already connected to a fake voice room: Settings used to
    # disappear exactly in that state. Never log into a Matrix account here.
    if scenario == "parity-members-band-top":
        settings = geometry()["profile-settings"]
        viewport = geometry()["workspace"]
        assert settings[1] >= 0 and settings[1] + settings[3] < viewport[3], (
            "Paramètres est coupé sous Sourdine")
        xdo("mousemove", "--window", window,
            round(settings[0] + settings[2] / 2), round(settings[1] + settings[3] / 2))
        xdo("click", 1)
        wait(lambda: "settings-panel" in geometry(),
             "Paramètres ne s’ouvre pas pendant un appel")

    print(f"OK {scenario}: molette, barre et pouce des membres", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/gpui-members-scroll-2026-11-19"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in [
        "parity-members-band-top",
        "parity-members-band-bottom",
        "parity-members-band-large",
        "parity-members-band-large-bottom",
        "parity-members-band-mixed",
        "parity-members-columns-large",
        "parity-large-members",
    ]:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination,
                        scenario, exercise=exercise)
