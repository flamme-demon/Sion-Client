#!/usr/bin/env python3
""""Advanced layout" section of Settings → Advanced, with real actions.

Room menu, navigation of the spaces, modules, sizes, width and global reset live
folded at the bottom of the Advanced tab, under "Advanced layout". Each control
is clicked at the centre of the rectangle measured by `record_bounds`, never at
a guessed distance; the three menu choices go through the drop-down selectors.

The French run is exhaustive. The English one is short: the actions do not
depend on the language, only the folded/unfolded order, the three cards and the
containment of the English labels remain to be proved in that locale.
"""
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(
        line.removeprefix("sion-preview-profile: ")
        for line in log.read_text().splitlines()
        if line.startswith("sion-preview-profile: ")
    ))
    assert profile.name.startswith("sion-gpui-preview-"), "Le profil doit être fictif"
    scenario = log.stem
    assert scenario in {"parity-settings", "parity-settings-en"}, scenario
    language = "en" if scenario.endswith("-en") else "fr"

    def load(name):
        return json.loads((profile / name).read_text())

    def state():
        return load("preferences.json")

    def bounds(key):
        previous = None
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                current = load("preview-layout.json")[key]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                current = None
            if current is not None and current == previous:
                return current
            previous = current
            time.sleep(.04)
        raise AssertionError(f"Rectangle instable : {key}")

    def frame_count():
        try:
            return int((profile / "preview-frame-count").read_text())
        except (FileNotFoundError, ValueError):
            return 0

    def settle(frames=2):
        """Waits until the window has been repainted after a state change: the
        Settings panel moves with the menu, and clicking its old bounds would
        hit the neighbouring control.
        """
        start = frame_count()
        deadline = time.monotonic() + 5
        while frame_count() < start + frames and time.monotonic() < deadline:
            time.sleep(.03)
        time.sleep(.12)

    def wait_for(predicate, description):
        deadline = time.monotonic() + 7
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    settle()
                    return
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                pass
            time.sleep(.08)
        raise AssertionError(description)

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)

    def key(*names):
        xdo("key", "--window", window, "--clearmodifiers", *names)

    def point(rect):
        xdo("mousemove", "--window", window, round(rect[0] + rect[2] / 2), round(rect[1] + rect[3] / 2))
        time.sleep(.12)
        focus = subprocess.check_output(["xdotool", "getwindowfocus"], text=True).strip()
        assert focus == window, "La fenêtre de contrôle a perdu le focus"

    def capture(name):
        time.sleep(.4)
        subprocess.run(["import", "-window", window,
                        str(destination / f"disposition-{language}-{name}.png")],
                       check=True, timeout=10)

    def panel():
        # Scrolling area of the section (the whole Settings window also carries
        # the navigation and the header).
        return bounds("settings-scroll-area")

    def inside(rect, frame):
        return (frame[0] - 1 <= rect[0] and rect[0] + rect[2] <= frame[0] + frame[2] + 1
                and frame[1] - 1 <= rect[1] and rect[1] + rect[3] <= frame[1] + frame[3] + 1)

    def wheel(down):
        p = panel()
        xdo("mousemove", "--window", window, round(p[0] + p[2] / 2),
            round(p[1] + p[3] - 40 if down else p[1] + 40))
        xdo("click", 5 if down else 4)
        time.sleep(.09)

    def show(name):
        """Brings the control into the visible area of the section."""
        wait_for(lambda: name in load("preview-layout.json"), f"Contrôle absent : {name}")
        for _ in range(320):
            try:
                b, p = bounds(name), panel()
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.05)
                continue
            top, bottom = p[1] + 4, p[1] + p[3] - 4
            if b[1] > top and b[1] + b[3] < bottom:
                time.sleep(.22)
                if bounds(name) == b:
                    return b
                continue
            # A control too high goes up, a control too low goes down. Same
            # lower bound as the test above: compared with the edge of the
            # panel, a control stopped in its last 14 pixels would go up then
            # down for ever.
            wheel(b[1] + b[3] >= bottom)
        raise AssertionError(f"Contrôle hors du défilement : {name} {bounds(name)}")

    def click_visible(name):
        show(name)
        # The scrolling of the panel may end after `show`: read the bounds again
        # just before aiming, or the click falls on the neighbouring control.
        time.sleep(.35)
        rect = bounds(name)
        point(rect)
        xdo("click", 1)
        # A change of mode or side rebuilds the whole panel: let the frame
        # publish the new bounds, or the next click aims at the old position of
        # the control.
        time.sleep(.8)
        return rect

    def choose(name, steps, predicate, message):
        """Chooses an entry of a drop-down selector (`settings_select`): click to
        open, `Down` × n, `Return`. The choice is checked by the remembered
        state, never by the position in the list.
        """
        for attempt in range(3):
            click_visible(name)
            time.sleep(.35)
            # The menu of GPUI Kit may open under the pointer (kept inside the
            # window): its hover would move the keyboard selection.
            panel = bounds("settings-panel")
            xdo("mousemove", "--window", window, round(panel[0] + panel[2] / 2), round(panel[1] + 60))
            time.sleep(.1)
            for _ in range(steps):
                key("Down")
                time.sleep(.08)
            key("Return")
            try:
                wait_for(predicate, message)
                return
            except AssertionError:
                if attempt == 2:
                    raise
                time.sleep(.2)
        raise AssertionError(message)

    def click_until(name, predicate, message, attempts=3):
        """Repeats a synthetic click (Lavapipe sometimes loses one during a frame)
        until the remembered state changes. The assertion stays that of the
        caller.
        """
        for attempt in range(attempts):
            click_visible(name)
            try:
                wait_for(predicate, message)
                return
            except AssertionError:
                if attempt == attempts - 1:
                    raise
                time.sleep(.2)

    xdo("windowactivate", "--sync", window)
    assert subprocess.check_output(["xdotool", "getwindowfocus"], text=True).strip() == window, \
        "La fenêtre de test n'a pas le focus"
    wait_for(lambda: (profile / "preview-layout.json").is_file(), "Trace de rectangles absente")
    wait_for(lambda: "settings-panel" in load("preview-layout.json"), "La fenêtre Paramètres n'est pas ouverte")

    # The layout has its own section: Appearance does not render it.
    wait_for(lambda: "settings-appearance-card" in load("preview-layout.json"), "Apparence absente")
    assert "page-disposition" not in load("preview-layout.json"), \
        "La disposition ne doit pas être rendue dans Apparence"
    nav = bounds("settings-nav-layout")
    point(nav)
    xdo("click", 1)
    time.sleep(.8)
    wait_for(lambda: all(name in load("preview-layout.json") for name in
                         ("page-disposition", "settings-disposition-card", "settings-modules-card", "settings-sizes-card")),
             "Les trois cartes de disposition ne sont pas rendues")
    assert "settings-disposition-advanced" not in load("preview-layout.json"), \
        "Le dépliant « Disposition avancée » ne doit plus exister"
    # Both segmented controls and the list fit in their group, each segment and
    # the label of the list in their control.
    disposition = bounds("settings-disposition-card")
    for name, parts in (
        ("settings-disposition-sidebar-mode", ("full", "rail", "hidden")),
        ("settings-disposition-sidebar-side", ("left", "right")),
    ):
        assert inside(bounds(name), disposition), f"{name} hors de sa carte : {bounds(name)}"
        for part in parts:
            assert inside(bounds(f"{name}-{part}"), bounds(name)), f"Segment {name}-{part} hors du contrôle"
    name = "settings-disposition-navigation"
    assert inside(bounds(name), disposition), f"{name} hors de sa carte : {bounds(name)}"
    assert inside(bounds(name + "-label"), bounds(name)), f"Libellé de {name} hors du champ"

    # Short English run: the sequence of actions below holds no assertion that
    # depends on the language, so it stays in the French run only. English keeps
    # what the length of its labels can break: three cards in the Layout
    # section, and the containment of the three selectors and labels.
    if language == "en":
        show("settings-disposition-sidebar-mode")
        capture("haut")
        checks = [
            "the Layout section renders the three disposition cards",
            "Appearance no longer renders the disposition",
            "the two segmented controls, the list and its label stay inside settings-disposition-card",
        ]
        (destination / f"disposition-{scenario}.json").write_text(json.dumps({
            "scenario": scenario,
            "language": language,
            "mode": "english-short",
            "page": "settings-layout",
            "checks": checks,
            "captures": [str(destination / f"disposition-{language}-haut.png")],
            "layout": state()["layout"],
            "panels": state()["panels"],
        }, indent=2) + "\n")
        print("OK disposition EN court : rubrique Disposition, trois cartes, "
              "segments, liste et libellé dans leur groupe", flush=True)
        return

    show("settings-disposition-sidebar-mode")
    capture("haut")
    checks = []

    # --- Room menu ---
    assert state()["layout"]["sidebar_mode"] == "full"
    click_until("settings-disposition-sidebar-mode-rail",
                lambda: state()["layout"]["sidebar_mode"] == "rail", "Mode rail non appliqué")
    click_until("settings-disposition-sidebar-mode-full",
                lambda: state()["layout"]["sidebar_mode"] == "full", "Retour au mode déployé absent")
    checks.append("sidebar mode full/rail")

    click_until("settings-disposition-sidebar-side-right",
                lambda: state()["layout"]["sidebar_side"] == "right", "Menu à droite non appliqué")
    click_until("settings-disposition-sidebar-side-left",
                lambda: state()["layout"]["sidebar_side"] == "left", "Menu à gauche non appliqué")
    checks.append("sidebar side")

    # --- Navigation of the spaces ---
    choose("settings-disposition-navigation", 3,
           lambda: state()["layout"]["navigation_position"] == "top", "Navigation en haut absente")
    choose("settings-disposition-navigation", 4,
           lambda: state()["layout"]["navigation_position"] == "bottom", "Navigation en bas absente")
    checks.append("space navigation")

    # --- Sizes of the panels and of the menu ---
    before = state()["layout"]["zone_sizes"]["right"]
    click_until("size-right-plus",
                lambda: state()["layout"]["zone_sizes"]["right"] == before + 20,
                "Pas de +20 px sur le panneau droit")
    click_until("size-right-reset",
                lambda: state()["layout"]["zone_sizes"]["right"] == 360,
                "Taille par défaut du panneau droit")
    checks.append("panel size step and reset")

    click_until("sidebar-width-plus",
                lambda: state()["layout"]["sidebar_width"] == 280,
                "Largeur du menu non modifiée")
    click_until("sidebar-width-reset",
                lambda: state()["layout"]["sidebar_width"] == 260,
                "Largeur du menu non réinitialisée")
    checks.append("menu width step and reset")

    # --- Modules: visibility, focus and order ---
    click_visible("module-members-toggle")
    wait_for(lambda: "members" in state()["panels"], "Le module Membres ne s'ouvre pas")
    assert bounds("members")[2] > 100, "Le panneau Membres n'est pas rendu"
    # The close button of the open module takes the focus.
    wait_for(lambda: "close-members" in load("preview-focus.json")["focused"],
             "La croix du module ne prend pas le focus")
    key("Escape")
    wait_for(lambda: "members" not in state()["panels"], "Échap ne ferme pas le module focalisé")
    wait_for(lambda: load("preview-focus.json")["focused"] == []
             and load("preview-focus.json")["app_focused"] is True,
             "Le focus n'est pas rendu après la fermeture")
    checks.append("Escape closes the focused module and returns focus")
    click_visible("module-members-toggle")
    wait_for(lambda: "members" in state()["panels"], "Le module Membres ne se rouvre pas")
    click_visible("module-pins-toggle")
    wait_for(lambda: "pins" in state()["panels"], "Le module Épinglés ne s'ouvre pas")
    wait_for(lambda: "close-pins" in load("preview-focus.json")["focused"],
             "La croix du second module ne prend pas le focus")
    click_visible("module-pins-earlier")
    wait_for(lambda: state()["panels"].index("pins") < state()["panels"].index("members"),
             "Monter le module Épinglés ne change pas l'ordre")
    checks.append("module visibility and order")

    capture("bas")

    # --- Global reset: positions cleared, modules and menu kept ---
    click_until("layout-reset",
                lambda: state()["panel_positions"] == {},
                "Le reset global ne vide pas les positions")
    assert "members" in state()["panels"], "Le reset global ferme les modules"
    assert state()["layout"]["sidebar_mode"] == "full", "Le reset global perd le mode du menu"
    checks.append("global reset scope")

    (destination / f"disposition-{scenario}.json").write_text(json.dumps({
        "scenario": scenario,
        "language": language,
        "mode": "french-exhaustive",
        "page": "settings-layout",
        "checks": checks,
        "captures": [str(destination / f"disposition-{language}-{name}.png") for name in ("haut", "bas")],
        "layout": state()["layout"],
        "panels": state()["panels"],
    }, indent=2) + "\n")
    print(f"OK disposition FR exhaustif ({scenario}) : Paramètres → Disposition, sélecteurs, tailles, reset, largeur, modules, Échap",
          flush=True)


if __name__ == "__main__":
    if __import__("os").environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/disposition"
    destination.mkdir(parents=True, exist_ok=True)
    scenarios = sys.argv[1:] or ["parity-settings", "parity-settings-en"]
    assert all(scenario in {"parity-settings", "parity-settings-en"} for scenario in scenarios)
    for scenario in scenarios:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
                        exercise=exercise)
