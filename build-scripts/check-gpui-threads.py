#!/usr/bin/env python3
"""Fils de discussion (`m.thread`) : affichages Conversation et Fils à part,
module Fils, réglage de Paramètres › Disposition.

`parity-threads`, `parity-threads-en` et `parity-threads-separate` : un fil
de quatre réponses lancé par Camille, un message ordinaire de Sam au milieu,
une réponse dont le départ n'est pas chargé (données fictives).

Conversation :
- chaque réponse du fil porte « Fil de Camille » au-dessus de sa bulle, la
  réponse orpheline « Dans un fil », ni le départ ni Sam n'en ont ;
- le repli `is_falling_back` ne s'affiche pas en citation, la vraie réponse à
  Lou garde la sienne ;
- un clic sur le nom du fil ouvre le fil dans le module Fils : départ,
  réponses, saisie ; un envoi y part au fil, sans viser de réponse ;
- la flèche revient à la liste des fils, la plus récemment active en haut ;
- Répondre à une réponse du fil, ou au départ, annonce « Reste dans le fil de
  Camille » dans la saisie ; Répondre à Sam ne l'annonce pas ;
- « 4 réponses dans ce fil » sous le départ ouvre aussi le fil.

Fils à part : les réponses quittent le salon, le résumé reste sous le départ ;
Répondre à Sam lance un fil sur son message, l'envoi reste hors du salon.

Paramètres › Disposition : les cartes Conversation et Fils à part changent
l'affichage enregistré.

À lancer sous Xvfb privé :
    python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-threads.py
"""
import importlib.util
import json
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


class Thread:
    def __init__(self, window, process, log, destination):
        self.scenario = destination.name
        self.window = window
        self.destination = destination
        self.f = feedback.Fixture(window, process, log, destination)

    def layout(self):
        return self.f.load("preview-layout.json")

    def threads(self):
        return self.f.status()["threads"]

    def capture(self, name):
        time.sleep(0.3)
        subprocess.run(["import", "-window", self.window, str(self.destination / f"{self.scenario}-{name}.png")],
                       check=True, timeout=10)

    def reveal(self, key, parent="chat-message-list"):
        """Fait défiler la liste du salon jusqu'à `key`, peinte ou non."""
        f = self.f
        for _ in range(120):
            try:
                b, p = f.bounds(key), f.bounds(parent)
            except KeyError:
                p = f.bounds(parent)
                f.point(p[0] + p[2] / 2, p[1] + p[3] / 2)
                f.xdo("click", 4)
                time.sleep(.08)
                continue
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(.05)
                continue
            if p[1] + 12 <= b[1] and b[1] + b[3] <= p[1] + p[3] - 12:
                time.sleep(.3)
                return
            f.point(p[0] + p[2] / 2, p[1] + p[3] / 2)
            f.xdo("click", 5 if b[1] > p[1] + 12 else 4)
            time.sleep(.08)
        raise AssertionError(f"{key} hors de la vue")

    def press_reply(self, message):
        """Le bouton Répondre est le second de la rangée d'actions."""
        key = f"message-actions-row-{message}"
        self.reveal(key)
        x, y, w, h = self.layout()[key]
        self.f.point(x + w * 0.75, y + h / 2)
        self.f.xdo("click", 1)

    def reply_to(self, message):
        self.press_reply(message)
        self.f.wait(lambda: self.f.status()["reply"] == f"${message}", f"Répondre n'a pas visé {message}")

    def cancel(self):
        self.f.click("cancel-reply")
        self.f.wait(lambda: self.f.status()["reply"] is None, "la réponse ne s'annule pas")

    def opened(self, root, message):
        self.f.wait(lambda: self.threads()["open"] == f"${root}" and self.threads()["panel"], message)
        self.f.wait(lambda: f"thread-view-{root}" in self.layout(), f"fil {root} absent du module")

    def send_in_thread(self, text, root):
        """Saisie du module Fils (déjà focalisée), Entrée : un envoi au fil."""
        self.f.xdo("type", "--window", self.window, "--clearmodifiers", text)
        self.f.wait(lambda: self.threads()["composer"] == text, "la saisie du fil ne reçoit pas le texte")
        self.f.key("Return")
        self.f.wait(lambda: any(p["thread"] == f"${root}" and p["text"] == text and p["reply"] is None
                                for p in self.threads()["pending"]), "envoi au fil absent")
        self.f.wait(lambda: self.threads()["composer"] == "", "la saisie du fil ne se vide pas")
        self.f.wait(lambda: any(k.startswith("thread-pending-") for k in self.layout()),
                    "l'envoi n'apparaît pas dans le fil")


