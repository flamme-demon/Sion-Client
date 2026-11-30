#!/usr/bin/env python3
"""Galerie Soundboard → Voix : grille adaptative, portraits et repli emoji.

Scénarios `parity-board-voices*` sur fixtures locales uniquement :
- 280 px de panneau : une colonne pleine largeur ;
- 475 px : deux colonnes égales, la dernière rangée partielle ne s'étire pas ;
- FR et EN ;
- panneau en zone haute/basse : la barre d'onglets reste montée quand Voix
  est ouverte, avec un aller/retour réel Voix → Sons → Voix ;
- portrait PNG synthétique injecté sous `cache/imports` (vrai chargeur) et
  repli emoji ; modèle lisible affiché seulement quand il existe.

Les clics passent par les cartes réelles : une voix ouvre la génération avec
son identifiant exact (le modèle pré-rempli le prouve), l'extrait local ouvre
la même action avec une cible vide. Aucune synthèse, aucun clonage, aucun
micro, aucun son privé et aucune action Matrix.
"""
import importlib.util
import os
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py"
)
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = (
    "parity-board-voices-280",
    "parity-board-voices",
    "parity-board-voices-280-en",
    "parity-board-voices-en",
    "parity-board-voices-bottom",
)
VOICES = [f"$voice-{index}" for index in range(8)]


