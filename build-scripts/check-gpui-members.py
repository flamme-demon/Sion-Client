#!/usr/bin/env python3
"""Exercise compact horizontal members and the connected rail's settings button."""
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
    profile = Path(next(line.split(": ", 1)[1] for line in log.read_text().splitlines()
                        if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def geometry():
        return json.loads((profile / "preview-layout.json").read_text())

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)
        if args[0] == "mousemove":
            time.sleep(0.12)

    def wait(predicate, message):
        deadline = time.monotonic()+5
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                pass
            time.sleep(0.04)
        raise AssertionError(message)

    def click(rect):
        xdo("mousemove", "--window", window, round(rect[0]+rect[2]/2), round(rect[1]+rect[3]/2))
        xdo("click", 1)

    def visible_members():
        bounds = geometry()
        panel = bounds["members"]
        return {key: rect for key, rect in bounds.items() if key.startswith("member-@")
                and rect[0] < panel[0]+panel[2] and rect[0]+rect[2] > panel[0]
                and rect[1] >= panel[1] and rect[1]+rect[3] <= panel[1]+panel[3]+1}

    xdo("windowactivate", "--sync", window)
    wait(lambda: len(visible_members()) >= 2, "Le bandeau n’affiche pas ses membres")
    bounds = geometry()
    panel, search = bounds["members"], bounds["members-search"]
    assert abs(panel[3]-98) < 2, panel
    assert search[1] < panel[1]+10 and search[2] <= 242, "La recherche consomme encore une seconde ligne"
    assert all(abs(rect[3]-34) < 1 for rect in visible_members().values()), "Les cartes ne sont pas compactes"
    if log.stem.endswith("large"):
        assert len(visible_members()) < 30, "La grande liste n’est pas virtualisée"
        click(search)
        xdo("type", "--window", window, "--clearmodifiers", "@member-1499:")
        wait(lambda: set(visible_members()) == {"member-@member-1499:sion.test"}, "Le dernier membre n’est pas trouvé dans le bandeau")
    subprocess.run(["import", "-window", window, str(destination/f"{log.stem}-checked.png")], check=True, timeout=8)

    # The fixture is already connected to a fake voice room: settings used to
    # disappear precisely in this state. Never log into a Matrix account here.
    settings = geometry()["profile-settings"]
    viewport = geometry()["workspace"]
    assert settings[1] >= 0 and settings[1]+settings[3] < viewport[3], "Paramètres est coupé sous Sourdine"
    click(settings)
    wait(lambda: "settings-panel" in geometry(), "Paramètres ne s’ouvre pas pendant un appel")
    print(f"OK {log.stem}: membres visibles, recherche dans l’en-tête, cartes 34 px, Paramètres en appel", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/members"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ["parity-members-band-top", "parity-members-band-bottom", "parity-members-band-large"]:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
