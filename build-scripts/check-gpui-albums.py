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

    def lengths():
        return [len(row) for row in read("preview-albums.json")["rows"]]

    def verify():
        data = geometry()
        rows = sorted([r for k, r in data.items() if k.startswith("message-")], key=lambda r:r[1])
        for a, b in zip(rows, rows[1:]):
            assert a[1] + a[3] <= b[1] + 1, f"Messages superposés : {a}, {b}"
        seen = set()
        manifest = read("preview-albums.json")["rows"]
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
    wait(lambda: lengths() == [2,1,3,1,10,1], "Regroupement initial incorrect")
    if log.stem.endswith("-async"):
        key("F2")
        wait(lambda:"album-cell-album-0" in read("preview-layout.json"),"Album initial absent")
        click("album-cell-album-0")
        wait(lambda:"/album-0.png" in REQUESTS,"Le média original n'est pas demandé")
        # Navigate while the first request is held by our local server.
        key("Right")
        wait(lambda:read("preview-interactions.json")["image_viewer"]["name"]=="Image 1.png","L'original suivant n'est pas décodé")
        assert read("preview-interactions.json")["image_viewer"]["height"]==800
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
        assert len(seen)==15, f"Images groupées non parcourues : {seen}"
        results.append({"window":[width,height],"album_images":len(seen),"overlap":False})

    xdo("windowsize", "--sync", window, 1440, 900)
    key("F2")
    wait(lambda:"album-cell-album-1" in read("preview-layout.json"),"Jump vers la deuxième image incorrect")
    verify()
    assert "reaction-album-1" in geometry() and "album-readers-album-1" in geometry(), "Réaction ou lecteurs perdus dans l'album"
    click("album-cell-album-1")
    wait(lambda:read("preview-gallery.json")["index"]==1,"La galerie n'ouvre pas l'image cliquée")
    assert read("preview-gallery.json")["count"]==2
    capture("gallery-second")
    click("viewer-previous")
    wait(lambda:read("preview-gallery.json")["index"]==0,"Bouton précédent non raccordé")
    key("Left"); time.sleep(.2)
    assert read("preview-gallery.json")["index"]==0, "Navigation avant le début"
    click("viewer-next")
    wait(lambda:read("preview-gallery.json")["index"]==1,"Bouton suivant non raccordé")
    key("Right");time.sleep(.2)
    assert read("preview-gallery.json")["index"]==1, "Navigation après la fin"
    # Zoom stays on the current picture, preserving arrow-key scrolling.
    click("viewer-picture");key("Left");time.sleep(.2)
    assert read("preview-gallery.json")["index"]==1, "La galerie change d'image pendant le zoom"
    key("Escape")
    wait(lambda:read("preview-interactions.json")["gallery"] is None,"La première fermeture garde l'image ouverte")
    key("F2")
    click("album-cell-album-1",3)
    wait(lambda:read("preview-message-menu.json")["event"]=="$album-1","Le menu vise un autre événement")
    assert read("preview-message-menu.json")["image"]=="album-image-1"
    capture("album-image-menu")
    key("Down");key("Return")
    wait(lambda:read("preview-interactions.json")["gallery"]["index"]==1 and read("preview-interactions.json")["image_viewer"]["name"]=="Image 1.png","Menu média vers la mauvaise image")
    key("Escape")
    wait(lambda:read("preview-interactions.json")["gallery"] is None,"La fermeture après le menu garde l'image ouverte")
    # The same native picker must keep the clicked event's reaction target.
    key("F2")
    click("emoji-reaction-$album-1")
    wait(lambda:read("preview-interactions.json")["picker"]["target"]=="reaction","Sélecteur absent sur l'image")
    assert read("preview-interactions.json")["gallery"] is None,"Le bouton de réaction ouvre aussi l'image"
    click("emoji-search");key("ctrl+a")
    xdo("type","--window",window,"--clearmodifiers",":joy:")
    catalog=json.loads((ROOT/"sion-gpui/assets/emoji.json").read_text())
    joy=next(i for i,e in enumerate(catalog) if e["emoji"]=="😂")
    wait(lambda:f"emoji-item-{joy}" in read("preview-layout.json"),"Emoji non filtré")
    click(f"emoji-item-{joy}")
    wait(lambda:(profile/"preview-reaction.json").exists(),"Réaction non transmise")
    assert read("preview-reaction.json")["event"]=="$album-1"
    wait(lambda:read("preview-interactions.json")["gallery"] is None,"Choisir une réaction clique à travers sur l'image")
    results.append({"gallery_buttons":True,"gallery_limits":True,"zoom_preserves_image":True,"menu_and_reaction_event":"$album-1"})

    key("F5");wait(lambda:lengths()==[2,1,3,1,10,2],"Ajout à un album non invalidé")
    key("F4");wait(lambda:lengths()==[2,1,1,2,1,10,2],"Nouvelle légende non séparée")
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
    key("F3");wait(lambda:lengths()==[2,1,2,1,10,2],"Suppression non regroupée")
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
    try:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-chat-albums-async",exercise=exercise)
    finally:
        RELEASE_ORIGINAL.set();server.shutdown();server.server_close()
