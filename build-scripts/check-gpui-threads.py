#!/usr/bin/env python3
"""Fils de discussion (`m.thread`) : affichages Conversation et Fils à part,
plongée dans un fil, menu Fils, réglage de Paramètres › Disposition.

`parity-threads`, `parity-threads-en`, `parity-threads-separate` et
`parity-threads-dive` : un fil de quatre réponses lancé par Camille (une
réaction, une capture, un fichier), un message ordinaire de Sam au milieu,
une réponse qui me mentionne dans un fil dont le départ n'est pas chargé
(données fictives). Les deux fils sont lus jusqu'à ma réponse.

Conversation :
- chaque réponse du fil porte « Fil de Camille » au-dessus de sa bulle, la
  réponse orpheline « Dans un fil », ni le départ ni Sam n'en ont ;
- le repli `is_falling_back` ne s'affiche pas en citation, la vraie réponse à
  Lou garde la sienne ;
- un clic sur le nom du fil ouvre le fil à la place du salon : en-tête
  « ‹ # Général › Fil de Camille », départ mis en valeur, réponses avec les
  bulles du salon (capture, fichier, réaction), sans nom de fil ;
- la saisie du salon écrit dans le fil (« Répondre dans le fil de
  Camille… ») : l'envoi part au fil ; chaque vue garde son brouillon ;
- la flèche, puis Échap, ramènent au salon ;
- le menu Fils liste les fils, le plus récemment actif en haut, et en ouvre
  un ;
- Répondre à une réponse du fil, ou au départ, annonce « Reste dans le fil de
  Camille » dans la saisie ; Répondre à Sam ne l'annonce pas ;
- « 4 réponses dans ce fil » sous le départ ouvre aussi le fil.

Fils à part : les réponses quittent le salon ; la carte de résumé reste sous
le départ avec « 1 nouvelle » et la dernière réponse, l'en-tête a son point ;
ouvrir le fil le lit et pose « Nouveau » ; « Suivi » se bascule ; Répondre à
Sam lance un fil sur son message, l'envoi reste hors du salon ; une pièce
jointe envoyée depuis le fil part dans le fil ; onglets Tous / Suivis / Non
lus du menu, « @ toi » sur le vieux fil ; en fenêtre étroite le fil occupe
toujours la carte.

Plongée : ouvert pendant que Sam écrivait, le fil montre « 1 nouveau message
dans Général » ; la pastille ramène au salon.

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
        """Fait défiler la liste du salon jusqu'à `key`, peinte ou non. Pas
        encore peinte : on remonte d'abord, puis on redescend."""
        f = self.f
        missing = 0
        for _ in range(160):
            try:
                b, p = f.bounds(key), f.bounds(parent)
            except KeyError:
                p = f.bounds(parent)
                f.point(p[0] + p[2] / 2, p[1] + p[3] / 2)
                f.xdo("click", 4 if missing < 40 else 5)
                missing += 1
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
        """Le bouton Répondre est le second de la rangée d'actions, dans le
        salon ou dans le fil ouvert."""
        key = f"message-actions-row-{message}"
        self.reveal(key, parent="thread-dive" if "thread-dive" in self.layout() else "chat-message-list")
        # Tracé relu en cours de frame : la sonde peut manquer un instant.
        for _ in range(40):
            box = self.layout().get(key)
            if box:
                break
            time.sleep(.05)
        x, y, w, h = box
        self.f.point(x + w * 0.75, y + h / 2)
        self.f.xdo("click", 1)

    def reply_to(self, message):
        self.press_reply(message)
        self.f.wait(lambda: self.f.status()["reply"] == f"${message}", f"Répondre n'a pas visé {message}")

    def cancel(self):
        self.f.click("cancel-reply")
        self.f.wait(lambda: self.f.status()["reply"] is None, "la réponse ne s'annule pas")

    def opened(self, root, message):
        """Le fil `root` est ouvert à la place du salon."""
        self.f.wait(lambda: self.threads()["open"] == f"${root}", message)
        self.f.wait(lambda: f"thread-view-{root}" in self.layout() and "thread-header" in self.layout(),
                    f"fil {root} absent de la carte")
        self.f.wait(lambda: not any(k.startswith("thread-summary-") or k.startswith("thread-tag-")
                                    for k in self.layout()), "le salon reste peint sous le fil")

    def closed(self, message):
        self.f.wait(lambda: self.threads()["open"] is None, message)
        self.f.wait(lambda: "thread-dive" not in self.layout() and "thread-header" not in self.layout(),
                    "le salon ne revient pas")

    def type(self, text):
        self.f.xdo("type", "--window", self.window, "--clearmodifiers", text)
        self.f.wait(lambda: self.threads()["composer"] == text, f"la saisie ne reçoit pas « {text} »")

    def send_in_thread(self, text, root, reply=None):
        """Saisie du salon, fil ouvert, Entrée : un envoi au fil."""
        self.f.click("composer-input")
        self.type(text)
        self.f.key("Return")
        self.f.wait(lambda: any(p["thread"] == f"${root}" and p["text"] == text and p["reply"] == reply
                                for p in self.threads()["pending"]), "envoi au fil absent")
        self.f.wait(lambda: self.threads()["composer"] == "", "la saisie ne se vide pas")
        self.f.wait(lambda: any(k.startswith("message-pending-") for k in self.layout()),
                    "l'envoi n'apparaît pas dans le fil")


