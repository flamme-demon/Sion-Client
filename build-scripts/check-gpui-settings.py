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

from PIL import Image

ROOT=Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location("gpui_ui",ROOT/"build-scripts/check-gpui-ui.py")
ui=importlib.util.module_from_spec(spec);spec.loader.exec_module(ui)
feedback_spec=importlib.util.spec_from_file_location("feedback",ROOT/"build-scripts/check-gpui-feedback.py")
feedback=importlib.util.module_from_spec(feedback_spec);feedback_spec.loader.exec_module(feedback)

# Cartes du panneau et contrôles qu'elles portent : le contrôle doit rester
# dans le rect de sa carte ET dans la colonne du panneau. Un suffixe « * »
# désigne un préfixe (thèmes, pastilles d'accent, modules, tailles).
CARD_CONTROLS={
    "general":{
        "settings-appearance-card":["theme-*","accent-*","theme-import","theme-import-label","theme-export","theme-export-label"],
        "settings-background-card":["settings-background-row-*","settings-background-grid-*","bg-mode-*","bg-chat-*"],
        "settings-profile-card":["export-preferences","export-preferences-label","import-preferences","import-preferences-label"],
        "settings-text-card":["font-minus","font-plus"],
        "settings-locale-card":["settings-language","settings-language-label","language-selector","settings-default-channel","settings-default-channel-label","settings-default-channel-icon"],
    },
    "audio":{
        "settings-audio-devices-card":["settings-audio-input","settings-audio-input-label","settings-audio-output","settings-audio-output-label","audio-threshold","audio-test-speaker","audio-test-speaker-label"],
        "settings-audio-processing-card":["setting-noise","setting-echo","setting-gain","settings-audio-quality","settings-audio-quality-label"],
        "settings-audio-voice-card":["setting-muted-alert","setting-join-muted"],
        # Bouton de navigation vers la page Caméra : posé sous la carte, sans
        # carte à lui (comme chez Tauri) ; sa surface de containment est le panneau.
        "settings-panel":["audio-camera","audio-camera-label"],
    },
    "channel":{
        "settings-notification-card":["notification-mode-*"],
        "settings-link-previews-card":["setting-link-previews","settings-link-previews-source","settings-link-previews-source-label","setting-link-previews-encrypted","setting-gifs"],
        "share-settings-card":["setting-share-auto-quality","settings-share-codec","settings-share-codec-label","share-resolution-*","share-framerate-*","setting-share-audio","setting-share-cursor-overlay"],
        "share-dock-card":["share-dock-inline","share-dock-floating","share-display-inline","share-display-floating","share-height-minus","share-height-plus"],
        "settings-transcription-card":["settings-transcription-model","settings-transcription-model-label","settings-transcription-language","settings-transcription-language-label","settings-asr-download","settings-asr-download-label","settings-summary-engine","settings-summary-engine-label","settings-summary-download","settings-summary-download-label"],
        "settings-voice-card":["setting-voice-cues","setting-quiet-cues","cue-preview-join","cue-preview-leave","cue-preview-timeout","cue-source-join","cue-source-leave","cue-source-timeout"],
        "settings-cues-card-settings.eventSoundsSection":["cue-preview-poke","cue-preview-kick","cue-preview-memberKicked","cue-source-poke","cue-source-kick","cue-source-memberKicked"],
        "settings-cues-card-settings.actionSoundsSection":["cue-preview-mute","cue-preview-unmute","cue-preview-deafen","cue-preview-undeafen","cue-source-mute","cue-source-unmute","cue-source-deafen","cue-source-undeafen"],
    },
    "shortcuts":{
        "settings-shortcuts-card":["record-shortcut-mute","record-shortcut-deafen","record-shortcut-push","setting-global-shortcuts","setting-push-to-talk"],
    },
    "advanced":{
        "advanced-update-card":[],
        "advanced-diagnostic-card":["advanced-diagnostic-mode","advanced-diagnostic-reports","advanced-diagnostic","advanced-diagnostic-label","advanced-diagnostic-folder","advanced-diagnostic-folder-label","advanced-feedback-diagnostic"],
        "advanced-tts-card":["advanced-tts-pick","advanced-tts-pick-label","advanced-tts-engine","advanced-tts-engine-label"],
        # Chemin personnalisé replié par défaut : état, vérification et repli.
        "advanced-yt-dlp-card":["advanced-ytdlp-state","advanced-ytdlp-versions","advanced-ytdlp-versions-label","advanced-ytdlp-custom","advanced-feedback-yt-dlp"],
        "advanced-models-card":["advanced-models","advanced-models-label"],
        "advanced-purge-card":["advanced-purge","advanced-purge-label","advanced-feedback-purge"],
        # « Disposition avancée », section repliée en bas de l'onglet : une fois
        # dépliée, ses trois cartes vivent dans la colonne de 280 px.
        "settings-disposition-card":["settings-disposition-sidebar-mode","settings-disposition-sidebar-mode-label","settings-disposition-sidebar-side","settings-disposition-sidebar-side-label","settings-disposition-navigation","settings-disposition-navigation-label"],
        "settings-modules-card":["module-*"],
        "settings-sizes-card":["size-*","sidebar-width","sidebar-width-minus","sidebar-width-plus","sidebar-width-reset","layout-reset"],
    },
}
# Présence exigée pendant le défilement : ces contrôles ont déjà fui (select
# codec et segments du partage) ou servent de témoins par onglet.
REQUIRED={
    "general":["theme-sion-dark","font-minus","settings-language","settings-default-channel"],
    "audio":["settings-audio-input","settings-audio-output","settings-audio-quality"],
    "channel":["settings-share-codec","settings-share-codec-label","share-dock-inline","share-dock-floating","settings-transcription-model","setting-link-previews"],
    "shortcuts":["record-shortcut-mute","setting-global-shortcuts","setting-push-to-talk"],
    "advanced":["advanced-ytdlp-state","advanced-models","advanced-diagnostic","advanced-purge","settings-disposition-sidebar-mode","module-members","size-right"],
}

