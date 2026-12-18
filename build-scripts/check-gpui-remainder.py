#!/usr/bin/env python3
"""Administration, seven active backgrounds and model states on a private GUI.

No real account, server mutation, model download or model deletion. Model
commands are simulated in the UI; deletion itself is tested on temporary files
by the native unit tests.
"""
import importlib.util
import argparse
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def contains(outer, inner):
    return (outer[0]-1 <= inner[0] and outer[1]-1 <= inner[1]
            and inner[0]+inner[2] <= outer[0]+outer[2]+1
            and inner[1]+inner[3] <= outer[1]+outer[3]+1)


def show(f, name):
    f.wait(lambda: name in f.load("preview-layout.json"), f"Contrôle absent : {name}")
    for _ in range(100):
        bounds, panel = f.bounds(name), f.bounds("settings-scroll-area")
        if panel[1]+4 <= bounds[1] and bounds[1]+bounds[3] <= panel[1]+panel[3]-4:
            return
        f.point(panel[0]+panel[2]/2, panel[1]+panel[3]-40)
        f.xdo("click", 5 if bounds[1] >= panel[1]+4 else 4)
        time.sleep(.07)
    raise AssertionError(f"Contrôle inaccessible : {name}, {f.bounds(name)}")


def admin(authorized):
    def exercise(window, process, log, destination):
        f = feedback.Fixture(window, process, log, destination)
        controls = ("header-admin", "rail-admin")
        # Le salon d'administration ne figure plus dans le rail : il s'ouvre
        # depuis la fenêtre Administration.
        admin_row = "channel-row-!preview-admin:sion.test"
        admin_icon = "compact-icon-!preview-admin:sion.test"
        if not authorized:
            assert not f.status()["server_admin"]
            assert all(name not in f.load("preview-layout.json") for name in controls)
            f.capture("admin-member-no-tools")
            print("OK non-admin : outils d’administration absents", flush=True)
            return
        f.wait(lambda: all(name in f.load("preview-layout.json") for name in controls), "Accès admin absent")
        assert admin_row not in f.load("preview-layout.json"), "Salon admin encore listé dans le rail"
        f.click("header-admin")
        f.wait(lambda: f.status()["admin_open"], "Le bouton de l’en-tête ne s’ouvre pas")
        f.key("Escape")
        f.wait(lambda: not f.status()["admin_open"], "Administration ne se ferme pas")
        f.click("rail-admin")
        f.wait(lambda: f.status()["admin_open"], "Le bouton du rail ne s’ouvre pas")
        f.click("open-admin-room")
        f.wait(lambda: f.load("preferences.json")["active_room"] == "!preview-admin:sion.test" and not f.status()["admin_open"], "Salon admin non ouvert dans le chat")
        f.click("space-!preview-secondary:sion.test")
        f.wait(lambda: f.load("preferences.json")["active_space"] == "!preview-secondary:sion.test", "Espace non changé")
        assert admin_row not in f.load("preview-layout.json"), "Salon admin listé hors de son espace"
        f.key("ctrl+b")
        f.wait(lambda: "compact-browse" in f.load("preview-layout.json"), "Rail réduit absent")
        assert admin_icon not in f.load("preview-layout.json"), "Salon admin épinglé en réduit"
        assert "rail-admin" in f.load("preview-layout.json")
        f.capture("admin-outside-space-compact")
        print("OK admin : deux boutons, salon ouvert depuis Administration, absent du rail large et réduit", flush=True)
    return exercise


