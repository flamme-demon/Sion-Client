#!/usr/bin/env python3
"""Shortcuts of the sounds and memes, and keys that mute the boards.

`parity-board-shortcuts` and `parity-board-shortcuts-en`: soundboard on the right, meme board in
the bottom band, four shortcuts set (fictitious data), muting the soundboard on Ctrl+F7.

- the keys are shown on the cards;
- right click → "Assign a shortcut…" opens the capture; plain key, Mute key and shortcut of the
  application refused, key of another sound offered as "Replace", free key saved;
- "Replace" removes it from the other sound, Escape closes, "Remove the shortcut" of the menu
  removes it, "Delete" is in the menu;
- in the window (global shortcuts missing from the preview), F6 plays its sound, Ctrl+F7 mutes
  then restores the soundboard;
- Settings → Shortcuts: toggles, list of the sounds and memes, system refusal reported, removal of
  a line, conflict refused for a toggle.

To run under a private Xvfb: python3 build-scripts/run-gpui-headless.py python3
build-scripts/check-gpui-board-shortcuts.py
"""
import importlib.util
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
BINARY = ROOT / "src-tauri/target/debug/sion-gpui"


def exercise(window, process, log, destination):
    scenario = destination.name
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def state():
        return f.status()["board_shortcuts"]

    def keys():
        return {(entry["id"], entry["key"]) for entry in state()["list"]}

    def capture(name):
        time.sleep(0.3)
        subprocess.run(["import", "-window", window, str(destination / f"{scenario}-{name}.png")],
                       check=True, timeout=10)

    def right_click(name):
        f.wait(lambda: name in layout(), f"Carte absente : {name}")
        rect = layout()[name]
        f.point(rect[0] + rect[2] / 2, rect[1] + min(rect[3] / 2, 24))
        f.xdo("click", 3)

    def menu(card, item, shot=None):
        """Right click on the card, then the `item` entry of the menu. The probes
        of a closed menu stay in the geometry: wait until that of the entry is
        set again near the new right click.
        """
        right_click(f"board-card-{card}")
        rect = layout()[f"board-card-{card}"]
        x, y = rect[0] + rect[2] / 2, rect[1] + min(rect[3] / 2, 24)

        def near():
            probe = layout()[f"board-menu-{item}"]
            return abs(probe[0] - x) < 260 and -40 < probe[1] - y < 260 or abs(probe[0] + probe[2] - x) < 260
        f.wait(lambda: f"board-menu-{item}" in layout() and near(), f"Menu sans « {item} » : {card}")
        time.sleep(0.25)
        if shot:
            capture(shot)
        f.click(f"board-menu-{item}")

    def issue():
        return (state()["capture"] or {}).get("issue")

    def press(key, expected, message):
        f.key(key)
        f.wait(lambda: state()["capture"] and state()["capture"]["key"] is not None
               and expected(issue()), message)

    # The keys on the cards.
    f.wait(lambda: all(f"board-keycap-{id}" in layout()
                       for id in ("$sound-sc-0", "$sound-sc-1", "$sound-sc-2", "$meme-sc-1")),
           "touches absentes des cartes")
    assert "board-keycap-$sound-sc-3" not in layout(), "touche sur une carte sans raccourci"
    for id in ("$sound-sc-0", "$meme-sc-1"):
        card, cap = layout()[f"board-card-{id}"], layout()[f"board-keycap-{id}"]
        assert card[0] <= cap[0] and cap[0] + cap[2] <= card[0] + card[2] + 1, f"touche hors de la carte {id}"
    capture("cards")

    # Capture : refus, conflit, touche libre.
    menu("$sound-sc-3", "shortcut")
    f.wait(lambda: (state()["capture"] or {}).get("id") == "$sound-sc-3"
           and "board-shortcut-state-waiting" in layout(), "la capture ne s'ouvre pas")
    assert "board-menu-delete" in layout(), "Supprimer absent du menu"
    capture("capture-waiting")
    press("a", lambda value: value == "Bare", "touche simple acceptée")
    f.wait(lambda: "board-shortcut-state-refused" in layout(), "état « refusé » absent")
    capture("capture-bare")
    press("F9", lambda value: value and value.startswith("Fixed"), "touche de Sourdine acceptée")
    press("ctrl+k", lambda value: value == "Reserved", "raccourci de l'application accepté")
    press("ctrl+2", lambda value: value and value.startswith("Taken"), "conflit avec Bravo ! non signalé")
    f.wait(lambda: "board-shortcut-state-taken" in layout(), "état « prise » absent")
    capture("capture-taken")
    press("ctrl+3", lambda value: value is None, "touche libre refusée")
    f.wait(lambda: "board-shortcut-state-free" in layout(), "état « libre » absent")
    capture("capture-free")
    f.click("board-shortcut-save")
    f.wait(lambda: state()["capture"] is None and ("$sound-sc-3", "ctrl-3") in keys(),
           "la touche libre n'est pas enregistrée")
    f.wait(lambda: "board-keycap-$sound-sc-3" in layout(), "la nouvelle touche n'apparaît pas sur la carte")

    # Replace: Ctrl+2 goes from one sound to the other.
    menu("$sound-sc-4", "shortcut")
    f.wait(lambda: (state()["capture"] or {}).get("id") == "$sound-sc-4", "la capture ne s'ouvre pas")
    press("ctrl+2", lambda value: value and value.startswith("Taken"), "conflit non signalé")
    f.click("board-shortcut-save")
    f.wait(lambda: ("$sound-sc-4", "ctrl-2") in keys()
           and not any(id == "$sound-sc-1" for id, _ in keys()), "Remplacer ne retire pas l'ancienne touche")
    f.wait(lambda: "board-keycap-$sound-sc-1" not in layout(), "l'ancienne touche reste sur sa carte")

    # Escape closes without changing anything; the menu removes a shortcut.
    before = keys()
    menu("$sound-sc-5", "shortcut")
    f.wait(lambda: (state()["capture"] or {}).get("id") == "$sound-sc-5", "la capture ne s'ouvre pas")
    f.key("Escape")
    f.wait(lambda: state()["capture"] is None, "Échap ne ferme pas la capture")
    assert keys() == before, "Échap a modifié les raccourcis"
    menu("$sound-sc-0", "remove-shortcut", shot="menu")
    f.wait(lambda: not any(id == "$sound-sc-0" for id, _ in keys()), "Retirer le raccourci sans effet")
    f.wait(lambda: "board-keycap-$sound-sc-0" not in layout(), "la touche retirée reste sur la carte")

    # In the window: F6 plays its sound, Ctrl+F7 mutes and restores.
    f.key("F6")
    f.wait(lambda: "board-sound:$sound-sc-2" in state()["log"], "F6 ne joue pas son son")
    f.key("ctrl+F7")
    f.wait(lambda: state()["soundboard_enabled"] is False, "Ctrl+F7 ne coupe pas la soundboard")
    capture("soundboard-off")
    f.key("ctrl+F7")
    f.wait(lambda: state()["soundboard_enabled"] is True, "Ctrl+F7 ne rétablit pas la soundboard")
    # Cue recorded, never played by the preview (audio output of the session).
    cues = [entry for entry in state()["log"] if entry.startswith("cue:")]
    assert cues == ["cue:mute", "cue:unmute"], cues

    # Settings → Shortcuts.
    f.key("ctrl+comma")
    f.wait(lambda: f.status()["settings"] is not None, "Paramètres absents")
    name = "settings-nav-shortcuts"
    f.click(name)
    f.wait(lambda: (f.status()["settings"] or {}).get("section") == "shortcuts", "rubrique Raccourcis absente")
    f.wait(lambda: "record-shortcut-toggle-sound" in layout() and "clear-shortcut-toggle-sound" in layout(),
           "ligne Couper la soundboard absente")
    assert "clear-shortcut-toggle-meme" not in layout(), "croix sur une bascule sans touche"
    for key in ("sound-$sound-sc-2", "sound-$sound-sc-3", "sound-$sound-sc-4", "meme-$meme-sc-1"):
        f.wait(lambda key=key: f"settings-board-key-{key}" in layout(), f"ligne absente : {key}")
    f.click("settings-board-key-meme-$meme-sc-1", parent="settings-scroll-area")
    capture("settings")
    f.wait(lambda: (state()["capture"] or {}).get("id") == "$meme-sc-1", "Changer n'ouvre pas la capture")
    f.key("Escape")
    f.wait(lambda: state()["capture"] is None, "Échap ne ferme pas la capture")
    f.click("settings-board-remove-sound-$sound-sc-3", parent="settings-scroll-area")
    f.wait(lambda: not any(id == "$sound-sc-3" for id, _ in keys()), "le retrait depuis les Paramètres échoue")
    f.wait(lambda: "settings-board-key-sound-$sound-sc-3" not in layout(), "la ligne retirée reste affichée")
    # A toggle takes neither the key of a sound nor that of the other toggle.
    f.click("record-shortcut-toggle-meme", parent="settings-scroll-area")
    f.wait(lambda: f.status()["recording"] == "toggle-meme", "capture de la bascule absente")
    f.key("ctrl+F7")
    time.sleep(0.4)
    assert state()["memeboard"] == "", "la bascule a pris la touche de l'autre"
    f.key("ctrl+2")
    time.sleep(0.4)
    assert state()["memeboard"] == "", "la bascule a pris la touche d'un son"
    f.key("ctrl+F8")
    f.wait(lambda: state()["memeboard"] == "ctrl-f8", "la bascule n'enregistre pas sa touche")
    f.wait(lambda: "clear-shortcut-toggle-meme" in layout(), "croix absente après attribution")
    f.click("clear-shortcut-toggle-meme", parent="settings-scroll-area")
    f.wait(lambda: state()["memeboard"] == "", "la croix ne retire pas la touche")
    capture("settings-after")
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print(f"OK {scenario} : cartes, capture (refus, conflit, remplacement, Échap), menu, "
          "touches dans la fenêtre, bascule et Paramètres", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/board-shortcuts"
    destination.mkdir(parents=True, exist_ok=True)
    wanted = sys.argv[1:] or ["board-shortcuts", "board-shortcuts-en"]
    for scenario in ("board-shortcuts", "board-shortcuts-en"):
        if scenario in wanted:
            target = destination / scenario
            target.mkdir(exist_ok=True)
            feedback.ui.run_scenario(BINARY, target, f"parity-{scenario}", exercise=exercise)
