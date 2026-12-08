#!/usr/bin/env python3
"""Fils de discussion (`m.thread`), affichage Conversation.

`parity-threads` et `parity-threads-en` : un fil de quatre réponses lancé par
Camille, un message ordinaire de Sam au milieu, une réponse dont le départ
n'est pas chargé (données fictives).

- chaque réponse du fil porte « Fil de Camille » au-dessus de sa bulle, la
  réponse orpheline « Dans un fil », ni le départ ni Sam n'en ont ;
- le repli `is_falling_back` ne s'affiche pas en citation, la vraie réponse à
  Lou garde la sienne ;
- le départ porte « 4 réponses dans ce fil », un clic mène à la dernière
  réponse ; un clic sur le nom du fil mène au départ ;
- Répondre à une réponse du fil, ou au départ, annonce « Reste dans le fil de
  Camille » dans la saisie ; Répondre à Sam ne l'annonce pas.

À lancer sous Xvfb privé :
    python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-threads.py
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

FIL = ["threads-1", "threads-2", "threads-3", "threads-5"]


def exercise(window, process, log, destination):
    scenario = destination.name
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def capture(name):
        time.sleep(0.3)
        subprocess.run(["import", "-window", window, str(destination / f"{scenario}-{name}.png")],
                       check=True, timeout=10)

    def reply_to(message):
        """Le bouton Répondre est le second de la rangée d'actions."""
        key = f"message-actions-row-{message}"
        f.wait(lambda: key in layout(), f"actions absentes : {message}")
        x, y, w, h = layout()[key]
        f.point(x + w * 0.75, y + h / 2)
        f.xdo("click", 1)
        f.wait(lambda: f.status()["reply"] == f"${message}", f"Répondre n'a pas visé {message}")

    def cancel():
        f.click("cancel-reply")
        f.wait(lambda: f.status()["reply"] is None, "la réponse ne s'annule pas")

    # Le fil s'ouvre sur la fin : les dernières réponses d'abord.
    f.wait(lambda: all(f"thread-tag-{m}" in layout() for m in ("threads-3", "threads-5")),
           "nom du fil absent d'une réponse")
    f.wait(lambda: "thread-tag-threads-6" in layout(), "réponse orpheline sans nom de fil")
    assert "thread-tag-threads-4" not in layout(), "Sam n'est pas dans un fil"
    for repli in ("threads-5", "threads-6"):
        assert f"reply-{repli}" not in layout(), f"repli affiché en citation : {repli}"
    assert "reply-threads-3" in layout(), "la vraie réponse à Lou a perdu sa citation"
    capture("fin")

    # Le nom du fil mène au départ, qui défile dans la vue avec ses réponses.
    f.click("thread-tag-threads-5")
    f.wait(lambda: f.status()["highlight"] == "$threads-0", "le nom du fil ne mène pas au départ")
    f.wait(lambda: "thread-summary-threads-0" in layout(), "résumé absent sous le départ")
    f.wait(lambda: all(f"thread-tag-{m}" in layout() for m in FIL), "nom du fil absent d'une réponse")
    assert "thread-tag-threads-0" not in layout(), "le départ n'est pas une réponse de fil"
    assert not any(k.startswith("thread-summary-") and k != "thread-summary-threads-0" for k in layout()), \
        "résumé posé ailleurs que sous le départ"
    for repli in ("threads-1", "threads-2"):
        assert f"reply-{repli}" not in layout(), f"repli affiché en citation : {repli}"
    capture("depart")
    f.click("thread-summary-threads-0")
    f.wait(lambda: f.status()["highlight"] == "$threads-5", "le résumé ne mène pas à la dernière réponse")

    f.click("thread-tag-threads-5")
    f.wait(lambda: f.status()["highlight"] == "$threads-0", "retour au départ impossible")
    reply_to("threads-2")
    f.wait(lambda: "composer-thread-hint" in layout(), "la saisie n'annonce pas le fil")
    capture("saisie-fil")
    cancel()
    f.wait(lambda: "composer-thread-hint" not in layout(), "l'annonce du fil reste après annulation")
    reply_to("threads-0")
    f.wait(lambda: "composer-thread-hint" in layout(), "répondre au départ n'annonce pas le fil")
    cancel()
    f.click("thread-summary-threads-0")
    f.wait(lambda: f.status()["highlight"] == "$threads-5", "retour à la fin impossible")
    reply_to("threads-4")
    time.sleep(0.5)
    assert "composer-thread-hint" not in layout(), "répondre à un message ordinaire annonce un fil"
    capture("saisie-ordinaire")
    cancel()
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print(f"OK {scenario} : noms de fil, replis sans citation, résumé, sauts, saisie", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/threads"
    destination.mkdir(parents=True, exist_ok=True)
    wanted = sys.argv[1:] or ["threads", "threads-en"]
    for scenario in ("threads", "threads-en"):
        if scenario in wanted:
            target = destination / scenario
            target.mkdir(exist_ok=True)
            feedback.ui.run_scenario(BINARY, target, f"parity-{scenario}", exercise=exercise)
