#!/usr/bin/env python3
"""Sion settings/editors, rail hover and shortcut gestures on isolated fixtures."""
import argparse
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


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines()
                        if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")
    def load(name):
        return json.loads((profile / name).read_text())
    def bounds(key):
        # La trace est réécrite plusieurs fois par frame (purge des clés
        # volatiles puis chaque `record_bounds`) et une frame de rendu logiciel
        # dure ~100 ms : deux lectures identiques donnent le rectangle stabilisé,
        # sinon un clic part de la position d'avant le défilement.
        previous = None
        deadline = time.monotonic()+5
        while time.monotonic() < deadline:
            try:
                current = load("preview-layout.json")[key]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                current = None
            if current is not None and current == previous:
                return current
            previous = current
            time.sleep(0.04)
        raise AssertionError(f"Rectangle instable : {key}")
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
    def attendre_frappe(cible, message):
        """Attend la valeur finale d'une saisie synthétique.

        Les événements clavier synthétiques sont drainés au rythme des
        frames (mesuré : ~13 caractères/s en rendu logiciel, donc plus que
        les 5 s du délai générique pour un nom de 28 caractères sous
        charge). On n'allonge pas un délai au hasard : on échoue dès que le
        champ cesse de progresser, en nommant le nombre de caractères reçus.
        """
        precedent = None
        immobile = 0
        deadline = time.monotonic()+30
        while time.monotonic() < deadline and process.poll() is None:
            try:
                courant = status()["fields"].get("name")
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                courant = None
            if courant == cible:
                return
            if courant is not None and courant == precedent:
                immobile += 1
                if immobile >= 6:
                    raise AssertionError(f"{message} (bloqué à {len(courant)}/{len(cible)} caractères)")
            else:
                immobile = 0
            precedent = courant
            time.sleep(0.2)
        raise AssertionError(message)
    def xdo(*args):
        subprocess.run(["xdotool", *map(str,args)], check=True, capture_output=True, timeout=5)
    def key(keys):
        xdo("key", "--window", window, "--clearmodifiers", keys)
    def point(rect):
        xdo("mousemove", "--window", window, round(rect[0]+rect[2]/2), round(rect[1]+rect[3]/2))
        time.sleep(0.12)
        assert subprocess.check_output(["xdotool","getwindowfocus"],text=True).strip()==window, "La fenêtre de contrôle a perdu le focus"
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
        if scenario.endswith("sound"):
            # Tauri enregistre un son même sans changement
            # (`SoundboardUploadModal.tsx:161`).
            click("save-board-edit")
            wait(lambda:(profile/"preview-submission.json").exists(),"Un son inchangé ne peut pas être enregistré")
            submission=load("preview-submission.json")
            assert abs(float(submission["gain"])-0.35)<0.001, "Le son inchangé perd son volume"
            (profile/"preview-submission.json").unlink()
        else:
            click("save-board-edit")
            assert not (profile/"preview-submission.json").exists(), "Un mème inchangé peut être envoyé"
        click("board-edit-name");key("ctrl+a")
        xdo("type","--window",window,"--clearmodifiers","Nom modifie pour le controle")
        attendre_frappe("Nom modifie pour le controle","Le nom édité n’est pas pris en compte")
        capture(scenario)
        click("save-board-edit")
        wait(lambda:(profile/"preview-submission.json").exists(),"Le bouton Enregistrer n’envoie pas les champs")
        submission=load("preview-submission.json")
        assert submission["name"]=="Nom modifie pour le controle"
        if scenario.endswith("sound"):
            assert abs(float(submission["gain"])-0.35)<0.001, "Éditer le nom réinitialise le volume"
        print(f"OK {scenario}: dimensions Sion, édition, validation, volume préservé",flush=True)
        return
    if scenario in ("parity-voice-roster", "parity-member-menu-admin"):
        key("ctrl+b")
        wait(lambda:load("preferences.json")["layout"]["sidebar_mode"]=="rail","Le rail ne se réduit pas")
        point(bounds("compact-room-!preview-3:sion.test"))
        wait(lambda:status()["hover"]=="!preview-3:sion.test","La carte de survol n’apparaît pas")
        capture("rail-hover")
        point(bounds("voice-hover-card"));time.sleep(0.4)
        assert status()["hover"], "La carte se ferme pendant le passage de la souris"
        point(bounds("hover-person-@lou:sion.test"));time.sleep(0.12);xdo("click",3)
        wait(lambda:status()["member_menu"]=={"user":"@lou:sion.test","room":"!preview-3:sion.test"},"Le menu ne cible pas le participant vocal")
        time.sleep(0.25)
        assert not (profile/"preview-chat-menu-opened").exists(), "Le clic traverse encore vers le menu du message"
        if scenario.endswith("admin"):
            assert "member-kick" in load("preview-layout.json"), "La modération autorisée n’est pas proposée"
            # Carte de profil : la bannière occupe toute la largeur du menu.
            band=bounds("member-menu-banner"); menu=bounds("member-menu")
            assert abs(band[2]-menu[2])<=1 and abs(band[2]/band[3]-3)<0.05, f"Bannière du menu non 3:1 : {band} dans {menu}"
            # Kick en accès rapide, dans la rangée des boutons rapides.
            kick=bounds("member-kick"); message=bounds("member-direct-message")
            assert abs(kick[1]-message[1])<=1 and abs(kick[3]-message[3])<=1, f"Kick hors de la rangée rapide : {kick} / {message}"
            assert menu[0] <= kick[0] and kick[0]+kick[2] <= menu[0]+menu[2], f"Kick hors du menu : {kick} / {menu}"
        else:
            assert "member-kick" not in load("preview-layout.json"), "La modération est proposée sans droits"
        # Placé d'après sa taille réelle : tout le contenu tient, sans
        # défilement, et le menu reste dans la fenêtre.
        menu=bounds("member-menu"); inner=bounds("member-menu-content")
        assert inner[3] <= menu[3]+1, f"Menu rogné (défilement) : contenu {inner} dans {menu}"
        # Et rien à faire défiler : la marge intérieure n'est plus comptée deux
        # fois dans la hauteur défilable (sondes au bord de la marge).
        point(bounds("member-menu")); time.sleep(0.3)
        vue=bounds("scroll-view-member-menu"); total=bounds("scroll-total-member-menu")
        assert total[3]-vue[3] < 0.5, f"Le menu défile de {total[3]-vue[3]:.1f} px alors que tout tient"
        name="member-menu-admin" if scenario.endswith("admin") else "member-menu"
        capture(name)
        hauteur=int(subprocess.run(["identify","-format","%h",str(destination/f"controls-{name}.png")],check=True,capture_output=True,text=True,timeout=8).stdout)
        assert menu[1] >= 7 and menu[1]+menu[3] <= hauteur-7, f"Menu hors de la fenêtre ({hauteur} px) : {menu}"
        if scenario.endswith("admin"):
            # Expulser, bannir et le rôle vivent dans le sous-menu Modération,
            # ouvert à côté du menu et aligné sur son bas.
            click("member-moderation")
            wait(lambda:"member-moderation-menu" in load("preview-layout.json"),"Le sous-menu Modération ne s’ouvre pas")
            time.sleep(0.3)
            sub=bounds("member-moderation-menu"); menu=bounds("member-menu")
            assert sub[0] >= menu[0]+menu[2] or sub[0]+sub[2] <= menu[0], f"Sous-menu sur le menu : {sub} / {menu}"
            assert abs((sub[1]+sub[3])-(menu[1]+menu[3]))<=2, f"Sous-menu non aligné sur le bas du menu : {sub} / {menu}"
            for name in ("member-kick-room","member-ban","member-role-user","member-role-moderator"):
                item=bounds(name)
                assert sub[0] <= item[0] and item[0]+item[2] <= sub[0]+sub[2] and sub[1] <= item[1] and item[1]+item[3] <= sub[1]+sub[3], f"{name} hors du sous-menu : {item} / {sub}"
            capture("member-menu-moderation")
            click("member-moderation")
            time.sleep(0.3)
        click("member-local-mute")
        wait(lambda:load("preferences.json")["participant_volumes"]["@lou:sion.test"]["muted"],"La coupure locale n’est pas persistée")
        point(bounds("member-volume-slider"));time.sleep(0.12)
        xdo("click","--repeat",2,"--delay",80,1)
        wait(lambda:not load("preferences.json")["participant_volumes"]["@lou:sion.test"]["muted"],"Le volume ne se réinitialise pas")
        click("member-direct-message")
        wait(lambda:(profile/"preview-member-action.json").exists(),"L’action du participant n’est pas reçue")
        assert load("preview-member-action.json")=={"user":"@lou:sion.test","room":"!preview-3:sion.test"},"L’action cible une autre personne ou un autre salon"
        assert not (profile/"preview-chat-menu-opened").exists()
        xdo("mousemove","--window",window,700,300)
        wait(lambda:status()["hover"] is None,"La carte reste ouverte après départ de la souris")
        before=status()["muted"];key("F8")
        wait(lambda:status()["muted"]!=before,"F8 ne coupe pas le micro de l’aperçu")
        before=status()["deafened"];key("F9")
        wait(lambda:status()["deafened"]!=before,"F9 ne bascule pas la sourdine")
        print("OK rail: survol, menu du bon participant sans traversée, carte de profil, Kick rapide, sous-menu Modération, volume local, droits ; F8/F9",flush=True)
        return
    assert scenario=="parity-shortcuts"
    assert load("preview-interactions.json")["settings"]["section"]=="shortcuts","Raccourcis n’ouvre pas sa rubrique"
    click("record-shortcut-mute");key("ctrl+alt+m")
    wait(lambda:load("preferences.json")["mute_shortcut"]=="ctrl-alt-m","La combinaison du micro n’est pas enregistrée")
    # Les extensions du port (maintien pour parler, raccourcis en arrière-plan)
    # vivent désormais dans le même onglet Raccourcis.
    assert "setting-global-shortcuts" in load("preview-layout.json"), "Raccourcis globaux absents de l’onglet"
    click("record-shortcut-push");key("ctrl+alt+space")
    wait(lambda:load("preferences.json")["push_shortcut"]=="ctrl-alt-space","La combinaison de maintien n’est pas enregistrée")
    click("setting-push-to-talk")
    wait(lambda:load("preferences.json")["push_to_talk"],"Le maintien pour parler n’est pas activé")
    capture("shortcuts-recorded")
    key("Escape")
    before=status()["muted"];key("ctrl+alt+m")
    wait(lambda:status()["muted"]!=before,"La combinaison personnalisée ne fonctionne pas")
    # XSendEvent (--window) does not update XKB's physical modifier state.
    # On the private display, use XTest so releases match real keyboard input.
    hold_target = [] if os.environ.get("SION_GPUI_HEADLESS") == "1" else ["--window", window]
    assert subprocess.check_output(["xdotool","getwindowfocus"],text=True).strip()==window
    for held in ("ctrl","alt","space"): xdo("keydown",*hold_target,held)
    wait(lambda:not status()["muted"],"Le maintien n’ouvre pas le micro de l’aperçu")
    xdo("keyup",*hold_target,"ctrl")
    wait(lambda:status()["muted"],"Relâcher un modificateur laisse le micro ouvert")
    xdo("keyup",*hold_target,"space")
    xdo("keyup",*hold_target,"alt")
    wait(lambda:status()["muted"],"Relâcher après un modificateur laisse le micro ouvert")
    for held in ("ctrl","alt","space"): xdo("keydown",*hold_target,held)
    wait(lambda:not status()["muted"],"Le maintien ne se réactive pas")
    xdo("keyup",*hold_target,"space")
    wait(lambda:status()["muted"],"Relâcher la touche principale laisse le micro ouvert")
    xdo("keyup",*hold_target,"ctrl")
    xdo("keyup",*hold_target,"alt")
    print("OK raccourcis: enregistrement, persistance, action et relâchement du maintien",flush=True)


if __name__=="__main__":
    scenarios=["parity-edit-sound","parity-edit-meme","parity-voice-roster","parity-member-menu-admin","parity-shortcuts"]
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios",nargs="*",choices=scenarios,default=scenarios)
    args=parser.parse_args()
    destination=ROOT/"sion-gpui/artifacts/controls"
    destination.mkdir(parents=True,exist_ok=True)
    for scenario in args.scenarios:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,scenario,exercise=exercise)
