#!/usr/bin/env python3
"""Check the real board Add buttons using isolated imports and dry-run sends."""
import importlib.util
import json
import os
from pathlib import Path
import time
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT/"build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
Fixture, ui = feedback.Fixture, feedback.ui
catalog = json.loads((ROOT/"sion-gpui/assets/emoji.json").read_text())
JOY = next(i for i, entry in enumerate(catalog) if entry["emoji"] == "😂")
JOY_MATCHES = sum("joy" in entry["keywords"] for entry in catalog)


def exercise(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    meme = log.stem.endswith("meme")
    panel = "memeboard" if meme else "soundboard"
    f.wait(lambda: "add-"+panel in f.load("preview-layout.json"), "Le vrai bouton Ajouter est absent")
    f.click("add-"+panel)
    f.wait(lambda: "board-import-dialog" in f.load("preview-layout.json"), "Ajouter ouvre encore l’ancien formulaire")
    dialog = f.bounds("board-import-dialog")
    assert abs(dialog[2]-560) <= 2 and dialog[1] >= 0 and dialog[1]+dialog[3] <= 900, dialog
    assert "source" in f.status()["fields"] and "end" in f.status()["fields"]
    assert f.status()["fields"]["category"] == "Jeux", "Ajouter perd la catégorie sélectionnée"

    def enter(name, value):
        f.click("board-import-"+name, "board-import-dialog")
        f.key("ctrl+a")
        f.xdo("type", "--window", window, "--clearmodifiers", value)
        f.wait(lambda: f.status()["fields"][name] == value, "Saisie absente : "+name)

    enter("name", "Nom choisi avant fichier")
    f.click("pick-import-file", "board-import-dialog")
    f.wait(lambda: bool(f.status()["fields"]["source"]), "Choix fichier non raccordé")
    assert f.status()["fields"]["name"] == "Nom choisi avant fichier", "L’analyse écrase un nom personnalisé"
    assert float(f.status()["fields"]["end"]) == (10 if meme else 20)
    enter("url", "https://sion.test/media")
    f.click("inspect-import-url", "board-import-dialog")
    f.wait(lambda: not f.status()["fields"]["source"], "Analyser l’URL ne retire pas l’ancienne source fichier")
    assert f.status()["fields"]["url"] == "https://sion.test/media"
    assert f.status()["fields"]["name"] == "Nom choisi avant fichier"
    f.click("pick-import-file", "board-import-dialog")
    f.wait(lambda: bool(f.status()["fields"]["source"]) and not f.status()["fields"]["url"], "Choisir un fichier ne retire pas l’ancienne URL")
    enter("end", "10.5" if meme else "20.5")
    f.click("prepare-import", "board-import-dialog")
    time.sleep(.2)
    clip = f.profile/"cache/imports/preview-clip.mp4"
    assert not clip.exists(), "Un extrait au-delà de la limite peut être préparé"
    enter("start", "100")
    enter("end", "101")
    f.click("prepare-import", "board-import-dialog")
    time.sleep(.2)
    assert not clip.exists(), "Une sélection après la fin de la source peut être préparée"
    enter("start", "0")
    enter("end", "2.5")
    f.capture("import-"+panel+"-selection")
    f.click("prepare-import", "board-import-dialog")
    f.wait(lambda: clip.exists() and "publish-import" in f.load("preview-layout.json"), "La préparation ne rend pas Test/Envoyer")
    if meme:
        f.wait(lambda: "board-import-thumbnail" in f.load("preview-layout.json"), "La vignette locale ne s’affiche pas")
        f.click("board-import-thumbnail", "board-import-dialog")
        frame = f.capture("import-memeboard-thumbnail")
        b = f.bounds("board-import-thumbnail")
        with Image.open(frame) as image:
            pixel = image.convert("RGB").getpixel((round(b[0]+b[2]/2), round(b[1]+b[3]/2)))
        assert all(abs(a-b)<4 for a,b in zip(pixel,(50,140,210))),f"Vignette non décodée : {pixel}"
        assert b[3] == 130, "La vignette agrandit le formulaire"
        with Image.open(frame) as image:
            # A square image must fit inside the preview, with empty sides.
            image = image.convert("RGB")
            for x, y in [(b[0]+5, b[1]+b[3]/2), (b[0]+b[2]/2, b[1]+b[3]+12)]:
                assert image.getpixel((round(x), round(y))) != pixel, "La vignette déborde de son cadre"
    stamp = clip.stat().st_mtime_ns
    f.click("listen-import", "board-import-dialog")
    f.wait(lambda: f.load("preview-settings-action.json")["action"] == "import-listen", "Préécoute absente")
    f.click("listen-import", "board-import-dialog")
    assert clip.stat().st_mtime_ns == stamp, "Tester réencode le clip"
    enter("name", "Nom final")
    enter("category", "Tests/Extraits")
    f.click("board-import-emoji", "board-import-dialog")
    f.wait(lambda: f.status()["picker"] and f.status()["picker"]["target"] == "board", "Sélecteur emoji absent")
    f.click("emoji-search")
    f.xdo("type", "--window", window, "--clearmodifiers", ":joy:")
    f.wait(lambda: f.status()["picker"]["matches"] == JOY_MATCHES, "Recherche emoji absente")
    f.click(f"emoji-item-{JOY}")
    f.wait(lambda: f.status()["fields"]["emoji"] == "😂", "Emoji non conservé")
    if not meme:
        b = f.bounds("board-import-gain")
        f.point(b[0]+b[2]*.18, b[1]+b[3]/2)
        f.xdo("click", 1)
        f.wait(lambda: 0 < float(f.status()["fields"]["gain"]) < 1, "Le gain ne suit pas le curseur")
    gain = f.status()["fields"].get("gain", "1")
    f.capture("import-"+panel+"-ready")
    if meme:
        f.click("board-import-name", "board-import-dialog")
        f.key("Return")
    else:
        f.click("publish-import", "board-import-dialog")
    f.wait(lambda: (f.profile/"preview-import-publish.json").exists(), "Envoi préparé non raccordé")
    sent = f.load("preview-import-publish.json")
    assert sent["board"] == "!preview-board:sion.test"
    assert sent["name"] == "Nom final" and sent["category"] == "Tests/Extraits" and sent["emoji"] == "😂"
    assert sent["file"] == str(clip) and sent["meme"] == meme
    assert sent.get("gain", "1") == gain and clip.stat().st_mtime_ns == stamp
    f.key("Escape")
    f.wait(lambda: not f.status()["fields"] and not clip.exists(), "Annuler conserve le clip temporaire")
    assert not (clip.parent/"preview-clip_apercu.webp").exists(), "Annuler conserve la vignette temporaire"
    print(f"OK {panel}: vrai bouton Ajouter, limites, nom conservé, préparation unique, Test, emoji/gain, cible et champs relus à l’envoi simulé, annulation", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT/"sion-gpui/artifacts/imports-nov8"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ["parity-import-meme", "parity-import-sound"]:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
