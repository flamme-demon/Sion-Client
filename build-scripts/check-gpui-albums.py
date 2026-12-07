#!/usr/bin/env python3
"""Exercise real album rows, gallery gestures and timeline mutations in isolation."""
import importlib.util
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
import os
from pathlib import Path
import subprocess
import time
import threading
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
RELEASE_ORIGINAL = threading.Event()
REQUESTS = []


class Originals(BaseHTTPRequestHandler):
    def do_GET(self):
        REQUESTS.append(self.path)
        number=int(self.path.rsplit("-",1)[1].split(".")[0])
        if number==0:
            RELEASE_ORIGINAL.wait(15)
        dimensions=[(800,450),(450,800),(400,400)][number%3]
        data=io.BytesIO()
        Image.new("RGB",dimensions,(50,100,180) if number else (180,100,50)).save(data,format="PNG")
        data=data.getvalue()
        self.send_response(200);self.send_header("Content-Type","image/png")
        self.send_header("Content-Length",str(len(data)));self.end_headers()
        try:self.wfile.write(data)
        except (BrokenPipeError,ConnectionResetError):pass

    def log_message(self,*args):pass


def exercise(window, process, log, destination):
    profile = Path(next(line.split(": ", 1)[1] for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def read(name):
        return json.loads((profile / name).read_text())

    def wait(predicate, message):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, TypeError, json.JSONDecodeError):
                pass
            time.sleep(.08)
        raise AssertionError(message)

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)

    def key(value):
        xdo("key", "--window", window, "--clearmodifiers", value)

    def geometry():
        previous = None
        for _ in range(50):
            data = read("preview-layout.json")
            if data == previous and any(k.startswith("message-album-") for k in data):
                return data
            previous = data
            time.sleep(.15)
        raise AssertionError("Disposition des albums non stabilisée")

    def click(name, button=1):
        rect = geometry()[name]
        xdo("mousemove", "--window", window, round(rect[0] + rect[2]/2), round(rect[1] + rect[3]/2))
        time.sleep(.15)
        xdo("click", button)

    def capture(name):
        time.sleep(.25)
        subprocess.run(["import", "-window", window, str(destination / f"{name}.png")], check=True, timeout=10)

    def crop(path, rect):
        with Image.open(path) as frame:
            image = frame.convert("RGB")
            x, y, width, height = (round(value) for value in rect)
            return image.crop((max(0, x), max(0, y), min(image.width, x + width), min(image.height, y + height))).copy()

    def changed_pixels(left, right):
        assert left.size == right.size, (left.size, right.size)
        return sum(
            1
            for a, b in zip(left.getdata(), right.getdata())
            if sum(abs(x - y) for x, y in zip(a, b)) > 30
        )

    def lengths():
        return [len(row) for row in read("preview-albums.json")["rows"]]

    def verify():
        data = geometry()
        # `message-` est aussi le préfixe de sondes enfants
        # (`message-body-*`, `message-actions-row-*`) : ne retenir que les clés
        # `message-<id>` dont l'id est un événement réel du manifeste, et
        # exiger dans la même disposition une sonde de ce message (bulle,
        # mosaïque, pièce jointe). Une clé enfant n'a pas un id du manifeste.
        manifest = read("preview-albums.json")["rows"]
        ids = {event.removeprefix("$") for group in manifest for event in group}
        containers = {
            key: rect
            for key, rect in data.items()
            if key.startswith("message-") and key.removeprefix("message-") in ids
        }
        assert containers, "Aucun conteneur de message identifié dans la disposition"
        probes = ("message-body-", "bubble-", "album-", "album-cell-", "attachment-", "file-")
        for key in containers:
            ident = key.removeprefix("message-")
            assert any(probe + ident in data for probe in probes), (
                f"Message sans sonde dans la disposition : {key}"
            )
        rows = sorted(containers.items(), key=lambda item: item[1][1])
        for (key_a, a), (key_b, b) in zip(rows, rows[1:]):
            assert a[1] + a[3] <= b[1] + 1, f"Messages superposés : {key_a} {a}, {key_b} {b}"
        seen = set()
        for group in manifest:
            if len(group) < 2:
                continue
            first = group[0].removeprefix("$")
            album = data.get("album-" + first)
            owner = data.get("message-" + first)
            if album is None or owner is None:
                continue
            assert album[2] <= 480.5 and album[3] > 50
            assert owner[1] <= album[1] and album[1] + album[3] <= owner[1] + owner[3] + 1
            cells = []
            for event in group:
                rect = data.get("album-cell-" + event.removeprefix("$"))
                if rect is None:
                    continue
                assert album[0]-1 <= rect[0] and rect[0]+rect[2] <= album[0]+album[2]+1
                assert album[1]-1 <= rect[1] and rect[1]+rect[3] <= album[1]+album[3]+1
                for other in cells:
                    overlap_x = min(rect[0]+rect[2],other[0]+other[2])-max(rect[0],other[0])
                    overlap_y = min(rect[1]+rect[3],other[1]+other[3])-max(rect[1],other[1])
                    assert overlap_x <= 1 or overlap_y <= 1, "Cases de mosaïque superposées"
                cells.append(rect)
                seen.add(event)
        return seen

    xdo("windowactivate", "--sync", window)
    # Aucune limite de nombre d'images (albums.rs, 30 novembre) : les onze
    # images de Camille restent une seule mosaïque.
    try:
        wait(lambda: lengths() == [2,1,3,1,11], "Regroupement initial incorrect")
    except AssertionError:
        raise AssertionError(f"Regroupement initial incorrect : {read('preview-albums.json')}") from None
    if log.stem.endswith("-async"):
        key("F2")
        wait(lambda:"album-cell-album-0" in read("preview-layout.json"),"Album initial absent")
        click("album-cell-album-0")
        wait(lambda:"/album-0.png" in REQUESTS,"Le média original n'est pas demandé")
        # Pendant le décodage : X et flèches disponibles, actions de fichier
        # (Enregistrer / Répondre / Ajusté) absentes, composeur bloqué.
        wait(
            lambda: "viewer-close" in read("preview-layout.json")
            and "viewer-previous" in read("preview-layout.json")
            and "viewer-next" in read("preview-layout.json"),
            "X ou flèches absents pendant le décodage",
        )
        for _ in range(4):
            data = read("preview-layout.json")
            state = read("preview-interactions.json")
            assert state["image_viewer"] is None, ("Image peinte avant décodage", state["image_viewer"])
            assert state["gallery"] and state["gallery"]["count"] == 2, state["gallery"]
            assert state["blocking_overlay"] is True, "Composeur/collage non bloqués pendant le décodage"
            assert "viewer-picture" not in data, "Image peinte avant décodage"
            assert "viewer-save" not in data, "Enregistrer offert avant décodage"
            assert "viewer-copy" not in data, "Copier l'image offert avant décodage"
            assert "viewer-reply" not in data, "Répondre offert avant décodage"
            assert "viewer-fit" not in data, "Zoom offert avant décodage"
            assert "viewer-close" in data and "viewer-counter" in data, "X/compteur absents pendant le décodage"
            time.sleep(.08)
        # Navigate while the first request is held by our local server.
        key("Right")
        wait(lambda:read("preview-interactions.json")["image_viewer"]["name"]=="Image 1.png","L'original suivant n'est pas décodé")
        assert read("preview-interactions.json")["image_viewer"]["height"]==800
        wait(
            lambda: all(key in read("preview-layout.json") for key in ("viewer-picture", "viewer-save", "viewer-reply", "viewer-fit")),
            "Les actions ne reviennent pas après décodage",
        )
        RELEASE_ORIGINAL.set();time.sleep(.7)
        assert read("preview-interactions.json")["image_viewer"]["name"]=="Image 1.png","Une réponse périmée remplace l'image courante"
        capture("async-second-original")
        # Hold the previous original again and close while it is loading.
        RELEASE_ORIGINAL.clear()
        before=REQUESTS.count("/album-0.png")
        key("Left")
        wait(lambda:REQUESTS.count("/album-0.png")>before,"L'original annulé a été conservé comme terminé")
        key("Escape")
        wait(lambda:read("preview-interactions.json")["gallery"] is None,"La fermeture garde une galerie active")
        wait(lambda:read("preview-interactions.json")["blocking_overlay"] is False,"Le voile bloque encore après fermeture")
        RELEASE_ORIGINAL.set();time.sleep(.7)
        assert read("preview-interactions.json")["image_viewer"] is None,"Le décodage terminé rouvre l'image fermée"
        result={"real_http_and_image_decode":True,"original_height":800,"late_result_ignored":True,"closed_request_stays_closed":True,"requests":REQUESTS}
        (destination/"async-report.json").write_text(json.dumps(result,indent=2)+"\n")
        print("OK galerie asynchrone : vrai original décodé, changement pendant le chargement, réponse périmée et fermeture",flush=True)
        return
    results = []
    for width, height in [(1440,900),(950,650),(800,650)]:
        xdo("windowsize", "--sync", window, width, height)
        time.sleep(.3)
        chat=geometry()["chat-message-list"]
        xdo("mousemove", "--window", window, round(chat[0]+chat[2]/2), round(chat[1]+100))
        xdo("click", "--repeat", 40, "--delay", 15, 4)
        seen=set()
        for step in range(9):
            seen |= verify()
            if step in (0,4,8): capture(f"albums-{width}-{step}")
            xdo("click", "--repeat", 3, "--delay", 30, 5)
        # 2 + 3 + 11 images dans des albums (l'image 17 n'est plus seule).
        assert len(seen)==16, f"Images groupées non parcourues : {seen}"
        results.append({"window":[width,height],"album_images":len(seen),"overlap":False})

    xdo("windowsize", "--sync", window, 1440, 900)
    key("F2")
    wait(lambda:"album-cell-album-1" in read("preview-layout.json"),"Jump vers la deuxième image incorrect")
    verify()
    assert "reaction-album-1" in geometry() and "album-readers-album-1" in geometry(), "Réaction ou lecteurs perdus dans l'album"

    def viewer():
        return read("preview-interactions.json")

    def current():
        return read("preview-gallery.json")

    def wait_image(index, label):
        wait(
            lambda: current()["index"] == index
            and viewer()["image_viewer"] is not None
            and viewer()["image_viewer"]["name"] == f"Image {index}.png",
            label,
        )

    def viewer_layout(*keys):
        """Une même frame complète et stable : `preview-layout.json` est réécrit
        clé par clé pendant la peinture, deux lectures identiques évitent de
        mélanger le rect d'une frame et celui de la suivante."""
        previous = None
        for _ in range(50):
            data = read("preview-layout.json")
            if all(key in data for key in keys):
                subset = {key: data[key] for key in keys}
                if subset == previous:
                    return data
                previous = subset
            time.sleep(.15)
        raise AssertionError("Sondes de visionneuse incomplètes : " + ", ".join(keys))

    def check_lightbox(index, count, label):
        """Rects de la lightbox Tauri : flèches 48 px à 18 px des bords,
        centrées verticalement, pied à 16 px, image centrée et sans carte."""
        keys = ["viewer-backdrop", "viewer-frame", "viewer-footer", "viewer-picture",
                "viewer-fit", "viewer-save", "viewer-copy", "viewer-close", "viewer-reply"]
        if count > 1:
            keys += ["viewer-previous", "viewer-next", "viewer-previous-glyph",
                     "viewer-next-glyph", "viewer-counter"]
        data = viewer_layout(*keys)
        background = data["viewer-backdrop"]
        frame = data["viewer-frame"]
        footer = data["viewer-footer"]
        picture = data["viewer-picture"]
        assert abs(background[0]) < 1 and abs(background[1]) < 1, (label, background)
        assert abs(picture[0] + picture[2] / 2 - frame[0] - frame[2] / 2) < 2, (label, "image décentrée")
        assert abs(picture[1] + picture[3] / 2 - frame[1] - frame[3] / 2) < 2, (label, "image décentrée")
        assert picture[2] <= background[2] * 0.90 + 1, (label, "largeur > 90 %", picture)
        reserve = 200 if background[2] <= 480 else 144
        assert picture[3] <= background[3] - reserve + 1, (label, "hauteur hors marges", picture)
        assert picture[1] + picture[3] <= footer[1] + 1, (label, "image sous le pied")
        assert abs(footer[0] - background[0] - 16) <= 1, (label, "pied gauche", footer)
        assert abs(footer[0] + footer[2] - (background[0] + background[2] - 16)) <= 1, (label, "pied droit", footer)
        assert abs(footer[1] + footer[3] - (background[1] + background[3] - 16)) <= 1, (label, "pied bas", footer)
        assert footer[2] > 100 and footer[3] > 20, (label, "pied non sondé", footer)
        assert abs(data["viewer-fit"][0] - background[0] - 16) <= 1, (label, "bouton ajusté")
        assert abs(data["viewer-fit"][1] - background[1] - 16) <= 1, (label, "bouton ajusté")
        close, save = data["viewer-close"], data["viewer-save"]
        assert abs(close[2] - 36) <= 1 and abs(close[3] - 36) <= 1, (label, "croix pas 36 px", close)
        assert abs(close[0] + close[2] - (background[0] + background[2] - 16)) <= 1, (label, "croix à droite", close)
        assert abs(close[1] - background[1] - 16) <= 1, (label, "croix en haut", close)
        assert abs(save[3] - 36) <= 1, (label, "bouton Enregistrer", save)
        assert abs(save[0] + save[2] + 8 - close[0]) <= 1, (label, "espace Enregistrer/croix", save, close)
        copy = data["viewer-copy"]
        # Même rangée, à gauche d'Enregistrer, séparés de 8 px (`image_viewer.rs`).
        assert abs(copy[3] - save[3]) <= 1, (label, "hauteur Copier/Enregistrer", copy, save)
        assert abs(copy[1] + copy[3] / 2 - (save[1] + save[3] / 2)) <= 1, (
            label, "Copier pas sur la rangée d'Enregistrer", copy, save)
        assert copy[0] + copy[2] < save[0], (label, "Copier n'est pas à gauche", copy, save)
        assert abs(save[0] - (copy[0] + copy[2]) - 8) <= 1, (
            label, "espace Copier/Enregistrer", copy, save)
        if count > 1:
            assert "viewer-counter" in data, (label, "compteur absent")
            assert data["viewer-counter"][0] + data["viewer-counter"][2] <= data["viewer-reply"][0] + 1, (
                label,
                "compteur après Répondre",
            )
            assert abs(data["viewer-reply"][0] + data["viewer-reply"][2] - (footer[0] + footer[2] - 12)) <= 2, (
                label,
                "Répondre au bord du pied",
            )
        else:
            assert "viewer-counter" not in data, (label, "compteur pour une image seule")
        if count > 1:
            previous, following = data["viewer-previous"], data["viewer-next"]
            for arrow, glyph in (
                (previous, data["viewer-previous-glyph"]),
                (following, data["viewer-next-glyph"]),
            ):
                assert abs(arrow[2] - 48) <= 1 and abs(arrow[3] - 48) <= 1, (label, "flèche pas 48 px", arrow)
                assert abs(arrow[1] + arrow[3] / 2 - (background[1] + background[3] / 2)) <= 1, (label, "flèche non centrée", arrow)
                assert abs(glyph[2] - 24) <= 1 and abs(glyph[3] - 24) <= 1, (label, "glyphe pas 24 px", glyph)
                assert abs(glyph[0] + glyph[2] / 2 - arrow[0] - arrow[2] / 2) <= 1, (label, "glyphe décentré", glyph, arrow)
                assert abs(glyph[1] + glyph[3] / 2 - arrow[1] - arrow[3] / 2) <= 1, (label, "glyphe décentré", glyph, arrow)
            assert abs(previous[0] - background[0] - 18) <= 1, (label, "flèche gauche", previous)
            assert abs(following[0] + following[2] - (background[0] + background[2] - 18)) <= 1, (label, "flèche droite", following)
            assert current()["count"] == count and current()["index"] + 1 == index + 1, (label, current())
        else:
            assert "viewer-previous" not in data and "viewer-next" not in data, (label, "flèches pour une image seule")
        return data

    def open_album(cell, index, count):
        key("F2")
        wait(lambda: cell in read("preview-layout.json"), f"Cellule absente : {cell}")
        click(cell)
        wait_image(index, f"Visionneuse non ouverte sur {cell}")
        assert current()["count"] == count, (cell, current())
        return check_lightbox(index, count, cell)

    open_album("album-cell-album-1", 1, 2)
    capture("gallery-second")
    # Copier l'image : clic réel sur le bouton, cible consignée au dispatch et
    # libellé « Image copiée ✓ » relâché après 1,5 s (Tauri `Message.tsx`).
    data = viewer_layout("viewer-copy", "viewer-save")
    copy = data["viewer-copy"]
    target = viewer()["image_viewer"]["target"]
    assert target.endswith("album-copy-1.png") or target.endswith("/album-1.png"), target
    region = (copy[0] - 80, copy[1] - 2, copy[2] + 160, copy[3] + 4)
    trace = profile / "preview-copy-image.json"
    trace.unlink(missing_ok=True)
    xdo("mousemove", "--window", window, round(copy[0] + copy[2] / 2), round(copy[1] + copy[3] / 2))
    time.sleep(.3)
    capture("copy-before")
    before = crop(destination / "copy-before.png", region)
    clicked_at = time.monotonic()
    xdo("click", 1)
    wait(lambda: trace.exists(), "Copier l'image ne consigne pas sa cible")
    payload = json.loads(trace.read_text())
    assert payload.get("url") == target, payload
    assert isinstance(payload.get("request"), int) and payload["request"] > 0, payload
    request = payload["request"]
    confirmed_state = None
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        state = viewer().get("image_copy")
        if state and state.get("request") == request and state.get("done"):
            confirmed_state = state
            break
        error = viewer().get("error")
        if error and state is None:
            raise AssertionError(f"Copie refusée par le presse-papiers : {error}")
        time.sleep(.05)
    assert confirmed_state is not None, (
        "Copie non confirmée", viewer().get("image_copy"), viewer().get("error"))
    confirmed_at = time.monotonic()
    # Un frame logiciel peut peindre plus lentement que la trace : laisser le
    # swap se produire avant de lire les pixels du libellé.
    time.sleep(.8)
    capture("copy-confirmed")
    confirmed = crop(destination / "copy-confirmed.png", region)
    confirmed.save(destination / "copy-confirmed-crop.png")
    deadline = time.monotonic() + 4
    restored_at = None
    while time.monotonic() < deadline:
        state = viewer().get("image_copy")
        if state is None or not state.get("done"):
            restored_at = time.monotonic()
            break
        time.sleep(.05)
    assert restored_at is not None, "Le libellé « Image copiée ✓ » ne revient jamais"
    elapsed = restored_at - confirmed_at
    assert 1.2 <= elapsed <= 2.0, (
        "Le libellé « Image copiée ✓ » ne dure pas ~1,5 s", elapsed)
    time.sleep(1.2)
    capture("copy-restored")
    restored = crop(destination / "copy-restored.png", region)
    restored.save(destination / "copy-restored-crop.png")
    label_pixels = changed_pixels(confirmed, restored)
    assert label_pixels > 40, (
        "Les libellés « Image copiée ✓ » et « Copier l'image » sont identiques en pixels",
        label_pixels)
    results.append({
        "copy_target": payload["url"],
        "copy_request": payload["request"],
        "copy_confirmed_seconds": round(elapsed, 2),
        "copy_total_seconds": round(restored_at - clicked_at, 2),
        "copy_label_pixels": label_pixels,
    })
    # Boucle aux deux extrémités, par les vrais boutons et le clavier.
    click("viewer-previous"); wait_image(0, "Bouton précédent non raccordé")
    key("Left"); wait_image(1, "Précédent au début ne boucle pas")
    key("Right"); wait_image(0, "Suivant à la fin ne boucle pas")
    click("viewer-next"); wait_image(1, "Bouton suivant non raccordé")
    click("viewer-next"); wait_image(0, "Suivant à la fin ne boucle pas (bouton)")
    click("viewer-previous"); wait_image(1, "Précédent au début ne boucle pas (bouton)")
    # Le zoom fige la cible : les flèches clavier défilent l'image, pas la galerie.
    data = viewer_layout("viewer-picture")
    picture = data["viewer-picture"]
    xdo("mousemove", "--window", window, round(picture[0] + picture[2] / 2), round(picture[1] + picture[3] / 2))
    xdo("click", 1)
    wait(lambda: viewer()["gallery"] and viewer()["gallery"]["zoomed"] is True, "Zoom non appliqué")
    key("Left"); time.sleep(.2)
    assert current()["index"] == 1, "La galerie change d'image pendant le zoom"
    # Pan réel dans le viewport dédié.
    data = viewer_layout("viewer-picture"); picture = data["viewer-picture"]
    before_pan = viewer()["scroll"]["viewer"]
    xdo("mousemove", "--window", window, round(picture[0] + picture[2] / 2), round(picture[1] + picture[3] / 3))
    xdo("mousedown", 1)
    xdo("mousemove", "--window", window, round(picture[0] + picture[2] / 2), round(picture[1] + picture[3] / 3 - 80))
    xdo("mouseup", 1)
    time.sleep(.3)
    assert viewer()["scroll"]["viewer"] != before_pan, "Le glissement de l'image ne déplace pas la vue"
    capture("gallery-zoom-pan")
    # Un clic hors de l'image ferme la lightbox et rend le fil.
    xdo("mousemove", "--window", window, 8, 8)
    xdo("click", 1)
    wait(lambda: viewer()["gallery"] is None, "Le clic hors image ne ferme pas la galerie")

    # Le compteur et les flèches tiennent aux trois tailles de fenêtre.
    for width, height in [(1440, 900), (950, 650), (800, 650)]:
        xdo("windowsize", "--sync", window, width, height)
        time.sleep(.3)
        open_album("album-cell-album-0", 0, 2)
        capture(f"gallery-two-{width}")
        if width == 1440:
            # En ajusté aussi, un clic sur le voile ferme.
            xdo("mousemove", "--window", window, 8, 8)
            xdo("click", 1)
        else:
            key("Escape")
        wait(lambda: viewer()["gallery"] is None, "La lightbox ne se ferme pas")
    xdo("windowsize", "--sync", window, 1440, 900)

    # Répondre vise l'événement de l'image affichée, pas celui du voisin.
    open_album("album-cell-album-1", 1, 2)
    click("viewer-reply")
    wait(lambda: viewer()["gallery"] is None, "Répondre ne ferme pas la galerie")
    wait(lambda: viewer()["reply"] == "$album-1", "Répondre vise un autre événement")
    capture("gallery-reply")
    click("cancel-reply")
    wait(lambda: viewer()["reply"] is None, "La réponse de test n'est pas annulée")
    # Enregistrer transmet la cible courante sans ouvrir de sélecteur réel.
    open_album("album-cell-album-1", 1, 2)
    save_target = viewer()["image_viewer"]["target"]
    click("viewer-save")
    wait(
        lambda: (profile / "preview-save.json").exists()
        and read("preview-save.json").get("name") == "Image 1.png",
        "Enregistrer n'est pas raccordé",
    )
    saved = read("preview-save.json")
    assert saved == {"url": save_target, "name": "Image 1.png"}, (saved, save_target)
    key("Escape")
    wait(lambda: viewer()["gallery"] is None, "La fermeture après Enregistrer garde l'image")

    results.append({"gallery_buttons":True,"gallery_loop":True,"zoom_preserves_image":True,"zoom_pan":True,"menu_and_reaction_event":"$album-1","reply_event":"$album-1","save_target":"album-1"})

    key("F5");wait(lambda:lengths()==[2,1,3,1,12],"Ajout à un album non invalidé")
    key("F4");wait(lambda:lengths()==[2,1,1,2,1,12],"Nouvelle légende non séparée")
    # Deleting the very image currently open must close the viewer too.
    for _ in range(12):
        data=geometry();chat=data["chat-message-list"];rect=data.get("album-cell-album-4")
        if rect and chat[1]+5 <= rect[1] and rect[1]+rect[3] <= chat[1]+chat[3]-5:
            break
        xdo("mousemove","--window",window,round(chat[0]+chat[2]/2),round(chat[1]+150))
        xdo("click","--repeat",2,"--delay",40,5)
    else:raise AssertionError("Image à supprimer hors du viewport")
    click("album-cell-album-4")
    wait(lambda:read("preview-gallery.json")["event"]=="$album-4","Image à supprimer non ouverte")
    key("F3");wait(lambda:lengths()==[2,1,2,1,12],"Suppression non regroupée")
    wait(lambda:read("preview-interactions.json")["gallery"] is None,"Image supprimée gardée dans la galerie")
    key("F2");verify()
    before=geometry()["message-album-0"]
    key("F6");wait(lambda:read("preview-albums.json")["messages"]==38,"Pagination non exécutée")
    after=geometry()["message-album-0"]
    assert abs(before[1]-after[1])<3,"L'historique déplace l'album visible"
    key("F2");verify()
    capture("albums-after-updates")
    results.append({"append_edit_remove":True,"history_anchor_preserved":True,"jump_to_inner_event":True})
    (destination/"report.json").write_text(json.dumps(results,indent=2)+"\n")
    print("OK albums : mosaïques, trois tailles, galerie/clavier/zoom, événement du menu et réaction, ajout/édition/suppression, historique et accès à une image intérieure",flush=True)


if __name__=="__main__":
    destination=ROOT/"sion-gpui/artifacts/albums-nov9"
    destination.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-chat-albums",exercise=exercise)
    server=ThreadingHTTPServer(("127.0.0.1",0),Originals)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    os.environ["SION_GPUI_TEST_IMAGE_ORIGIN"]=f"http://127.0.0.1:{server.server_port}"
    # Les originaux viennent de 127.0.0.1 : sans cette autorisation de
    # fixture, les médias partagés refusent le réseau local (backend.rs).
    os.environ["SION_GPUI_PREVIEW_LINK_FIXTURE"]="1"
    try:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-chat-albums-async",exercise=exercise)
    finally:
        RELEASE_ORIGINAL.set();server.shutdown();server.server_close()
