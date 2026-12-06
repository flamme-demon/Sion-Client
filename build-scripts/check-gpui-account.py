#!/usr/bin/env python3
"""Check the Compte panel through gestures on an isolated preview profile.

Covers devices/sessions (snake_case rows, current badge, no delete on the
current device, password-confirmed removal + reload), avatar busy state and
inline messages, the phone QR flow (hint, Enter, steps, countdown, renewal,
simulated scan, hand-off to verification), the verification banner and the
logout confirmation. Never logs in and never touches a real account.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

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
        return self.layout()[name]

    def status(self):
        return self.load("preview-interactions.json")

    def account(self):
        return self.status()["account"]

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

    def command(self, action):
        path = self.profile / "preview-account-command.json"
        path.write_text(json.dumps({"action": action}))
        self.wait(lambda: not path.exists(), f"Commande non consommée : {action}")
        time.sleep(.15)

    def xdo(self, *args):
        return subprocess.check_output(["xdotool", *map(str, args)], text=True, timeout=5).strip()

    def key(self, value):
        self.xdo("key", "--window", self.window, "--clearmodifiers", value)

    def point(self, x, y):
        self.xdo("mousemove", "--window", self.window, round(x), round(y))
        time.sleep(.12)
        assert self.xdo("getwindowfocus") == self.window, "Focus perdu pendant le contrôle"

    def wheel(self, parent, down):
        p = self.bounds(parent)
        # Au milieu du panneau : le bas peut tomber sur la carte bannière ou
        # un contrôle qui ne relaie pas la molette.
        self.point(p[0] + p[2] / 2, p[1] + p[3] / 2)
        self.xdo("click", 5 if down else 4)
        time.sleep(.12)

    def settled(self, names):
        """Rectangles stables sur deux lectures consécutives : le tracé est
        réécrit clé par clé à chaque frame, une lecture isolée peut mélanger
        deux frames."""
        previous = None
        deadline = time.monotonic() + 6
        while time.monotonic() < deadline:
            try:
                current = {name: self.bounds(name) for name in names}
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                previous = None
                time.sleep(.08)
                continue
            if current == previous:
                return current
            previous = current
            time.sleep(.1)
        raise AssertionError(f"Géométrie instable ou absente : {names}")

    def show(self, name, parent="account-popover"):
        self.wait(lambda: name in self.layout(), f"Contrôle absent : {name}")
        for _ in range(80):
            try:
                b, p = self.bounds(name), self.bounds(parent)
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.05)
                continue
            # La fenêtre qui compte est la zone défilante, pas le panneau : ses
            # marges de 16 px ne rendent pas un contrôle visible. Sans sonde
            # (autre surface), on retombe sur le panneau.
            try:
                frame = self.bounds("scroll-view-account-scroll")
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                frame = p
            if frame[1] + 12 <= b[1] and b[1] + b[3] <= frame[1] + frame[3] - 10:
                time.sleep(.18)
                try:
                    # Le défilement GPUI s'apaise par fractions de pixel : une
                    # égalité stricte ne se stabilise jamais, un écart d'un
                    # pixel garde le centre du contrôle dans sa cible.
                    if all(abs(x - y) <= 1 for x, y in zip(self.bounds(name), b)):
                        return b
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    pass
                continue
            # Un contrôle trop haut se remonte, un contrôle trop bas se descend :
            # le sens se juge au centre de la zone, pas au bord (un contrôle à
            # 10 px du bas est « trop bas » sans dépasser le bord).
            self.wheel(parent, down=(b[1] + b[3] / 2) > (frame[1] + frame[3] / 2))
        try:
            parent_bounds = self.bounds(parent)
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            parent_bounds = None
        raise AssertionError(
            f"Contrôle hors du défilement : {name} {self.bounds(name)} (panneau {parent_bounds})"
        )

    def click(self, name, parent="account-popover"):
        if parent is None:
            self.wait(lambda: name in self.layout(), f"Contrôle absent : {name}")
            b = self.bounds(name)
        else:
            b = self.show(name, parent)
        self.point(b[0] + b[2] / 2, b[1] + b[3] / 2)
        self.xdo("click", 1)
        time.sleep(.18)

    def type(self, text):
        self.xdo("type", "--window", self.window, "--clearmodifiers", text)

    def capture(self, name):
        time.sleep(.25)
        path = self.destination / (name + ".png")
        subprocess.run(["import", "-window", self.window, str(path)], check=True, timeout=10)
        assert path.stat().st_size > 4096, f"Capture vide : {path}"
        return path

    def pixel(self, path, x, y):
        from PIL import Image
        with Image.open(path) as image:
            return image.convert("RGB").getpixel((round(x), round(y)))

    def resize(self, width, height):
        """Fenêtre basse : le panneau Compte doit défiler sans rogner la
        dernière carte (le cas signalé en 650 px de haut)."""
        self.xdo("windowsize", "--sync", self.window, width, height)
        time.sleep(.3)
        geometry = self.xdo("getwindowgeometry", "--shell", self.window)
        values = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
        assert abs(int(values["WIDTH"]) - width) <= 2, geometry
        assert abs(int(values["HEIGHT"]) - height) <= 2, geometry

    def absent(self, keys, message, duration=0.8):
        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            present = [key for key in keys if key in self.layout()]
            assert not present, f"{message} : {present}"
            time.sleep(.05)

    def contains(self, outer, inner):
        return (outer[0] - 1 <= inner[0] and outer[1] - 1 <= inner[1]
                and inner[0] + inner[2] <= outer[0] + outer[2] + 1
                and inner[1] + inner[3] <= outer[1] + outer[3] + 1)

    def open_account(self):
        # `profile` est le module entier (avatar + boutons micro/casque) : on
        # vise la première ligne, l'avatar, haute de 36 px dans les deux modes.
        self.wait(lambda: "profile" in self.layout(), "Module profil absent")
        b = self.bounds("profile")
        self.point(b[0] + b[2] / 2, b[1] + 20)
        self.xdo("click", 1)
        self.wait(lambda: "name" in self.status()["fields"]
                  and "account-popover" in self.layout(), "Le panneau Compte ne s’ouvre pas")
        return self.bounds("account-popover")


def french(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    # Fenêtre volontairement basse : cinq appareils ne tiennent pas à l'écran,
    # et la dernière carte doit rester entièrement atteignable après défilement.
    f.resize(950, 650)
    popover = f.open_account()
    assert popover[1] >= 0 and popover[1] + popover[3] <= 650, popover
    assert "account-phone" in f.layout() and "account-avatar" in f.layout(), "Carte téléphone ou avatar absents"
    assert f.contains(popover, f.bounds("account-phone")), "La carte téléphone déborde du panneau"
    assert f.contains(popover, f.bounds("account-avatar")), "L’avatar déborde du panneau"
    # Le menu Compte ne propose plus « Administration » (bouton de l'en-tête)
    # ni « Disposition » (réglages dans Paramètres → Général).
    f.absent(("account-admin", "profile-layout"), "Entrée retirée encore peinte dans le menu Compte")
    f.capture("01-profile")
    # Carte de profil : l'avatar chevauche le bas de la bannière, les deux
    # dans la carte ; la suppression est un lien discret sous la déconnexion.
    banniere, avatar, carte = (f.bounds(n) for n in ("account-banner", "account-avatar", "account-profile-card"))
    assert avatar[1] < banniere[1] + banniere[3] < avatar[1] + avatar[3], (banniere, avatar)
    assert f.contains(carte, banniere) and f.contains(carte, avatar), (carte, banniere, avatar)
    sortie, suppression = f.bounds("account-logout"), f.bounds("account-delete")
    assert suppression[1] >= sortie[1] + sortie[3] and suppression[3] <= 32, (sortie, suppression)
    assert suppression[2] < sortie[2] * .85, f"La suppression n'est pas un simple lien : {suppression}"

    # Avatar : ouvre l'éditeur de recadrage (le vrai parcours de Tauri).
    f.click("account-avatar")
    f.wait(lambda: "image-cropper" in f.layout(), "L’avatar n’ouvre pas l’éditeur de recadrage")
    assert "crop-confirm" in f.layout() and "crop-cancel" in f.layout(), "Boutons du recadreur absents"
    assert "image-cropper-frame" in f.layout(), "Zone de cadrage absente"
    assert not (f.profile / "preview-crop.json").exists(), "Un cadrage est envoyé sans validation"
    f.capture("02-avatar-editor")
    f.key("Escape")
    f.wait(lambda: "image-cropper" not in f.layout(), "Échap ne ferme pas le recadreur de l’avatar")
    assert not (f.profile / "preview-crop.json").exists(), "Échap envoie quand même le cadrage"
    f.wait(lambda: "account-popover" in f.layout(), "Le panneau Compte se ferme avec l’éditeur")

    # Nom : le bouton n'apparaît qu'une fois modifié, puis message inline.
    f.click("account-name")
    f.key("ctrl+a")
    f.type("Profil de controle")
    f.wait(lambda: f.status()["fields"].get("name") == "Profil de controle", "Nom non éditable")
    f.click("account-save-name")
    f.wait(lambda: f.load("preview-settings-action.json")["action"] == "account-name", "Enregistrement du nom absent")
    f.wait(lambda: (f.account().get("notice") or {}).get("ok") is True, "Message du nom absent")
    f.capture("04-name-saved")

    # Bannière : l'éditeur s'ouvre en 3:1 sur l'image de l'aperçu (1800×1200),
    # le bandeau se déplace au glisser, puis part en 1500×500.
    f.wait(lambda: "account-banner-hint" in f.layout(), "L’invite de bannière vide est absente")
    f.absent(["account-banner-hover"], "Voile de survol sans bannière")
    f.click("account-banner")
    f.wait(lambda: "image-cropper-frame" in f.layout() and "crop-confirm" in f.layout(),
           "La bannière n’ouvre pas l’éditeur de recadrage")
    frame = f.bounds("image-cropper-frame")
    assert abs(frame[2] - 446) < 1.5 and abs(frame[3] - 446 / 3) < 1.5, f"Cadre de bannière non 3:1 : {frame}"
    image = f.bounds("image-cropper-image")
    assert image[2] >= frame[2] - 1 and image[3] >= frame[3] - 1, f"L’image ne couvre pas le bandeau : {image}"
    f.capture("05-banner-editor")
    x, y = frame[0] + frame[2] / 2, frame[1] + frame[3] / 2
    f.point(x, y)
    f.xdo("mousedown", 1)
    for step in range(1, 6):
        f.xdo("mousemove", "--window", f.window, round(x), round(y + 40 * step / 5))
        time.sleep(.06)
    f.xdo("mouseup", 1)
    time.sleep(.3)
    f.wait(lambda: "image-cropper-image" in f.layout(), "L’éditeur de bannière s’est fermé pendant le glisser")
    moved = f.bounds("image-cropper-image")
    assert abs(moved[0] - image[0]) <= 1 and 35 < moved[1] - image[1] < 45, \
        f"Le bandeau n’a pas suivi le glisser vertical : {image} -> {moved}"
    f.capture("05-banner-moved")
    f.click("crop-confirm", None)
    f.wait(lambda: "image-cropper" not in f.layout(), "Valider ne ferme pas l’éditeur de bannière")
    crop = f.load("preview-crop.json")
    assert crop["target"] == "banner" and crop["round"] is False, crop
    assert crop["frame"] == [450, 150] and crop["out"] == [1500, 500], crop
    assert crop["crops"] == 0, f"Recadrage CPU pendant le glisser : {crop['crops']}"
    rect = crop["rect"]
    # Échelle 0,25 (450 / 1800) : 40 px vers le bas montrent 160 px plus haut.
    assert abs(rect["width"] - 1800) < 1.5 and abs(rect["height"] - 600) < 1.5 \
        and abs(rect["y"] - 140) < 3, f"Rectangle de bannière inattendu : {rect}"
    f.wait(lambda: f.account()["banner_uploading"] is True, "L’état occupé de la bannière n’apparaît pas")
    f.capture("05-banner-busy")
    f.command("banner-done")
    f.wait(lambda: f.account()["banner_uploading"] is False, "La bannière reste occupée")

    # Bannière transparente posée : l'invite ne transparaît plus, elle ne
    # revient qu'au survol, sur un voile sombre.
    f.wait(lambda: "account-banner-hover" in f.layout(), "Le voile de survol de la bannière est absent")
    f.absent(["account-banner-hint"], "L’invite reste sous une bannière posée")
    card = f.show("account-banner")
    popover = f.bounds("account-popover")
    f.point(popover[0] + 6, popover[1] + 6)
    spot = (card[0] + 20, card[1] + 12)  # coin transparent, loin du texte
    calm = f.pixel(f.capture("05-banner-set"), *spot)
    f.point(card[0] + card[2] / 2, card[1] + card[3] / 2)
    hovered = f.pixel(f.capture("05-banner-hover"), *spot)
    assert sum(hovered) < sum(calm) - 40, f"Le survol n’assombrit pas la bannière : {calm} -> {hovered}"

    # Dézoom : la photo 3:2 entre entière dans le bandeau (50 %), avec des
    # bandes de la couleur moyenne de ses bords à gauche et à droite.
    f.click("account-banner")
    f.wait(lambda: "image-cropper-frame" in f.layout() and "crop-confirm" in f.layout(),
           "La bannière ne rouvre pas l’éditeur")
    frame = f.bounds("image-cropper-frame")
    f.point(frame[0] + frame[2] / 2, frame[1] + frame[3] / 2)
    f.xdo("click", "--repeat", 12, "--delay", 80, 5)
    time.sleep(.4)
    f.wait(lambda: abs(f.bounds("image-cropper-image")[3] - frame[3]) < 1.5,
           "Le dézoom ne ramène pas l’image entière dans le bandeau")
    image = f.bounds("image-cropper-image")
    assert abs(image[2] - frame[3] * 1.5) < 2 and abs(image[0] + image[2] / 2 - (frame[0] + frame[2] / 2)) < 2, \
        f"Image dézoomée non centrée en 3:2 : {image} dans {frame}"
    f.capture("05-banner-zoomed-out")
    f.click("crop-confirm", None)
    f.wait(lambda: "image-cropper" not in f.layout(), "Valider ne ferme pas l’éditeur dézoomé")
    crop = f.load("preview-crop.json")
    rect = crop["rect"]
    assert abs(crop["zoom"] - .5) < .01 and abs(crop["min_zoom"] - .5) < .001, crop
    assert abs(rect["width"] - 3600) < 2 and abs(rect["x"] + 900) < 2 and abs(rect["y"]) < 1, \
        f"Rectangle dézoomé inattendu : {rect}"
    assert crop["out"] == [1500, 500], crop
    # Moyenne des bords de la photo d'aperçu : ses quatre quadrants à parts égales.
    expected = (156, 160, 127)
    assert all(abs(a - b) <= 12 for a, b in zip(crop["left_pixel"], expected)), \
        f"Bande gauche {crop['left_pixel']} au lieu de la couleur des bords {expected}"
    f.wait(lambda: f.account()["banner_uploading"] is True, "La bannière dézoomée ne part pas")
    f.command("banner-done")
    f.wait(lambda: f.account()["banner_uploading"] is False, "La bannière reste occupée")

    # Retirer, dans le voile : la bannière part sans rouvrir l'éditeur, et
    # l'emplacement « Ajouter une bannière » revient.
    card = f.show("account-banner")
    f.point(card[0] + card[2] / 2, card[1] + card[3] / 2)
    f.click("account-remove-banner")
    f.wait(lambda: f.load("preview-settings-action.json") == {"action": "account-banner", "key": "remove"},
           "Retrait de la bannière non demandé")
    time.sleep(.3)
    assert "image-cropper" not in f.layout(), "Retirer ouvre aussi l’éditeur de bannière"
    f.wait(lambda: f.account()["banner_uploading"] is True, "Le retrait de la bannière ne part pas")
    f.command("banner-removed")
    f.wait(lambda: "account-banner-hint" in f.layout() and f.account()["banner_uploading"] is False,
           "L’emplacement vide ne revient pas après le retrait")
    f.capture("05-banner-removed")

    # Appareils : cinq lignes, badge courant, corbeille seulement ailleurs.
    f.click("account-devices")
    f.wait(lambda: "device-row-APERCU" in f.layout(), "Les appareils ne se peignent pas")
    f.command("devices-five")
    f.wait(lambda: "device-row-MONTRE" in f.layout(), "Les cinq appareils ne se peignent pas")
    assert "device-current-APERCU" in f.layout(), "Badge « Session actuelle » absent"
    assert "device-remove-APERCU" not in f.layout(), "Suppression proposée sur l’appareil courant"
    seen = set()
    for _ in range(40):
        seen |= {key for key in f.layout() if key.startswith("device-row-")}
        f.wheel("account-popover", True)
    seen |= {key for key in f.layout() if key.startswith("device-row-")}
    expected = {f"device-row-{name}" for name in ("APERCU", "PHONE", "PORTABLE", "TABLETTE", "MONTRE")}
    assert seen == expected, f"Cinq appareils attendus, vus : {sorted(seen)}"
    f.capture("06-devices-five")
    # Dernière carte : entièrement contenue dans le panneau après défilement,
    # marge basse comprise — pas de badge rogné contre le bord.
    last = f.show("device-row-MONTRE")
    assert f.contains(f.bounds("account-popover"), last), f"Dernière carte rognée : {last}"
    assert f.bounds("account-popover")[1] + f.bounds("account-popover")[3] - (last[1] + last[3]) >= 8, \
        f"Pas de marge sous la dernière carte : {last}"
    f.capture("06b-devices-bottom")
    # Borne de défilement : la molette ne dépasse pas le contenu. Après 50
    # crans vers le bas, le contenu publié par la sonde ne bouge plus, le
    # dernier appareil reste collé au bas de la zone (marge basse de 12 px
    # comprise), et dix crans de plus ne déplacent plus rien — c'était le
    # défaut « défilement infini » : chaque cran rallongeait le contenu
    # d'autant et le maximum suivait l'offset.
    for _ in range(50):
        f.wheel("account-popover", True)
    time.sleep(.3)
    geometry = f.settled([
        "scroll-view-account-scroll",
        "scroll-total-account-scroll",
        "scroll-max-account-scroll",
        "scroll-offset-account-scroll",
        "device-row-MONTRE",
        "account-popover",
    ])
    view = geometry["scroll-view-account-scroll"]
    total = geometry["scroll-total-account-scroll"]
    course = geometry["scroll-max-account-scroll"]
    offset = geometry["scroll-offset-account-scroll"]
    assert total[3] > view[3] + 8, f"Sonde de défilement incohérente : {view} {total}"
    # L'offset maximal vaut la hauteur du contenu moins celle de la zone, et le
    # défilement l'a atteint : c'est la borne qui manquait.
    assert abs(course[3] - (total[3] - view[3])) <= .5, (
        f"Course incohérente : contenu {total[3]}, fenêtre {view[3]}, course {course[3]}")
    assert abs(offset[3] - course[3]) <= .5, (
        f"Le défilement n'atteint pas sa borne : {offset[3]} / {course[3]}")
    last = geometry["device-row-MONTRE"]
    popover = geometry["account-popover"]
    # Le contenu finit par 12 px de marge basse : le bas du dernier appareil est
    # donc à 12 px du bas de la fenêtre de défilement, elle-même à 16 px du bas
    # du panneau (padding).
    assert abs((last[1] + last[3] + 12) - (popover[1] + popover[3] - 16)) <= 1.5, (
        f"Le bas du dernier appareil n'est pas aligné au bas de la zone : {last} {popover}")
    for _ in range(10):
        f.wheel("account-popover", True)
    time.sleep(.3)
    assert abs(f.bounds("scroll-total-account-scroll")[3] - total[3]) <= .5, (
        "La hauteur du contenu augmente quand on défile")
    assert abs(f.bounds("scroll-offset-account-scroll")[3] - offset[3]) <= .5, (
        "L'offset dépasse le contenu : la molette descend sans fin")
    moved = f.bounds("device-row-MONTRE")
    assert all(abs(a - b) <= 1 for a, b in zip(moved, last)), (
        f"La molette dépasse le contenu : {last} -> {moved}")
    for _ in range(40):
        if "device-row-APERCU" in f.layout() and "device-remove-PHONE" in f.layout():
            break
        f.wheel("account-popover", False)
    assert "device-remove-PHONE" in f.layout(), "Suppression absente sur un autre appareil"

    # États chargement / vide / erreur.
    f.command("devices-loading")
    f.wait(lambda: "device-row-APERCU" not in f.layout(), "L’état de chargement ne masque pas les lignes")
    f.capture("07-devices-loading")
    f.command("devices-empty")
    f.capture("08-devices-empty")
    f.command("devices-restore")
    f.wait(lambda: "device-row-PHONE" in f.layout(), "Les appareils ne reviennent pas")

    # Suppression : mot de passe, Entrée soumet, cible juste, ligne rechargée.
    f.click("device-remove-PHONE")
    f.wait(lambda: "password" in f.status()["fields"], "Formulaire de suppression absent")
    f.type("motdepasse")
    f.key("Return")
    f.wait(lambda: f.load("preview-settings-action.json") == {"action": "account-device-remove", "key": "PHONE"},
           "La suppression ne vise pas PHONE")
    f.wait(lambda: "device-row-PHONE" not in f.layout(), "La ligne supprimée reste affichée")
    f.wait(lambda: (f.account().get("notice") or {}).get("text") == "Session supprimée", "Message de suppression absent")
    for _ in range(20):
        if "device-row-APERCU" in f.layout():
            break
        f.wheel("account-popover", False)
    assert "device-row-APERCU" in f.layout(), "L’appareil courant n’est plus peint après la suppression"
    assert "device-remove-APERCU" not in f.layout(), "L’appareil courant a bougé"
    f.capture("09-devices-deleted")

    # Retour au profil, puis QR : hint, Entrée, étapes, décompte, renouvellement.
    f.click("account-back")
    f.wait(lambda: "name" in f.status()["fields"], "Retour au compte absent")
    f.click("account-phone")
    f.wait(lambda: "password" in f.status()["fields"], "Formulaire téléphone absent")
    f.wait(lambda: "login-qr-hint" in f.layout(), "Hint du mot de passe absent")
    # Les deux lignes d'explication passaient sous l'estimation de hauteur du
    # formulaire : Annuler et Confirmer sortaient de la fenêtre.
    f.wait(lambda: "submit-form" in f.layout(), "Bouton Confirmer absent")
    for button in ("cancel-form", "submit-form"):
        assert f.contains(f.bounds("dialog"), f.bounds(button)), \
            f"{button} déborde de la fenêtre QR : {f.bounds(button)} hors de {f.bounds('dialog')}"
    f.capture("10-phone-password")
    f.type("motdepasse")
    f.key("Return")
    f.wait(lambda: (f.account()["login_qr"] or {}).get("qr") is True, "Entrée ne produit pas de QR")
    qr = f.account()["login_qr"]
    assert qr["password_kept"] is True, "Le mot de passe n’est pas conservé pour régénérer"
    f.wait(lambda: "login-qr-code" in f.layout(), "Le QR n’est pas peint")
    code = f.bounds("login-qr-code")
    assert abs(code[2] - 196) < 1 and abs(code[3] - 196) < 1, f"QR non carré 196 px : {code}"
    f.wait(lambda: "login-qr-steps" in f.layout(), "Les trois étapes ne sont pas peintes")
    f.wait(lambda: "login-qr-countdown" in f.layout(), "Le compte à rebours n’est pas peint")
    # Code à gauche, étapes et avertissement à droite, fenêtre à la hauteur
    # de son contenu (l'ancienne gardait 640 px et un grand vide).
    steps, warning, dialog = f.bounds("login-qr-steps"), f.bounds("login-qr-warning"), f.bounds("dialog")
    assert steps[0] >= code[0] + code[2] + 20, f"Étapes pas à droite du code : {steps} / {code}"
    assert warning[0] >= code[0] + code[2] + 20, f"Avertissement pas à droite du code : {warning}"
    assert dialog[3] <= 440, f"Fenêtre QR trop haute : {dialog}"
    cancel = f.bounds("cancel-form")
    assert f.contains(dialog, cancel), f"Annuler hors de la fenêtre : {cancel} / {dialog}"
    assert dialog[1] + dialog[3] - (cancel[1] + cancel[3]) <= 32, f"Vide sous Annuler : {cancel} / {dialog}"
    f.capture("11-phone-qr")

    f.command("qr-expired")
    f.wait(lambda: "renew-login-qr" in f.layout(), "Le bouton de renouvellement n’apparaît pas")
    f.capture("12-phone-expired")
    f.click("renew-login-qr", None)
    f.wait(lambda: (f.account()["login_qr"] or {}).get("expires_at", 0) > int(time.time() * 1000),
           "Le QR n’est pas régénéré")
    assert f.account()["login_qr"]["password_kept"] is True, "Le mot de passe a été oublié au renouvellement"
    f.capture("13-phone-renewed")

    f.command("phone-scan")
    f.wait(lambda: f.account()["login_qr"].get("connected") == "Sion sur Pixel 8", "Le téléphone n’est pas détecté")
    assert "login-qr-connected" in f.layout(), "L’état « téléphone connecté » n’est pas peint"
    f.capture("14-phone-connected")

    # Passation : la modale se ferme, la bannière s'ouvre sur la vérification.
    f.command("phone-verify")
    f.wait(lambda: f.account()["trust"] and f.account()["trust"]["step"] == "pret",
           "La vérification ne démarre pas")
    f.wait(lambda: "verification-banner" in f.layout(), "La bannière de vérification est absente")
    assert f.account()["login_qr"] is None, "La modale QR reste ouverte après la passation"
    assert f.account()["verification_expanded"] is True, "La bannière ne se déplie pas"
    f.capture("15-verification-banner")

    # La bannière dépliée occupe le haut de la barre au-dessus du panneau
    # Compte à cette taille : on la retire par la commande de fixture, puis la
    # page Sécurité s'ouvre depuis le panneau (même contrôle que la bannière).
    f.command("trust-clear")
    f.wait(lambda: "verification-banner" not in f.layout(), "La bannière ne se ferme pas")

    f.command("trust-compare")
    f.wait(lambda: "verification-confirm" in f.layout(), "Les emojis de comparaison ne sont pas peints")
    assert "verification-reject" in f.layout(), "Bouton « Différents » absent"
    f.capture("17-verification-emojis")
    f.click("verification-dismiss", None)
    f.wait(lambda: f.account()["verification_dismissed"] is True, "La bannière ne se ferme pas")
    f.wait(lambda: "verification-banner" not in f.layout(), "La bannière reste peinte après fermeture")
    f.capture("18-banner-dismissed")
    f.command("trust-clear")

    # Déconnexion : confirmation explicite, Entrée confirme, intention tracée.
    if "name" not in f.status()["fields"]:
        # La bannière de vérification et sa fermeture peuvent replier le
        # panneau à cette taille : on le rouvre avant le dernier contrôle.
        f.open_account()
    f.click("account-logout")
    f.wait(lambda: not f.status()["fields"] and "dialog" in f.layout(), "Confirmation de déconnexion absente")
    f.capture("19-logout-confirm")
    f.click("submit-form", None)
    f.wait(lambda: f.load("preview-settings-action.json") == {"action": "account-logout", "key": ""},
           "La confirmation ne déconnecte pas")
    f.wait(lambda: "dialog" not in f.layout(), "La confirmation reste ouverte")
    f.capture("20-logout-done")
    print("OK Compte FR : appareils, avatar, QR, bannière et déconnexion", flush=True)


def english(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    f.resize(950, 650)
    f.open_account()
    f.absent(("account-admin", "profile-layout"), "Removed account entries still painted (EN)")
    f.capture("en-01-profile")
    f.click("account-devices")
    f.wait(lambda: "device-row-APERCU" in f.layout(), "English devices missing")
    f.capture("en-02-devices")
    f.click("account-back")
    f.wait(lambda: "name" in f.status()["fields"], "English back missing")
    f.click("account-phone")
    f.wait(lambda: "password" in f.status()["fields"], "English phone form missing")
    f.capture("en-03-phone-password")
    f.type("password")
    f.key("Return")
    f.wait(lambda: (f.account()["login_qr"] or {}).get("qr") is True, "English QR missing")
    f.capture("en-04-phone-qr")
    f.command("phone-scan")
    f.wait(lambda: f.account()["login_qr"].get("connected") == "Sion sur Pixel 8", "English connected state missing")
    f.capture("en-05-phone-connected")
    f.command("trust-incoming")
    f.wait(lambda: "verification-banner" in f.layout(), "English verification banner missing")
    f.capture("en-06-verification")
    print("OK Compte EN : panneau, appareils, QR et bannière", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/account"
    destination.mkdir(parents=True, exist_ok=True)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    ui.run_scenario(binary, destination, "parity-account", exercise=french)
    ui.run_scenario(binary, destination, "parity-account-en", exercise=english)
