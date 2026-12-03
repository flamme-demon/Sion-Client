#!/usr/bin/env python3
"""Section « Disposition avancée » de Paramètres → Avancé, par gestes réels.

L'ancienne page Disposition n'existe plus : menu des salons, navigation des
espaces, modules, tailles, largeur et reset global vivent désormais repliés en
bas de l'onglet Avancé, sous « Disposition avancée ». Chaque contrôle est
cliqué au centre du rectangle mesuré par `record_bounds`, jamais à une distance
devinée ; les trois choix de menu passent par les sélecteurs déroulants.

La passe française est exhaustive. La passe anglaise est courte (audit §5 F1) :
les gestes ne dépendent pas de la langue, seuls l'ordre replié/déplié, les trois
cartes et le containment des libellés anglais restent à prouver dans ce locale.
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
        """Attend que la fenêtre ait repeint après un changement d'état : le
        panneau Réglages se déplace avec le menu, et cliquer ses anciennes
        bornes visait le contrôle voisin."""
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
        return bounds("settings-panel")

    def inside(rect, frame):
        return (frame[0] - 1 <= rect[0] and rect[0] + rect[2] <= frame[0] + frame[2] + 1
                and frame[1] - 1 <= rect[1] and rect[1] + rect[3] <= frame[1] + frame[3] + 1)

    def wheel(down):
        p = panel()
        xdo("mousemove", "--window", window, round(p[0] + p[2] / 2),
            round(p[1] + p[3] - 60 if down else p[1] + 150))
        xdo("click", 5 if down else 4)
        time.sleep(.09)

    def show(name):
        """Amène le contrôle dans la zone visible du panneau Réglages."""
        wait_for(lambda: name in load("preview-layout.json"), f"Contrôle absent : {name}")
        for _ in range(320):
            try:
                b, p = bounds(name), panel()
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.05)
                continue
            top, bottom = p[1] + 120, p[1] + p[3] - 14
            if b[1] > top and b[1] + b[3] < bottom:
                time.sleep(.22)
                if bounds(name) == b:
                    return b
                continue
            # Un contrôle trop haut remonte, un contrôle trop bas descend. Même
            # borne basse que le test ci-dessus : comparé au bord du panneau,
            # un contrôle arrêté dans ses 14 derniers pixels faisait remonter,
            # puis redescendre d'un cran, sans fin (849 ↔ 912).
            wheel(b[1] + b[3] >= bottom)
        raise AssertionError(f"Contrôle hors du défilement : {name} {bounds(name)}")

    def click_visible(name):
        show(name)
        # Le défilement du panneau peut finir après `show` : relire la borne
        # juste avant de viser, sinon le clic tombe sur le contrôle voisin.
        time.sleep(.35)
        rect = bounds(name)
        point(rect)
        xdo("click", 1)
        # Un changement de mode ou de côté reconstruit tout le panneau : sans
        # laisser le frame publier les nouvelles bornes, le clic suivant vise
        # l'ancienne position du contrôle.
        time.sleep(.8)
        return rect

    def choose(name, steps, predicate, message):
        """Choisit une entrée d'un sélecteur déroulant (`settings_select`) :
        ouverture au clic, `Down` × n, `Return`. Le choix est vérifié par
        l'état mémorisé, jamais par la position de la liste."""
        for attempt in range(3):
            click_visible(name)
            time.sleep(.35)
            # Le menu de GPUI Kit peut s'ouvrir sous le pointeur (recalé dans
            # la fenêtre) : son survol déplacerait la sélection clavier.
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
        """Rejoue un clic synthétique (Lavapipe en perd parfois un pendant une
        trame) jusqu'à ce que l'état mémorisé change. L'assertion reste celle
        de l'appelant."""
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
    wait_for(lambda: "settings-panel" in load("preview-layout.json"), "Le panneau Réglages n'est pas ouvert")
    assert abs(panel()[2] - 280) < 1, panel()

    # La section a quitté Général : l'onglet ne garde que l'apparence, la
    # langue et le canal au démarrage.
    wait_for(lambda: "settings-appearance-card" in load("preview-layout.json"), "Général absent")
    assert "page-disposition" not in load("preview-layout.json"), \
        "La disposition ne doit plus être rendue dans Général"
    # L'onglet Avancé porte la section repliée, tout en bas.
    tab = bounds("settings-tab-advanced")
    point(tab)
    xdo("click", 1)
    time.sleep(.8)
    wait_for(lambda: "settings-disposition-advanced" in load("preview-layout.json"),
             "En-tête « Disposition avancée » absent")
    assert "page-disposition" not in load("preview-layout.json"), \
        "« Disposition avancée » doit être repliée par défaut"
    show("settings-disposition-advanced")
    collapsed = load("preview-layout.json")
    assert collapsed["settings-disposition-advanced"][1] > collapsed["advanced-purge-card"][1], \
        "« Disposition avancée » doit être en bas de l'onglet Avancé"
    click_visible("settings-disposition-advanced")
    wait_for(lambda: "page-disposition" in load("preview-layout.json"),
             "La section repliée ne se déplie pas")
    wait_for(lambda: all(name in load("preview-layout.json") for name in
                         ("settings-disposition-card", "settings-modules-card", "settings-sizes-card")),
             "Les trois cartes de disposition ne sont pas rendues")
    # Les trois sélecteurs tiennent dans leur carte, libellés compris.
    disposition = bounds("settings-disposition-card")
    for name in ("settings-disposition-sidebar-mode", "settings-disposition-sidebar-side",
                 "settings-disposition-navigation"):
        assert inside(bounds(name), disposition), f"{name} hors de sa carte : {bounds(name)}"
        assert inside(bounds(name + "-label"), bounds(name)), f"Libellé de {name} hors du champ"

    # Passe anglaise courte (audit §5 F1) : la séquence de gestes ci-dessous ne
    # contient aucune assertion dépendante de la langue, elle reste donc dans la
    # seule passe FR. L'anglais garde ce que la longueur de ses libellés peut
    # casser : section repliée par défaut, en bas de l'onglet, trois cartes au
    # dépliage, et containment des trois sélecteurs + libellés à 280 px.
    if language == "en":
        show("settings-disposition-sidebar-mode")
        capture("haut")
        checks = [
            "advanced tab keeps Disposition avancée collapsed by default",
            "Disposition avancée sits below advanced-purge-card",
            "expanding renders the three disposition cards",
            "the three selectors and labels stay inside settings-disposition-card at 280 px",
        ]
        (destination / f"disposition-{scenario}.json").write_text(json.dumps({
            "scenario": scenario,
            "language": language,
            "mode": "english-short",
            "page": "settings-advanced-disposition",
            "checks": checks,
            "captures": [str(destination / f"disposition-{language}-haut.png")],
            "layout": state()["layout"],
            "panels": state()["panels"],
        }, indent=2) + "\n")
        print("OK disposition EN court : replié en bas de l'onglet Avancé, déplié, "
              "trois cartes, trois sélecteurs et libellés dans 280 px", flush=True)
        return

    show("settings-disposition-sidebar-mode")
    capture("haut")
    checks = []

    # ── Menu des salons ────────────────────────────────────────────────────
    assert state()["layout"]["sidebar_mode"] == "full"
    choose("settings-disposition-sidebar-mode", 2,
           lambda: state()["layout"]["sidebar_mode"] == "rail", "Mode rail non appliqué")
    choose("settings-disposition-sidebar-mode", 1,
           lambda: state()["layout"]["sidebar_mode"] == "full", "Retour au mode déployé absent")
    checks.append("sidebar mode full/rail")

    choose("settings-disposition-sidebar-side", 2,
           lambda: state()["layout"]["sidebar_side"] == "right", "Menu à droite non appliqué")
    choose("settings-disposition-sidebar-side", 1,
           lambda: state()["layout"]["sidebar_side"] == "left", "Menu à gauche non appliqué")
    checks.append("sidebar side")

    # ── Navigation des espaces ─────────────────────────────────────────────
    choose("settings-disposition-navigation", 3,
           lambda: state()["layout"]["navigation_position"] == "top", "Navigation en haut absente")
    choose("settings-disposition-navigation", 4,
           lambda: state()["layout"]["navigation_position"] == "bottom", "Navigation en bas absente")
    checks.append("space navigation")

    # ── Tailles des panneaux et du menu ────────────────────────────────────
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

    # ── Modules : visibilité, focus et ordre ───────────────────────────────
    click_visible("module-members-toggle")
    wait_for(lambda: "members" in state()["panels"], "Le module Membres ne s'ouvre pas")
    assert bounds("members")[2] > 100, "Le panneau Membres n'est pas rendu"
    # La croix du module ouvert prend le focus (`PanneauLateral.tsx:40-48`).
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

    # ── Reset global : positions vidées, modules et menu conservés ─────────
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
        "page": "settings-advanced-disposition",
        "checks": checks,
        "captures": [str(destination / f"disposition-{language}-{name}.png") for name in ("haut", "bas")],
        "layout": state()["layout"],
        "panels": state()["panels"],
    }, indent=2) + "\n")
    print(f"OK disposition FR exhaustif ({scenario}) : Paramètres → Avancé → Disposition avancée dépliée, sélecteurs, tailles, reset, largeur, modules, Échap",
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
