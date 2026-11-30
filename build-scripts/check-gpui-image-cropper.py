#!/usr/bin/env python3
"""Contrôle l'éditeur de recadrage d'image (avatar, logo d'espace, salon).

Chaque geste part d'un rectangle publié par `record_bounds` : ouverture depuis
le panneau Compte, molette (zoom affiché), glisser, valider (payload de
vérification : rectangle source attendu, sortie 256×256), annuler sans envoi,
Échap. Un second passage vérifie le logo d'espace et le bouton du logo de
salon dans la gestion du salon, en français puis en anglais.

Les captures du cadrage sont aussi lues au pixel, sur la fixture synthétique
quatre quadrants : rouge et bleu doivent rester distincts (une texture RGBA
donnée à `RenderImage` inverse R/B), aucune diagonale ne doit être recouverte
par le masque des coins (l'ancien traçait une croix jusqu'au centre), et les
coins hors du galbe doivent rester masqués, carré comme médaillon rond.
"""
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

    def layout(self):
        return self.load("preview-layout.json")

    def bounds(self, name):
        # Le fichier est réécrit à chaque image (purge des clés volatiles puis
        # `record_bounds`) : deux lectures identiques donnent le rectangle posé.
        previous = None
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                current = self.layout().get(name)
            except (FileNotFoundError, json.JSONDecodeError):
                current = None
            if current is not None and current == previous:
                return current
            previous = current
            time.sleep(.04)
        raise AssertionError(f"Rectangle instable ou absent : {name}")

    def fields(self):
        return self.load("preview-interactions.json")["fields"]

    def wait(self, predicate, message):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline and self.process.poll() is None:
            try:
                if predicate():
                    return
            except (FileNotFoundError, KeyError, TypeError, json.JSONDecodeError,
                    subprocess.CalledProcessError):
                pass
            time.sleep(.05)
        raise AssertionError(message)

    def xdo(self, *args):
        return subprocess.check_output(["xdotool", *map(str, args)], text=True, timeout=5).strip()

    def key(self, value):
        self.xdo("key", "--window", self.window, "--clearmodifiers", value)

    def point(self, x, y):
        self.xdo("mousemove", "--window", self.window, round(x), round(y))
        time.sleep(.15)
        assert self.xdo("getwindowfocus") == self.window, "Focus perdu pendant le contrôle"

    def click_at(self, rect):
        self.point(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
        self.xdo("click", 1)
        time.sleep(.2)

    def click(self, name):
        self.wait(lambda: name in self.layout(), f"Contrôle absent : {name}")
        b = self.bounds(name)
        time.sleep(.15)
        self.click_at(b)
        return b

    def command(self, action):
        path = self.profile / "preview-account-command.json"
        path.write_text(json.dumps({"action": action}))
        self.wait(lambda: not path.exists(), f"Commande non consommée : {action}")
        time.sleep(.15)

    def capture(self, name):
        time.sleep(.25)
        path = self.destination / (name + ".png")
        subprocess.run(["import", "-window", self.window, str(path)], check=True, timeout=10)
        assert path.stat().st_size > 4096, f"Capture vide : {path}"
        return path

    def open_account(self):
        self.wait(lambda: "profile" in self.layout(), "Module profil absent")
        b = self.bounds("profile")
        self.point(b[0] + b[2] / 2, b[1] + 20)
        self.xdo("click", 1)
        self.wait(lambda: "name" in self.fields() and "account-popover" in self.layout(),
                  "Le panneau Compte ne s’ouvre pas")

    def crop_keys(self, message):
        self.wait(lambda: "image-cropper" in self.layout()
                  and "crop-confirm" in self.layout()
                  and "crop-cancel" in self.layout()
                  and "image-cropper-frame" in self.layout(), message)

    def crop_closed(self, message):
        self.wait(lambda: "image-cropper" not in self.layout(), message)

    def payload(self):
        return self.load("preview-crop.json")

    def wheel_up(self, count=3):
        frame = self.bounds("image-cropper-frame")
        self.point(frame[0] + frame[2] / 2, frame[1] + frame[3] / 2)
        self.xdo("click", "--repeat", count, "--delay", 120, 4)
        time.sleep(.35)

    def drag(self, dx, dy):
        frame = self.bounds("image-cropper-frame")
        x = frame[0] + frame[2] / 2
        y = frame[1] + frame[3] / 2
        self.point(x, y)
        self.xdo("mousedown", 1)
        for step in range(1, 6):
            self.xdo("mousemove", "--window", self.window,
                     round(x + dx * step / 5), round(y + dy * step / 5))
            time.sleep(.06)
        self.xdo("mouseup", 1)
        time.sleep(.3)

    def open_room_management(self):
        self.click("room-settings")
        time.sleep(.3)
        self.key("Down")
        self.key("Return")
        self.wait(lambda: "room-avatar" in self.layout(), "La gestion du salon ne s’ouvre pas")


# Quadrants de `image_crop::fixture` : rouge en haut à gauche, bleu en haut à
# droite, jaune en bas à gauche, vert en bas à droite.
QUADRANTS = {
    (False, False): (214, 88, 74),
    (True, False): (74, 168, 214),
    (False, True): (232, 196, 92),
    (True, True): (104, 190, 128),
}


def distance(actual, expected):
    return sum((a - e) ** 2 for a, e in zip(actual[:3], expected)) ** .5


def assert_pixel(image, x, y, expected, label, tolerance=55):
    actual = image.getpixel((round(x), round(y)))
    assert distance(actual, expected) <= tolerance, (
        f"{label} : pixel {actual} à ({round(x)}, {round(y)}), attendu {expected}")


def captured_cropper(f, name):
    """Capture l'éditeur seulement quand la texture est réellement peinte.

    `crop_keys` attend les sondes de layout, écrites avant que la texture
    décodée ne soit peinte ; sous Lavapipe la première capture peut montrer le
    fond du panneau. Trois lectures bornées, le même oracle de couleurs décide
    (quadrant bas-droit, toujours couvert par le cadre rond ou carré).
    """
    frame = f.bounds("image-cropper-frame")
    path = f.capture(name)
    actual = None
    for _ in range(3):
        with Image.open(path) as capture:
            image = capture.convert("RGB")
        cx = frame[0] + frame[2] / 2
        cy = frame[1] + frame[3] / 2
        actual = image.getpixel((round(cx + 14), round(cy + 14)))
        if distance(actual, QUADRANTS[(True, True)]) <= 55:
            return path, frame
        time.sleep(.4)
        path = f.capture(name)
    raise AssertionError(f"Texture du recadrage non peinte après 3 captures : {actual}")


def assert_cropper_pixels(path, frame, round_):
    """Pixels du cadrage : quadrants distincts, pas de croix, galbe conservé.

    Le repère blanc de la fixture occupe le centre : les diagonales sont
    échantillonnées à partir de 14 px du centre, sur toute leur longueur, pour
    qu'un trait sombre reliant les coins au centre soit vu même s'il est fin.
    """
    with Image.open(path) as capture:
        image = capture.convert("RGB")
    cx = frame[0] + frame[2] / 2
    cy = frame[1] + frame[3] / 2
    # Dans le médaillon rond, la diagonale sort du disque au-delà de ~91 px.
    max_diagonal = 72 if round_ else 100
    for offset in range(14, max_diagonal + 1, 3):
        for sx in (-1, 1):
            for sy in (-1, 1):
                assert_pixel(
                    image, cx + sx * offset, cy + sy * offset,
                    QUADRANTS[(sx > 0, sy > 0)],
                    f"diagonale {'ronde' if round_ else 'carrée'} à {offset} px")
    # Rouge et bleu doivent rester franchement opposés : une texture RGBA
    # donnée à `RenderImage` (BGRA) inverse les canaux R/B.
    red = image.getpixel((round(cx - 80), round(cy - 80)))
    blue = image.getpixel((round(cx + 80), round(cy - 80)))
    assert red[0] > 150 and red[2] < 130, f"quadrant rouge inversé : {red}"
    assert blue[2] > 160 and blue[0] < 130, f"quadrant bleu inversé : {blue}"
    # Le coin hors de l'arc est masqué à la couleur du panneau, pas à celle de
    # l'image ; le bord (loin des coins et de la frontière des quadrants) reste
    # couvert par l'image.
    corner = image.getpixel((round(frame[0] + 1), round(frame[1] + 1)))
    assert distance(corner, QUADRANTS[(False, False)]) > 45, (
        f"coin {'rond' if round_ else 'carré'} non masqué : {corner}")
    assert_pixel(image, frame[0] + (4 if round_ else 1), cy - 20,
                 QUADRANTS[(False, False)], "bord gauche du cadrage")
    if round_:
        assert_pixel(image, frame[0] + 40, frame[1] + 40, QUADRANTS[(False, False)],
                     "intérieur du médaillon rond")
    else:
        # Un rayon de 12 px ne masque que le coin : à 20 px l'image est visible.
        assert_pixel(image, frame[0] + 20, frame[1] + 20, QUADRANTS[(False, False)],
                     "intérieur du cadre carré")


def expected_rect(width, height, zoom, offset):
    """Même géométrie que `image_crop::crop_rect`, en pixels source."""
    scale = max(260. / width, 260. / height) * max(1., min(5., zoom))
    side = min(260. / scale, float(width), float(height))
    x = max(0., min((width - side) / 2. - offset[0] / scale, width - side))
    y = max(0., min((height - side) / 2. - offset[1] / scale, height - side))
    return x, y, side


def assert_payload(f, expected_target, zoom=None, offset=None):
    assert (f.profile / "preview-crop.json").is_file(), "Aucun payload de cadrage écrit"
    data = f.payload()
    assert data["target"] == expected_target, data
    assert isinstance(data["round"], bool), data
    assert data["out"] == [256, 256], f"Sortie non 256×256 : {data['out']}"
    assert data["bytes"] > 1024, f"JPEG trop petit : {data['bytes']}"
    if zoom is not None:
        assert abs(data["zoom"] - zoom) < .02, f"Zoom envoyé {data['zoom']} au lieu de {zoom}"
    if offset is not None:
        assert abs(data["offset"][0] - offset[0]) < 2 and abs(data["offset"][1] - offset[1]) < 2, \
            f"Déplacement envoyé {data['offset']} au lieu de {offset}"
    x, y, side = expected_rect(1200, 800, data["zoom"], data["offset"])
    rect = data["rect"]
    assert abs(rect["x"] - x) < 1.5 and abs(rect["y"] - y) < 1.5 \
        and abs(rect["side"] - side) < 1.5, f"Rectangle {rect} au lieu de {(x, y, side)}"
    return data


def account_french(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    f.open_account()
    f.click("account-avatar")
    f.crop_keys("L’avatar n’ouvre pas l’éditeur de recadrage")
    assert (f.profile / "preview-crop.json").exists() is False, "Payload écrit avant validation"
    frame = f.bounds("image-cropper-frame")
    # 260 px de cadre, moins la bordure 2 px de chaque côté : le canvas
    # enregistre sa boîte de contenu.
    assert abs(frame[2] - 256) < 1 and abs(frame[3] - 256) < 1, f"Zone de cadrage {frame}"
    image = f.bounds("image-cropper-image")
    assert image[2] >= 256 and image[3] >= 256, (
        f"La texture ne couvre pas la zone de cadrage : {image}")
    path, frame = captured_cropper(f, "00-account-editor")
    assert_cropper_pixels(path, frame, round_=True)

    f.wheel_up(3)
    # La molette ne change que l'échelle de la boîte (aucun recadrage CPU) :
    # 384 px de large à zoom 1, ×1,1³ ≈ 511 px.
    zoomed = f.bounds("image-cropper-image")
    assert abs(zoomed[2] - 384 * 1.1 ** 3) <= 6, f"Zoom non appliqué à la texture : {zoomed}"
    f.drag(60, 30)
    f.capture("01-account-zoom-drag")
    # Le glisser déplace la texture par la mise en page (aucun recadrage CPU) :
    # l'image doit avoir suivi la souris, au rapport de la boîte de contenu.
    moved = f.bounds("image-cropper-image")
    assert abs(moved[2] - zoomed[2]) <= 1 and abs(moved[3] - zoomed[3]) <= 1, (
        f"Le glisser a changé l'échelle de l'image : {zoomed} -> {moved}")
    assert 50 < moved[0] - zoomed[0] < 70 and 25 < moved[1] - zoomed[1] < 35, (
        f"L'image n'a pas suivi le glisser : {zoomed} -> {moved}")
    f.click("crop-confirm")
    f.crop_closed("Valider ne ferme pas l’éditeur")
    data = assert_payload(f, "account", zoom=1.1 ** 3, offset=(60, 30))
    assert data["crops"] == 0, (
        f"{data['crops']} recadrage(s) CPU pendant le glisser et la molette, attendu 0")
    assert data["round"] is True, "L’avatar du compte doit être rond"
    f.wait(lambda: f.load("preview-interactions.json")["account"]["avatar_uploading"] is True,
           "L’avatar validé ne passe pas en envoi")
    f.capture("02-account-confirmed")
    f.command("avatar-done")

    # Annuler : aucun payload, aucune mise en attente.
    (f.profile / "preview-crop.json").unlink(missing_ok=True)
    f.click("account-avatar")
    f.crop_keys("Le second avatar n’ouvre pas l’éditeur")
    f.click("crop-cancel")
    f.crop_closed("Annuler ne ferme pas l’éditeur")
    assert not (f.profile / "preview-crop.json").exists(), "Annuler envoie le cadrage"
    f.capture("03-account-cancelled")

    # Échap : même contrat.
    f.click("account-avatar")
    f.crop_keys("Le troisième avatar n’ouvre pas l’éditeur")
    f.key("Escape")
    f.crop_closed("Échap ne ferme pas l’éditeur")
    assert not (f.profile / "preview-crop.json").exists(), "Échap envoie le cadrage"
    f.capture("04-account-escape")
    print("OK éditeur d’image FR : avatar (molette, glisser, 256×256), annuler, Échap",
          flush=True)


def room_logo_geometry(f, message):
    """Le logo éditable vit dans l'en-tête de la fenêtre : carré de 36 px,
    badge crayon, aucune ligne « Changer l'image » dans le corps."""
    f.wait(lambda: "room-avatar" in f.layout(), message)
    room = f.layout()["room-avatar"]
    assert abs(room[2] - room[3]) <= 1, f"logo d’en-tête non carré : {room}"
    assert 30 <= room[2] <= 44, f"logo d’en-tête hors taille : {room}"
    header = f.layout()["roomdlg-header"]
    assert header[1] <= room[1] and room[1] + room[3] <= header[1] + header[3], (
        f"le logo n’est pas dans l’en-tête : {room} / {header}")
    badge = f.layout()["room-avatar-badge"]
    centre = (badge[0] + badge[2] / 2, badge[1] + badge[3] / 2)
    assert room[0] + room[2] / 2 <= centre[0] <= room[0] + room[2] + 4, (
        f"badge non ancré au coin droit : {badge} / {room}")
    assert room[1] + room[3] / 2 <= centre[1] <= room[1] + room[3] + 4, (
        f"badge non ancré au coin bas : {badge} / {room}")


def room_french(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    room_logo_geometry(f, "Logo d’en-tête absent de la gestion du salon")
    f.capture("05-room-management")
    f.click("room-avatar")
    f.crop_keys("Le logo de salon n’ouvre pas l’éditeur")
    path, frame = captured_cropper(f, "06-room-editor")
    assert_cropper_pixels(path, frame, round_=False)
    f.click("crop-cancel")
    f.crop_closed("Annuler ne ferme pas l’éditeur du salon")
    assert not (f.profile / "preview-crop.json").exists(), "Le logo de salon est envoyé sans validation"
    print("OK éditeur d’image FR : logo d’en-tête (36 px, badge) et éditeur ouvert", flush=True)


def account_english(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    f.open_account()
    f.click("account-avatar")
    f.crop_keys("English avatar does not open the cropper")
    f.capture("en-01-account-editor")
    f.click("crop-confirm")
    f.crop_closed("English confirm does not close the cropper")
    assert_payload(f, "account")
    f.command("avatar-done")
    print("OK éditeur d’image EN : avatar confirmé (256×256)", flush=True)


def room_english(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    room_logo_geometry(f, "English room header logo missing")
    f.capture("en-02-room-management")
    f.click("room-avatar")
    f.crop_keys("English room logo does not open the cropper")
    f.capture("en-03-room-editor")
    f.key("Escape")
    f.crop_closed("English Escape does not close the room cropper")
    assert not (f.profile / "preview-crop.json").exists(), "English Escape sent the room crop"
    print("OK éditeur d’image EN : bouton de logo de salon et Échap sans envoi", flush=True)


def space_french(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    f.wait(lambda: "space-logo-pick" in f.layout(), "Le logo d’espace n’est pas peint")
    f.capture("07-space-dialog")
    f.click("space-logo-pick")
    f.crop_keys("Le logo d’espace n’ouvre pas l’éditeur")
    assert not (f.profile / "preview-crop.json").exists(), "Payload écrit sans validation"
    path, frame = captured_cropper(f, "08-space-editor")
    assert_cropper_pixels(path, frame, round_=False)
    f.click("crop-confirm")
    f.crop_closed("Valider ne ferme pas l’éditeur du logo d’espace")
    action = f.load("preview-space-action.json")
    assert action["action"] == "avatar", action
    data = assert_payload(f, "space:" + action["space"])
    assert data["round"] is False, "Le logo d’espace ne doit pas être masqué en rond"
    f.capture("09-space-confirmed")
    print("OK éditeur d’image FR : logo d’espace confirmé (256×256, cible espace)", flush=True)


def space_english(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    f.wait(lambda: "space-logo-pick" in f.layout(), "English space logo missing")
    f.click("space-logo-pick")
    f.crop_keys("English space logo does not open the cropper")
    f.capture("en-03-space-editor")
    f.key("Escape")
    f.crop_closed("English Escape does not close the cropper")
    assert not (f.profile / "preview-crop.json").exists(), "English Escape sent the crop"
    print("OK éditeur d’image EN : logo d’espace, Échap sans envoi", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/image-cropper"
    destination.mkdir(parents=True, exist_ok=True)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    ui.run_scenario(binary, destination, "parity-account", exercise=account_french)
    ui.run_scenario(binary, destination, "parity-account-en", exercise=account_english)
    ui.run_scenario(binary, destination, "parity-room-management", exercise=room_french)
    ui.run_scenario(binary, destination, "parity-room-management-en", exercise=room_english)
    ui.run_scenario(binary, destination, "parity-spaces", exercise=space_french)
    ui.run_scenario(binary, destination, "parity-spaces-en", exercise=space_english)
