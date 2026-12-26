#!/usr/bin/env python3
"""Avatar, name and mention in the thread: one click, left or right, opens the profile card of the
person; the menu of the message stays on the rest of the line.

python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-author-profile.py
"""
import importlib.util
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = Path(log.name).stem
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(.4)
    layout = lambda: f.load("preview-layout.json")
    message_menu = f.profile / "preview-message-menu-phase.json"

    def click(name, button):
        f.wait(lambda: name in layout(), "Absent : " + name)
        x, y, width, height = f.bounds(name)
        f.point(x + width / 2, y + min(height / 2, 18))
        time.sleep(.1)
        f.xdo("click", button)

    def opens(name, user):
        for button in (3, 1):
            click(name, button)
            f.wait(lambda: (f.status()["member_menu"] or {}).get("user") == user, f"{name}, bouton {button} : pas de carte de {user}")
            time.sleep(.2)
            assert not message_menu.exists(), f"{name} ouvre aussi le menu du message"
            if button == 3:
                f.capture(f"{scenario}-{name.split('-')[0]}")
            f.xdo("key", "--window", window, "Escape")
            f.wait(lambda: f.status()["member_menu"] is None, "Échap ne ferme pas la carte")

    if scenario == "parity-message-delete":
        opens("avatar-preview-1", "@alex:sion.test")
        opens("author-preview-1", "@alex:sion.test")
        click("message-body-preview-1", 3)
        f.wait(message_menu.exists, "Le menu du message a disparu")
        assert f.status()["member_menu"] is None
        print("OK avatar et nom : carte de profil ; bulle : menu du message", flush=True)
    else:
        f.wait(lambda: any(key.startswith("mention-") for key in layout()), "Aucune mention")
        # First message of the thread: out of sight when the window opens at the
        # bottom.
        f.point(900, 400)
        f.xdo("click", "--repeat", 20, "--delay", 20, 4)
        time.sleep(.6)
        opens(next(key for key in layout() if key.startswith("mention-")), "@picsou:sion.test")
        print("OK mention : carte de profil", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/author-profile"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ("parity-message-delete", "parity-chat-formatted"):
        feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
