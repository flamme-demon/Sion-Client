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
        return json.loads((profile / "preview-layout.json").read_text())[key]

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
    if "share-floating" in geometry:
        rect=bounds("share-floating")
        drag((rect[0]+50,rect[1]+16),(rect[0]-90,rect[1]+96))
        wait_for(lambda:state()["layout"]["share_rect"][0]<rect[0]-60,"Déplacement du partage")
        moved=bounds("share-floating")
        drag((moved[0]+moved[2]-7,moved[1]+moved[3]-7),(moved[0]+moved[2]+83,moved[1]+moved[3]+53))
        wait_for(lambda:state()["layout"]["share_rect"][2]>rect[2]+60,"Taille du partage")
        resized=bounds("share-floating")
        capture("share-moved-resized")
        xdo("mousemove","--window",window,round(resized[0]+resized[2]-35),round(resized[1]+16))
        xdo("click",1)
        wait_for(lambda:not state()["layout"]["share_floating"],"Réintégration du partage")
        capture("share-docked")
        (destination/"share-checks.json").write_text(json.dumps({"checks":["floating move","floating resize","inline docking"],"layout":state()["layout"]},indent=2)+"\n")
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
    assert all(scenario in {"workspace","layout-many","share-floating"} for scenario in scenarios)
    for scenario in scenarios:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