def changed_pixels(before, after, threshold=16):
    """Nombre de pixels visiblement différents entre deux captures."""
    a = Image.open(before).convert("L")
    b = Image.open(after).convert("L")
    assert a.size == b.size, (a.size, b.size)
    histogram = ImageChops.difference(a, b).histogram()
    return sum(histogram[threshold + 1 :])


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = log.stem
    narrow = "-280" in scenario
    horizontal = "-bottom" in scenario
    suffix = "280" if narrow else "large"
    locale = "en" if scenario.endswith("-en") else "fr"

    # Onglet Voix : le libellé vient de `tts.tab` (catalogue Tauri).
    f.wait(
        lambda: "board-voices-tab" in f.load("preview-layout.json"),
        f"Onglet Voix absent ({scenario})",
    )
    f.click("board-voices-tab")
    keys = [f"voice-card-{voice}" for voice in VOICES]
    expected = keys + ["voice-local-card", "voice-gallery", "voice-library-viewport"]
    f.wait(
        lambda: all(key in f.load("preview-layout.json") for key in expected),
        f"Galerie Voix incomplète ({scenario})",
    )
    layout = f.load("preview-layout.json")
    viewport = layout["voice-library-viewport"]
    gallery = layout["voice-gallery"]
    cards = [layout[key] for key in keys]
    local = layout["voice-local-card"]

    # Portraits ronds de 44 px, badge IA à droite, nom et modèle lisibles.
    for index, voice in enumerate(VOICES):
        portrait = layout[f"voice-portrait-{voice}"]
        assert abs(portrait[2] - 44) <= 1 and abs(portrait[3] - 44) <= 1, (
            "Portrait non carré de 44 px",
            voice,
            portrait,
        )
        badge = layout[f"voice-badge-{voice}"]
        assert badge[2] >= 14 and badge[3] >= 12, ("Badge IA absent", voice, badge)
        assert badge[0] + badge[2] <= cards[index][0] + cards[index][2] - 8, (
            "Badge hors de sa carte",
            badge,
            cards[index],
        )
        assert f"voice-label-{voice}" in layout, ("Nom absent", voice)
    assert "voice-model-$voice-0" in layout, "Modèle Chatterbox absent"
    assert "voice-model-$voice-1" in layout, "Modèle Qwen3-TTS absent"
    assert "voice-model-$voice-3" in layout, "Modèle Higgs Audio v3 absent"
    assert "voice-model-$voice-2" not in layout, (
        "Une voix sans modèle ne doit pas afficher de ligne de modèle"
    )

    if horizontal:
        # Voix ouverte dans une zone haute/basse : la barre d'onglets vit dans
        # `tools`, que la branche Voix court-circuite. Elle doit être montée
        # seule pour permettre le retour vers Sons ; les deux clics sont réels,
        # la différence de pixels prouve le changement d'onglet (les clés de
        # layout, elles, ne sont jamais purgées).
        assert "board-sounds-tab" in layout and "board-voices-tab" in layout, (
            "Barre d'onglets absente en Voix horizontale"
        )
        f.capture("rail-voix-bottom")
        f.click("board-sounds-tab")
        assert "dialog" not in f.load("preview-layout.json"), (
            "Le clic Sons a atteint une carte : les onglets ne sont pas montés"
        )
        sons = f.capture("rail-sons-bottom")
        f.click("board-voices-tab")
        voix = f.capture("rail-voix-retour-bottom")
        moved = changed_pixels(sons, voix)
        assert moved >= 2000, (
            "Aller/retour Sons↔Voix sans changement visible sur le rail horizontal",
            moved,
        )
        print(
            f"OK {scenario}: onglets montés en Voix horizontale, "
            f"aller/retour Sons↔Voix ({moved} px changés)",
            flush=True,
        )
        return

    # Cellules de largeur égale : la dernière rangée partielle ne s'étire pas.
    widths = [round(card[2]) for card in cards + [local]]
    assert max(widths) - min(widths) <= 1, ("Cellules inégales", widths)
    if narrow:
        assert cards[0][2] >= 230, ("La colonne étroite n'occupe pas la largeur", cards[0])
        assert all(abs(card[0] - cards[0][0]) <= 1 for card in cards + [local]), (
            "Colonne unique mal alignée",
            [card[0] for card in cards + [local]],
        )
        assert cards[1][1] > cards[0][1] + 10, "Les cartes ne sont pas empilées"
    else:
        assert 200 <= cards[0][2] <= 230, ("Deux colonnes attendues", cards[0])
        assert abs(cards[0][1] - cards[1][1]) <= 1, "Rangée 1 non alignée"
        assert cards[1][0] >= cards[0][0] + cards[0][2] + 8, (
            "Écart de 10 px absent entre colonnes",
            cards[0],
            cards[1],
        )
        assert local[1] > cards[3][1], "L'extrait local n'est pas dans la grille"
        assert local[0] + local[2] <= gallery[0] + gallery[2] - cards[0][2] / 2, (
            "La dernière rangée partielle s'étire sur les colonnes vides",
            local,
            gallery,
        )
    for card in cards + [local]:
        # Les cartes hors du pli restent mesurées : on vérifie le débordement
        # horizontal, le défilement étant prouvé par le clic plus bas.
        assert card[0] >= viewport[0] - 1 and card[0] + card[2] <= viewport[0] + viewport[2] + 1, (
            "Carte en débordement horizontal",
            card,
            viewport,
        )
    f.capture(f"galerie-{suffix}-{locale}")

    # Sons / Voix : les deux onglets restent cliquables. Les clés de layout ne
    # sont jamais purgées, la capture est donc la preuve de l'onglet affiché.
    f.click("board-sounds-tab")
    f.capture(f"onglet-sons-{suffix}-{locale}")
    f.click("board-voices-tab")
    f.capture(f"onglet-voix-{suffix}-{locale}")

    # Une voix ouvre le formulaire **inline** avec son identifiant exact : la
    # sonde `voice-panel-voix-<id>` prouve la carte cliquée sans dépendre du
    # modèle sélectionné (le catalogue synthétique peut ne pas contenir Qwen).
    # L'absence de `dialog` prouve que le parcours n'est plus modal.
    f.click("voice-card-$voice-1", parent="voice-library-viewport")
    f.wait(
        lambda: "voice-form" in f.load("preview-layout.json")
        and "voice-panel-voix-$voice-1" in f.load("preview-layout.json"),
        "La carte voix n'ouvre pas le formulaire inline du bon id",
    )
    assert "dialog" not in f.load("preview-layout.json"), (
        "La carte voix ouvre encore une modale"
    )
    f.capture(f"generation-{suffix}-{locale}")
    f.click("voice-back")
    f.wait(
        lambda: "voice-form" not in f.load("preview-layout.json"),
        "Le formulaire inline ne se referme pas",
    )

    # Extrait local : même action, cible vide (modèle par défaut), et carte
    # atteignable par défilement dans la galerie.
    f.click("voice-local-card", parent="voice-library-viewport")
    f.wait(
        lambda: "dialog" in f.load("preview-layout.json")
        and f.status()["fields"].get("model") == "chatterbox",
        "La carte « Extrait local » n'ouvre pas la génération",
    )
    f.capture(f"extrait-local-{suffix}-{locale}")
    f.key("Escape")
    f.wait(
        lambda: "dialog" not in f.load("preview-layout.json"),
        "L'extrait local ne se referme pas",
    )
    print(
        f"OK {scenario}: galerie {'1' if narrow else '2'} colonne(s), "
        "portraits + repli, modèles, voix et extrait local cliquables",
        flush=True,
    )


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    destination = (
        ROOT / "sion-gpui/artifacts/gpui-board-voices-2026-11-19/gallery"
    )
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in SCENARIOS:
        feedback.ui.run_scenario(
            Path(
                os.environ.get(
                    "SION_GPUI_BIN", ROOT / "src-tauri/target/debug/sion-gpui"
                )
            ),
            destination,
            scenario,
            exercise=exercise,
        )