def inside(layout, key, parent):
    b, p = layout[key], layout[parent]
    return p[0] - 1 <= b[0] and b[0] + b[2] <= p[0] + p[2] + 1


def conversation(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f, layout = t.f, t.layout
    en = t.scenario.endswith("-en")

    # Le salon s'ouvre sur la fin : les dernières réponses d'abord.
    f.wait(lambda: all(f"thread-tag-{m}" in layout() for m in ("threads-3", "threads-5")),
           "nom du fil absent d'une réponse")
    f.wait(lambda: "thread-tag-threads-6" in layout(), "réponse orpheline sans nom de fil")
    assert "thread-tag-threads-4" not in layout(), "Sam n'est pas dans un fil"
    for repli in ("threads-5", "threads-6"):
        assert f"reply-{repli}" not in layout(), f"repli affiché en citation : {repli}"
    assert "reply-threads-3" in layout(), "la vraie réponse à Lou garde sa citation"
    assert t.threads()["view"] == "conversation"
    room_placeholder = t.threads()["placeholder"]
    t.capture("fin")

    # Un brouillon du salon, puis le nom du fil ouvre le fil à sa place.
    f.click("composer-input")
    t.type("Brouillon du salon")
    f.click("thread-tag-threads-5")
    t.opened("threads-0", "le nom du fil n'ouvre pas le fil")
    f.wait(lambda: t.threads()["composer"] == "", "le brouillon du salon a suivi dans le fil")
    placeholder = t.threads()["placeholder"]
    expected = "Reply in Camille’s thread…" if en else "Répondre dans le fil de Camille…"
    assert placeholder == expected, placeholder
    f.wait(lambda: all(f"message-{m}" in layout() for m in ("threads-3", "threads-5")), "réponse absente du fil")
    assert not any(k.startswith("thread-tag-") for k in layout()), "nom du fil répété dans le fil"
    for other in ("threads-4", "threads-6"):
        assert f"message-{other}" not in layout(), f"{other} n'est pas dans ce fil"
    # Le départ en tête, puis la capture, la réaction et le fichier.
    t.reveal("thread-root-threads-0", parent="thread-dive")
    t.capture("depart")
    t.reveal("attachment-threads-2", parent="thread-dive")
    t.reveal("reaction-threads-1", parent="thread-dive")
    assert inside(layout(), "attachment-threads-2", "thread-dive"), "capture hors du fil"
    t.reveal("message-threads-3", parent="thread-dive")
    assert "file-threads-3" in layout() or "attachment-threads-3" in layout(), "fichier absent du fil"
    t.capture("fil")

    # La saisie du salon écrit dans le fil, sans viser de réponse.
    t.send_in_thread("Je confirme", "threads-0")
    t.capture("envoi")
    # Brouillon propre au fil, puis retour : celui du salon revient.
    t.type("Brouillon du fil")
    f.click("thread-back")
    t.closed("la flèche ne ramène pas au salon")
    f.wait(lambda: t.threads()["composer"] == "Brouillon du salon", "le brouillon du salon est perdu")
    assert t.threads()["placeholder"] == room_placeholder, t.threads()["placeholder"]
    assert t.threads()["drafts"].get("$threads-0") == "Brouillon du fil", t.threads()["drafts"]

    # Le menu Fils liste les fils, le plus récemment actif en haut.
    f.click("header-threads")
    f.wait(lambda: t.threads()["menu"] and "threads-menu" in layout(), "le bouton Fils n'ouvre pas le menu")
    f.wait(lambda: all(f"thread-row-{r}" in layout() for r in ("threads-0", "threads-ancien")),
           "fil absent du menu")
    rows = layout()
    assert rows["thread-row-threads-ancien"][1] < rows["thread-row-threads-0"][1], \
        "le fil le plus récemment actif doit être en haut"
    menu, button = rows["threads-menu"], rows["header-threads"]
    assert menu[1] >= button[1] + button[3] and abs(menu[0] + menu[2] - (button[0] + button[2])) < 4, \
        f"menu loin du bouton Fils : {menu} / {button}"
    t.capture("menu")
    f.click("thread-row-threads-0")
    t.opened("threads-0", "le menu n'ouvre pas le fil")
    f.wait(lambda: t.threads()["composer"] == "Brouillon du fil", "le brouillon du fil est perdu")
    assert not t.threads()["menu"], "le menu reste ouvert sur le fil"
    # Échap revient au salon.
    f.click("composer-input")
    f.key("ctrl+a")
    f.key("BackSpace")
    f.key("Escape")
    t.closed("Échap ne ramène pas au salon")

    # Le menu ouvre aussi le vieux fil, dont le départ n'est pas chargé.
    f.click("header-threads")
    f.wait(lambda: "thread-row-threads-ancien" in layout(), "vieux fil absent du menu")
    f.click("thread-row-threads-ancien")
    t.opened("threads-ancien", "le menu n'ouvre pas le vieux fil")
    f.wait(lambda: "message-threads-6" in layout(), "réponse orpheline absente de son fil")
    f.click("thread-room-link")
    t.closed("« # Général » ne ramène pas au salon")

    # Répondre : dans le fil pour un message de fil, citation sinon.
    f.wait(lambda: "composer-input" in layout(), "saisie absente")
    f.click("composer-input")
    f.key("ctrl+a")
    f.key("BackSpace")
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

    # Le résumé sous le départ ouvre le fil. On remonte en haut du salon.
    lst = f.bounds("chat-message-list")
    f.point(lst[0] + lst[2] / 2, lst[1] + lst[3] / 2)
    for _ in range(40):
        f.xdo("click", 4)
        time.sleep(.03)
    time.sleep(.4)
    t.reveal("thread-summary-threads-0")
    assert not any(k.startswith("thread-summary-") and k != "thread-summary-threads-0" for k in layout()), \
        "résumé posé ailleurs que sous le départ"
    f.click("thread-summary-threads-0")
    t.opened("threads-0", "le résumé n'ouvre pas le fil")

    # Dans le fil, Répondre à une réponse la cite et reste dans le fil.
    t.reveal("message-actions-row-threads-2", parent="thread-dive")
    t.reply_to("threads-2")
    t.send_in_thread("Bien vu", "threads-0", reply="$threads-2")
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print(f"OK {t.scenario} : noms de fil, replis, plongée (départ, médias, envoi, brouillons, retour), menu, "
          "saisie, résumé", flush=True)


def separate(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f, layout = t.f, t.layout

    f.wait(lambda: all(f"message-threads-{i}" in layout() for i in (0, 4)), "départ ou Sam absent du salon")
    assert t.threads()["view"] == "separate"
    for i in (1, 2, 3, 5, 6):
        assert f"message-threads-{i}" not in layout(), f"réponse de fil restée dans le salon : threads-{i}"
    assert not any(k.startswith("thread-tag-") for k in layout()), "nom de fil dans le salon en Fils à part"
    f.wait(lambda: "thread-summary-threads-0" in layout(), "résumé absent sous le départ")
    # Lu jusqu'à ma réponse : la dernière d'Alex est nouvelle, le vieux fil me mentionne.
    f.wait(lambda: "thread-badge-summary-threads-0" in layout(), "pastille « 1 nouvelle » absente du résumé")
    f.wait(lambda: "header-threads-unread" in layout(), "point des fils suivis absent de l'en-tête")
    rows = {r["root"]: r for r in t.threads()["rows"]}
    assert rows["$threads-0"]["unread"] == 1 and rows["$threads-0"]["followed"], rows
    assert rows["$threads-ancien"]["mention"] and rows["$threads-ancien"]["followed"], rows
    before = t.threads()["markers"]["$threads-0"]
    # Le résumé est un tiroir collé sous la bulle, à sa largeur.
    card, bubble = layout()["thread-summary-threads-0"], layout()["bubble-threads-0"]
    # (bordure d’1 px de la carte non comptée par sa sonde)
    assert abs(card[0] - bubble[0]) <= 1 and abs(card[2] - bubble[2]) <= 2, \
        f"carte de résumé décalée de sa bulle : {card} / {bubble}"
    assert abs(card[1] - (bubble[1] + bubble[3])) <= 1, f"tiroir décollé de sa bulle : {card} / {bubble}"
    t.capture("salon")

    # Ouvrir le fil le lit ; « Nouveau » précède la réponse d'Alex.
    f.click("thread-summary-threads-0")
    t.opened("threads-0", "le résumé n'ouvre pas le fil")
    f.wait(lambda: all(f"message-threads-{i}" in layout() for i in (3, 5)), "réponse absente du fil")
    f.wait(lambda: "thread-new-divider" in layout(), "« Nouveau » absent du fil")
    new, alex = layout()["thread-new-divider"], layout()["message-threads-5"]
    assert new[1] + new[3] <= alex[1] + 2, f"« Nouveau » doit précéder la réponse d'Alex : {new} / {alex}"
    f.wait(lambda: t.threads()["markers"]["$threads-0"] > before, "ouvrir le fil ne le lit pas")
    f.wait(lambda: {r["root"]: r for r in t.threads()["rows"]}["$threads-0"]["unread"] == 0,
           "le fil ouvert reste non lu")
    t.capture("fil")

    # « Suivi » se bascule et s'enregistre.
    f.click("thread-follow-threads-0")
    f.wait(lambda: t.threads()["follow"].get("$threads-0") is False, "« Suivi » ne désactive pas le suivi")
    f.wait(lambda: f.load("preferences.json").get("thread_follow", {}).get("$threads-0") is False,
           "le suivi n'est pas enregistré")
    f.click("thread-follow-threads-0")
    f.wait(lambda: t.threads()["follow"].get("$threads-0") is True, "« Suivre » ne réactive pas le suivi")

    # Une pièce jointe envoyée depuis le fil part dans le fil.
    sequence = 0

    def command(**value):
        nonlocal sequence
        sequence += 1
        value["_sequence"] = sequence
        tmp = f.profile / "attachment.tmp"
        tmp.write_text(json.dumps(value))
        tmp.replace(f.profile / "preview-attachment-command.json")
        f.wait(lambda: not (f.profile / "preview-attachment-command.json").exists(), "commande non traitée")
        f.wait(lambda: f.load("preview-attachment-command-done.json")["sequence"] == sequence,
               "commande non achevée")

    command(op="add", keys=["document"])
    f.wait(lambda: f.status()["attachments"]["files"] and
           all(x["stage"] == "ready" for x in f.status()["attachments"]["files"]), "pièce jointe non prête")
    t.capture("piece-jointe")
    f.click("send-message")
    f.wait(lambda: (f.profile / "preview-draft-send.json").exists(), "envoi de la pièce jointe absent")
    batch = f.load("preview-draft-send.json")
    assert batch["thread"] == "$threads-0", f"la pièce jointe ne part pas dans le fil : {batch}"
    command(op="ack")
    command(op="finish", ok=True)
    f.wait(lambda: not f.status()["attachments"]["files"], "l'envoi de la pièce jointe ne s'achève pas")

    # Retour, puis Répondre à Sam lance un fil sur son message.
    f.click("thread-back")
    t.closed("la flèche ne ramène pas au salon")
    t.press_reply("threads-4")
    t.opened("threads-4", "Répondre à Sam n'ouvre pas de fil")
    assert f.status()["reply"] is None, "Répondre ne doit pas viser le salon en Fils à part"
    t.send_in_thread("On lance un fil", "threads-4")
    t.capture("nouveau-fil")
    f.key("Escape")
    t.closed("Échap ne ramène pas au salon")
    time.sleep(0.4)
    assert not any(k.startswith("message-pending-") for k in layout()), "envoi au fil affiché dans le salon"

    # Répondre au départ d'un fil y retourne.
    t.press_reply("threads-0")
    t.opened("threads-0", "Répondre au départ n'ouvre pas son fil")
    f.click("thread-back")
    t.closed("la flèche ne ramène pas au salon")

    # Onglets du menu.
    f.click("header-threads")
    f.wait(lambda: "thread-badge-row-threads-ancien" in layout(), "« @ toi » absent du vieux fil")
    t.capture("menu")
    f.click("threads-tab-unread")
    f.wait(lambda: [r["root"] for r in t.threads()["rows"]] == ["$threads-ancien"],
           "l'onglet Non lus doit ne garder que le vieux fil")
    t.capture("non-lus")
    f.click("threads-tab-followed")
    f.wait(lambda: {r["root"] for r in t.threads()["rows"]} >= {"$threads-0", "$threads-ancien"},
           "l'onglet Suivis doit garder les fils suivis")
    f.click("threads-tab-all")
    f.wait(lambda: t.threads()["filter"] == "All", "l'onglet Tous ne revient pas")
    # Un clic hors du menu le ferme, sans rouvrir.
    chat = layout()["chat-message-list"]
    f.point(chat[0] + 40, chat[1] + chat[3] - 40)
    f.xdo("click", 1)
    f.wait(lambda: not t.threads()["menu"] and "threads-menu" not in layout(), "le clic extérieur laisse le menu")

    # Fenêtre étroite : le fil occupe toujours la carte de conversation.
    f.click("header-threads")
    f.wait(lambda: "thread-row-threads-ancien" in layout(), "menu absent")
    f.click("thread-row-threads-ancien")
    t.opened("threads-ancien", "le menu n'ouvre pas le fil")
    f.xdo("windowsize", window, 900, 650)
    f.wait(lambda: layout()["thread-dive"][2] > 500, "le fil n'occupe pas la largeur de la conversation")
    t.capture("etroit")
    f.click("thread-back")
    t.closed("la flèche ne ramène pas au salon")
    t.capture("etroit-salon")
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print(f"OK {t.scenario} : salon, lecture et « Nouveau », suivi, pièce jointe au fil, nouveau fil, menu, "
          "fenêtre étroite", flush=True)


def dive(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f, layout = t.f, t.layout
    t.opened("threads-0", "le fil n'est pas ouvert")
    f.wait(lambda: t.threads()["room_news"] == 1, "un message du salon est arrivé pendant la lecture")
    f.wait(lambda: "thread-room-news" in layout(), "pastille des nouveaux messages du salon absente")
    pill, view = layout()["thread-room-news"], layout()["thread-dive"]
    assert abs((pill[0] + pill[2] / 2) - (view[0] + view[2] / 2)) < 4 and pill[1] - view[1] < 30, \
        f"pastille mal placée : {pill} / {view}"
    time.sleep(0.6)
    t.capture("pastille")
    # Le départ est un message comme dans le salon, sans son résumé.
    t.reveal("message-threads-0", parent="thread-dive")
    assert inside(layout(), "message-threads-0", "thread-root-threads-0"), "départ hors de sa carte"
    # Deux images de Lou à la suite : un album, qui ouvre la galerie.
    t.reveal("album-cell-threads-album", parent="thread-dive")
    assert "album-threads-2" in layout() and inside(layout(), "album-threads-2", "thread-dive"), \
        "les deux images du fil ne forment pas un album"
    f.click("album-cell-threads-album", parent="thread-dive")
    f.wait(lambda: (f.status()["gallery"] or {}).get("count") == 2, "l'album du fil n'ouvre pas la galerie")
    t.capture("galerie")
    f.key("Escape")
    f.wait(lambda: f.status()["gallery"] is None, "Échap ne ferme pas la galerie")
    assert t.threads()["open"] == "$threads-0", "fermer la galerie a fermé le fil"
    # Une citation mène à son message dans le fil, pas dans le salon.
    t.reveal("reply-threads-3", parent="thread-dive")
    view = layout()["thread-dive"]
    f.click("reply-threads-3", parent="thread-dive")
    f.wait(lambda: f.status()["highlight"] == "$threads-2", "la citation ne vise pas son message")
    f.wait(lambda: layout()["album-threads-2"][1] >= view[1] - 1, "la citation ne défile pas jusqu'au message")
    assert t.threads()["open"] == "$threads-0", "la citation a quitté le fil"
    t.capture("citation")
    f.click("thread-room-news")
    t.closed("la pastille ne ramène pas au salon")
    print(f"OK {t.scenario} : pastille du salon, départ, album et galerie, citation, retour", flush=True)


def compact(window, process, log, destination):
    t = Thread(window, process, log, destination)
    f, layout = t.f, t.layout

    def card(message, mine):
        key = f"thread-summary-{message}"
        t.reveal(key)
        box, bubble = layout()[key], layout()[f"bubble-{message}"]
        # Bordure d'1 px de la carte non comptée par sa sonde.
        assert box[2] <= bubble[2] + 2, f"carte de {message} plus large que sa bulle : {box} / {bubble}"
        assert abs(box[1] - (bubble[1] + bubble[3])) <= 1, f"tiroir de {message} décollé de sa bulle : {box} / {bubble}"
        if mine:
            assert abs((box[0] + box[2]) - (bubble[0] + bubble[2])) <= 1, f"{message} : carte pas à droite"
        else:
            assert abs(box[0] - bubble[0]) <= 1, f"{message} : carte pas à gauche"
        return box, bubble

    # Ma capture en portrait : icône et « 2 » ; la question de Sam :
    # « 1 réponse » ; le départ de Camille garde la carte complète.
    portrait, image = card("threads-portrait", True)
    assert image[2] < 120, f"vignette en portrait inattendue : {image}"
    card("threads-court", False)
    t.capture("cartes")
    t.reveal("thread-summary-threads-0")
    full, bubble = layout()["thread-summary-threads-0"], layout()["bubble-threads-0"]
    assert abs(full[2] - bubble[2]) <= 2, f"carte complète décalée : {full} / {bubble}"
    t.reveal("thread-summary-threads-portrait")
    f.click("thread-summary-threads-portrait")
    t.opened("threads-portrait", "la carte réduite n'ouvre pas le fil")
    f.wait(lambda: "message-threads-8" in layout() and "message-threads-9" in layout(), "réponses absentes du fil")
    print(f"OK {t.scenario} : cartes réduites sous une bulle étroite, complète sinon, ouverture", flush=True)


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
    "threads-dive": ("parity-threads-dive", dive),
    "threads-compact": ("parity-threads-compact", compact),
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
