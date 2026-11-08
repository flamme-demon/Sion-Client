#!/usr/bin/env python3
"""Check the five settings tabs through actual gestures in an isolated profile.

Speaker/cue previews, file choosers, downloads and diagnostics are recorded as
intents. No microphone, output device, Matrix account or live profile is used.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT=Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location("gpui_ui",ROOT/"build-scripts/check-gpui-ui.py")
ui=importlib.util.module_from_spec(spec);spec.loader.exec_module(ui)

def exercise(window,process,log,destination):
    profile=Path(next(l.split(": ",1)[1] for l in log.read_text().splitlines() if l.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")
    def read(name):return json.loads((profile/name).read_text())
    def bounds(name):return read("preview-layout.json")[name]
    def prefs():return read("preferences.json")
    def wait(predicate,message):
        deadline=time.monotonic()+7
        while time.monotonic()<deadline and process.poll() is None:
            try:
                if predicate():return
            except (FileNotFoundError,KeyError,TypeError,json.JSONDecodeError):pass
            time.sleep(.05)
        raise AssertionError(message)
    def xdo(*args):subprocess.run(["xdotool",*map(str,args)],check=True,capture_output=True,timeout=5)
    def key(value):xdo("key","--window",window,"--clearmodifiers",value)
    def point(x,y):
        xdo("mousemove","--window",window,round(x),round(y));time.sleep(.12)
        assert subprocess.check_output(["xdotool","getwindowfocus"],text=True).strip()==window,"Focus perdu pendant le contrôle"
    def show(name):
        wait(lambda:name in read("preview-layout.json"),f"Contrôle absent : {name}")
        for _ in range(60):
            b=bounds(name);p=bounds("settings-panel")
            if b[1]>p[1]+115 and b[1]+b[3]<p[1]+p[3]-12:return b
            point(p[0]+p[2]/2,p[1]+p[3]-80)
            xdo("click",5 if b[1]>p[1]+115 else 4);time.sleep(.08)
        raise AssertionError(f"Contrôle hors du défilement : {name} {bounds(name)}")
    def click(name,scroll=True):
        b=show(name) if scroll else bounds(name)
        point(b[0]+b[2]/2,b[1]+b[3]/2);xdo("click",1);time.sleep(.15)
    def choose(name,steps):
        click(name)
        for _ in range(steps):key("Down")
        key("Return")
    def capture(name):
        time.sleep(.2);subprocess.run(["import","-window",window,str(destination/f"settings-{name}.png")],check=True,timeout=8)
    def top():
        p=bounds("settings-panel");point(p[0]+150,p[1]+180)
        xdo("click","--repeat",30,"--delay",8,4);time.sleep(.2)
    def tab(name):click("settings-tab-"+name,False);top()
    def contains(outer,inner):
        return (outer[0]-1<=inner[0] and outer[1]-1<=inner[1]
                and inner[0]+inner[2]<=outer[0]+outer[2]+1
                and inner[1]+inner[3]<=outer[1]+outer[3]+1)
    xdo("windowactivate","--sync",window)
    assert abs(bounds("settings-panel")[2]-280)<1
    for name in ("general","audio","channel","shortcuts","advanced"):
        assert contains(bounds("settings-tab-"+name),bounds("settings-label-"+name)),f"Libellé hors de son onglet : {name}"
    card=bounds("settings-background-card")
    for scope in ("chat","channels","members","soundboard","memeboard","transcription","pins"):
        assert contains(card,bounds("settings-background-row-"+scope)),f"Réglage hors de sa carte : {scope}"
    capture("general-top")
    click("accent-custom");capture("custom-accent");key("Escape")
    click("theme-sion-light");wait(lambda:prefs()["theme_id"]=="sion-light","Le thème clair n’est pas mémorisé")
    click("theme-sion-dark");wait(lambda:prefs()["theme_id"]=="sion-dark","Le thème sombre n’est pas mémorisé")
    choose("settings-default-channel",5)
    wait(lambda:prefs()["default_channel"]=="!preview-3:sion.test","Le salon vocal par défaut n’est pas mémorisé")
    click("setting-auto-join-voice");wait(lambda:prefs()["auto_join_voice"],"Connexion automatique non mémorisée")
    capture("general-bottom")
    tab("audio");wait(lambda:read("preview-interactions.json")["audio_settings_active"],"Cycle de vie Audio absent")
    capture("audio-top")
    click("audio-test-speaker");wait(lambda:read("preview-settings-action.json")["action"]=="speaker","Test haut-parleur non raccordé")
    b=show("audio-threshold");point(b[0]+b[2]*.65,b[1]+b[3]/2);xdo("click",1)
    wait(lambda:prefs()["mic_threshold"]>.04,"Le seuil micro ne suit pas le curseur")
    choose("settings-audio-quality",3);wait(lambda:prefs()["audio_quality"]=="musicStereo","Qualité audio non mémorisée")
    click("setting-join-muted");wait(lambda:prefs()["join_muted"],"Arrivée micro coupé non mémorisée")
    click("setting-muted-alert");wait(lambda:not prefs()["muted_speak_alert"],"Alerte micro coupé non mémorisée")
    capture("audio-bottom")
    tab("channel");wait(lambda:not read("preview-interactions.json")["audio_settings_active"],"Audio reste actif après changement d’onglet")
    capture("channel-top")
    choose("settings-transcription-model",1)
    wait(lambda:prefs()["transcription_preset"]=="whisper-base","Modèle non mémorisé")
    choose("settings-transcription-language",3)
    wait(lambda:prefs()["transcription_language"]=="en","Langue parlée non mémorisée")
    button=show("settings-asr-download")
    assert button[2]>=80 and button[3]<=60,f"Bouton Télécharger comprimé : {button}"
    assert contains(button,bounds("settings-asr-download-label")),"Libellé Télécharger hors de son bouton"
    click("settings-asr-download")
    wait(lambda:read("preview-settings-action.json")["action"]=="asr-model","Téléchargement du modèle non raccordé")
    choose("settings-transcription-model",4)
    wait(lambda:prefs()["transcription_preset"]=="parakeet-v3","Parakeet non mémorisé")
    click("setting-link-previews");wait(lambda:not prefs()["link_previews"],"Aperçus non désactivés")
    click("setting-gifs");wait(lambda:prefs()["enable_gifs"],"GIF non activés")
    click("notification-mode-all");wait(lambda:prefs()["notification_mode"]=="all","Notifications non mémorisées")
    click("cue-preview-join");wait(lambda:read("preview-settings-action.json")=={"action":"cue-preview","key":"join"},"Préécoute mal ciblée")
    click("cue-source-join");key("Down");key("Down");key("Return")
    wait(lambda:"url" in read("preview-interactions.json")["fields"],"Import URL non ouvert")
    key("Escape");wait(lambda:not read("preview-interactions.json")["fields"],"Le formulaire URL ne rend pas les paramètres")
    show("cue-preview-undeafen");capture("channel-bottom")
    tab("shortcuts");click("record-shortcut-mute");key("F7")
    wait(lambda:prefs()["mute_shortcut"]=="f7","Raccourci non mémorisé")
    capture("shortcuts")
    tab("advanced");capture("advanced-top")
    click("settings-pick-ffmpeg");wait(lambda:read("preview-settings-action.json")=={"action":"settings-tool-pick","key":"ffmpeg"},"Choix ffmpeg non raccordé")
    click("advanced-diagnostic");wait(lambda:read("preview-settings-action.json")["action"]=="settings-diagnostic-export","Diagnostic non raccordé")
    capture("advanced-bottom")
    assert "could not find asset" not in log.read_text(),"Icône absente dans les paramètres"
    print("OK paramètres : thèmes, défaut vocal, audio, notifications, GIF, sons/URL, raccourcis, outils et diagnostic",flush=True)

if __name__=="__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination=ROOT/"sion-gpui/artifacts/settings-nov8";destination.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-settings",exercise=exercise)