def contains(outer,inner):
    return (outer[0]-1<=inner[0] and outer[1]-1<=inner[1]
            and inner[0]+inner[2]<=outer[0]+outer[2]+1
            and inner[1]+inner[3]<=outer[1]+outer[3]+1)

def stable_layout(f,tries=40):
    """Image stable de la trace : record_bounds réécrit le fichier en cours de
    peinture, une lecture isolée peut tomber entre deux clés."""
    previous=None
    for _ in range(tries):
        try:
            data=f.load("preview-layout.json")
        except (FileNotFoundError,json.JSONDecodeError):
            time.sleep(.05);continue
        if previous==data:
            return data
        previous=data;time.sleep(.06)
    return data

def audit_tab(f,tab,destination):
    """Défile l'onglet de haut en bas et vérifie chaque contrôle enregistré.

    Le panneau fait 280 px : tout rect de contrôle doit rester dans le rect de
    sa carte et dans la bande [panneau.x+16, panneau.droite-16]. Les clés d'un
    autre onglet traînent dans la trace (record_bounds ne les purge pas) : la
    table ci-dessus ne cite que celles de l'onglet courant.
    """
    f.click("settings-tab-"+tab)
    time.sleep(.35)
    p=f.bounds("settings-panel")
    f.point(p[0]+p[2]/2,p[1]+170)
    f.xdo("click","--repeat",40,"--delay",8,4)
    # La trace peut garder les rects de la visite précédente de l'onglet tant
    # que la nouvelle image n'est pas peinte : laisser le rendu logiciel finir.
    time.sleep(.8)
    seen=set(); captured=set(); previous=None
    for _ in range(16):
        data=stable_layout(f)
        panel=data.get("settings-panel")
        assert panel and abs(panel[2]-280)<1,"Panneau Paramètres absent ou mal dimensionné"
        column=(panel[0]+16,panel[0]+panel[2]-16)
        viewport=(panel[1]+115,panel[1]+panel[3]-2)
        for card_key,specs in CARD_CONTROLS[tab].items():
            card=data.get(card_key)
            if card is None:
                continue
            for name,b in data.items():
                if not any(name==s or (s.endswith("*") and name.startswith(s[:-1])) for s in specs):
                    continue
                if name==card_key or name.startswith("settings-label-"):
                    continue
                seen.add(name)
                # La carte et le contrôle doivent être tous deux entièrement
                # visibles : une carte hors du viewport ne repeint plus et garde
                # son rect d'une autre position de défilement, alors que son
                # enfant visible, lui, est à jour.
                visible=(b[1]>=viewport[0]-1 and b[1]+b[3]<=viewport[1]+1
                         and card[1]>=viewport[0]-1 and card[1]+card[3]<=viewport[1]+1)
                if visible and not contains(card,b):
                    # preview-layout.json est réécrit à chaque record_bounds :
                    # une lecture peut mélanger deux images. Rejouer sur une
                    # image posée ; un vrai débordement persiste, un mélange non.
                    for _ in range(3):
                        time.sleep(.45)
                        retry=stable_layout(f)
                        b=retry.get(name,b); card=retry.get(card_key,card)
                        panel=retry.get("settings-panel",panel)
                        if contains(card,b):break
                if visible:
                    assert contains(card,b),f"{tab}: {name} {b} hors de {card_key} {card}"
                assert b[0]>=panel[0]-1 and b[0]+b[2]<=panel[0]+panel[2]+1,\
                    f"{tab}: {name} {b} hors du panneau {panel}"
                assert b[0]>=column[0]-1 and b[0]+b[2]<=column[1]+1,\
                    f"{tab}: {name} {b} hors de la colonne de cartes {column}"
        # Captures du défaut signalé, aux deux positions qui le montrent.
        for key,shot in (("share-settings-card","audit-channel-share"),("share-dock-card","audit-channel-dock")):
            if tab=="channel" and shot not in captured and key in data:
                b=data[key]
                if p[1]+120<b[1] and b[1]+b[3]<p[1]+p[3]-12:
                    f.capture(shot);captured.add(shot)
        offset=data["scroll-offset-settings"][3]
        if previous is not None and offset==previous:
            break
        previous=offset
        f.point(p[0]+p[2]/2,p[1]+p[3]-80)
        f.xdo("click","--repeat",6,"--delay",8,5);time.sleep(.35)
    missing=[name for name in REQUIRED[tab] if name not in seen]
    assert not missing,f"{tab}: contrôles absents pendant le défilement : {missing}"

