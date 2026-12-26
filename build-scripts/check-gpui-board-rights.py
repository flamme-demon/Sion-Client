#!/usr/bin/env python3
"""Soundboard/meme board cards: the actions follow the rights.

The preview fixtures have a single author (`@apercu:sion.test`, editor of the
board): they prove that the pencil **and** the bin are rendered for an editor on
both boards, and that the pencil opens the editor. A second author, a member
without rights and a moderator of the active room but not of the board are
covered by the pure tests of `sion-gpui/src/ui/boards.rs`.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-soundboard", "parity-memeboard")


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = log.stem
    meme = "memeboard" in scenario
    panel = "memeboard" if meme else "soundboard"
    prefix = "$meme-" if meme else "$sound-"
    card = f"board-card-{prefix}0"
    edit = f"board-edit-action-{prefix}0"
    delete = f"board-delete-action-{prefix}0"

    f.wait(lambda: card in f.load("preview-layout.json"), f"Carte absente : {card}")
    # The actions are hidden without a hover (`group_hover`): their rectangles
    # only exist once the card is hovered.
    for _ in range(30):
        try:
            bounds = f.bounds(card)
            f.point(bounds[0] + bounds[2] / 2, bounds[1] + bounds[3] / 2)
            time.sleep(.2)
            layout = f.load("preview-layout.json")
            if edit in layout and delete in layout:
                break
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            pass
    else:
        raise AssertionError(f"Actions absentes au survol : {edit} / {delete}")

    edit_bounds = layout[edit]
    delete_bounds = layout[delete]
    assert edit_bounds[2] >= 20 and delete_bounds[2] >= 20, (edit_bounds, delete_bounds)
    assert delete_bounds[0] >= edit_bounds[0] + edit_bounds[2] - 1, (
        "La corbeille recouvre le crayon",
        edit_bounds,
        delete_bounds,
    )
    f.capture(f"{panel}-actions-redacteur")

    # Bin: compact confirmation, fitted to its content (no gap under the
    # buttons), with "Cancel" and a delete button.
    f.click(delete)
    f.wait(lambda: "dialog" in f.load("preview-layout.json") and "submit-form" in f.load("preview-layout.json"),
           "La corbeille n'ouvre pas la confirmation")
    time.sleep(.6)
    f.capture(f"{panel}-suppression")
    # The "dialog" probe is purged then painted again at each frame. Measure the
    # three rectangles on one complete publication of the trace.
    def confirmation_ready():
        nonlocal layout
        layout = f.load("preview-layout.json")
        return all(k in layout for k in ("dialog", "submit-form", "cancel-form"))

    f.wait(confirmation_ready, "Rectangles de confirmation incomplets")
    dialog, submit, cancel = layout["dialog"], layout["submit-form"], layout["cancel-form"]
    gap = dialog[1] + dialog[3] - (submit[1] + submit[3])
    assert gap <= 28, ("Vide sous les boutons de la confirmation", gap, dialog, submit)
    assert abs(submit[3] - cancel[3]) <= 1 and submit[3] >= 32, ("Boutons inégaux", submit, cancel)
    assert submit[0] > cancel[0], ("Supprimer doit suivre Annuler", cancel, submit)
    f.click("cancel-form")
    f.wait(lambda: not f.status().get("blocking_overlay"), "Annuler ne ferme pas la confirmation")
    time.sleep(.4)
    for _ in range(30):
        bounds = f.bounds(card)
        f.point(bounds[0] + bounds[2] / 2, bounds[1] + bounds[3] / 2)
        time.sleep(.2)
        if edit in f.load("preview-layout.json"):
            break

    f.click(edit)
    f.wait(lambda: "board-edit-dialog" in f.load("preview-layout.json"),
           "Le crayon n'ouvre pas l'éditeur")
    f.capture(f"{panel}-editeur")
    print(f"OK {panel}: crayon + corbeille pour un rédacteur, éditeur ouvert", flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    destination = ROOT / "sion-gpui/artifacts/board-rights"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in SCENARIOS:
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise
        )
