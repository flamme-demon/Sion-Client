#!/usr/bin/env python3
"""Choose English, French and system language through the actual settings menu."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT/"build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(line.split(": ",1)[1] for line in log.read_text().splitlines()
                        if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")
    def xdo(*args):
        subprocess.run(["xdotool", *map(str,args)], check=True, capture_output=True, timeout=5)
    def choose(locale, keys):
        for _ in range(25):
            layout = json.loads((profile/"preview-layout.json").read_text())
            bounds = layout["language-selector"]; panel=layout["settings-panel"]
            if panel[1]+120 < bounds[1] and bounds[1]+bounds[3] < panel[1]+panel[3]-10: break
            xdo("mousemove","--window",window,round(panel[0]+panel[2]/2),round(panel[1]+panel[3]-80))
            xdo("click",5 if bounds[1]>panel[1]+120 else 4)
            time.sleep(.12)
        else: raise AssertionError("Le choix de langue reste hors de la zone défilable")
        xdo("mousemove", "--window", window, round(bounds[0]+bounds[2]/2), round(bounds[1]+bounds[3]/2))
        assert subprocess.check_output(["xdotool","getwindowfocus"],text=True).strip()==window, "La fenêtre de contrôle a perdu le focus"
        time.sleep(0.12); xdo("click",1); time.sleep(0.4)
        # GPUI Kit recale le menu dans la fenêtre : en bas du panneau, il
        # s'ouvre sous le pointeur, dont le survol déplacerait la sélection.
        # Le pointeur part sur l'en-tête du panneau avant les touches.
        xdo("mousemove","--window",window,round(panel[0]+panel[2]/2),round(panel[1]+60)); time.sleep(0.2)
        for key in keys:
            xdo("key", "--window", window, "--clearmodifiers",key)
        deadline = time.monotonic()+5
        while time.monotonic() < deadline and process.poll() is None:
            try:
                preferences = json.loads((profile/"preferences.json").read_text())
                if preferences["language"] == locale:
                    break
            except (FileNotFoundError, json.JSONDecodeError):
                pass
            time.sleep(0.05)
        else:
            subprocess.run(["import","-window",window,str(destination/f"language-{locale or 'system'}-failed.png")],check=True,timeout=8)
            raise AssertionError(f"Langue non enregistrée : {locale}")
        time.sleep(0.25)
        subprocess.run(["import","-window",window,str(destination/f"language-{locale or 'system'}.png")],check=True,timeout=8)
    xdo("windowactivate", "--sync", window)
    choose("en",["Up","Return"])
    choose("fr",["Down","Down","Return"])
    choose("",["Down","Return"])
    print("OK langues : choix anglais/français/système enregistré par le sélecteur natif",flush=True)


if __name__=="__main__":
    destination=ROOT/"sion-gpui/artifacts/languages"
    destination.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-settings",exercise=exercise)
