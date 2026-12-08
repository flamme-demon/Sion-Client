#!/usr/bin/env python3
"""Exercise native layout gestures against one isolated fixture window."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile_line = next(line for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: "))
    profile = Path(profile_line.removeprefix("sion-preview-profile: "))
    assert profile.name.startswith("sion-gpui-preview-"), "Le profil doit être fictif"

    def state():
        return json.loads((profile / "preferences.json").read_text())

    def bounds(key):
        # La trace est réécrite pendant la peinture : un instantané isolé peut
        # être pris entre la purge d'une clé volatile et son `record_bounds`,
        # ou avant que le glisser ne soit reflété. Deux lectures identiques
        # d'affilée donnent le rectangle de la frame stabilisée.
        previous = None
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                current = json.loads((profile / "preview-layout.json").read_text())[key]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                current = None
            if current is not None and current == previous:
                return current
            previous = current
            time.sleep(0.05)
        raise AssertionError(f"Rectangle instable : {key}")

    def wait_for(predicate, description):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                pass
            time.sleep(0.1)
        raise AssertionError(description)

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)

    def capture(name):
        subprocess.run(["import", "-window", window, str(destination / f"layout-{name}.png")], check=True, timeout=10)

    def key(value):
        xdo("key", "--window", window, "--clearmodifiers", value)

    def drag(source, target, cancel=False):
        xdo("mousemove", "--window", window, round(source[0]), round(source[1]))
        xdo("mousedown", 1)
        try:
            for ratio in (0.1, 0.25, 0.5, 0.75, 1):
                xdo("mousemove", "--window", window,
                    round(source[0] + (target[0] - source[0]) * ratio),
                    round(source[1] + (target[1] - source[1]) * ratio))
                time.sleep(0.1)
            if cancel:
                capture("drag-preview")
                key("Escape")
        finally:
            xdo("mouseup", 1)

    # Pointer gestures need the test window on top. Never type in another app.
    xdo("windowactivate", "--sync", window)
    focus = subprocess.check_output(["xdotool", "getwindowfocus"], text=True).strip()
    assert focus == window, "La fenêtre de test n'a pas le focus"
    wait_for(lambda: state()["layout"]["sidebar_mode"] == "full", "Profil initial absent")
    geometry=json.loads((profile/"preview-layout.json").read_text())
    if log.stem == "layout-stack":
        # P0 de l'audit : cinq modules dans une même colonne débordent la zone
        # (5 × 180 + 4 × 12 = 948 px) et le cinquième doit rester atteignable.
        xdo("windowsize", window, 1440, 900)
        time.sleep(0.9)
        zone = bounds("zone-right")
        cards = {k: bounds(k) for k in ("members", "soundboard", "memeboard", "transcription", "pins")}
        assert cards["pins"][1] + cards["pins"][3] > zone[1] + zone[3] + 1, (
            "La colonne ne déborde pas : le cas P0 n'est pas exercé", cards["pins"], zone)
        capture("stack-top")

        def fully_visible(rect, frame):
            return rect[1] >= frame[1] - 1 and rect[1] + rect[3] <= frame[1] + frame[3] + 1

        for _ in range(40):
            if fully_visible(bounds("pins"), bounds("zone-right")):
                break
            frame = bounds("zone-right")
            # Le pointeur reste sur un en-tête de carte : une liste interne
            # (membres, boards) avalerait la molette au lieu de la colonne.
            header = next((bounds(f"panel-header-{key}")
                           for key in ("transcription", "pins", "memeboard", "soundboard")
                           if frame[1] <= bounds(f"panel-header-{key}")[1] <= frame[1] + frame[3] - 40), None)
            assert header is not None, "Aucun en-tête de carte visible pour défiler"
            xdo("mousemove", "--window", window,
                round(header[0] + header[2] / 2), round(header[1] + header[3] / 2))
            xdo("click", 5)
            time.sleep(0.25)
        assert fully_visible(bounds("pins"), bounds("zone-right")), (
            "La cinquième carte reste inaccessible par défilement", bounds("pins"), bounds("zone-right"))
        # La colonne de zone défile **sans barre** (le client de référence n'en
        # peint aucune sur les colonnes) et sa course s'arrête au contenu :
        # douze crans de plus ne changent plus rien et le dernier module reste
        # collé au bas de la zone.
        for _ in range(12):
            frame = bounds("zone-right")
            header = next((bounds(f"panel-header-{key}")
                           for key in ("transcription", "pins", "memeboard", "soundboard")
                           if frame[1] <= bounds(f"panel-header-{key}")[1] <= frame[1] + frame[3] - 40), None)
            assert header is not None, "Aucun en-tête de carte visible pour défiler"
            xdo("mousemove", "--window", window,
                round(header[0] + header[2] / 2), round(header[1] + header[3] / 2))
            xdo("click", 5)
            time.sleep(0.25)
        layout = json.loads((profile / "preview-layout.json").read_text())
        assert "scroll-thumb-zone-cards-right" not in layout, (
            "Barre de défilement peinte sur la colonne de zone")
        bottom = bounds("pins")
        frame = bounds("zone-right")
        assert abs((bottom[1] + bottom[3]) - (frame[1] + frame[3])) <= 1.5, (
            "La colonne dépasse son contenu", bottom, frame)
        column_end = (bottom[1] + bottom[3], frame[1] + frame[3])
        capture("stack-scrolled")
        # Géométrie du même instant que la capture (le dump final de la course
        # est un état plus tardif).
        (destination / "stack-scrolled.layout.json").write_text(json.dumps(
            {key: bounds(key) for key in ("zone-right", "soundboard", "memeboard", "pins")}
        ))
        print("OK pile : 5e carte atteinte par défilement, colonne sans barre et bornée", flush=True)

        # Aperçu de glisser : rectangle du MODULE à sa place finale + carte de
        # 230 px avec destination, pas le rectangle de la zone.
        original = state()
        source = bounds("panel-title-soundboard")
        target = bounds("pins")
        zone = bounds("zone-right")
        xdo("mousemove", "--window", window, round(source[0] + 6), round(source[1] + 6))
        xdo("mousedown", 1)
        try:
            for ratio in (0.2, 0.5, 0.8, 1.0):
                xdo("mousemove", "--window", window,
                    round(source[0] + 6 + (target[0] + target[2] / 2 - source[0]) * ratio),
                    round(source[1] + 6 + (target[1] + target[3] * 0.8 - source[1]) * ratio))
                time.sleep(0.15)
            preview = bounds("drop-preview")
            card = bounds("drag-card")
            dragged = bounds("soundboard")
            assert abs(preview[2] - zone[2]) <= 3, (
                "L'aperçu ne fait pas la largeur du module", preview, zone)
            assert preview[3] < zone[3] - 200, (
                "L'aperçu fait la hauteur de la zone au lieu d'une part", preview, zone)
            assert abs(card[2] - 230) <= 3, ("La carte de glisser ne fait pas 230 px", card)
            assert card[0] >= 0 and card[1] >= 0 and card[0] + card[2] <= 1440 and card[1] + card[3] <= 900, (
                "La carte de glisser sort de la fenêtre", card)
            (destination / "stack-drag.layout.json").write_text(json.dumps(
                {"soundboard": dragged, "zone-right": zone, "preview": preview, "card": card}
            ))
            capture("stack-drag")
        finally:
            key("Escape")
            time.sleep(0.4)
            xdo("mouseup", 1)
        time.sleep(0.5)
        assert state()["panel_positions"] == original["panel_positions"], "Échap déplace un module"

        # La source est réellement atténuée : même carte, même contenu, avant
        # et pendant le geste (opacité .45 de `.sion-module-saisi`).
        from PIL import Image, ImageStat
        before = json.loads((destination / "stack-scrolled.layout.json").read_text())["soundboard"]
        during = json.loads((destination / "stack-drag.layout.json").read_text())["soundboard"]

        def brightness(path, rect):
            image = Image.open(path).convert("L")
            box = (round(rect[0] + 8), round(rect[1] + 8),
                   round(rect[0] + rect[2] - 8), round(rect[1] + rect[3] - 20))
            crop = image.crop(box)
            stats = ImageStat.Stat(crop)
            return stats.mean[0], stats.extrema[0][1]

        calm, calm_max = brightness(destination / "layout-stack-scrolled.png", before)
        dimmed, dimmed_max = brightness(destination / "layout-stack-drag.png", during)
        assert dimmed < calm * 0.8, (
            "La source n'est pas atténuée pendant le glisser", calm, dimmed)
        assert dimmed_max < calm_max * 0.85, (
            "Le texte de la source garde sa luminosité", calm_max, dimmed_max)

        # Menu de position d'un module : 90 × 24 comme le `<select>` Tauri, et
        # capture ouverte pour vérifier la coche et le groupe « Ordre ».
        menu = bounds("panel-menu-soundboard")
        assert abs(menu[2] - 90) <= 2 and abs(menu[3] - 24) <= 2, (
            "Le contrôle de position ne fait pas 90 × 24", menu)
        point = (menu[0] + menu[2] / 2, menu[1] + menu[3] / 2)
        xdo("mousemove", "--window", window, round(point[0]), round(point[1]))
        xdo("click", 1)
        time.sleep(0.6)
        capture("stack-menu")
        key("Escape")
        time.sleep(0.4)

        (destination / "stack-checks.json").write_text(json.dumps({
            "checks": ["five stacked modules overflow", "fifth card reachable by wheel",
                       "column scrolls silently, bound at content bottom",
                       "drag preview at module slot size",
                       "230 px drag card", "source dimmed", "Escape cancels",
                       "module position menu 90x24"],
            "zone": zone, "preview": preview, "card": card,
            "zone_bottom": list(column_end),
            "pins": bounds("pins"), "source_brightness": [calm, dimmed],
            "source_max": [calm_max, dimmed_max], "menu": menu,
        }, indent=2) + "\n")
        print("OK aperçu : rectangle du module, carte 230 px, source atténuée, Échap sans effet", flush=True)
        return
    if "share-floating" in geometry:
        rect=bounds("share-floating")
        drag((rect[0]+50,rect[1]+16),(rect[0]-90,rect[1]+96))
        wait_for(lambda:state()["layout"]["share_rect"][0]<rect[0]-60,"Déplacement du partage")
        # L'état est persisté avant la peinture : attendre que le rectangle
        # dessiné suive, sinon le glisser suivant part de l'ancien coin.
        wait_for(lambda:bounds("share-floating")[0]<rect[0]-48,"Position dessinée du partage")
        moved=bounds("share-floating")
        drag((moved[0]+moved[2]-7,moved[1]+moved[3]-7),(moved[0]+moved[2]+83,moved[1]+moved[3]+53))
        wait_for(lambda:state()["layout"]["share_rect"][2]>rect[2]+60,"Taille du partage")
        wait_for(lambda:bounds("share-floating")[2]>rect[2]+48,"Taille du partage non dessinée")
        resized=bounds("share-floating")
        capture("share-moved-resized")
        # La réintégration se clique sur le bouton lui-même (`share-dock`) :
        # le bord droit de l'en-tête porte désormais l'incrustation (PiP),
        # donc un clic à distance fixe du bord ouvrait le PiP au lieu de
        # réancrer le partage.
        dock=bounds("share-dock")
        assert resized[0] <= dock[0] and dock[0]+dock[2] <= resized[0]+resized[2], (resized, dock)
        assert resized[1] <= dock[1] and dock[1]+dock[3] <= resized[1]+resized[3], (resized, dock)
        xdo("mousemove","--window",window,round(dock[0]+dock[2]/2),round(dock[1]+dock[3]/2))
        xdo("click",1)
        wait_for(lambda:not state()["layout"]["share_floating"],"Réintégration du partage")
        capture("share-docked")
        (destination/"share-checks.json").write_text(json.dumps({"checks":["floating move","floating resize","inline docking"],"dock":dock,"layout":state()["layout"]},indent=2)+"\n")
        print("OK partage : déplacement, taille, réintégration et persistance",flush=True)
        return
    if len(state()["panels"])==5:
        original=state()
        source=bounds("memeboard");target=bounds("soundboard")
        drag((source[0]+16,source[1]+14),(target[0]+40,target[1]+40))
        def bottom_order():
            current=state()
            return [key for key in current["panels"] if current["panel_positions"].get(key,"right")=="bottom"]
        wait_for(lambda:bottom_order()==["memeboard","soundboard"],"Ordre des panneaux")
        assert state()["panel_positions"]==original["panel_positions"],"Le tri déplace un autre module"
        capture("reordered")
        panel=bounds("soundboard")
        xdo("mousemove","--window",window,round(panel[0]+panel[2]-24),round(panel[1]+15))
        xdo("click",1)
        wait_for(lambda:"soundboard" not in state()["panels"],"Fermeture d'un seul module")
        assert set(state()["panels"])==set(original["panels"])-{"soundboard"}
        xdo("windowsize",window,900,650);time.sleep(0.7)
        capture("many-narrow")
        assert len(state()["panels"])==4
        (destination/"multi-checks.json").write_text(json.dumps({"checks":["reorder without changing zones","close one module","narrow with both sides"],"panels":state()["panels"],"positions":state()["panel_positions"]},indent=2)+"\n")
        print("OK modules : ordre, fermeture isolée et fenêtre étroite",flush=True)
        return
    for mode in ("rail", "hidden", "full"):
        key("ctrl+b")
        wait_for(lambda: state()["layout"]["sidebar_mode"] == mode, f"Ctrl+B vers {mode}")
        capture(mode)

    original = state()
    panel = bounds("soundboard")
    main = bounds("main")
    drag((panel[0] + 16, panel[1] + 18), (main[0] + main[2] / 2, main[1] + 8), cancel=True)
    time.sleep(0.6)
    assert state()["panel_positions"] == original["panel_positions"], "Échap modifie les préférences"

    for zone in ("top", "bottom", "left", "right"):
        panel = bounds("soundboard")
        main = bounds("main")
        target = {
            "top": (main[0] + main[2] / 2, main[1] + 8),
            "bottom": (main[0] + main[2] / 2, main[1] + main[3] - 80),
            "left": (main[0] + 8, main[1] + main[3] / 2),
            "right": (main[0] + main[2] - 8, main[1] + main[3] / 2),
        }[zone]
        drag((panel[0] + 16, panel[1] + 18), target)
        wait_for(lambda: state()["panel_positions"].get("soundboard", "right") == zone, f"Déplacement vers {zone}")
        capture(zone)

    panel = bounds("soundboard")
    old_width = state()["layout"]["zone_sizes"]["right"]
    drag((panel[0] - 6, panel[1] + panel[3] / 2), (panel[0] - 56, panel[1] + panel[3] / 2))
    wait_for(lambda: state()["layout"]["zone_sizes"]["right"] > old_width + 30, "Redimensionnement du panneau")
    card=bounds("board-card-$sound-1")
    xdo("mousemove","--window",window,round(card[0]+card[2]/2),round(card[1]+card[3]/2))
    xdo("click",3)
    time.sleep(0.3)
    # Menu de la carte : « Attribuer un raccourci… », séparateur, puis
    # « Ajouter aux favoris » (le séparateur est sauté au clavier).
    key("Down")
    key("Down")
    key("Return")
    wait_for(lambda:"$sound-1" in state()["sound_favorites"],"Favori non enregistré")
    capture("favorite")
    for zone in ("left","top","right","bottom"):
        nav=bounds("espaces")
        workspace=bounds("workspace")
        target={"left":(20,450),"top":(720,20),"right":(1420,450),"bottom":(720,880)}[zone]
        drag((nav[0]+(14 if nav[2]>nav[3] else 32),nav[1]+(32 if nav[2]>nav[3] else 14)),target)
        wait_for(lambda:state()["layout"]["navigation_position"]==zone,f"Navigation vers {zone}")
        capture(f"navigation-{zone}")
    # Shrinking the window must keep modules mounted and accessible.
    xdo("windowsize",window,900,650)
    time.sleep(0.7)
    capture("narrow")
    assert state()["panels"]==["soundboard"]
    result = {"checks": ["sidebar full/rail/hidden", "drag cancellation", "four panel edges", "panel resizing", "persistent favorite", "four navigation edges", "narrow window"],
              "layout": state()["layout"], "panels": state()["panels"], "positions": state()["panel_positions"]}
    (destination / "layout-checks.json").write_text(json.dumps(result, indent=2) + "\n")
    print("OK interactions : repli, annulation, quatre bords, taille et persistance", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/layout"
    destination.mkdir(parents=True, exist_ok=True)
    import sys
    scenarios=sys.argv[1:] or ["workspace","layout-many","share-floating"]
    assert all(scenario in {"workspace","layout-many","share-floating","layout-stack"} for scenario in scenarios)
    for scenario in scenarios:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
