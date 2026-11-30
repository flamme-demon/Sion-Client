#!/usr/bin/env python3
"""Contrôle la flèche ronde « aller tout en bas » du chat (Tauri MessageList).

Scénarios : `parity-history-scroll` (FR) et `parity-history-scroll-en` (EN),
historique long de 80 messages. Prouve : bouton absent au chargement (vue en
bas), présent après la molette avec le placement 12 px / 24 px de Tauri et
au-dessus de la zone de saisie, infobulle localisée, point rouge quand un
message d'un autre arrive alors qu'on lit l'historique (la vue ne bouge pas),
clic qui recolle le dernier message au bas (±1 px), éteint le point et cache
le bouton. Captures FR et EN.
"""
import importlib.util
import json
import math
import time
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

TOOLTIP = {"fr": "Aller tout en bas", "en": "Go to the bottom"}
UNREAD_BELOW = {"fr": "Nouveaux messages plus bas", "en": "New messages below"}


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    language = "en" if log.stem.endswith("-en") else "fr"

    def layout():
        try:
            return f.load("preview-layout.json")
        except (FileNotFoundError, ValueError):
            return {}

    def snapshot(*keys):
        """Une seule frame : `preview-layout.json` est réécrit pendant la
        peinture, une clé volatile peut manquer entre la purge et son
        `record_bounds`. On relit jusqu'à ce qu'une même frame porte toutes
        les clés demandées."""
        captured = {}

        def complete():
            nonlocal captured
            captured = layout()
            return all(key in captured for key in keys)

        f.wait(complete, "Trace incomplète : " + ", ".join(keys))
        return captured

    def scroll_state():
        return f.load("preview-chat-scroll.json")

    def settle_scroll(tries=40):
        """GPUI poursuit la molette sur quelques frames : une lecture juste
        après le dernier cran décrit une position encore mouvante. On attend
        deux lectures identiques (ligne et distance) avant de mesurer."""
        previous = None
        for _ in range(tries):
            state = scroll_state()
            current = (state["item_ix"], round(state["distance_from_bottom"]))
            if current == previous:
                return state
            previous = current
            time.sleep(0.1)
        raise AssertionError("Le défilement ne se stabilise pas")

    def absent(key, reads=6):
        """Une absence se prouve sur plusieurs lectures consécutives."""
        for _ in range(reads):
            assert key not in layout(), f"{key} devrait être absent"
            time.sleep(0.12)

    def assert_geometry(geometry, label):
        chat, view, composer = geometry["chat"], geometry["chat-message-list"], geometry["composer"]
        button = geometry["chat-scroll-down"]
        assert chat[0] - 1 <= button[0] and button[0] + button[2] <= chat[0] + chat[2] + 1, (
            f"{label}: flèche hors du chat {button} / {chat}")
        assert view[0] - 1 <= button[0] and button[0] + button[2] <= view[0] + view[2] + 1, (
            f"{label}: flèche hors de la vue des messages {button} / {view}")
        assert abs((view[0] + view[2] - 24) - (button[0] + button[2])) <= 2, (
            f"{label}: marge droite de 24 px absente {button} / {view}")
        assert abs((view[1] + view[3] - 12) - (button[1] + button[3])) <= 2, (
            f"{label}: marge basse de 12 px absente {button} / {view}")
        assert button[1] + button[3] <= composer[1] + 1, (
            f"{label}: la flèche empiète sur la zone de saisie {button} / {composer}")
        assert abs(button[2] - 36) <= 1 and abs(button[3] - 36) <= 1, f"{label}: diamètre {button}"

    def assert_painted(capture, geometry, label):
        shot = Image.open(capture).convert("RGB")
        button = geometry["chat-scroll-down"]
        left, top = round(button[0]), round(button[1])
        width, height = round(button[2]), round(button[3])
        assert 0 <= left and 0 <= top and left + width <= shot.width and top + height <= shot.height
        crop = shot.crop((left, top, left + width, top + height))
        data = crop.tobytes()

        def at(index):
            return (data[3 * index], data[3 * index + 1], data[3 * index + 2])

        def near(pixel, reference, tolerance):
            return all(abs(pixel[k] - reference[k]) <= tolerance for k in range(3))

        # Le remplissage est échantillonné au-dessus du chevron, dans le disque.
        fill = crop.getpixel((width // 2, round(height * 0.22)))
        total = width * height

        def filled(pixel):
            return near(pixel, fill, 10)

        rows = [sum(1 for x in range(width) if filled(crop.getpixel((x, y))))
                for y in range(height)]
        disc = sum(rows)
        # Aire d'un disque de 36 px : 1018 px. Un carré arrondi en compterait
        # 1296, un rectangle plein davantage : la fourchette prouve le rond.
        expected = math.pi * (width / 2) ** 2
        assert 0.82 * expected <= disc <= 1.10 * expected, (
            f"{label}: le bouton n'est pas rond ({disc} px de fond pour {expected:.0f} attendus)")
        widest = max(rows)
        # Un disque plein de 36 px mesure 34-35 px de large au pixel près
        # (bords anticrénelés) ; un carré en garderait 36 sur toute sa hauteur.
        assert widest >= 0.9 * width, f"{label}: disque trop étroit ({widest} px sur {width})"
        # Remplissage rapporté au cadre du disque : π/4 ≈ 0,79 pour un cercle,
        # ~1,0 pour un carré même à coins arrondis. La mesure ne dépend pas de
        # l'alignement du rectangle enregistré sur le pixel peint.
        filled_rows = [count for count in rows if count > 0]
        ratio = disc / (widest * len(filled_rows))
        assert ratio <= 0.90, (
            f"{label}: le bouton est carré, pas rond (remplissage {ratio:.2f} du cadre)")
        # Chevron : trait franc (18 px de large, épaisseur 3) sur le disque.
        mark = sum(1 for index in range(total)
                   if max(abs(at(index)[k] - fill[k]) for k in range(3)) >= 40)
        assert mark >= 25, f"{label}: chevron absent ou trop fin ({mark} pixels)"

    f.xdo("windowactivate", "--sync", window)
    initial = snapshot("chat", "chat-message-list", "composer", "message-documents-79")
    last = initial["message-documents-79"]
    assert scroll_state()["at_bottom"] is True, "La vue ne s'ouvre pas collée au bas"
    absent("chat-scroll-down")
    absent("chat-scroll-dot")
    f.capture(f"scroll-down-hidden-{language}")

    view = initial["chat-message-list"]
    f.point(view[0] + view[2] / 2, view[1] + 180)
    f.xdo("click", "--repeat", 6, "--delay", 45, 4)
    f.wait(lambda: "chat-scroll-down" in layout(), "La flèche n'apparaît pas après la molette")
    f.wait(lambda: scroll_state()["distance_from_bottom"] >= 50,
           "La distance au bas reste sous le seuil de 50 px")
    settle_scroll()
    geometry = snapshot("chat", "chat-message-list", "composer", "chat-scroll-down")
    assert_geometry(geometry, language)
    scrolled = geometry["chat-scroll-down"]
    assert_painted(f.capture(f"scroll-down-{language}"), geometry, language)

    # Ancre de lecture : la ligne visible la plus proche du haut de la vue,
    # relue juste avant l'évènement. La dernière ligne n'est plus peinte une
    # fois remonté (la liste est virtualisée), c'est donc une ligne visible qui
    # prouve qu'on ne bouge plus.
    rows = {key: rect for key, rect in geometry.items() if key.startswith("message-documents-")}
    assert rows, "Aucune ligne de message peinte"
    anchor_key = min(rows, key=lambda key: abs(rows[key][1] - (view[1] + 60)))
    assert view[1] - 1 <= rows[anchor_key][1] < view[1] + view[3] - 1, (
        f"Ancre hors de la vue {anchor_key} {rows[anchor_key]}")

    # Infobulle localisée : le constructeur n'est appelé qu'une fois le survol
    # reconnu (délai GPUI), la sonde écrit le texte attendu.
    f.point(scrolled[0] + scrolled[2] / 2, scrolled[1] + scrolled[3] / 2)
    f.wait(lambda: f.load("preview-chat-scroll-tooltip.json")["text"] == TOOLTIP[language],
           "Infobulle absente ou non traduite : " + TOOLTIP[language])
    time.sleep(0.35)
    f.capture(f"scroll-down-tooltip-{language}")

    # Nouveau message pendant la lecture de l'historique : la vue reste où
    # elle est, la flèche garde sa place et porte le point rouge. La position
    # de référence est relue juste avant la commande : la molette de GPUI finit
    # de s'appliquer sur quelques frames et le survol laisse passer du temps.
    f.point(view[0] + view[2] / 2, view[1] + 120)
    settle_scroll()
    before = snapshot("chat-message-list", anchor_key)
    anchor = before[anchor_key]
    # F8 est le raccourci de sourdine par défaut (`config.rs:268`) et, sans
    # champ focalisé, il est consommé avant les raccourcis d'aperçu : le canal
    # de commandes du scénario injecte le message à sa place.
    (f.profile / "preview-chat-command.json").write_text(json.dumps({"action": "incoming"}))
    f.wait(lambda: (f.profile / "preview-chat-incoming").exists(),
           "Le message entrant de test n'a pas été publié")
    f.wait(lambda: "chat-scroll-dot" in layout(), "Le point rouge n'apparaît pas")
    after = snapshot("chat", "chat-message-list", "composer", "chat-scroll-down", "chat-scroll-dot")
    (destination / f"anchor-before-{language}.json").write_text(json.dumps(before, indent=2) + "\n")
    (destination / f"anchor-after-{language}.json").write_text(json.dumps(after, indent=2) + "\n")
    try:
        assert abs(after[anchor_key][1] - anchor[1]) <= 3
    except AssertionError:
        # La trace d'ancrage explique le saut : ligne visée, offset et ligne
        # résolue par `receive` (le diagnostic reste dans l'assertion).
        raise AssertionError(
            f"Le message entrant déplace la vue : {anchor_key} passe de {anchor[1]} à "
            f"{after[anchor_key][1]} ; ancre={f.load('preview-chat-anchor.json')}") from None
    assert_geometry(after, language + "-entrant")
    dot = after["chat-scroll-dot"]
    button = after["chat-scroll-down"]
    assert dot[0] >= button[0] and dot[1] <= button[1] + 6 and dot[0] + dot[2] <= button[0] + button[2] + 1, (
        f"Le point rouge n'est pas dans le coin du bouton {dot} / {button}")
    incoming = after.get("message-incoming-80")
    if incoming is not None:
        assert incoming[1] >= after["chat-message-list"][1] + after["chat-message-list"][3] - 1, (
            "Le nouveau message est visible alors qu'on lit l'historique")
    f.point(scrolled[0] + scrolled[2] / 2, scrolled[1] + scrolled[3] / 2)
    f.wait(lambda: f.load("preview-chat-scroll-tooltip.json")["text"] == UNREAD_BELOW[language],
           "L'infobulle ne signale pas les nouveaux messages plus bas")
    f.point(view[0] + view[2] / 2, view[1] + 120)
    time.sleep(0.3)
    f.capture(f"scroll-down-new-{language}")

    # Clic : le dernier message revient collé au bas (±1 px), la flèche et son
    # point disparaissent.
    f.point(button[0] + button[2] / 2, button[1] + button[3] / 2)
    f.wait(lambda: "chat-scroll-down" in layout(), "La flèche a disparu avant le clic")
    f.xdo("click", 1)
    f.wait(lambda: "chat-scroll-down" not in layout(), "La flèche reste après le clic")
    absent("chat-scroll-down")
    absent("chat-scroll-dot")
    f.wait(lambda: scroll_state()["distance_from_bottom"] == 0, "La vue n'est pas revenue au bas")
    settled = snapshot("message-incoming-80", "chat-message-list", "composer")
    bottom = settled["message-incoming-80"]
    assert abs((bottom[1] + bottom[3]) - (last[1] + last[3])) <= 1, (
        f"Le dernier message n'est pas au bas de la vue {bottom} / {last}")
    assert bottom[1] + bottom[3] <= settled["composer"][1] + 1
    f.capture(f"scroll-down-clicked-{language}")
    print(f"OK flèche « aller tout en bas » ({language}) : apparition, placement 12/24, "
          f"infobulle, point rouge, clic au bas ±1 px", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/scroll-down"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ["parity-history-scroll", "parity-history-scroll-en"]:
        feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination,
                                 scenario, exercise=exercise)
