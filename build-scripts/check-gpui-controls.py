#!/usr/bin/env python3
"""Sion settings/editors, rail hover and shortcut gestures on isolated fixtures."""
import argparse
import importlib.util
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines()
                        if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")
    def load(name):
        return json.loads((profile / name).read_text())
    def bounds(key):
        return load("preview-layout.json")[key]
    def status():
        return load("preview-interactions.json")
    def wait(predicate, message):
        deadline = time.monotonic()+5
        while time.monotonic() < deadline and process.poll() is None:
            try:
                if predicate(): return
            except (FileNotFoundError, KeyError, json.JSONDecodeError): pass
            time.sleep(0.03)
        raise AssertionError(message)
    def xdo(*args):
        subprocess.run(["xdotool", *map(str,args)], check=True, capture_output=True, timeout=5)
    def key(keys):
        xdo("key", "--window", window, "--clearmodifiers", keys)
    def point(rect):
        xdo("mousemove", "--window", window, round(rect[0]+rect[2]/2), round(rect[1]+rect[3]/2))
    def click(key):
        point(bounds(key)); xdo("click",1); time.sleep(0.12)
    def capture(name):
        time.sleep(0.15)
        subprocess.run(["import","-window",window,str(destination/f"controls-{name}.png")], check=True, timeout=8)
    xdo("windowactivate","--sync",window)
    scenario=log.stem
    if scenario.startswith("parity-edit-"):
        width=560 if scenario.endswith("sound") else 420
        rect=bounds("board-edit-dialog")
        assert abs(rect[2]-width)<2 and rect[3]<450, "L’éditeur utilise encore la grande modale"
        assert not (profile/"preview-submission.json").exists()
        click("save-board-edit")
        assert not (profile/"preview-submission.json").exists(), "Un formulaire inchangé peut être envoyé"
        click("board-edit-name");key("ctrl+a")
        xdo("type","--window",window,"--clearmodifiers","Nom modifie pour le controle")
        wait(lambda:status()["fields"]["name"]=="Nom modifie pour le controle","Le nom édité n’est pas pris en compte")
        capture(scenario)
        click("save-board-edit")
        wait(lambda:(profile/"preview-submission.json").exists(),"Le bouton Enregistrer n’envoie pas les champs")
        submission=load("preview-submission.json")
        assert submission["name"]=="Nom modifie pour le controle"
        if scenario.endswith("sound"):
            assert abs(float(submission["gain"])-0.35)<0.001, "Éditer le nom réinitialise le volume"
        print(f"OK {scenario}: dimensions Sion, édition, validation, volume préservé",flush=True)
        return
    if scenario=="parity-voice-roster":
        key("ctrl+b")
        wait(lambda:load("preferences.json")["layout"]["sidebar_mode"]=="rail","Le rail ne se réduit pas")
        point(bounds("compact-room-!preview-3:sion.test"))
        wait(lambda:status()["hover"]=="!preview-3:sion.test","La carte de survol n’apparaît pas")
        capture("rail-hover")
        point(bounds("voice-hover-card"));time.sleep(0.4)
        assert status()["hover"], "La carte se ferme pendant le passage de la souris"
        xdo("mousemove","--window",window,700,300)
        wait(lambda:status()["hover"] is None,"La carte reste ouverte après départ de la souris")
        before=status()["muted"];key("F8")
        wait(lambda:status()["muted"]!=before,"F8 ne coupe pas le micro de l’aperçu")
        before=status()["deafened"];key("F9")
        wait(lambda:status()["deafened"]!=before,"F9 ne bascule pas la sourdine")
        print("OK rail: ouverture, passage dans la carte, fermeture ; F8/F9",flush=True)
        return
    assert scenario=="parity-shortcuts"
    assert abs(bounds("settings-panel")[2]-280)<2
    click("record-shortcut-mute");key("ctrl+alt+m")
    wait(lambda:load("preferences.json")["mute_shortcut"]=="ctrl-alt-m","La combinaison du micro n’est pas enregistrée")
    click("record-shortcut-push");key("ctrl+alt+space")
    wait(lambda:load("preferences.json")["push_shortcut"]=="ctrl-alt-space","La combinaison de maintien n’est pas enregistrée")
    click("setting-push-to-talk")
    wait(lambda:load("preferences.json")["push_to_talk"],"Le maintien pour parler n’est pas activé")
    capture("shortcuts-recorded")
    key("Escape")
    before=status()["muted"];key("ctrl+alt+m")
    wait(lambda:status()["muted"]!=before,"La combinaison personnalisée ne fonctionne pas")
    for held in ("ctrl","alt","space"): xdo("keydown","--window",window,held)
    wait(lambda:not status()["muted"],"Le maintien n’ouvre pas le micro de l’aperçu")
    xdo("keyup","--window",window,"ctrl")
    xdo("keyup","--window",window,"space")
    xdo("keyup","--window",window,"alt")
    wait(lambda:status()["muted"],"Relâcher après un modificateur laisse le micro ouvert")
    print("OK raccourcis: enregistrement, persistance, action et relâchement du maintien",flush=True)


if __name__=="__main__":
    scenarios=["parity-edit-sound","parity-edit-meme","parity-voice-roster","parity-shortcuts"]
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios",nargs="*",choices=scenarios,default=scenarios)
    args=parser.parse_args()
    destination=ROOT/"sion-gpui/artifacts/controls"
    destination.mkdir(parents=True,exist_ok=True)
    for scenario in args.scenarios:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,scenario,exercise=exercise)
