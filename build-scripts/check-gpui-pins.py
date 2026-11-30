#!/usr/bin/env python3
"""Exercise Sion pin cards and request-scoped previews on a private display."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def command(**value):
        temporary = f.profile / "pin-command.tmp"
        temporary.write_text(json.dumps(value))
        temporary.replace(f.profile / "preview-pin-command.json")
        f.wait(lambda: not (f.profile / "preview-pin-command.json").exists(), "Commande non traitée")

    def preview():
        return f.status()["message_preview"]

    def snapshot(*keys):
        """Trace d'une seule frame : `preview-layout.json` est réécrit pendant
        la peinture, une clé volatile peut manquer dans un instantané pris
        entre la purge et son `record_bounds`. On relit jusqu'à ce qu'une même
        frame porte toutes les clés demandées (jamais pour constater une
        absence : une absence se prouve sur plusieurs lectures)."""
        captured = {}

        def complete():
            nonlocal captured
            captured = f.load("preview-layout.json")
            return all(key in captured for key in keys)

        f.wait(complete, "Trace incomplète : " + ", ".join(keys))
        return captured

    def bounds(key):
        return snapshot(key)[key]

    def ready():
        return preview() and preview()["ready"]

    def reply(**overrides):
        command(op="reply", **overrides)

    def request():
        return f.load("preview-message-request.json")

    def close():
        f.key("Escape")
        f.wait(lambda: preview() is None, "L'aperçu ne se ferme pas")

    def click_pin(event):
        key = "pinned-" + event
        geometry = snapshot(key, "pins-body")
        row, body = geometry[key], geometry["pins-body"]
        assert body[1] <= row[1] + row[3]/2 < body[1] + body[3], (key, row, body)
        f.point(row[0] + row[2]/2, row[1] + row[3]/2)
        f.xdo("click", 1)
        time.sleep(.18)
        if event.startswith("$old-"):
            f.wait(lambda: preview() and preview()["event"] == event and preview()["request"] is not None,
                   "Le clic n'ouvre pas l'ancien épinglé : " + event)

    def message_menu(label):
        geometry = {}
        def drawn():
            nonlocal geometry
            geometry = snapshot("bubble-old-text", "message-preview-dialog")
            rect, dialog = geometry["bubble-old-text"], geometry["message-preview-dialog"]
            return rect[3] < 400 and rect[1] >= dialog[1] + 40 and rect[1] + 20 < dialog[1] + dialog[3]
        f.wait(drawn, "Le message court n'a pas fini son dessin")
        rect = geometry["bubble-old-text"]
        f.point(rect[0] + 30, rect[1] + 20)
        f.xdo("click", 3)
        f.wait(lambda: f.load("preview-message-menu.json")["event"] == "$old-text" and label in f.load("preview-message-menu.json")["labels"], "Commande absente : " + label)
        menu = f.load("preview-message-menu.json")
        assert menu["event"] == "$old-text"
        f.xdo("key", "--window", window, *(["Down"]*(menu["labels"].index(label)+1)), "Return")

    def long_message(name, window_height=900):
        """Ouvre l'épinglé long, défile jusqu'à la borne et la mesure.

        La barre de défilement ne doit pas suivre l'offset : après 50 crans de
        molette, le bas du message est aligné au bas de la zone (±1 px) et
        `scroll-max` vaut le contenu moins la fenêtre. Le bloc de code non vide
        est peint (pixels de texte), et le bloc de code vide de la fixture n'a
        produit ni cadre ni sonde.
        """
        click_pin("$old-text")
        reply(long=True)
        f.wait(ready, "Message long absent")
        f.wait(lambda: bounds("message-preview-dialog")[3] > 600, "Message long tronqué sans zone défilante")
        dialog, initial_y = bounds("message-preview-dialog"), bounds("message-old-text")[1]
        assert dialog[3] <= window_height*.85 + 1, ("Aperçu plus haut que la fenêtre", dialog)
        f.point(dialog[0] + 120, dialog[1] + 180)
        f.xdo("click", "--repeat", 8, "--delay", 40, 5)
        f.wait(lambda: bounds("message-old-text")[1] < initial_y - 50, "Le message long ne défile pas")
        for _ in range(2):
            f.xdo("click", "--repeat", 21, "--delay", 40, 5)
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            geometry = f.load("preview-layout.json")
            if ("scroll-offset-message-preview-content" in geometry
                    and abs(geometry["scroll-offset-message-preview-content"][3]
                            - geometry["scroll-max-message-preview-content"][3]) <= 1):
                break
            time.sleep(.1)
        else:
            raise AssertionError("La molette n'atteint pas la borne basse")
        screenshot = f.capture(name)
        geometry = snapshot("bubble-old-text", "message-old-text", "scroll-view-message-preview-content",
                            "scroll-total-message-preview-content", "scroll-max-message-preview-content",
                            "scroll-offset-message-preview-content")
        view = geometry["scroll-view-message-preview-content"]
        message = geometry["message-old-text"]
        total = geometry["scroll-total-message-preview-content"]
        maximum = geometry["scroll-max-message-preview-content"]
        offset = geometry["scroll-offset-message-preview-content"]
        assert abs(offset[3] - maximum[3]) <= 1, ("Offset hors borne", offset, maximum)
        assert abs(message[1] + message[3] - (view[1] + view[3])) <= 1, (
            "Le bas du message n'est pas aligné au bas de la zone", message, view)
        assert abs(maximum[3] - (total[3] - view[3])) <= 1, (
            "La borne ne vaut pas contenu − fenêtre", maximum, total, view)
        codes = {key: rect for key, rect in geometry.items()
                 if key.startswith("markdown-code-message-content-old-text-")}
        assert len(codes) == 3, f"Sondes de blocs de code : {sorted(codes)}"
        visible = [rect for rect in codes.values()
                   if rect[1] >= view[1] - 1 and rect[1] + rect[3] <= view[1] + view[3] + 1]
        assert visible, ("Aucun bloc de code visible à la borne", codes, view)
        code = visible[0]
        assert code[3] > 40, ("Bloc de code vide", code)
        with feedback.Image.open(screenshot) as frame:
            crop = frame.convert("RGB").crop((round(code[0]+4), round(code[1]+4),
                                              round(code[0]+code[2]-40), round(code[1]+code[3]-4)))
            bright = sum(1 for pixel in crop.getdata() if min(pixel) > 140)
        assert bright > 40, f"Texte du bloc de code absent : {bright} pixels clairs"
        print(
            f"OK {name} : message {message[3]:.0f} px, fenêtre {view[3]:.0f}, "
            f"max {maximum[3]:.0f}, offset {offset[3]:.0f}, "
            f"bas {message[1]+message[3]:.0f} == {view[1]+view[3]:.0f}, "
            f"blocs de code sondés {len(codes)}, texte {bright} px clairs",
            flush=True,
        )
        bubble = geometry["bubble-old-text"]
        with feedback.Image.open(screenshot) as frame:
            crop = frame.convert("RGB").crop((round(bubble[0]+16),round(dialog[1]+60),
                                               round(bubble[0]+bubble[2]-16),round(dialog[1]+dialog[3]-25)))
            wide_rows = []
            for y in range(crop.height):
                columns = [x for x in range(crop.width) if min(crop.getpixel((x,y))) > 140]
                if columns and max(columns)-min(columns)>150: wide_rows.append(y)
            groups = sum(i==0 or y>wide_rows[i-1]+1 for i,y in enumerate(wide_rows))
            assert groups>=3, "Les paragraphes peints sont comprimés en une colonne"
        return geometry

    def report_preview(kind, width, height):
        """Aperçu du rapport réel fourni, MD ou HTML, à la taille demandée.

        Au bas : l'offset atteint la borne, le bas du message est celui de la
        zone, le pouce de la barre touche le bas, aucun vide ne subsiste après
        le dernier bloc, les cinq tableaux tiennent dans la bulle et le bloc
        de code visible porte du texte peint (pas seulement son cadre).
        """
        name = f"report-{kind}-{width}"
        click_pin("$old-text")
        reply(report=kind)
        f.wait(ready, f"Rapport {kind} absent")
        f.xdo("windowsize", "--sync", window, width, height)

        # Le rapport fait ~7 700 px à 718 : le premier rendu après
        # redimensionnement est lent sous Lavapipe et l'ancienne géométrie
        # reste dans le fichier. Attendre une fenêtre réellement recentrée.
        def dialog_settled():
            try:
                geometry = f.load("preview-layout.json")
                dialog = geometry["message-preview-dialog"]
                view = geometry["scroll-view-message-preview-content"]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                return False
            return (dialog[2] <= width - 30
                    and abs(dialog[0] + dialog[2] / 2 - width / 2) <= 4
                    and abs(view[1] - dialog[1] - 60) <= 1
                    and abs(dialog[3] - view[3] - 80) <= 2
                    and view[3] > 200)

        deadline = time.monotonic() + 30
        while time.monotonic() < deadline and not dialog_settled():
            time.sleep(.1)
        assert dialog_settled(), "L'aperçu ne se redessine pas après redimensionnement"
        f.wait(lambda: bounds("message-old-text")[2] <= width - 30, "Message du rapport hors fenêtre")
        dialog = bounds("message-preview-dialog")
        assert dialog[3] <= height*.85 + 1, ("Aperçu plus haut que la fenêtre", dialog)
        view = bounds("scroll-view-message-preview-content")
        assert 0 <= view[3] <= height*.85, ("Zone du rapport absente", view)
        # Le premier bloc de code est en haut de l'aperçu : c'est là que le
        # texte peint est mesuré (au bas, seul le dernier paragraphe reste).
        def top_code():
            geometry = f.load("preview-layout.json")
            viewport = geometry["scroll-view-message-preview-content"]
            for key, rect in geometry.items():
                if not key.startswith("markdown-code-message-content-old-text-"):
                    continue
                top = max(rect[1], viewport[1])
                bottom = min(rect[1] + rect[3], viewport[1] + viewport[3])
                if bottom - top >= 100:
                    return (rect[0], top, rect[2], bottom - top)
            return None

        f.wait(lambda: top_code() is not None, "Aucun bloc de code peint en haut du rapport")
        top_shot = f.capture(f"{name}-top")
        code = top_code()
        with feedback.Image.open(top_shot) as frame:
            crop = frame.convert("RGB").crop((round(code[0] + 4), round(code[1] + 4),
                                              round(code[0] + code[2] - 40), round(code[1] + code[3] - 4)))
            top_bright = sum(1 for pixel in crop.getdata() if min(pixel) > 140)
        assert top_bright > 40, f"Texte du bloc de code absent : {top_bright} pixels clairs"
        f.point(dialog[0] + 120, dialog[1] + 180)

        # Un tableau qui couvre la zone (le plus grand fait 1 145 px) : on
        # mesure sa partie visible. Des pas de 5 crans (~315 px) ne peuvent
        # pas sauter les fenêtres des tableaux de 290 px.
        table = None
        for _ in range(30):
            geometry = f.load("preview-layout.json")
            for key, rect in geometry.items():
                if not key.startswith("markdown-table-message-content-old-text-"):
                    continue
                top = max(rect[1], view[1])
                bottom = min(rect[1] + rect[3], view[1] + view[3])
                if bottom - top >= 200:
                    table = (key, (rect[0], top, rect[2], bottom - top))
                    break
            if table:
                break
            before = geometry.get("scroll-offset-message-preview-content")
            f.xdo("click", "--repeat", 5, "--delay", 25, 5)
            f.wait(lambda: (lambda g: g.get("scroll-offset-message-preview-content") is not None
                            and (before is None
                                 or g["scroll-offset-message-preview-content"] != before))(f.load("preview-layout.json")),
                   "La molette du rapport ne fait pas défiler")
        assert table, f"Aucun tableau du rapport n'est entré dans la zone ({name})"
        time.sleep(.3)
        geometry = snapshot(table[0], "bubble-old-text", "scroll-view-message-preview-content")
        table_key, table_rect = table[0], table[1]
        bubble = geometry["bubble-old-text"]
        assert table_rect[2] <= bubble[2] - 30, ("Tableau plus large que la bulle", table_rect, bubble)
        assert table_rect[2] >= 180 and table_rect[3] >= 80, ("Tableau écrasé", table_rect)
        shot = f.capture(f"{name}-table")
        with feedback.Image.open(shot) as frame:
            crop = frame.convert("RGB").crop((round(table_rect[0] + 4), round(table_rect[1] + 2),
                                              round(table_rect[0] + table_rect[2] - 4),
                                              round(table_rect[1] + table_rect[3] - 2)))
            rows_with_text = [y for y in range(crop.height)
                              if any(min(crop.getpixel((x, y))) > 140 for x in range(crop.width))]
            bright = len(rows_with_text)
        groups = sum(i == 0 or y > rows_with_text[i-1] + 1 for i, y in enumerate(rows_with_text))
        assert bright > 30 and groups >= 3, (
            f"Tableau illisible ({table_key}) : {bright} lignes de texte, {groups} rangées")
        # Un tableau dont la première colonne est écrasée écrit son en-tête
        # une lettre par ligne : la largeur peinte d'une ligne de cette
        # colonne doit couvrir un mot, pas un glyphe. On mesure l'étendue
        # horizontale des pixels clairs (les lettres ont des trous, une
        # plage continue ne mesure pas un mot).
        left = crop.crop((0, 0, max(1, round(crop.width * 0.20)), crop.height))
        extent = 0
        for y in range(left.height):
            columns = [x for x in range(left.width) if min(left.getpixel((x, y))) > 140]
            if columns:
                extent = max(extent, max(columns) - min(columns))
        assert extent >= 25, (
            f"Première colonne illisible ({table_key}) : mot peint large de {extent} px")

        # Descente jusqu'à la butée basse.
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            geometry = f.load("preview-layout.json")
            if ("scroll-offset-message-preview-content" in geometry
                    and "scroll-max-message-preview-content" in geometry
                    and abs(geometry["scroll-offset-message-preview-content"][3]
                            - geometry["scroll-max-message-preview-content"][3]) <= 1):
                break
            before = geometry.get("scroll-offset-message-preview-content")
            f.xdo("click", "--repeat", 10, "--delay", 25, 5)
            f.wait(lambda: (lambda g: g.get("scroll-offset-message-preview-content") is not None
                            and (before is None
                                 or g["scroll-offset-message-preview-content"] != before))(f.load("preview-layout.json")),
                   "La molette n'avance plus vers la borne : " + name)
        else:
            raise AssertionError("La molette n'atteint pas la borne basse : " + name)
        time.sleep(.4)
        screenshot = f.capture(name)
        geometry = snapshot("bubble-old-text", "message-old-text",
                            "scroll-view-message-preview-content",
                            "scroll-total-message-preview-content",
                            "scroll-max-message-preview-content",
                            "scroll-offset-message-preview-content",
                            "scroll-thumb-message-preview-content")
        message = geometry["message-old-text"]
        total = geometry["scroll-total-message-preview-content"]
        maximum = geometry["scroll-max-message-preview-content"]
        offset = geometry["scroll-offset-message-preview-content"]
        thumb = geometry["scroll-thumb-message-preview-content"]
        assert abs(offset[3] - maximum[3]) <= 1, ("Offset hors borne", offset, maximum)
        assert abs(message[1] + message[3] - (view[1] + view[3])) <= 1, (
            "Le bas du message n'est pas aligné au bas de la zone", message, view)
        assert abs(maximum[3] - (total[3] - view[3])) <= 1, (
            "La borne ne vaut pas contenu − fenêtre", maximum, total, view)
        assert abs(thumb[1] + thumb[3] - (view[1] + view[3])) <= 1, (
            "Le pouce de la barre n'est pas au bas de la zone", thumb, view)
        live = f.load("preview-scroll.json")
        assert abs(abs(live["offset"][1]) - live["max"][1]) <= 1, ("Barre vivante hors borne", live)
        blocks = [rect for key, rect in geometry.items()
                  if key.startswith("markdown-message-content-old-text")]
        assert blocks, f"Blocs du rapport absents ({name})"
        last_bottom = max(rect[1] + rect[3] for rect in blocks)
        blank = message[1] + message[3] - last_bottom
        assert 0 <= blank <= 80, ("Vide excessif après le dernier bloc", blank, message, blocks)
        tables = [rect for key, rect in geometry.items()
                  if key.startswith("markdown-table-message-content-old-text-")]
        assert len(tables) == 5, f"Tableaux sondés : {len(tables)}"
        bubble = geometry["bubble-old-text"]
        for rect in tables:
            assert rect[0] >= bubble[0] + 16 - 1 and rect[0] + rect[2] <= bubble[0] + bubble[2] - 16 + 1, (
                "Tableau hors de la bulle", rect, bubble)
        codes = {key: rect for key, rect in geometry.items()
                 if key.startswith("markdown-code-message-content-old-text-")}
        assert len(codes) == 5, f"Sondes de blocs de code : {sorted(codes)}"
        for key, rect in codes.items():
            assert rect[3] > 40, (f"Bloc de code vide ({key})", rect)
        print(
            f"OK {name} : message {message[3]:.0f} px, fenêtre {view[3]:.0f}, "
            f"max {maximum[3]:.0f}, offset {offset[3]:.0f}, pouce {thumb[1]+thumb[3]:.0f} "
            f"== bas {view[1]+view[3]:.0f}, vide {blank:.0f} px, tableaux {len(tables)}, "
            f"code {top_bright} px clairs",
            flush=True,
        )
        close()

    def insert_thread_report(kind):
        suffix = "html" if kind == "html" else "md"
        command(op="thread", report=kind)
        f.wait(lambda: any(key.startswith(f"markdown-message-content-report-thread-{suffix}-")
                           for key in f.load("preview-layout.json")),
               f"Rapport {kind} non inséré dans le fil")

    def thread_report(kind, width, height):
        """Rapport réel dans le fil virtualisé.

        La ligne occupe la largeur du fil, la bulle ne la dépasse pas, le
        document markdown la remplit sans vide interne, et le message suivant
        commence exactement à son bas. Le fil atteint sa butée : le dernier
        message inséré repose sur le rembourrage bas de la liste.
        """
        name = f"thread-{kind}-{width}"
        suffix = "html" if kind == "html" else "md"
        f.xdo("windowsize", "--sync", window, width, height)
        # La fenêtre change de mode (compact/large) et la géométrie du fichier
        # reste celle de l'ancienne taille un moment : n'utiliser que des
        # rectangles lus après que `workspace` porte la taille demandée.
        f.wait(lambda: (lambda g: g.get("workspace") is not None
                        and abs(g["workspace"][2] - width) <= 1
                        and abs(g["workspace"][3] - height) <= 1)(f.load("preview-layout.json")),
               f"Fenêtre non redimensionnée en {width}x{height}")
        time.sleep(.3)
        chat = None
        for _ in range(20):
            first = f.load("preview-layout.json").get("chat-message-list")
            time.sleep(.2)
            second = f.load("preview-layout.json").get("chat-message-list")
            if first and first == second:
                chat = first
                break
        assert chat, f"Géométrie du fil instable en {width}x{height}"
        f.point(chat[0] + chat[2]/2, chat[1] + chat[3]/2)

        def last_at_bottom():
            geometry = f.load("preview-layout.json")
            last = geometry.get("message-after-report-html")
            return last is not None and abs(last[1] + last[3]
                                            - (chat[1] + chat[3] - 20)) <= 2

        for _ in range(30):
            if last_at_bottom():
                break
            f.xdo("click", "--repeat", 20, "--delay", 25, 5)
            time.sleep(.25)
        assert last_at_bottom(), f"Le fil n'atteint pas sa butée ({name})"

        # Le rapport HTML est le dernier : son bas est déjà dans la zone. Pour
        # le Markdown, il faut remonter au-dessus du rapport HTML et de sa
        # suite. La ligne est peinte dès qu'elle touche la zone (fenêtre de
        # plusieurs milliers de pixels), puis on ajuste son bas au cran près :
        # sous Lavapipe, des pas de 20 crans sautent la bande visée.
        def bubble_bottom():
            bubble = f.load("preview-layout.json").get(f"bubble-report-thread-{suffix}")
            return None if bubble is None else bubble[1] + bubble[3]

        for _ in range(60):
            bottom = bubble_bottom()
            if bottom is not None:
                break
            f.xdo("click", "--repeat", 6, "--delay", 25, 4)
            time.sleep(.22)
        assert bubble_bottom() is not None, f"Le rapport {kind} n'entre pas dans la zone"
        low, high = chat[1] + 60, chat[1] + chat[3] - 120
        for _ in range(140):
            bottom = bubble_bottom()
            if bottom is not None and low <= bottom <= high:
                break
            if bottom is None or bottom < low:
                f.xdo("click", 4)
            else:
                f.xdo("click", 5)
            time.sleep(.12)
        assert bubble_bottom() is not None and low <= bubble_bottom() <= high, (
            "Le bas du rapport n'est pas ajusté dans la zone",
            f"bas={bubble_bottom()}", (low, high))
        keys = ("chat-message-list", f"message-report-thread-{suffix}",
                f"bubble-report-thread-{suffix}",
                f"markdown-root-message-content-report-thread-{suffix}",
                f"message-after-report-{suffix}", f"bubble-after-report-{suffix}")
        geometry = snapshot(*keys)
        row = geometry[f"message-report-thread-{suffix}"]
        bubble = geometry[f"bubble-report-thread-{suffix}"]
        root = geometry[f"markdown-root-message-content-report-thread-{suffix}"]
        after = geometry[f"message-after-report-{suffix}"]
        assert abs(row[2] - chat[2]) <= 1, ("La ligne du rapport ne suit pas la largeur du fil", row, chat)
        assert bubble[0] + bubble[2] <= row[0] + row[2] + 1, ("La bulle dépasse la ligne", bubble, row)
        assert bubble[2] <= row[2], ("Bulle plus large que le fil", bubble, row)
        assert root[0] >= bubble[0] - 1 and root[0] + root[2] <= bubble[0] + bubble[2] + 1, (
            "Le document dépasse la bulle", root, bubble)
        gap = bubble[1] + bubble[3] - (root[1] + root[3])
        assert 0 <= gap <= 64, ("Vide interne sous le texte", gap, bubble, root)
        assert abs(after[1] - (row[1] + row[3])) <= 1, (
            "Le message suivant ne colle pas au rapport", after, row)
        f.capture(name)
        print(
            f"OK {name} : ligne {row[2]:.0f} px, bulle {bubble[2]:.0f} px, "
            f"document {root[3]:.0f} px, vide {gap:.0f} px, suivant à {after[1]:.0f} px",
            flush=True,
        )
        if suffix != "html":
            for _ in range(30):
                if last_at_bottom():
                    break
                f.xdo("click", "--repeat", 20, "--delay", 25, 5)
                time.sleep(.25)
            assert last_at_bottom(), f"Le fil ne revient pas au bas ({name})"

    def verify(name):
        captured = {}
        def painted():
            nonlocal captured
            captured = f.load("preview-layout.json")
            return "pins-body" in captured and any(k.startswith("pinned-") for k in captured)
        f.wait(painted, "Liste absente")
        data, panel = captured, captured["pins-body"]
        rows = {k: r for k, r in data.items() if k.startswith("pinned-")}
        assert rows and len(rows) < 32, f"Lignes hors écran construites : {len(rows)}"
        for key, rect in rows.items():
            assert rect[3] <= 79 and rect[2] > 180, (key, rect)
            image = data.get(key.replace("pinned-", "pin-media-"))
            if image:
                assert 23 <= image[2] <= 57 and abs(image[2] - image[3]) < 1
                assert rect[1] <= image[1] and image[1] + image[3] <= rect[1] + rect[3] + 1
            text = data.get(key.replace("pinned-", "pin-text-"))
            if text:
                assert text[3] <= 57 and text[0] + text[2] <= rect[0] + rect[2] + 1
        f.capture(name)
        return data, panel, len(rows)

    f.xdo("windowactivate", "--sync", window)
    f.wait(lambda: f.status()["pin_count"] in (6, 512), "Les épinglés ne sont pas chargés")
    initial, panel, count = verify("pins-wide")
    scenario = log.stem
    result = {"scenario": scenario, "rendered_rows": count, "total_pins": f.status()["pin_count"]}
    if scenario.endswith("-large"):
        f.point(panel[0] + panel[2]/2, panel[1] + 120)
        f.xdo("click", "--repeat", 15, "--delay", 35, 5)
        f.wait(lambda: any(k.startswith("pinned-$old-extra-") for k in f.load("preview-layout.json")), "La grande liste ne défile pas")
        verify("pins-large-scrolled")
        result["virtualized"] = True
    elif scenario.endswith(("-top", "-bottom")):
        before = f.load("preview-layout.json").get("pinned-$old-error")
        f.point(panel[0] + panel[2]/2, panel[1] + panel[3]/2)
        f.xdo("click", "--repeat", 8, "--delay", 50, 5)
        f.wait(lambda: f.load("preview-layout.json").get("pinned-$old-error") != before, "Molette horizontale inactive")
        verify("pins-horizontal-scrolled")
        for width, height in [(950, 650), (800, 650)]:
            f.xdo("windowsize", "--sync", window, width, height)
            verify(f"pins-{width}")
        result["horizontal_wheel"] = True
    elif scenario.endswith("-en"):
        f.capture("pins-english")
        long_message("old-message-long-en")
        close()
        result["english"] = True
        result["long_message_english"] = True
    else:
        current = next(k for k in initial if k.startswith("pinned-$preview-"))
        click_pin(current.removeprefix("pinned-"))
        event = current.removeprefix("pinned-")
        f.wait(lambda: f.status()["highlight"] == event, "Message chargé non retrouvé")
        assert preview() is None
        f.click("pin-menu-$old-text")
        assert preview() is None, "Le bouton de menu déclenche aussi la carte"
        f.capture("pin-menu")
        f.key("Down")
        f.key("Return")
        f.wait(lambda: preview() and preview()["event"] == "$old-text", "Ancien épinglé non ouvert")
        first = request()
        reply(request=first["request"] + 50)
        assert not ready(), "Réponse d'une autre requête acceptée"
        reply(room="!wrong:sion.test")
        assert not ready(), "Réponse d'un autre salon acceptée"
        reply()
        f.wait(ready, "Message ancien non rendu")
        f.wait(lambda: any(k.startswith("markdown-message-content-old-text") for k in f.load("preview-layout.json")), "Markdown absent")
        dialog, message = bounds("message-preview-dialog"), bounds("message-old-text")
        assert dialog[3] <= message[3] + 90, ("L'aperçu court garde une grande zone vide", dialog, message)
        action = bounds("emoji-reaction-$old-text")
        assert action[1] + action[3] <= dialog[1] + dialog[3] - 19, ("Actions coupées", dialog, action)
        f.capture("old-message")
        for width, height in [(950, 650), (800, 650)]:
            f.xdo("windowsize", "--sync", window, width, height)
            f.wait(lambda: bounds("message-preview-dialog")[2] <= width - 30, "Aperçu trop large")
            f.capture(f"old-message-{width}")
        close()
        f.xdo("windowsize", "--sync", window, 1440, 900)
        f.wait(lambda: bounds("pins-body")[0] > 1000, "La disposition large n'est pas revenue")
        # Taille de la fenêtre du rapport utilisateur : 720×1137. Le même
        # message long doit s'arrêter au bas de la zone, sans réserve vide.
        f.xdo("windowsize", "--sync", window, 720, 1137)
        time.sleep(.8)
        long_message("old-message-long-720", 1137)
        close()
        f.xdo("windowsize", "--sync", window, 1440, 900)
        f.wait(lambda: bounds("pins-body")[0] > 1000, "La disposition large n'est pas revenue")
        long_message("old-message-long-scrolled")
        close()
        # Rapport réel fourni par l'utilisateur (bloc de code externe coupé,
        # cinq tableaux), rendu MD puis HTML, dans l'aperçu et dans le fil
        # virtualisé, aux deux tailles mesurées (720×1137 et 1440×900).
        for kind in ("markdown", "html"):
            for width, height in [(718, 1150), (1440, 900)]:
                report_preview(kind, width, height)
        f.xdo("windowsize", "--sync", window, 1440, 900)
        f.wait(lambda: bounds("pins-body")[0] > 1000, "La disposition large n'est pas revenue")
        for kind in ("markdown", "html"):
            insert_thread_report(kind)
        for kind in ("markdown", "html"):
            for width, height in [(718, 1150), (1440, 900)]:
                thread_report(kind, width, height)
        f.xdo("windowsize", "--sync", window, 1440, 900)
        f.wait(lambda: bounds("pins-body")[0] > 1000, "La disposition large n'est pas revenue")
        click_pin("$old-text")
        reply()
        f.wait(ready, "Message à citer absent")
        message_menu("Répondre")
        f.wait(lambda: preview() is None and f.status()["reply"] == "$old-text", "Réponse à l'ancien message inactive")
        assert f.status()["composer_target"][2].startswith("Camille")
        assert "##" not in f.status()["composer_target"][2]
        f.capture("old-message-reply")
        f.click("cancel-reply")
        f.wait(lambda: f.status()["reply"] is None and f.status()["composer_target"] is None, "Citation non annulée")
        click_pin("$old-text")
        reply(own=True)
        f.wait(ready, "Ancien message personnel absent")
        message_menu("Modifier le message")
        f.wait(lambda: preview() is None and f.status()["edit"] == "$old-text", "Édition ancienne inactive")
        assert f.status()["composer"].startswith("## Installer Sion")
        f.capture("old-message-edit")
        f.click("cancel-reply")
        f.key("ctrl+a")
        f.key("BackSpace")
        click_pin("$old-image")
        reply()
        f.wait(ready, "Image ancienne absente")
        f.click("attachment-old-image")
        f.wait(lambda: f.status()["image_viewer"] is not None, "Visionneuse absente depuis l'aperçu")
        f.capture("old-image-viewer")
        f.key("Escape")
        f.wait(ready, "La visionneuse ne rend pas le message")
        close()
        click_pin("$old-video")
        reply()
        f.wait(ready, "Vidéo ancienne absente")
        f.click("video-image-$old-video")
        command(op="video")
        f.wait(lambda: f.status()["inline"] and f.status()["inline"]["frame"], "Vidéo non lue dans l'ancien message")
        assert f.status()["inline"]["event"] == "$old-video"
        f.capture("old-video-playing")
        close()
        f.wait(lambda: f.status()["inline"] is None, "La fermeture garde le lecteur de l'aperçu")
        click_pin("$old-missing")
        command(op="missing")
        f.wait(lambda: preview() and preview()["error"], "Message manquant sans explication")
        f.capture("old-message-missing")
        f.click("message-preview-retry")
        f.wait(lambda: preview() and preview()["request"] is not None, "Réessayer ne relance pas")
        close()
        click_pin("$old-error")
        command(op="error")
        f.wait(lambda: preview() and preview()["error"], "Erreur de lecture absente")
        f.click("message-preview-retry")
        reply()
        f.wait(ready, "Erreur non récupérée")
        close()
        click_pin("$old-text")
        old = request()
        close()
        reply(**old)
        assert preview() is None, "Réponse qui rouvre l'aperçu fermé"
        click_pin("$old-text")
        old = request()
        command(op="scope")
        reply(**old)
        assert preview() is None, "Réponse qui rouvre l'ancien salon"
        command(op="scope", room="!preview-0:sion.test")
        command(op="pins-error")
        f.wait(lambda: "pins-retry" in f.load("preview-layout.json"), "Erreur de liste invisible")
        f.click("pins-retry")
        f.wait(lambda: (f.profile/"preview-pins-retry").exists(), "Réessayer les épinglés inactif")
        command(op="pins")
        verify("pins-recovered")
        command(op="pins", count=0)
        f.capture("pins-empty")
        result.update({"current_jump": True, "old_message": True, "old_image": True, "old_video": True,
                       "request_and_room_scope": True, "cancelled_result_ignored": True, "missing_retry_error": True,
                       "long_message_scroll": True, "reply_old_message": True, "edit_own_old_message": True, "pin_menu": True})
    (destination/"report.json").write_text(json.dumps(result, indent=2) + "\n")
    print("OK " + scenario + " : " + json.dumps(result, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    cases = ["parity-pins", "parity-pins-top", "parity-pins-bottom", "parity-pins-large", "parity-pins-en"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios", nargs="*", choices=cases, default=cases)
    args = parser.parse_args()
    destination = ROOT/"sion-gpui/artifacts/pins-nov9"
    destination.mkdir(parents=True, exist_ok=True)
    video = destination/"silent.mkv"
    video.write_bytes((ROOT/"build-scripts/fixtures/media/silent-256x128-4s.mkv").read_bytes())
    os.environ["SION_GPUI_TEST_VIDEO"] = str(video)
    for scenario in args.scenarios:
        selected = destination/scenario
        selected.mkdir(parents=True, exist_ok=True)
        (selected/"report.json").unlink(missing_ok=True)
        feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui", selected, scenario, exercise=exercise)