def backgrounds(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scopes = ("chat", "channels", "members", "soundboard", "memeboard", "transcription", "pins")
    f.wait(lambda: all(f"bg-tile-{s}" in f.load("preview-layout.json") for s in scopes), "Vignettes des fonds incomplètes")
    tiles = f.bounds("settings-background-tiles")
    rects = [f.bounds(f"bg-tile-{scope}") for scope in scopes]
    for scope, rect in zip(scopes, rects):
        assert contains(tiles, rect), (scope, tiles, rect)
    for i, first in enumerate(rects):
        for second in rects[i + 1:]:
            apart = (first[0] + first[2] <= second[0] or second[0] + second[2] <= first[0]
                     or first[1] + first[3] <= second[1] or second[1] + second[3] <= first[1])
            assert apart, f"Les vignettes des fonds se superposent : {first} {second}"
    # Chaque vignette montre le détail de son fond : image, effet, opacité,
    # position (grille 3×3).
    for scope in scopes:
        show(f, f"bg-tile-{scope}")
        for _ in range(3):
            f.click(f"bg-tile-{scope}")
            try:
                f.wait(lambda: f"settings-background-grid-{scope}" in f.load("preview-layout.json"), "")
                break
            except AssertionError:
                pass
        else:
            raise AssertionError(f"Détail du fond absent : {scope}")
        time.sleep(.3)
        card = f.bounds("settings-background-card")
        row = f.bounds(f"settings-background-row-{scope}")
        grid = f.bounds(f"settings-background-grid-{scope}")
        assert contains(card, row) and contains(card, grid), (scope, card, row, grid)
        assert grid[2] == 48., (scope, grid)
        for anchor in ("tl","tc","tr","ml","mc","mr","bl","bc","br"):
            assert contains(grid,f.bounds(f"bg-{scope}-{anchor}")), (scope,anchor)
    show(f,"bg-pins-br")
    f.click("bg-pins-br")
    f.wait(lambda:f.load("preferences.json")["layout"]["backgrounds"]["pins"]["anchor"]=="br", "Ancrage non mémorisé")
    show(f,"bg-mode-pins-blur")
    f.click("bg-mode-pins-blur")
    f.wait(lambda:f.load("preferences.json")["layout"]["backgrounds"]["pins"]["mode"]=="blur", "Mode non mémorisé")
    f.capture("seven-backgrounds-bottom")
    f.xdo("windowsize", "--sync", window, 950, 650)
    f.wait(lambda:f.bounds("workspace")[2:]==[950.,650.], "La petite fenêtre n’est pas prête")
    time.sleep(.6)
    show(f,"bg-pins-tl")
    f.click("bg-pins-tl")
    f.wait(lambda:f.load("preferences.json")["layout"]["backgrounds"]["pins"]["anchor"]=="tl", "Ancrage inaccessible sur petite fenêtre")
    assert contains(f.bounds("settings-background-card"),f.bounds("settings-background-row-pins"))
    f.capture("seven-backgrounds-small")
    print("OK sept fonds actifs : vignettes sans superposition, détail de chaque fond, grilles 3×3, commandes accessibles", flush=True)


def models(loaded):
    def exercise(window, process, log, destination):
        f = feedback.Fixture(window, process, log, destination)
        button = "settings-asr-download"
        show(f,button)
        state = "installed" if loaded else "checking"
        assert f"model-{button}-{state}" in f.load("preview-layout.json")
        f.click(button)
        if not loaded:
            assert not (f.profile/"preview-model-action.json").exists(), "Une vérification inconnue déclenche un téléchargement"
            f.capture("models-checking")
            print("OK modèles inconnus : attente explicite et aucun téléchargement", flush=True)
            return
        f.wait(lambda:"model-delete-confirmation" in f.load("preview-layout.json"), "Suppression partagée non confirmée")
        f.click("model-delete-cancel")
        f.wait(lambda:not f.status()["model_delete"], "Annulation sans effet")
        assert not (f.profile/"preview-model-action.json").exists()
        show(f,button)
        f.click(button)
        f.click("model-delete-confirm")
        f.wait(lambda:(f.profile/"preview-model-action.json").exists(), "Commande de suppression non transmise")
        action = f.load("preview-model-action.json")
        assert action["command"] == "asr-delete" and action["fields"]["confirmed_external"]
        f.wait(lambda:f"model-{button}-missing" in f.load("preview-layout.json"), "Statut non actualisé")
        f.click("settings-nav-tools")
        f.wait(lambda: (f.status()["settings"] or {}).get("section") == "tools", "Rubrique Modèles et outils non ouverte")
        show(f,"advanced-tts-chatterbox")
        assert "model-advanced-tts-chatterbox-installed" in f.load("preview-layout.json")
        f.click("advanced-tts-chatterbox")
        f.wait(lambda:"model-delete-confirmation" in f.load("preview-layout.json"), "TTS partagé sans confirmation")
        f.click("model-delete-cancel")
        show(f,"advanced-models")
        f.click("advanced-models")
        show(f,"asr-install-whisper-base")
        assert "model-asr-install-whisper-base-installed" in f.load("preview-layout.json")
        f.click("asr-install-whisper-base")
        f.wait(lambda:f.load("preview-model-action.json")["command"]=="asr-delete" and f.load("preview-model-action.json")["fields"]["model"]=="whisper-base", "Suppression du modèle privé absente")
        f.wait(lambda:"model-asr-install-whisper-base-missing" in f.load("preview-layout.json"), "Modèle privé toujours affiché installé")
        f.capture("models-manager")
        print("OK modèles : états cohérents Transcription/Outils/Modèles, confirmation partagée, annulation et suppression simulée", flush=True)
    return exercise


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser run-gpui-headless.py"
    destination = ROOT / "sion-gpui/artifacts/remainder-nov9"
    destination.mkdir(parents=True,exist_ok=True)
    cases={"admin":("parity-admin-authorized",admin(True)),"member":("parity-admin-member",admin(False)),"backgrounds":("parity-backgrounds-all",backgrounds),"models-loading":("parity-models-loading",models(False)),"models-installed":("parity-models-installed",models(True))}
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cases",nargs="*",choices=cases,default=list(cases))
    args=parser.parse_args()
    for scenario, exercise in (cases[name] for name in args.cases):
        feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,scenario,exercise=exercise)