def conversation(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f, layout = t.f, t.layout

    # Le salon s'ouvre sur la fin : les dernières réponses d'abord.
    f.wait(lambda: all(f"thread-tag-{m}" in layout() for m in ("threads-3", "threads-5")),
           "nom du fil absent d'une réponse")
    f.wait(lambda: "thread-tag-threads-6" in layout(), "réponse orpheline sans nom de fil")
    assert "thread-tag-threads-4" not in layout(), "Sam n'est pas dans un fil"
    for repli in ("threads-5", "threads-6"):
        assert f"reply-{repli}" not in layout(), f"repli affiché en citation : {repli}"
    assert "reply-threads-3" in layout(), "la vraie réponse à Lou a perdu sa citation"
    assert t.threads()["view"] == "conversation"
    t.capture("fin")

    # Le nom du fil ouvre le fil dans le module Fils.
    f.click("thread-tag-threads-5")
    t.opened("threads-0", "le nom du fil n'ouvre pas le fil")
    f.wait(lambda: all(f"thread-message-{m}" in layout() for m in FIL), "réponse absente du fil")
    assert "thread-root-threads-0" in layout(), "départ absent du fil"
    for other in ("threads-4", "threads-6"):
        assert f"thread-message-{other}" not in layout(), f"{other} n'est pas dans ce fil"
    t.capture("panneau")

    # Un envoi depuis la saisie du fil part au fil, sans viser de réponse.
    f.click("thread-composer")
    t.send_in_thread("Je confirme", "threads-0")
    t.capture("envoi")

    # La flèche revient à la liste, le fil le plus récemment actif en haut.
    f.click("thread-back")
    f.wait(lambda: t.threads()["open"] is None, "la flèche ne ferme pas le fil")
    f.wait(lambda: all(f"thread-row-{r}" in layout() for r in ("threads-0", "threads-ancien")),
           "fil absent de la liste")
    rows = layout()
    assert rows["thread-row-threads-ancien"][1] < rows["thread-row-threads-0"][1], \
        "le fil le plus récemment actif doit être en haut"
    t.capture("liste")
    f.click("thread-row-threads-ancien")
    t.opened("threads-ancien", "la liste n'ouvre pas le fil")
    assert "thread-message-threads-6" in layout(), "réponse orpheline absente de son fil"

    # Le bouton de l'en-tête ferme et rouvre le module.
    f.click("header-threads")
    f.wait(lambda: not t.threads()["panel"], "le bouton Fils ne ferme pas le module")

    # Répondre : dans le fil pour un message de fil, citation sinon.
    t.reply_to("threads-2")
    f.wait(lambda: "composer-thread-hint" in layout(), "la saisie n'annonce pas le fil")
    t.capture("saisie-fil")
    t.cancel()
    f.wait(lambda: "composer-thread-hint" not in layout(), "l'annonce du fil reste après annulation")
    t.reply_to("threads-0")
    f.wait(lambda: "composer-thread-hint" in layout(), "répondre au départ n'annonce pas le fil")
    t.cancel()
    t.reply_to("threads-4")
    time.sleep(0.5)
    assert "composer-thread-hint" not in layout(), "répondre à un message ordinaire annonce un fil"
    t.capture("saisie-ordinaire")
    t.cancel()

    # Le résumé sous le départ ouvre le fil.
    t.reveal("thread-summary-threads-0")
    f.click("thread-summary-threads-0")
    t.opened("threads-0", "le résumé n'ouvre pas le fil")
    assert not any(k.startswith("thread-summary-") and k != "thread-summary-threads-0" for k in layout()), \
        "résumé posé ailleurs que sous le départ"
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print(f"OK {t.scenario} : noms de fil, replis, module Fils (fil, envoi, liste), saisie, résumé", flush=True)


def separate(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f, layout = t.f, t.layout

    f.wait(lambda: all(f"message-threads-{i}" in layout() for i in (0, 4)), "départ ou Sam absent du salon")
    assert t.threads()["view"] == "separate"
    for i in (1, 2, 3, 5, 6):
        assert f"message-threads-{i}" not in layout(), f"réponse de fil restée dans le salon : threads-{i}"
    assert not any(k.startswith("thread-tag-") for k in layout()), "nom de fil affiché en Fils à part"
    f.wait(lambda: "thread-summary-threads-0" in layout(), "résumé absent sous le départ")
    t.capture("salon")

    f.click("thread-summary-threads-0")
    t.opened("threads-0", "le résumé n'ouvre pas le fil")
    f.wait(lambda: all(f"thread-message-{m}" in layout() for m in FIL), "réponse absente du fil")

    # Répondre à Sam lance un fil sur son message, la saisie du fil a la main.
    t.press_reply("threads-4")
    t.opened("threads-4", "Répondre à Sam n'ouvre pas de fil")
    assert f.status()["reply"] is None, "Répondre ne doit pas viser le salon en Fils à part"
    t.send_in_thread("On lance un fil", "threads-4")
    time.sleep(0.4)
    assert not any(k.startswith("message-pending-") for k in layout()), "envoi au fil affiché dans le salon"
    t.capture("nouveau-fil")

    # Répondre au départ d'un fil y retourne.
    t.press_reply("threads-0")
    t.opened("threads-0", "Répondre au départ n'ouvre pas son fil")
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print(f"OK {t.scenario} : réponses hors du salon, résumé, fil, nouveau fil depuis Répondre", flush=True)


def settings(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f = t.f

    def view():
        return f.load("preferences.json").get("threads_view")

    f.wait(lambda: "settings-panel" in t.layout(), "la fenêtre Paramètres n'est pas ouverte")
    f.click("settings-nav-layout")
    f.wait(lambda: "settings-threads-conversation" in t.layout(), "réglage des fils absent de Disposition")
    assert view() in (None, "conversation"), "Conversation doit être l'affichage par défaut"
    f.click("settings-threads-separate", parent="settings-scroll-area")
    f.wait(lambda: view() == "separate", "la carte Fils à part ne change pas le réglage")
    t.capture("fils-a-part")
    f.click("settings-threads-conversation", parent="settings-scroll-area")
    f.wait(lambda: view() == "conversation", "la carte Conversation ne change pas le réglage")
    print(f"OK {t.scenario} : réglage Conversation / Fils à part", flush=True)


SCENARIOS = {
    "threads": ("parity-threads", conversation),
    "threads-en": ("parity-threads-en", conversation),
    "threads-separate": ("parity-threads-separate", separate),
    "threads-settings": ("parity-settings", settings),
}

if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/threads"
    destination.mkdir(parents=True, exist_ok=True)
    wanted = sys.argv[1:] or list(SCENARIOS)
    for name, (scenario, exercise) in SCENARIOS.items():
        if name in wanted:
            target = destination / name
            target.mkdir(exist_ok=True)
            feedback.ui.run_scenario(BINARY, target, scenario, exercise=exercise)
