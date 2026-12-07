#!/usr/bin/env python3
"""Contrôle du bandeau d'erreur global GPUI.

Le bandeau doit être une carte opaque en haut de la zone de contenu, sous
l'en-tête du salon. Un clic réel dans la carte ne doit pas atteindre le
gestionnaire racine qui referme l'administration ; « Fermer » ne doit effacer
que l'erreur, laisser `admin.open` et la surface active inchangés. Un clic hors
de la carte doit continuer à fermer l'administration normalement.

Fixture synthétique `parity-admin-error-banner`, données fictives, profil
temporaire, aucun compte ni serveur réel.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
assert spec is not None and spec.loader is not None
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

THEMES = json.loads((ROOT / "sion-gpui/assets/themes.json").read_text())


def _channel(value: float) -> float:
    value /= 255.0
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def _luminance(hex_color: str) -> float:
    value = hex_color.lstrip("#")
    red, green, blue = (int(value[index:index + 2], 16) for index in (0, 2, 4))
    return 0.2126 * _channel(red) + 0.7152 * _channel(green) + 0.0722 * _channel(blue)


def contrast(first: str, second: str) -> float:
    high, low = sorted((_luminance(first), _luminance(second)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def inside(inner, outer, tolerance: float = 1.0) -> bool:
    return (
        outer[0] - tolerance <= inner[0]
        and inner[0] + inner[2] <= outer[0] + outer[2] + tolerance
        and outer[1] - tolerance <= inner[1]
        and inner[1] + inner[3] <= outer[1] + outer[3] + tolerance
    )


def pixel_color(path: Path, x: float, y: float) -> tuple[int, int, int]:
    with Image.open(path) as image:
        pixel = image.convert("RGB").getpixel((round(x), round(y)))
        assert isinstance(pixel, tuple) and len(pixel) == 3
        return int(pixel[0]), int(pixel[1]), int(pixel[2])


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def state():
        return f.status()["admin_state"]

    def layout():
        return f.load("preview-layout.json")

    def read(name):
        """Lit un rectangle volatile, sans course avec la réécriture du JSON."""
        deadline = time.monotonic() + 5.
        while time.monotonic() < deadline and process.poll() is None:
            try:
                return f.bounds(name)
            except (KeyError, json.JSONDecodeError, FileNotFoundError):
                time.sleep(.04)
        raise AssertionError(f"Contrôle illisible : {name}")

    def probes_present():
        current = layout()
        return all(key in current for key in ("global-error", "error-message", "dismiss-error", "error-banner-witness"))

    def command(message):
        (f.profile / "preview-error-command.json").write_text(
            json.dumps({"message": message})
        )

    def geometry():
        values = dict(
            line.split("=", 1)
            for line in f.xdo("getwindowgeometry", "--shell", window).splitlines()
            if "=" in line
        )
        return int(values["WIDTH"]), int(values["HEIGHT"])

    def stable_capture(name):
        before = {key: read(key) for key in ("global-error", "error-message", "dismiss-error")}
        path = f.capture(name)
        after = {key: read(key) for key in before}
        assert before == after, f"géométrie instable pendant la capture {name}: {before} -> {after}"
        return path, after

    witness_file = f.profile / "preview-error-witness.json"
    witness_file.unlink(missing_ok=True)

    def assert_card(where):
        card, message, button = (read(key) for key in ("global-error", "error-message", "dismiss-error"))
        witness = read("error-banner-witness")
        header, main = read("header"), read("main")
        width, height = geometry()
        assert inside(message, card, 1.), f"{where}: le texte sort de la carte {message} / {card}"
        assert inside(button, card, 1.), f"{where}: le bouton sort de la carte {button} / {card}"
        assert inside(witness, card, 1.), f"{where}: le témoin n'est pas sous la carte {witness} / {card}"
        assert header[3] >= 40., f"{where}: l'en-tête du salon n'est pas peint {header}"
        assert button[0] >= message[0] + message[2] - 1., f"{where}: bouton et texte se chevauchent"
        assert card[1] >= header[1] + header[3] + 4., (
            f"{where}: la carte recouvre l'en-tête du salon {card} / {header}"
        )
        assert card[1] + card[3] < height * 0.5, f"{where}: la carte n'est pas en haut {card} / {height}"
        assert card[2] <= main[2] * 0.8 + 1., (
            f"{where}: la carte recouvre toute la zone de contenu {card} / {main}"
        )
        assert abs((card[0] + card[2] / 2.) - (main[0] + main[2] / 2.)) <= 2., (
            f"{where}: la carte n'est pas centrée dans la zone de contenu {card} / {main}"
        )
        assert card[2] <= width - 80., f"{where}: la carte n'a aucune marge latérale {card} / {width}"
        return card, message, button

    def assert_opaque(path, card):
        # Pixel dans le rembourrage gauche, à mi-hauteur : ni texte, ni bord,
        # ni coin arrondi. Une carte opaque doit peindre exactement le token
        # `color-error` du thème sombre par défaut.
        expected = THEMES["sion-dark"]["color-error"]
        actual = pixel_color(path, card[0] + 6., card[1] + card[3] / 2.)
        target = tuple(int(expected.lstrip("#")[index:index + 2], 16) for index in (0, 2, 4))
        assert max(abs(a - b) for a, b in zip(actual, target)) <= 6, (
            f"fond non opaque : pixel {actual}, token attendu {target}"
        )

    # Les deux thèmes doivent garder un libellé lisible dans la carte et sur le
    # bouton (paires error/on-error inversées).
    for theme in ("sion-dark", "sion-light"):
        ratio = contrast(THEMES[theme]["color-error"], THEMES[theme]["color-on-error"])
        assert ratio >= 4.5, f"contraste insuffisant dans {theme}: {ratio:.2f}"

    f.wait(
        lambda: state()["global_error"]
        and state()["global_error"].startswith("La synchronisation")
        and probes_present(),
        "Le bandeau d'erreur long n'est pas peint",
    )
    assert state()["open"] is False, "La fixture a ouvert l'administration sans clic"

    card, message, _ = assert_card("admin fermé")
    assert len(state()["global_error"]) > 500, "Le message long de fixture est absent"
    assert message[3] <= 134., f"Le corps d'erreur n'est pas borné en hauteur : {message}"
    path, stable = stable_capture("admin-closed-long")
    card = stable["global-error"]
    assert_opaque(path, card)

    # Un clic dans le texte de la carte ne ferme rien, n'ouvre rien et
    # n'atteint pas le témoin interactif placé dessous.
    f.click("error-message")
    time.sleep(.25)
    assert state()["global_error"] and not state()["open"], "Un clic dans la carte a changé l'administration"
    f.point(card[0] + 6., card[1] + 6.)
    f.xdo("click", 1)
    time.sleep(.25)
    assert not witness_file.exists(), "Un clic dans le rembourrage de la carte a atteint le témoin dessous"
    assert not state()["open"], "Un clic dans la carte a ouvert l'administration"

    # Fenêtre étroite : le texte et le bouton restent dans la carte.
    f.xdo("windowsize", "--sync", window, 560, 720)
    time.sleep(1.0)
    f.wait(lambda: geometry()[0] <= 562, "La fenêtre n'a pas été redimensionnée")
    f.wait(lambda: read("main")[2] < 600., "La zone de contenu n'a pas suivi le redimensionnement")
    narrow_card, _, _ = assert_card("fenêtre étroite")
    assert narrow_card[2] >= 180., f"Carte écrasée en fenêtre étroite : {narrow_card}"
    path, stable = stable_capture("admin-closed-narrow")
    narrow_card = stable["global-error"]
    assert_opaque(path, narrow_card)

    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(1.0)
    f.wait(lambda: geometry()[0] >= 1438, "La fenêtre n'a pas retrouvé sa taille")
    f.wait(lambda: read("main")[2] > 1000., "La zone de contenu n'a pas retrouvé sa largeur")

    # Ouvrir l'administration avec l'erreur déjà présente, puis cliquer dans
    # la carte : le listener racine ne doit pas recevoir le mouse down.
    f.click("header-admin")
    f.wait(lambda: state()["open"] and "admin-panel" in layout(), "Le panneau admin ne s'ouvre pas")
    before_panel = read("admin-panel")
    before_state = {
        key: state()[key]
        for key in ("open", "section", "form", "scope", "accounts", "requests", "deleting")
    }
    f.click("error-message")
    time.sleep(.25)
    assert state()["open"], "Un clic dans la carte a fermé l'administration"
    assert state()["global_error"], "Un clic dans la carte a effacé l'erreur"
    assert not witness_file.exists(), "Un clic dans la carte a atteint le témoin dessous"
    assert read("admin-panel") == before_panel, "Le panneau admin a bougé sous la carte"

    # Vrai clic down/up sur Fermer : seul self.error disparaît.
    f.click("dismiss-error")
    f.wait(lambda: state()["global_error"] is None, "Fermer n'efface pas l'erreur")
    f.wait(lambda: not probes_present(), "Les sondes du bandeau survivent à sa disparition")
    assert state()["open"] is True, "Fermer a fermé l'administration"
    assert state()["section"] == "overview" and state()["form"] is None, (
        f"Fermer a ouvert ou fermé une autre surface : {state()['section']} / {state()['form']}"
    )
    assert f.status()["blocking_overlay"] is False, "Fermer a laissé un voile modal"
    assert not witness_file.exists(), "Fermer a atteint le témoin sous la carte"
    assert read("admin-panel") == before_panel, "Le panneau admin a changé après Fermer"
    after_state = {key: state()[key] for key in before_state}
    assert after_state == before_state, f"État admin modifié par Fermer : {before_state} -> {after_state}"
    f.capture("admin-dismissed")

    # Réinjection : un clic hors de la carte doit continuer à fermer
    # l'administration par le chemin normal.
    command("Réponse périmée")
    f.wait(lambda: state()["global_error"] == "Réponse périmée" and probes_present(), "Réinjection absente")
    assert state()["open"], "L'administration s'est fermée avant le clic extérieur"
    # Point dans la gouttière de la fenêtre, hors de tout enfant interactif :
    # le listener racine doit recevoir le clic et fermer l'administration.
    outside = read("workspace")
    f.point(outside[0] + 6., outside[1] + outside[3] - 6.)
    f.xdo("click", 1)
    f.wait(lambda: not state()["open"], "Un clic hors de la carte ne ferme plus l'administration")
    assert state()["global_error"] == "Réponse périmée", "Le clic extérieur a effacé l'erreur"
    # La fermeture de l'admin élargit la zone de contenu : attendre que la
    # carte ait repris sa place avant de viser le bouton, puis rejouer le clic
    # synthétique si Lavapipe l'a perdu (oracle : l'erreur reste visible).
    f.wait(lambda: read("main")[2] > 1000., "La zone de contenu n'a pas repris sa largeur après fermeture admin")
    f.wait(lambda: read("global-error")[0] > 500., "Le bandeau n'a pas repris sa place après fermeture admin")

    # Admin fermé : Fermer reste local et ne rouvre aucune surface.
    dismissal_attempts = 0
    for attempt in range(3):
        dismissal_attempts += 1
        f.click("dismiss-error")
        try:
            f.wait(
                lambda: state()["global_error"] is None and not probes_present(),
                "Fermer échoue admin fermé",
            )
            break
        except AssertionError:
            if attempt == 2:
                raise
            time.sleep(.3)
    assert state()["open"] is False, "Fermer a rouvert l'administration"
    assert f.status()["blocking_overlay"] is False, "Fermer admin fermé a créé un voile"

    # Disparition automatique (délai court fixé par le harnais) : suspendue
    # tant que la souris est sur la carte, puis le bandeau part seul.
    short = "Attends quelques secondes avant de relancer un mème."
    (f.profile / "preview-error-command.json").write_text(
        json.dumps({"message": short, "dismiss_ms": 1200})
    )
    f.wait(lambda: state()["global_error"] == short and probes_present(), "Message court absent")
    card = read("error-message")
    f.point(card[0] + 10., card[1] + card[3] / 2.)
    time.sleep(2.4)
    assert state()["global_error"] == short, "Le bandeau a disparu sous la souris"
    away = read("workspace")
    f.point(away[0] + 6., away[1] + away[3] - 6.)
    started = time.monotonic()
    f.wait(lambda: state()["global_error"] is None and not probes_present(), "Le bandeau ne disparaît pas seul")
    waited = time.monotonic() - started
    assert waited > .8, f"Le bandeau est parti avant la fin du délai ({waited:.2f} s)"
    # Le même message reposé repart pour un délai complet.
    (f.profile / "preview-error-command.json").write_text(
        json.dumps({"message": short, "dismiss_ms": 1200})
    )
    f.wait(lambda: state()["global_error"] == short, "Message reposé absent")
    f.wait(lambda: state()["global_error"] is None, "Le message reposé ne disparaît pas seul")

    assert "[panic]" not in log.read_text(errors="replace"), "Panique pendant le scénario"
    (destination / "report.json").write_text(json.dumps({
        "top_under_header": True,
        "opaque_card": True,
        "contrast_tokens_dark_light": True,
        "long_message_bounded": True,
        "narrow_containment": True,
        "real_dismiss_click": True,
        "admin_stays_open": True,
        "witness_not_clicked": True,
        "outside_click_still_closes": True,
        "probes_purged": True,
        "auto_dismiss_paused_on_hover": True,
        "dismissal_attempts_after_outside": dismissal_attempts,
    }, indent=2) + "\n")
    print(
        "OK bandeau d'erreur : carte opaque en haut sous l'en-tête, Fermer réel "
        f"sans fermer l'admin, clic extérieur toujours actif, disparition seule après "
        f"le délai et en pause au survol (essais fermeture finale : {dismissal_attempts})",
        flush=True,
    )


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser run-gpui-headless.py"
    destination = ROOT / "sion-gpui/artifacts/error-banner"
    destination.mkdir(parents=True, exist_ok=True)
    binary = Path(os.environ.get("SION_GPUI_BINARY", ROOT / "src-tauri/target/debug/sion-gpui"))
    feedback.ui.run_scenario(
        binary,
        destination,
        "parity-admin-error-banner",
        exercise=exercise,
    )
