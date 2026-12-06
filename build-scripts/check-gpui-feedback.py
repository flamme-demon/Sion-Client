#!/usr/bin/env python3
"""Exercise the November 8 account, rail, vocal wave and background regressions.

Run with run-gpui-headless.py: all windows, focus changes and synthetic gestures
stay on the private display. Fixtures never log in or capture audio.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


class Fixture:
    def __init__(self, window, process, log, destination):
        self.window, self.process, self.destination = window, process, destination
        self.profile = Path(next(line.split(": ", 1)[1] for line in log.read_text().splitlines()
                                 if line.startswith("sion-preview-profile: ")))
        assert self.profile.name.startswith("sion-gpui-preview-")

    def load(self, name):
        return json.loads((self.profile / name).read_text())

    def bounds(self, name):
        return self.load("preview-layout.json")[name]

    def status(self):
        return self.load("preview-interactions.json")

    def wait(self, predicate, message):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline and self.process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, json.JSONDecodeError, subprocess.CalledProcessError):
                pass
            time.sleep(.05)
        raise AssertionError(message)

    def xdo(self, *args):
        return subprocess.check_output(["xdotool", *map(str, args)], text=True, timeout=5).strip()

    def key(self, key):
        self.xdo("key", "--window", self.window, "--clearmodifiers", key)

    def point(self, x, y):
        self.xdo("mousemove", "--window", self.window, round(x), round(y))
        time.sleep(.12)

    def click(self, name, parent=None):
        self.wait(lambda: name in self.load("preview-layout.json"), f"Contrôle absent : {name}")
        notches = 0
        if parent:
            for _ in range(65):
                try:
                    b, p = self.bounds(name), self.bounds(parent)
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    time.sleep(.05)
                    continue
                if p[1]+12 <= b[1] and b[1]+b[3] <= p[1]+p[3]-12:
                    break
                self.point(p[0]+p[2]/2, p[1]+p[3]-35)
                self.xdo("click", 5 if b[1] > p[1]+12 else 4)
                notches += 1
                time.sleep(.08)
            else:
                raise AssertionError(f"Contrôle inaccessible : {name}")
        if notches:
            # Les notches de molette continuent de défiler quelques frames
            # après la dernière : le premier rectangle relu décrit encore
            # l'ancien décalage. Viser avant que la géométrie ne se pose
            # envoyait le clic à l'ancienne ordonnée (menu jamais ouvert,
            # puis « liste des salons rattachables absente », alors que le
            # bouton était publié 102 px plus haut).
            previous = None
            deadline = time.monotonic()+3
            while time.monotonic() < deadline:
                frame = int((self.profile/"preview-frame-count").read_text())
                try:
                    current = self.bounds(name)
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    current = None
                if current is not None and previous is not None \
                        and previous[0] < frame and previous[1] == current:
                    break
                previous = (frame, current)
                time.sleep(.04)
        for _ in range(20):
            # The layout trace is published by prepaint canvases; a redraw may
            # briefly clear a dynamic row before its new bounds are recorded.
            try:
                b = self.bounds(name)
                self.point(b[0]+b[2]/2, b[1]+b[3]/2)
                if b == self.bounds(name):
                    break
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.05)
        else:
            raise AssertionError(f"Contrôle instable : {name}")
        self.xdo("click", 1)
        time.sleep(.18)

    def capture(self, name):
        time.sleep(.2)
        path = self.destination / (name+".png")
        subprocess.run(["import", "-window", self.window, str(path)], check=True, timeout=10)
        return path


def account_and_rail(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    # The expanded fixture deliberately has different source/name orders.
    initial = f.load("preview-layout.json")
    full = sorted((k.removeprefix("channel-row-"), b[1]) for k, b in initial.items()
                  if k.startswith("channel-row-"))
    full = [k for k, _ in sorted(full, key=lambda item: item[1])]
    b = f.bounds("profile")
    f.point(b[0]+70, b[1]+25)
    f.xdo("click", 1)
    f.wait(lambda: "name" in f.status()["fields"] and "account-popover" in f.load("preview-layout.json"), "Le panneau Compte ne s’ouvre pas")
    p, a = f.bounds("account-popover"), f.bounds("profile")
    assert abs(p[0]-a[0]) < 2 and p[1]+p[3] <= a[1], "Compte n’est pas ancré au profil"
    f.capture("account-profile")
    f.click("account-name", "account-popover")
    f.key("ctrl+a")
    f.xdo("type", "--window", window, "--clearmodifiers", "Profil de controle")
    f.wait(lambda: f.status()["fields"]["name"] == "Profil de controle", "Nom non éditable")
    f.click("account-save-name", "account-popover")
    f.wait(lambda: f.load("preview-settings-action.json")["action"] == "account-name", "Enregistrement du nom absent")
    f.click("account-banner", "account-popover")
    banner = f.bounds("account-banner")
    assert abs(banner[2]/banner[3]-3.) < .12, "La bannière n’utilise pas le ratio 3:1"
    f.wait(lambda: f.load("preview-settings-action.json") == {"action":"account-banner", "key":"pick"}, "Choix de bannière absent")
    # L'aperçu ouvre l'éditeur 3:1 sur une image fixe : Échap le referme,
    # sinon le clic suivant ne sert qu'à fermer son voile.
    f.wait(lambda: "image-cropper" in f.load("preview-layout.json"), "Éditeur de bannière absent")
    f.key("Escape")
    f.wait(lambda: "image-cropper" not in f.load("preview-layout.json"), "Échap ne ferme pas l’éditeur de bannière")
    f.click("account-password", "account-popover")
    f.wait(lambda: "old" in f.status()["fields"], "Formulaire de mot de passe absent")
    f.key("Escape")
    f.wait(lambda: f.status()["fields"].get("name") == "Profil de controle", "Échap ne rend pas le compte")
    f.click("account-devices", "account-popover")
    f.wait(lambda: not f.status()["fields"], "La page Appareils ne s’ouvre pas")
    f.click("account-back", "account-popover")
    f.wait(lambda: "name" in f.status()["fields"], "Retour Compte absent")
    f.click("account-delete", "account-popover")
    f.wait(lambda: "password" in f.status()["fields"], "Formulaire de suppression absent")
    f.capture("account-delete-form")
    f.key("Escape")
    f.wait(lambda: "name" in f.status()["fields"], "Échap ne rend pas le compte après suppression annulée")
    f.key("Escape")
    f.wait(lambda: not f.status()["fields"], "Compte ne se ferme pas")
    f.key("ctrl+b")
    f.wait(lambda: f.load("preferences.json")["layout"]["sidebar_mode"] == "rail", "Rail non ouvert")
    f.wait(lambda: "compact-people-!preview-3:sion.test" in f.load("preview-layout.json"), "Avatars absents du rail")
    current = f.load("preview-layout.json")
    rail = [(k.removeprefix("compact-room-"), b[1]) for k, b in current.items() if k.startswith("compact-room-")]
    assert full == [k for k, _ in sorted(rail, key=lambda item: item[1])], "Les salons changent d’ordre en réduit"
    icon, people = f.bounds("compact-icon-!preview-3:sion.test"), f.bounds("compact-people-!preview-3:sion.test")
    assert icon[2] >= 18 and icon[3] >= 18 and icon[1]+icon[3] <= people[1], "Le logo du salon doit rester au-dessus des avatars"
    assert people[3] >= 18, "Les avatars sont comprimés"
    f.capture("rail-icon-and-people")
    f.point(700, 300)
    print("OK Compte : ancrage, nom/bannière simulés, pages et retours ; rail : ordre stable, logo et avatars en dessous", flush=True)


def wave(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    key = "voice-wave-@camille:sion.test"
    f.wait(lambda: key in f.load("preview-layout.json"), "Indicateur vocal absent")
    initial = f.load("preview-layout.json")
    box = f.bounds(key)
    assert box[2:] == [16., 16.], box
    rows = {k: b for k, b in initial.items() if k.startswith("member-@")}
    assert rows, "Membres absents"
    crops = set()
    area = (round(box[0]), round(box[1]), round(box[0]+box[2]), round(box[1]+box[3]))
    for i in range(6):
        path = f.capture(f"wave-{i}")
        with Image.open(path) as frame:
            crops.add(frame.convert("RGB").crop(area).tobytes())
        assert {k: f.bounds(k) for k in rows} == rows, "L’animation déplace une carte de membre"
        assert f.bounds(key) == box, "La boîte de l’indicateur bouge"
        time.sleep(.13)
    assert len(crops) >= 2, "Les barres ne s’animent pas pendant la parole"
    print("OK animation vocale : plusieurs états, boîte 16×16 et positions des membres fixes", flush=True)


def background(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    f.wait(lambda: f.status()["background_ticks"] >= 3, "Le fond animé ne démarre pas")
    f.wait(lambda: f.status()["texture_reuses"] >= 2, "La texture vidéo n’est pas réutilisée")
    # Reusing the GPU key must still display new pixels. The middle of the chat
    # panel contains the solid-color fixture, away from text/rounded borders.
    chat = f.bounds("chat")
    pixels = set()
    # Irregular intervals avoid repeatedly sampling the same phase of the
    # 300 ms fixture (capture itself already waits and costs some time).
    for index, delay in enumerate((.017, .061, .113, .179, .227, .041, .097, .153)):
        path = f.capture(f"background-frame-{index}")
        with Image.open(path) as frame:
            pixels.add(frame.convert("RGB").getpixel((round(chat[0]+chat[2]*.85),round(chat[1]+chat[3]*.6))))
        time.sleep(delay)
    assert len(pixels) > 1, "La clé GPU est réutilisée mais les pixels restent figés"
    other = subprocess.Popen(["xmessage", "-title", "Sion Focus Test", "-geometry", "200x80+1500+10", "Focus de contrôle"],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        # Xt's xmessage does not set _NET_WM_PID without a window manager.
        # This title is unique on our private display.
        f.wait(lambda: f.xdo("search", "--onlyvisible", "--name", "^Sion Focus Test$"), "Fenêtre de focus absente")
        other_window = f.xdo("search", "--onlyvisible", "--name", "^Sion Focus Test$").splitlines()[0]
        f.xdo("windowfocus", "--sync", other_window)
        f.wait(lambda: not f.status()["window_active"], "La fenêtre Sion reste active")
        before = f.status()["background_ticks"]
        f.wait(lambda: f.status()["background_ticks"] >= before+4, "Le fond s’arrête quand la fenêtre visible perd le focus")
        assert f.xdo("getwindowfocus") == other_window, "Le test a repris le focus"
        f.capture("background-without-focus")
        print("OK fond animé : lecture continue dans la fenêtre visible sans focus", flush=True)
    finally:
        other.terminate()
        other.wait(timeout=5)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    cases = {"account-rail": ("parity-voice-roster", account_and_rail),
             "wave": ("parity-wave", wave), "background": ("parity-background-focus", background)}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cases", nargs="*", choices=cases, default=list(cases))
    args = parser.parse_args()
    destination = ROOT / "sion-gpui/artifacts/feedback-nov8"
    destination.mkdir(parents=True, exist_ok=True)
    for name in args.cases:
        scenario, exercise = cases[name]
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
