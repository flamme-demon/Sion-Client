#!/usr/bin/env python3
"""Autocomplétion du composeur : mentions « @ » et smileys « : ».

Deux scénarios (FR et EN) sur `parity-autocomplete`. Le harnais tape de vraies
touches dans la zone de saisie et vérifie, sur les rectangles publiés par la
peinture et sur les pixels de la capture :

- « @a » filtre les membres du salon (Camille, Alex, Aperçu, Sam), la liste est
  peinte **au-dessus** de la saisie, dans la fenêtre, avec la première ligne
  surlignée (couleur prélevée dans la PNG) ;
- ↓ ↓ puis Entrée insère « @Aperçu » sans envoyer le message (le composeur
  garde le texte, aucune bulle d'envoi) ;
- « :sm » propose huit shortcodes, « joy » en tête pour la requête exacte,
  Tab insère l'emoji ;
- Échap ferme la liste sans toucher au texte ;
- le bouton « @ » insère le marqueur et ouvre la liste des membres.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-autocomplete", "parity-autocomplete-en")
MEMBERS = ["Camille", "Alex", "Aperçu", "Lou", "Sam"]


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    english = log.stem.endswith("-en")

    def status():
        return f.status()

    def autocomplete():
        return status().get("autocomplete")

    def layout():
        """Instantané cohérent : la liste et ses lignes dans la même lecture.

        Le tracé est réécrit plusieurs fois par frame (purge des clés
        volatiles, puis chaque `record_bounds`) : une lecture au milieu d'une
        frame peut voir la liste sans ses lignes.
        """
        data = {}
        for _ in range(80):
            data = f.load("preview-layout.json")
            rows = [key for key in data if key.startswith("autocomplete-row-")]
            if bool(rows) == ("autocomplete-list" in data):
                return data
            time.sleep(.05)
        return data

    def rows_in(data):
        return sorted(key for key in data if key.startswith("autocomplete-row-"))

    def wait_list(count, message):
        f.wait(lambda: (autocomplete() or {}).get("items") is not None
               and len(autocomplete()["items"]) == count, message)
        f.wait(lambda: len(rows_in(layout())) == count, message + " (lignes absentes)")

    def wait_closed(message):
        """Liste fermée : l'état publié, puis son absence dans le tracé.

        Ne pas déplacer le curseur pour forcer une frame : `sync_autocomplete`
        réévalue la requête à chaque frame (comme `onSelect` côté Tauri) et un
        retour du curseur sur « :sm » rouvrirait la liste. L'absence est
        confirmée sur trois lectures consécutives.
        """
        f.wait(lambda: autocomplete() is None or autocomplete()["items"] == [], message)
        f.wait(lambda: "autocomplete-list" not in f.load("preview-layout.json")
               and not any(k.startswith("autocomplete-row-")
                           for k in f.load("preview-layout.json")), message + " (tracé)")
        for _ in range(3):
            data = f.load("preview-layout.json")
            assert "autocomplete-list" not in data and not rows_in(data), (
                message + " : " + repr(sorted(k for k in data if k.startswith("autocomplete-"))))
            time.sleep(.08)

    def box(data, name):
        assert name in data, f"Rectangle absent : {name}"
        return data[name]

    def phrase(keys):
        f.click("composer-input")
        f.key("ctrl+a")
        f.xdo("type", "--window", window, "--clearmodifiers", keys)

    def clear():
        f.click("composer-input")
        f.key("ctrl+a")
        f.key("BackSpace")
        f.wait(lambda: status()["composer"] == "", "Composeur non vidé")

    def typed(expected, message):
        f.wait(lambda: status()["composer"] == expected, message)

    f.xdo("windowactivate", "--sync", window)
    f.wait(lambda: "composer" in f.status(), "État du composeur absent")
    assert status()["composer"] == "", "Le composeur de contrôle n'est pas vide"

    # --- 1. Mention : « @a » filtre le salon, liste au-dessus de la saisie.
    phrase("@a")
    wait_list(4, "Liste de mentions incomplète pour « @a »")
    state = autocomplete()
    noms = [item["name"] for item in state["items"]]
    assert noms == ["Camille", "Alex", "Aperçu", "Sam"], f"Membres filtrés : {noms}"
    assert all(item["id"].startswith("@") for item in state["items"]), state
    assert state["kind"] == "mention" and state["index"] == 0, state
    data = layout()
    liste, saisie = box(data, "autocomplete-list"), box(data, "composer-input")
    champ, carte = box(data, "composer-field"), box(data, "chat")
    rows = [box(data, key) for key in rows_in(data)]
    assert liste[1] + liste[3] <= saisie[1] + 1., (
        f"La liste n'est pas au-dessus de la saisie : liste {liste} saisie {saisie}")
    # Tauri : liste ancrée au-dessus de la carte de saisie, `marginBottom: 4`.
    # `record_bounds` mesure l'intérieur de la bordure de 2 px de la carte.
    bordure = 2.
    assert abs((champ[1] - bordure) - (liste[1] + liste[3]) - 4.) <= 1., (
        f"Écart liste/carte de saisie hors des 4 px de Tauri : {liste} {champ}")
    assert abs(liste[0] - (champ[0] - bordure)) <= 1. and abs(liste[2] - (champ[2] + 2 * bordure)) <= 1., (
        f"La liste ne couvre pas la carte de saisie : {liste} {champ}")
    assert liste[0] >= carte[0] and liste[0] + liste[2] <= carte[0] + carte[2] + 1., (
        f"La liste sort de la carte : {liste} {carte}")
    assert 30. <= liste[3] <= 320.5, f"Hauteur de liste hors 320 px : {liste}"
    for index, row in enumerate(rows):
        # Tauri : conteneur `padding: 4`, lignes pleine largeur dedans.
        assert abs(row[2] - (liste[2] - 8.)) <= 1., f"Ligne {index} non pleine largeur : {row} {liste}"
        assert row[1] >= liste[1] - 1. and row[1] + row[3] <= liste[1] + liste[3] + 1., row
        if index:
            assert rows[index - 1][1] + rows[index - 1][3] <= row[1] + 1., (rows, index)

    capture = "autocomplete-mentions-en" if english else "autocomplete-mentions"
    path = f.capture(capture)
    # La ligne active doit être peinte dans la capture, sinon la liste est
    # rognée : sa couleur diffère de celle d'une ligne inactive au même x.
    with Image.open(path) as frame:
        image = frame.convert("RGB")
        x = round(liste[0] + 8)
        active = image.getpixel((x, round(rows[0][1] + rows[0][3] / 2)))
        calm = image.getpixel((x, round(rows[3][1] + rows[3][3] / 2)))
        assert active != calm, f"Ligne active non peinte (liste rognée ?) : {active} {calm}"
        assert image.getpixel((x, round(liste[1] + 2))) not in (active,), (
            "Le fond de la liste recouvre la ligne active")

    # --- 2. ↓ ↓ puis Entrée : insertion sans envoi.
    f.key("Down")
    f.key("Down")
    f.wait(lambda: autocomplete()["index"] == 2, "La flèche bas ne parcourt pas la liste")
    f.key("Return")
    typed("@Aperçu ", "Entrée n'insère pas la mention choisie")
    wait_closed("La liste reste ouverte après insertion")
    assert autocomplete() is None, "La liste garde une requête active après insertion"

    # --- 3. Emoji : « :sm », huit shortcodes, Tab insère.
    phrase(":sm")
    wait_list(8, "Liste de smileys incomplète pour « :sm »")
    state = autocomplete()
    assert state["kind"] == "emoji", state
    assert state["items"][0]["shortcode"] == "small_airplane", state["items"][:3]
    assert state["items"][5]["shortcode"] == "smile", state["items"]
    emoji_capture = "autocomplete-emoji-en" if english else "autocomplete-emoji"
    f.capture(emoji_capture)
    f.key("Tab")
    typed("🛩️", "Tab n'insère pas le smiley choisi")
    wait_closed("La liste de smileys reste ouverte après insertion")

    phrase(":joy")
    # « joy » puis « joy_cat » (préfixe) avant « joystick » (contenu).
    wait_list(3, "« :joy » ne propose pas les trois shortcodes attendus")
    assert [item["shortcode"] for item in autocomplete()["items"]] == ["joy", "joy_cat", "joystick"]
    assert autocomplete()["items"][0]["emoji"] == "😂", autocomplete()
    f.key("Tab")
    typed("😂", "Tab n'insère pas le smiley « joy »")

    # --- 4. Échap ferme sans toucher au texte.
    phrase(":sm")
    wait_list(8, "Liste absente avant Échap")
    f.key("Escape")
    wait_closed("Échap ne ferme pas la liste")
    assert status()["composer"] == ":sm", "Échap a modifié le texte"

    # --- 5. Le bouton « @ » ouvre la liste.
    clear()
    f.click("mention")
    typed("@", "Le bouton « @ » n'insère pas le marqueur")
    wait_list(len(MEMBERS), "Le bouton « @ » n'ouvre pas la liste des membres")
    data = layout()
    liste, saisie = box(data, "autocomplete-list"), box(data, "composer-input")
    assert liste[1] + liste[3] <= saisie[1] + 1., (liste, saisie)
    f.click("autocomplete-row-1")
    typed("@Alex ", "Le clic sur une ligne n'insère pas le membre")
    wait_closed("La liste reste ouverte après un clic")

    report = {
        "scenario": log.stem,
        "language": "en" if english else "fr",
        "members": MEMBERS,
        "list": liste,
        "input": saisie,
        "composer": status()["composer"],
    }
    (destination / ("report-en.json" if english else "report.json")).write_text(
        json.dumps(report, indent=2) + "\n")
    print("OK autocomplétion " + ("EN" if english else "FR")
          + " : mention filtrée/insérée au clavier et au clic, smileys triés, Échap, bouton « @ »",
          flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    destination = ROOT / "sion-gpui/artifacts/autocomplete"
    destination.mkdir(parents=True, exist_ok=True)
    for name in ("report.json", "report-en.json"):
        (destination / name).unlink(missing_ok=True)
    for scenario in SCENARIOS:
        feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