def audit_tabs(f,destination):
    assert abs(f.bounds("settings-panel")[2]-280)<1
    for tab in ("general","audio","channel","shortcuts","advanced"):
        audit_tab(f,tab,destination)
    print("OK audit : tous les contrôles des cinq onglets tiennent dans leur carte",flush=True)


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
            try:
                b=bounds(name);p=bounds("settings-panel")
            except (FileNotFoundError,KeyError,json.JSONDecodeError):
                time.sleep(.05);continue
            if b[1]>p[1]+115 and b[1]+b[3]<p[1]+p[3]-12:
                # La trace est publiée à la peinture : après le dernier cran de
                # molette il faut une image de plus pour que le rect se pose.
                # Rendu sans ce délai, le clic partait 63 px trop bas et le menu
                # ne s'ouvrait jamais (Canal au démarrage restait « Aucun »).
                time.sleep(.25)
                try:
                    if bounds(name)==b:return b
                except (FileNotFoundError,KeyError,json.JSONDecodeError):pass
                continue
            point(p[0]+p[2]/2,p[1]+p[3]-80)
            xdo("click",5 if b[1]>p[1]+115 else 4);time.sleep(.08)
        raise AssertionError(f"Contrôle hors du défilement : {name} {bounds(name)}")
    def click(name,scroll=True):
        b=show(name) if scroll else bounds(name)
        point(b[0]+b[2]/2,b[1]+b[3]/2);xdo("click",1);time.sleep(.15)
    def choose(name,steps,expected=None):
        # Le clic synthétique rate parfois sous Lavapipe (image d'ouverture pas
        # encore peinte quand les flèches partent) : trois essais complets, puis
        # échec nommé. Le choix lui-même reste vérifié par l'état mémorisé.
        for attempt in range(3):
            click(name)
            time.sleep(.6)
            # Le menu de GPUI Kit peut s'ouvrir sous le pointeur (recalé dans
            # la fenêtre) : son survol déplacerait la sélection clavier.
            panel=bounds("settings-panel");point(panel[0]+panel[2]/2,panel[1]+60)
            for _ in range(steps):key("Down");time.sleep(.08)
            key("Return")
            if expected is None:
                time.sleep(.3);return
            deadline=time.monotonic()+2.5
            while time.monotonic()<deadline:
                try:
                    if expected():time.sleep(.15);return
                except (FileNotFoundError,KeyError,json.JSONDecodeError):pass
                time.sleep(.05)
        raise AssertionError(f"Choix non mémorisé après 3 essais : {name}")
    def capture(name):
        time.sleep(.2);path=destination/f"settings-{name}.png"
        subprocess.run(["import","-window",window,str(path)],check=True,timeout=8)
        return path
    def ensure(name,predicate,message,attempts=3):
        """Clique jusqu'à ce que l'état attendu soit mémorisé (3 essais bornés).

        Sous Lavapipe, un clic synthétique peut partir pendant une image lente
        et ne rien toucher ; l'échec final reste nommé."""
        for _ in range(attempts):
            click(name)
            deadline=time.monotonic()+2.5
            while time.monotonic()<deadline:
                try:
                    if predicate():time.sleep(.12);return
                except (FileNotFoundError,KeyError,json.JSONDecodeError):pass
                time.sleep(.05)
        raise AssertionError(message)
    def top():
        p=bounds("settings-panel");point(p[0]+150,p[1]+180)
        xdo("click","--repeat",30,"--delay",8,4);time.sleep(.2)
    def ensure_key(name,keys,predicate,message):
        for _ in range(3):
            click(name)
            time.sleep(.5)
            # Même précaution que `choose` pour les menus (sans effet sur la
            # capture d'un raccourci, qui garde le focus clavier).
            panel=bounds("settings-panel");point(panel[0]+panel[2]/2,panel[1]+60)
            for value in keys:
                key(value);time.sleep(.12)
            deadline=time.monotonic()+2.5
            while time.monotonic()<deadline:
                try:
                    if predicate():time.sleep(.12);return
                except (FileNotFoundError,KeyError,json.JSONDecodeError):pass
                time.sleep(.05)
        raise AssertionError(message)
    def tab(name):click("settings-tab-"+name,False);top()
    def contains(outer,inner):
        return (outer[0]-1<=inner[0] and outer[1]-1<=inner[1]
                and inner[0]+inner[2]<=outer[0]+outer[2]+1
                and inner[1]+inner[3]<=outer[1]+outer[3]+1)
    def layout():
        """Image stable des rectangles : record_bounds réécrit le fichier en
        cours de peinture, une lecture isolée peut mélanger deux images."""
        previous=None
        for _ in range(80):
            try:
                current=read("preview-layout.json")
            except (FileNotFoundError,json.JSONDecodeError):
                current=None
            if current is not None and current==previous:
                return current
            previous=current;time.sleep(.05)
        raise AssertionError("Trace de rectangles instable")
    def painted(path,rect,minimum,message):
        image=Image.open(path).convert("RGB")
        area=(round(rect[0]),round(rect[1]),round(rect[0]+rect[2]),round(rect[1]+rect[3]))
        assert area[2]>area[0] and area[3]>area[1],f"Zone vide : {rect}"
        pixels=image.crop(area).tobytes()
        colors=len({pixels[i:i+3] for i in range(0,len(pixels),3)})
        assert colors>=minimum,f"{message} ({colors} couleur(s), attendu {minimum})"
    def channel_option(room):
        return "default-channel-option-"+room
    def open_channel_menu():
        click("settings-default-channel")
        wait(lambda:"default-channel-menu" in read("preview-layout.json"),"La liste des canaux ne s'ouvre pas")
        time.sleep(.35)
        return layout()
    xdo("windowactivate","--sync",window)
    assert abs(bounds("settings-panel")[2]-280)<1
    for name in ("general","audio","channel","shortcuts","advanced"):
        assert contains(bounds("settings-tab-"+name),bounds("settings-label-"+name)),f"Libellé hors de son onglet : {name}"
    card=bounds("settings-background-card")
    for scope in ("chat","channels","members","soundboard","memeboard","transcription","pins"):
        assert contains(card,bounds("settings-background-row-"+scope)),f"Réglage hors de sa carte : {scope}"
    capture("general-top")
    # Ordre Tauri de Général (`SettingsPanel.tsx:439-611`) : Apparence,
    # Taille du texte (ajout GPUI, sous Apparence), fonds, profil, puis la
    # carte Langue → Canal au démarrage → Rejoindre en vocal.
    sections=("settings-appearance-card","settings-text-card","settings-background-card","settings-profile-card","settings-locale-card")
    initial=layout()
    tops=[initial[key][1] for key in sections]
    assert tops==sorted(tops),f"Ordre des sections de Général différent de Tauri : {dict(zip(sections,tops))}"
    locale=initial["settings-locale-card"]
    assert contains(locale,initial["settings-language"]),"Langue hors de sa carte"
    assert contains(locale,initial["settings-default-channel"]),"Canal au démarrage hors de sa carte"
    assert initial["settings-language"][1] < initial["settings-default-channel"][1], \
        "Canal au démarrage doit suivre Langue"
    # Les trois blocs de disposition ne vivent plus dans Général.
    assert "page-disposition" not in initial,"La disposition est encore rendue dans Général"
    assert "settings-disposition-card" not in initial,"La carte Disposition est encore dans Général"
    assert "settings-disposition-advanced" not in initial,"« Disposition avancée » n'appartient pas à Général"
    # Survol de la couleur personnalisée : la roue reste entière. Le bouton du
    # sélecteur, plus petit et calé en haut à gauche, y peignait un carré
    # sombre au survol tant que la roue était dessous.
    wheel=show("accent-custom");point(wheel[0]+wheel[2]*.35,wheel[1]+wheel[3]*.35);time.sleep(.4)
    shot=Image.open(capture("custom-accent-hover")).convert("RGB")
    cx,cy,radius=wheel[0]+wheel[2]/2,wheel[1]+wheel[3]/2,wheel[2]*.3
    dark=[(x,y) for x in range(int(cx-radius),int(cx+radius)+1) for y in range(int(cy-radius),int(cy+radius)+1)
          if (x-cx)**2+(y-cy)**2<=radius**2 and max(shot.getpixel((x,y)))<90]
    assert not dark,f"Zone sombre dans la roue au survol : {len(dark)} pixels"
    click("accent-custom");capture("custom-accent");key("Escape")
    ensure("theme-sion-light",lambda:prefs()["theme_id"]=="sion-light","Le thème clair n’est pas mémorisé")
    ensure("theme-sion-dark",lambda:prefs()["theme_id"]=="sion-dark","Le thème sombre n’est pas mémorisé")
    # Canal au démarrage : liste peinte avec le logo de chaque salon. Un
    # textual d'abord : « Rejoindre en vocal » ne doit pas apparaître.
    menu_layout=open_channel_menu()
    capture("channel-menu")
    menu=menu_layout["default-channel-menu"]
    assert "default-channel-option-none" in menu_layout,"Entrée « Aucun » absente de la liste"
    assert "default-channel-search" not in menu_layout,"Recherche affichée pour cinq salons (seuil : plus de quinze)"
    assert "default-channel-option-!preview-1:sion.test-badge" not in menu_layout, \
        "Badge haut-parleur posé sur un salon textuel"
    image=Image.open(destination/"settings-channel-menu.png")
    assert menu[0]>=0 and menu[1]>=0 and menu[0]+menu[2]<=image.width and menu[1]+menu[3]<=image.height, \
        f"Liste des canaux hors de la fenêtre : {menu} dans {image.size}"
    assert menu[3]<=321,f"Liste des canaux non bornée en hauteur : {menu}"
    for room in ("!preview-3:sion.test","!preview-4:sion.test"):
        option_key=channel_option(room)
        assert option_key in menu_layout,f"Salon vocal absent de la liste : {room}"
        painted(destination/"settings-channel-menu.png",menu_layout[option_key+"-icon"],3,
                f"Pastille du salon vocal non peinte : {room}")
        assert option_key+"-badge" in menu_layout,f"Badge haut-parleur absent : {room}"
        painted(destination/"settings-channel-menu.png",menu_layout[option_key+"-badge"],2,
                f"Badge haut-parleur non peint : {room}")
    for room,expected in (("!preview-1:sion.test","textuel"),("!preview-3:sion.test","vocal")):
        for attempt in range(3):
            current=open_channel_menu()
            option=channel_option(room)
            assert option in current,f"Salon absent de la liste : {room}"
            b=current[option]
            point(b[0]+b[2]/2,b[1]+b[3]/2);xdo("click",1);time.sleep(.25)
            try:
                wait(lambda:prefs()["default_channel"]==room,f"Canal {expected} non mémorisé")
                break
            except AssertionError:
                if attempt==2:raise
        assert prefs()["default_channel"]==room,f"Canal {expected} non mémorisé"
        if room=="!preview-1:sion.test":
            wait(lambda:"setting-auto-join-voice" not in read("preview-layout.json"),
                 "« Rejoindre en vocal » visible pour un salon textuel")
        else:
            wait(lambda:"setting-auto-join-voice" in read("preview-layout.json"),
                 "« Rejoindre en vocal » absent pour un salon vocal")
    ensure("setting-auto-join-voice",lambda:prefs()["auto_join_voice"],"Connexion automatique non mémorisée")
    capture("general-bottom")
    after=layout()
    assert contains(after["settings-default-channel"],after["settings-default-channel-icon"]), \
        "Le logo du canal choisi sort du champ"
    painted(destination/"settings-general-bottom.png",after["settings-default-channel-icon"],3,
            "Le logo du canal choisi n'est pas peint dans le champ")
    tab("audio");wait(lambda:read("preview-interactions.json")["audio_settings_active"],"Cycle de vie Audio absent")
    capture("audio-top")
    ensure("audio-test-speaker",lambda:read("preview-settings-action.json")["action"]=="speaker","Test haut-parleur non raccordé")
    b=show("audio-threshold");point(b[0]+b[2]*.65,b[1]+b[3]/2);xdo("click",1)
    wait(lambda:prefs()["mic_threshold"]>.04,"Le seuil micro ne suit pas le curseur")
    choose("settings-audio-quality",3,lambda:prefs()["audio_quality"]=="musicStereo");wait(lambda:prefs()["audio_quality"]=="musicStereo","Qualité audio non mémorisée")
    ensure("setting-join-muted",lambda:prefs()["join_muted"],"Arrivée micro coupé non mémorisée")
    ensure("setting-muted-alert",lambda:not prefs()["muted_speak_alert"],"Alerte micro coupé non mémorisée")
    capture("audio-bottom")
    tab("channel");wait(lambda:not read("preview-interactions.json")["audio_settings_active"],"Audio reste actif après changement d’onglet")
    capture("channel-top")
    choose("settings-transcription-model",1,lambda:prefs()["transcription_preset"]=="whisper-base")
    wait(lambda:prefs()["transcription_preset"]=="whisper-base","Modèle non mémorisé")
    choose("settings-transcription-language",3,lambda:prefs()["transcription_language"]=="en")
    wait(lambda:prefs()["transcription_language"]=="en","Langue parlée non mémorisée")
    button=show("settings-asr-download")
    assert button[2]>=80 and button[3]<=60,f"Bouton Télécharger comprimé : {button}"
    assert contains(button,bounds("settings-asr-download-label")),"Libellé Télécharger hors de son bouton"
    ensure("settings-asr-download",lambda:read("preview-settings-action.json")["action"]=="asr-model","Téléchargement du modèle non raccordé")
    choose("settings-transcription-model",4,lambda:prefs()["transcription_preset"]=="parakeet-v3")
    wait(lambda:prefs()["transcription_preset"]=="parakeet-v3","Parakeet non mémorisé")
    # Revenir à Whisper : le sélecteur de langue reste alors rendu, et l'audit
    # de containment qui visite l'onglet plus tard vérifie un contrôle réel au
    # lieu d'un rectangle laissé par une frame précédente.
    choose("settings-transcription-model",1,lambda:prefs()["transcription_preset"]=="whisper-base")
    wait(lambda:prefs()["transcription_preset"]=="whisper-base","Retour à Whisper non mémorisé")
    # Aperçus de liens : défauts GPUI (serveur puis appareil, chiffrés coupés)
    # puis les trois contrôles.
    assert prefs()["link_previews"] is True,"Aperçus désactivés par défaut"
    assert prefs()["preview_source"]=="server_then_client","Source par défaut inattendue"
    assert prefs()["previews_in_encrypted_rooms"] is False,"Aperçus chiffrés activés par défaut"
    show("settings-link-previews-source");show("setting-link-previews-encrypted")
    choose("settings-link-previews-source",2,lambda:prefs()["preview_source"]=="server")
    wait(lambda:prefs()["preview_source"]=="server","Source « serveur » non mémorisée")
    choose("settings-link-previews-source",3,lambda:prefs()["preview_source"]=="client")
    wait(lambda:prefs()["preview_source"]=="client","Source « appareil » non mémorisée")
    ensure("setting-link-previews-encrypted",lambda:prefs()["previews_in_encrypted_rooms"],"Aperçus chiffrés non activés")
    ensure("setting-link-previews-encrypted",lambda:not prefs()["previews_in_encrypted_rooms"],"Aperçus chiffrés non désactivés")
    ensure("setting-link-previews",lambda:not prefs()["link_previews"],"Aperçus non désactivés")
    ensure("setting-gifs",lambda:prefs()["enable_gifs"],"GIF non activés")
    ensure("notification-mode-all",lambda:prefs()["notification_mode"]=="all","Notifications non mémorisées")
    ensure("cue-preview-join",lambda:read("preview-settings-action.json")=={"action":"cue-preview","key":"join"},"Préécoute mal ciblée")
    ensure_key("cue-source-join",["Down","Down","Return"],
               lambda:"url" in read("preview-interactions.json")["fields"],"Import URL non ouvert")
    key("Escape");wait(lambda:not read("preview-interactions.json")["fields"],"Le formulaire URL ne rend pas les paramètres")
    show("cue-preview-undeafen");capture("channel-bottom")
    tab("shortcuts")
    ensure_key("record-shortcut-mute",["F7"],lambda:prefs()["mute_shortcut"]=="f7","Raccourci non mémorisé")
    capture("shortcuts")
    tab("advanced");capture("advanced-top")
    data=read("preview-interactions.json")["advanced"]["data"]
    assert set(data["tools"])=={"yt-dlp"},"Outil non supprimé des réglages"
    assert data["video_module"]["ok"],"Module vidéo intégré absent"
    assert "advanced-path-ffmpeg" not in read("preview-layout.json"),"Champ ffmpeg encore présent"
    # Module en état de marche : pas de carte (elle n'apparaît qu'en panne).
    assert "advanced-video-module-card" not in read("preview-layout.json"),"Carte du module affichée sans panne"
    card=bounds("advanced-yt-dlp-card")
    assert contains(card,bounds("advanced-ytdlp-state")),"État de yt-dlp hors de sa carte"
    show("advanced-ytdlp-state");capture("advanced-ytdlp")
    ensure("advanced-diagnostic",lambda:read("preview-settings-action.json")["action"]=="settings-diagnostic-export","Diagnostic non raccordé")
    capture("advanced-bottom")
    # « Disposition avancée » : repliée par défaut, tout en bas de l'onglet,
    # puis dépliée — les trois cartes doivent réapparaître dans la colonne.
    show("settings-disposition-advanced")
    collapsed=layout()
    assert "page-disposition" not in collapsed,"La disposition doit être repliée par défaut"
    assert "settings-disposition-card" not in collapsed,"Les cartes de disposition sont déjà dépliées"
    assert collapsed["settings-disposition-advanced"][1] > collapsed["advanced-purge-card"][1], \
        "« Disposition avancée » doit être en bas de l'onglet Avancé"
    capture("advanced-disposition-collapsed")
    ensure("settings-disposition-advanced",lambda:"page-disposition" in read("preview-layout.json"),
           "« Disposition avancée » ne se déplie pas")
    wait(lambda:all(name in read("preview-layout.json") for name in
                    ("settings-disposition-card","settings-modules-card","settings-sizes-card")),
         "Les trois cartes de disposition ne sont pas rendues")
    wait(lambda:"settings-disposition-advanced-hint" in read("preview-layout.json"),
         "La phrase d'aide de « Disposition avancée » est absente")
    expanded=layout()
    assert expanded["advanced-purge-card"][1] < expanded["settings-disposition-advanced"][1], \
        "« Disposition avancée » n'est plus la dernière carte de l'onglet"
    for name in ("settings-disposition-card","settings-modules-card","settings-sizes-card"):
        b=expanded[name]
        assert b[0]>=expanded["settings-panel"][0]-1 and b[0]+b[2]<=expanded["settings-panel"][0]+281, \
            f"{name} déborde la colonne de 280 px"
    capture("advanced-disposition")
    # Preuves visuelles des trois cartes, une par écran à 280 px.
    show("settings-disposition-card");capture("advanced-disposition-menu")
    show("settings-modules-card");capture("advanced-disposition-modules")
    show("settings-sizes-card");capture("advanced-disposition-sizes")
    # Audit générique de largeur : chaque onglet est défilé en entier et chaque
    # contrôle enregistré doit rester dans sa carte et dans le panneau 280 px.
    audit_tabs(feedback.Fixture(window,process,log,destination),destination)
    assert "could not find asset" not in log.read_text(),"Icône absente dans les paramètres"
    print("OK paramètres : thèmes, défaut vocal, audio, notifications, GIF, sons/URL, raccourcis, outils et diagnostic",flush=True)

