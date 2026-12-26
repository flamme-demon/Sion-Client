#!/usr/bin/env python3
"""Players of the thread: sounds in their card, same language for the video.

- An Opus voice in `.ogx` (`application/ogg`, like received synthetic voices)
  and an AAC tone play in the card of the message: round ▶, bar, time, speaker
  and gauge. No window opens.
- One media at a time: a sound replaces the other, the video of the thread stops
  the sound and vice versa; the volume is shared by all.
- End of the sound: back to the start. Changing rooms stops the playback.
- Player window (file opened outside the thread): a sound alone only has the row
  of controls, without a black frame; a video keeps its frame with the band of
  the thread. Title: the name of the file, not that of the cache. Local files
  only: no account, no network, sound muted.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path

from PIL import Image
import time

ROOT = Path(__file__).resolve().parent.parent


def _module(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ui = _module("gpui_ui", "build-scripts/check-gpui-ui.py")
feedback = _module("feedback", "build-scripts/check-gpui-feedback.py")

VOIX, TON, VIDEO = "audio-ogx", "audio-m4a", "audio-video"
SALON, AUTRE = "!preview-0:sion.test", "!preview-1:sion.test"
LISTE = "chat-message-list"


def lecteurs(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    layout = lambda: f.load("preview-layout.json")
    inline = lambda: f.status()["inline"]
    popup = lambda: f.status()["popup"]

    def command(action, **fields):
        """One command at a time: the next one would overwrite this one before it is
        read.
        """
        path = f.profile / "preview-audio-command.json"
        path.write_text(json.dumps({"action": action, **fields}))
        f.wait(lambda: not path.exists(), f"commande {action} jamais lue")

    def at(name, fraction):
        """Click at a fraction of the width of a bar or gauge."""
        f.wait(lambda: name in layout(), f"Contrôle absent : {name}")
        x, y, w, h = f.bounds(name)
        f.point(x + w * fraction, y + h / 2)
        f.xdo("click", 1)
        time.sleep(.18)

    attendre = f.wait

    def wait(predicate, message):
        try:
            attendre(predicate, message)
        except AssertionError as error:
            etat = f.status()
            raise AssertionError(f"{error} — lecteur : {inline()} ; fenêtre : {popup()} ; "
                                 f"erreur : {etat.get('error')} ; overlay : {etat.get('blocking_overlay')}") from None

    f.wait = wait

    def lit(event, audio=True):
        s = inline()
        return (s and s["event"] == event and s["audio"] is audio and s["request"] is None
                and s["player_id"] and s["paused"] is False)

    f.wait(lambda: f"audio-play-{VOIX}" in layout() and f"audio-play-{TON}" in layout(),
           "cartes de son absentes")
    f.wait(lambda: f"video-{VIDEO}" in layout(), "aperçu de la vidéo absent")
    assert inline() is None and popup() is None
    f.capture("repos")

    # The .ogx voice plays in its card, without a window.
    f.click(f"audio-play-{VOIX}", parent=LISTE)
    f.wait(lambda: lit("$audio-6"), "la voix .ogx ne se lit pas dans sa carte")
    assert popup() is None, "un son ouvre encore la fenêtre du lecteur"
    debut = inline()["position"]
    f.wait(lambda: inline()["position"] > debut, "la position du son n'avance pas")
    duree = inline()["duration"]
    assert 3500 <= duree <= 4500, f"durée de la voix inattendue : {duree}"
    f.capture("lecture")

    # Pause and resume: round button, then Space.
    f.click(f"audio-play-{VOIX}", parent=LISTE)
    f.wait(lambda: inline()["paused"], "le bouton rond ne met pas en pause")
    f.key("space")
    f.wait(lambda: not inline()["paused"], "Espace ne relance pas le son")
    f.key("space")
    f.wait(lambda: inline()["paused"], "Espace ne remet pas le son en pause")

    # The bar moves the playback (the sound stays paused).
    at(f"audio-seek-{VOIX}", .75)
    f.wait(lambda: inline()["request"] is None and abs(inline()["position"] - .75 * duree) < 600,
           "la barre ne déplace pas la lecture")
    assert inline()["paused"], "déplacer la lecture a relancé un son en pause"

    # Speaker and gauge: the shared volume.
    avant = inline()["gain"]
    f.click(f"audio-mute-{VOIX}", parent=LISTE)
    f.wait(lambda: inline()["gain"] == 0, "le haut-parleur ne coupe pas le son")
    f.click(f"audio-mute-{VOIX}", parent=LISTE)
    f.wait(lambda: inline()["gain"] == avant, "le haut-parleur ne remet pas le volume")
    at(f"audio-volume-{VOIX}", .5)
    f.wait(lambda: abs(inline()["gain"] - .75) < .1, "la jauge ne règle pas le volume")

    # End of the sound: back to the start, ready to play again.
    f.key("space")
    f.wait(lambda: inline()["ended"], "le son n'arrive pas au bout")
    f.capture("fin")

    # One media at a time.
    f.click(f"audio-play-{TON}", parent=LISTE)
    f.wait(lambda: lit("$audio-7"), "la tonalité ne remplace pas la voix")
    f.click(f"video-{VIDEO}", parent=LISTE)
    f.wait(lambda: lit("$audio-8", audio=False), "la vidéo n'arrête pas le son")
    assert abs(inline()["gain"] - .75) < .1, "la vidéo n'a pas le volume des sons"
    f.capture("video")
    f.click(f"audio-play-{VOIX}", parent=LISTE)
    f.wait(lambda: lit("$audio-6"), "le son n'arrête pas la vidéo")

    # Changing rooms stops the playback.
    command("room", room=AUTRE)
    f.wait(lambda: inline() is None, "le son continue après un changement de salon")
    command("room", room=SALON)
    f.wait(lambda: f.status()["links"]["active_room"] == SALON, "retour au salon des sons impossible")

    # Player window, sound alone: one row, no black frame.
    command("popup", file="audio-voix.ogx")
    f.wait(lambda: popup() and popup()["video"] is False and not popup()["paused"],
           "la fenêtre du lecteur ne lit pas le son")
    assert popup()["title"] == "audio-voix.ogx", popup()["title"]
    f.wait(lambda: all(k in layout() for k in ("player-pause", "player-seek", "player-volume")),
           "contrôles de la fenêtre absents")
    assert "player-surface" not in layout(), "cadre noir affiché pour un son seul"
    assert abs(popup()["gain"] - .75) < .1, "la fenêtre n'a pas le volume partagé"
    f.capture("fenetre-son")
    f.key("space")
    f.wait(lambda: popup()["paused"], "Espace ne met pas la fenêtre en pause")
    f.key("Escape")
    f.wait(lambda: popup() is None, "la fenêtre du son ne se ferme pas")

    # Player window, video: the frame and the band of the thread.
    command("popup", file="inline-fixture.mkv")
    f.wait(lambda: popup() and popup()["video"] and not popup()["paused"],
           "la fenêtre ne lit pas la vidéo")
    f.wait(lambda: "player-surface" in layout() and "player-seek" in layout(),
           "cadre ou barre de la vidéo absents")
    total = popup()["duration"]
    at("player-seek", .5)
    f.wait(lambda: popup() and abs(popup()["position"] - total / 2) < 2500,
           "la barre de la fenêtre ne déplace pas la vidéo")
    avant = popup()["position"]
    f.key("Right")
    f.wait(lambda: popup() and popup()["position"] >= avant + 4000, "→ n'avance pas la vidéo")
    f.click("player-pause")
    f.wait(lambda: popup()["paused"], "pause de la fenêtre sans effet")
    f.capture("fenetre-video")
    f.key("Escape")
    f.wait(lambda: popup() is None, "la fenêtre vidéo ne se ferme pas")

    # Vertical video: its portrait thumbnail fits in the frame of the preview
    # (black bands on the sides) instead of showing its enlarged top.
    cle = "video-video-verticale"
    for _ in range(40):
        x, y, w, h = f.bounds(cle) if cle in layout() else (0, -1, 0, 0)
        liste = f.bounds(LISTE)
        if y >= liste[1] + 12 and y + h <= liste[1] + liste[3] - 12:
            break
        f.point(liste[0] + liste[2] / 2, liste[1] + liste[3] / 2)
        f.xdo("click", "4")
        time.sleep(.15)
    else:
        raise AssertionError("aperçu de la vidéo verticale inaccessible")
    time.sleep(.4)
    x, y, w, h = f.bounds(cle)
    image = Image.open(f.capture("video-verticale")).convert("RGB")
    bord = image.getpixel((int(x + 8), int(y + h / 2)))
    haut = image.getpixel((int(x + w / 2 - 40), int(y + 12)))
    bas = image.getpixel((int(x + w / 2 - 40), int(y + h - 12)))
    assert max(bord) < 30, f"miniature verticale étirée sur toute la largeur : bord {bord}"
    # Red top, blue bottom (BGRA in the fixture): the whole picture is visible.
    assert haut != bas and min(max(haut), max(bas)) > 120, f"miniature recadrée : haut {haut}, bas {bas}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--destination", type=Path, default=ROOT / "sion-gpui/artifacts/audio")
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    if not args.binary.is_file():
        parser.error("Construire le binaire avant ce contrôle")
    args.destination.mkdir(parents=True, exist_ok=True)
    fixtures = ROOT / "build-scripts/fixtures/media"
    os.environ["SION_GPUI_PREVIEW_AUDIO"] = str(fixtures / "tone-4s.m4a")
    # Test sink of the program: the PCM is really consumed, without a device.
    os.environ["SION_GPUI_TEST_AUDIO_SINK"] = "1"
    os.environ["SION_GPUI_PREVIEW_VIDEO"] = str(fixtures / "inline-320x180-40s.mkv")
    ui.run_scenario(args.binary.resolve(), args.destination, "parity-chat-audio", exercise=lecteurs)
    print("OK sons dans le fil, un seul média à la fois, fenêtre du lecteur", flush=True)


if __name__ == "__main__":
    main()
