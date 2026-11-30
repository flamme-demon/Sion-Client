#!/usr/bin/env python3
"""Contraste au survol des boutons colorés (erreur / accent).

Reproduit le défaut signalé : un bouton construit sur `control()` recevait
`p.high` au survol, alors que son libellé restait `on_accent` — le texte
devenait quasi invisible. Le contrôle survole de vrais boutons dans trois
fenêtres, lit les pixels de la capture et exige un contraste WCAG >= 3:1 entre
le libellé et le fond, avec un fond qui garde sa teinte (pas de gris neutre).
"""
import importlib.util
import json
import os
from collections import Counter
from pathlib import Path
import subprocess
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

ui_spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(ui_spec)
ui_spec.loader.exec_module(ui)

ROOM = "!preview-0:sion.test"


def _luminance(rgb):
    def channel(value):
        value /= 255.0
        return value / 12.92 if value <= 0.03928 else ((value + 0.055) / 1.055) ** 2.4
    return 0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])


def _contrast(a, b):
    high, low = sorted((_luminance(a), _luminance(b)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def _crop(path, bounds):
    x, y, width, height = bounds
    inset = 4.0 if height >= 32 else 2.0
    area = (
        round(x + inset),
        round(y + inset),
        round(x + width - inset),
        round(y + height - inset),
    )
    assert area[2] > area[0] and area[3] > area[1], f"bouton trop petit : {bounds}"
    with Image.open(path) as frame:
        return frame.convert("RGB").crop(area)


def background(path, bounds):
    pixels = list(_crop(path, bounds).getdata())
    bins = Counter((r // 16 * 16, g // 16 * 16, b // 16 * 16) for r, g, b in pixels)
    return bins.most_common(1)[0][0]


def measure(path, bounds):
    """Fond dominant et couleur du libellé dans le rectangle du bouton."""
    crop = _crop(path, bounds)
    pixels = list(crop.getdata())
    if not pixels:
        raise AssertionError("capture vide")
    # Quantification 16 pas : le fond uni reste le groupe le plus peuplé.
    bins = Counter((r // 16 * 16, g // 16 * 16, b // 16 * 16) for r, g, b in pixels)
    background, _ = bins.most_common(1)[0]

    def distance(color):
        return sum((color[i] - background[i]) ** 2 for i in range(3)) ** 0.5

    ranked = sorted({pixel for pixel in pixels if distance(pixel) >= 40}, key=distance)
    assert len(ranked) >= 3, f"aucun libellé distinct du fond {background} dans {bounds}"
    # Les pixels de glyphe forment la frange la plus éloignée du fond ; les
    # valeurs intermédiaires sont l'anticrénelage.
    label = ranked[min(len(ranked) - 1, int(len(ranked) * 0.95))]
    return _contrast(background, label), background, label


def snapshot(f, names, message, state=None):
    """Toutes les bornes sur une frame stable (deux lectures identiques).

    `preview-layout.json` est réécrit pendant la peinture : les sondes
    `device-row-*`, `device-current-*` et `device-remove-*` sont purgées à
    chaque frame puis repeintes. Une lecture unique après `wait` peut donc
    tomber dans la purge ; on exige deux lectures identiques de **toutes** les
    bornes, avec l'état corrélé, avant de capturer ou de viser.
    """
    previous = None
    for _ in range(50):
        try:
            layout = f.load("preview-layout.json")
            if state is not None and not state(f.status()):
                previous = None
                time.sleep(.08)
                continue
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            previous = None
            time.sleep(.08)
            continue
        if not all(name in layout for name in names):
            previous = None
            time.sleep(.08)
            continue
        current = {name: layout[name] for name in names}
        if current == previous:
            return current
        previous = current
        time.sleep(.12)
    raise AssertionError(message)


def check(f, name, label, capture_name, expect_red=False, context=(), state=None):
    names = (name, *context)
    f.wait(lambda: name in f.load("preview-layout.json"), f"Bouton absent : {name}")
    before = snapshot(
        f, names, f"{label} : bornes instables avant le geste ({', '.join(names)})", state
    )
    bounds = before[name]
    rest = f.capture(capture_name + "-repos")
    f.point(bounds[0] + bounds[2] / 2, bounds[1] + bounds[3] / 2)
    time.sleep(0.45)
    hovered = f.capture(capture_name + "-survol")
    ratio, hover_background, label_color = measure(hovered, bounds)
    rest_background = background(rest, bounds)
    assert hover_background != rest_background, (
        f"{label} : le survol n'a pas changé le fond ({hover_background} == {rest_background})"
    )
    assert ratio >= 3.0, (
        f"{label} : contraste {ratio:.2f}:1 au survol, fond {hover_background}, libellé {label_color}"
    )
    if expect_red:
        red, green, blue = hover_background
        assert red > green + 12 and red > blue + 12, (
            f"{label} : le fond du survol n'est pas la teinte d'erreur mais {hover_background}"
        )
    # Le survol ne doit ni fermer ni démonter la surface : les mêmes bornes,
    # parent compris, restent peintes et l'état corrélé est inchangé. Un
    # timeout ici est une fermeture réelle, pas la purge d'une frame.
    after = snapshot(f, names, f"{label} : le survol a fermé ou démonté {name}", state)
    assert all(abs(a - b) <= 1 for a, b in zip(before[name], after[name])), (
        f"{label} : le bouton a bougé pendant la mesure ({before[name]} -> {after[name]})"
    )
    if state is not None:
        assert state(f.status()), f"{label} : l'état de la fenêtre a changé au survol"
    print(
        f"OK {label} : survol {ratio:.2f}:1 "
        f"(fond {hover_background}, libellé {label_color}, repos {rest_background})",
        flush=True,
    )


def room_settings_buttons(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    command = f.profile / "preview-room-command.json"
    command.write_text(json.dumps({"action": "open", "room": ROOM, "tab": "advanced"}))
    f.wait(lambda: "roomdlg-dialog" in f.load("preview-layout.json"), "Paramètres du salon absents")
    f.wait(lambda: "roomdlg-leave" in f.load("preview-layout.json"), "Bouton Quitter absent")
    check(f, "roomdlg-leave", "Quitter (paramètres du salon)", "quitter", expect_red=True,
          context=("roomdlg-dialog",))
    f.click("roomdlg-leave")
    f.wait(
        lambda: "roomdlg-leave-confirm" in f.load("preview-layout.json"),
        "Confirmation de départ absente",
    )
    check(f, "roomdlg-leave-confirm", "Quitter (confirmation)", "quitter-confirm", expect_red=True,
          context=("roomdlg-dialog",))


def account_buttons(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def devices_page(status):
        """Page Appareils : aucun champ de formulaire, aucun QR de connexion."""
        return not status["fields"] and status["account"]["login_qr"] is None

    f.wait(lambda: "profile" in f.load("preview-layout.json"), "Profil absent")
    profile = f.bounds("profile")
    f.point(profile[0] + profile[2] / 2, profile[1] + 20)
    f.xdo("click", 1)
    f.wait(lambda: "account-popover" in f.load("preview-layout.json"), "Panneau Compte absent")
    f.click("account-devices")
    f.wait(lambda: devices_page(f.status()), "La page Appareils ne s'ouvre pas")
    f.wait(lambda: "device-remove-PHONE" in f.load("preview-layout.json"), "Suppression d'appareil absente")
    check(f, "device-remove-PHONE", "Suppression d'appareil", "appareil",
          context=("device-row-PHONE", "account-popover"), state=devices_page)
    f.click("account-back")
    f.wait(lambda: "account-avatar" in f.load("preview-layout.json"), "Avatar du compte absent")
    f.click("account-avatar")
    f.wait(lambda: "crop-confirm" in f.load("preview-layout.json"), "Éditeur d'image absent")
    check(f, "crop-confirm", "Éditeur d'image : Utiliser", "recadreur",
          context=("image-cropper",))


def share_buttons(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "share-screen" in f.load("preview-layout.json"), "Bouton partage absent")
    f.click("share-screen")
    f.wait(lambda: "share-options-confirm" in f.load("preview-layout.json"), "Options de partage absentes")
    check(f, "share-options-confirm", "Options de partage : Démarrer", "partage",
          context=("share-options-dialog",))


def run(binary, destination, scenario, exercise):
    ui.run_scenario(binary, destination, scenario, exercise=exercise)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/colored-buttons"
    destination.mkdir(parents=True, exist_ok=True)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    run(binary, destination, "parity-room-settings", room_settings_buttons)
    run(binary, destination, "parity-account", account_buttons)
    run(binary, destination, "parity-share-options", share_buttons)
    for log in destination.glob("*.log"):
        assert "[panic]" not in log.read_text(errors="replace"), f"panique pendant {log.name}"
    print("OK boutons colorés : libellés lisibles au survol dans les trois fenêtres", flush=True)