def exercise_english(window,process,log,destination):
    """Audit des cinq onglets, puis les deux surfaces neuves, en anglais : les
    libellés sont plus longs, c'est le cas limite de la colonne de 280 px."""
    f=feedback.Fixture(window,process,log,destination)
    f.xdo("windowactivate","--sync",window)

    def show(name):
        f.wait(lambda:name in f.load("preview-layout.json"),f"Contrôle absent : {name}")
        for _ in range(200):
            b,p=f.bounds(name),f.bounds("settings-panel")
            if p[1]+115<b[1] and b[1]+b[3]<p[1]+p[3]-12:return b
            f.point(p[0]+p[2]/2,p[1]+p[3]-80)
            f.xdo("click",5 if b[1]>p[1]+115 else 4);time.sleep(.08)
        raise AssertionError(f"Contrôle inaccessible en anglais : {name}")

    def inside(inner,outer):
        return (outer[0]-1<=inner[0] and outer[1]-1<=inner[1]
                and inner[0]+inner[2]<=outer[0]+outer[2]+1
                and inner[1]+inner[3]<=outer[1]+outer[3]+1)

    # Ordre Tauri de Général, libellés anglais.
    f.click("settings-tab-general");time.sleep(.45)
    order_keys=("settings-appearance-card","settings-text-card","settings-background-card","settings-profile-card","settings-locale-card")
    f.wait(lambda:all(name in f.load("preview-layout.json") for name in order_keys),"Sections de Général absentes (EN)")
    general=f.load("preview-layout.json")
    tops=[general[name][1] for name in order_keys]
    assert tops==sorted(tops),f"Ordre des sections de Général EN : {dict(zip(order_keys,tops))}"
    assert "page-disposition" not in general,"Disposition encore rendue dans Général (EN)"
    show("settings-default-channel")
    f.click("settings-default-channel")
    f.wait(lambda:"default-channel-menu" in f.load("preview-layout.json"),"Liste des canaux absente (EN)")
    option="default-channel-option-!preview-3:sion.test"
    f.wait(lambda:option in f.load("preview-layout.json"),"Salon vocal absent de la liste (EN)")
    f.capture("channel-menu-en")
    f.click(option)
    f.wait(lambda:f.load("preferences.json")["default_channel"]=="!preview-3:sion.test",
           "Canal au démarrage non mémorisé (EN)")
    f.wait(lambda:"setting-auto-join-voice" in f.load("preview-layout.json"),
           "« Rejoindre en vocal » absent pour un vocal (EN)")
    f.capture("general-channel-en")

    # « Disposition avancée » repliée en bas d'Avancé, dépliée à la demande.
    f.click("settings-tab-advanced")
    show("settings-disposition-advanced")
    advanced=f.load("preview-layout.json")
    assert "page-disposition" not in advanced,"Disposition dépliée par défaut (EN)"
    assert advanced["settings-disposition-advanced"][1] > advanced["advanced-purge-card"][1], \
        "« Disposition avancée » n'est pas en bas de l'onglet (EN)"
    f.click("settings-disposition-advanced")
    f.wait(lambda:"page-disposition" in f.load("preview-layout.json"),"Section non dépliée (EN)")
    f.wait(lambda:all(name in f.load("preview-layout.json") for name in
                      ("settings-disposition-card","settings-modules-card","settings-sizes-card")),
           "Cartes de disposition absentes (EN)")
    expanded=f.load("preview-layout.json")
    for name in ("settings-disposition-card","settings-modules-card","settings-sizes-card"):
        b=expanded[name]
        assert b[0]>=expanded["settings-panel"][0]-1 and b[0]+b[2]<=expanded["settings-panel"][0]+281, \
            f"{name} déborde la colonne de 280 px (EN)"
    f.capture("disposition-advanced-en")
    show("settings-modules-card")
    f.capture("disposition-advanced-modules-en")

    # Audit des cinq onglets, section dépliée : ses trois cartes doivent tenir
    # dans la colonne de 280 px, libellés anglais plus longs compris.
    audit_tabs(f,destination)

    # Carte yt-dlp : même contenu qu'en français, libellés plus longs.
    f.click("settings-tab-advanced")
    p=f.bounds("settings-panel")
    for _ in range(120):
        try:
            b=f.bounds("advanced-ytdlp-state")
        except (FileNotFoundError,KeyError,json.JSONDecodeError):
            time.sleep(.1);continue
        if p[1]+115<b[1] and b[1]+b[3]<p[1]+p[3]-12:break
        f.point(p[0]+p[2]/2,p[1]+p[3]-80)
        f.xdo("click",5 if b[1]>p[1]+115 else 4);time.sleep(.08)
    else:raise AssertionError("Carte yt-dlp inaccessible en anglais")
    f.capture("advanced-ytdlp-en")
    assert "could not find asset" not in log.read_text(),"Icône absente dans les paramètres EN"
    print("OK paramètres EN : ordre de Général, liste des canaux avec logos, « Disposition avancée » repliée/dépliée",flush=True)

if __name__=="__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination=ROOT/"sion-gpui/artifacts/settings-nov8";destination.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-settings",exercise=exercise)
    english=destination/"en";english.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",english,"parity-settings-en",exercise=exercise_english)
