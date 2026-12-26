#!/usr/bin/env python3
"""Check the settings window (14 sections) through actual gestures in an isolated profile.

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

# Cards of each section and the controls they carry: the control must stay in
# the rectangle of its card AND in the content column of the window. A trailing
# "*" means a prefix (themes, accent swatches, modules).
CARD_CONTROLS={
    "appearance":{
        "settings-theme-grid":["theme-sion-*","theme-custom-*"],
        "settings-accent-row":["accent-*"],
        "settings-text-card":["font-minus","font-plus"],
        "settings-background-tiles":["bg-tile-*"],
        "settings-background-card":["settings-background-row-*","settings-background-grid-*","bg-mode-*","bg-opacity-*","bg-pick-*","bg-remove-*","bg-chat-*"],
        "settings-appearance-card":["theme-import","theme-import-label","theme-export","theme-export-label"],
    },
    "language":{
        "settings-locale-card":["settings-language-*","language-selector","settings-default-channel","settings-default-channel-label","settings-default-channel-icon","setting-auto-join-voice"],
    },
    "audio":{
        "settings-audio-devices-card":["settings-audio-input","settings-audio-input-label","settings-audio-output","settings-audio-output-label","audio-test-speaker","audio-test-speaker-label"],
        "settings-audio-threshold-card":["audio-threshold"],
        "settings-audio-processing-card":["setting-noise","audio-noise-mix","setting-echo","setting-gain","settings-audio-quality","settings-audio-quality-label"],
        "settings-audio-voice-card":["setting-muted-alert","setting-join-muted"],
    },
    "notifications":{
        "settings-notification-card":["notification-mode-*"],
        "settings-voice-card":["setting-voice-cues","setting-quiet-cues","cue-preview-join","cue-preview-leave","cue-preview-timeout","cue-source-join","cue-source-leave","cue-source-timeout"],
        "settings-cues-card-settings.eventSoundsSection":["cue-preview-poke","cue-preview-kick","cue-preview-memberKicked","cue-source-poke","cue-source-kick","cue-source-memberKicked"],
        "settings-cues-card-settings.actionSoundsSection":["cue-preview-mute","cue-preview-unmute","cue-preview-deafen","cue-preview-undeafen","cue-source-mute","cue-source-unmute","cue-source-deafen","cue-source-undeafen"],
    },
    "links":{
        "settings-link-previews-card":["setting-link-previews","settings-link-previews-source","settings-link-previews-source-label","setting-link-previews-encrypted","setting-gifs"],
    },
    "share":{
        "share-settings-card":["setting-share-auto-quality","settings-share-codec","settings-share-codec-label","share-resolution-*","share-framerate-*"],
        "share-during-card":["setting-share-audio","setting-share-cursor-overlay"],
        "share-dock-card":["share-dock-inline","share-dock-floating","share-height-minus","share-height-plus"],
    },
    "transcription":{
        "settings-transcription-card":["transcription-model-*","settings-asr-download","settings-asr-download-label"],
        "settings-transcription-language-card":["settings-transcription-language","settings-transcription-language-label"],
        "settings-summary-card":["settings-summary-engine","settings-summary-engine-label","settings-summary-download","settings-summary-download-label"],
    },
    "shortcuts":{
        "settings-shortcuts-card":["record-shortcut-mute","record-shortcut-deafen","setting-global-shortcuts"],
        "settings-push-card":["setting-push-to-talk","record-shortcut-push"],
    },
    "updates":{
        "advanced-update-card":["update-check"],
        "settings-update-beta-card":["update-beta"],
    },
    "tools":{
        "advanced-models-card":["advanced-models","advanced-models-label"],
        "advanced-tts-card":["advanced-tts-pick","advanced-tts-pick-label","advanced-tts-engine","advanced-tts-engine-label"],
        # Custom path folded by default: state, check and folding.
        "advanced-yt-dlp-card":["advanced-ytdlp-state","advanced-ytdlp-versions","advanced-ytdlp-versions-label","advanced-ytdlp-custom"],
    },
    "diagnostic":{
        "advanced-diagnostic-card":["advanced-diagnostic-mode","advanced-diagnostic-reports","advanced-diagnostic","advanced-diagnostic-label","advanced-diagnostic-folder","advanced-diagnostic-folder-label"],
    },
    "storage":{
        "settings-profile-card":["export-preferences","export-preferences-label","import-preferences","import-preferences-label"],
        "advanced-purge-card":["advanced-purge","advanced-purge-label"],
    },
    "layout":{
        "settings-disposition-card":["settings-disposition-sidebar-mode-*","settings-disposition-sidebar-side-*","settings-disposition-navigation","settings-disposition-navigation-label"],
        "settings-modules-card":["module-*"],
        "settings-sizes-card":["size-*","sidebar-width","sidebar-width-minus","sidebar-width-plus","sidebar-width-reset"],
        "settings-layout-reset-card":["layout-reset","layout-reset-label"],
    },
}
# Presence required while scrolling: these controls have already leaked (codec
# select and segments of the share) or serve as witnesses for each section.
REQUIRED={
    "appearance":["theme-sion-dark","font-minus","bg-tile-pins","theme-export"],
    "language":["settings-language-fr","settings-default-channel"],
    "audio":["settings-audio-input","settings-audio-output","settings-audio-quality"],
    "notifications":["notification-mode-all","setting-voice-cues","cue-preview-undeafen"],
    "links":["setting-link-previews","setting-gifs"],
    "share":["settings-share-codec","settings-share-codec-label","share-dock-inline","share-dock-floating"],
    "transcription":["transcription-model-whisper-base","settings-asr-download"],
    "shortcuts":["record-shortcut-mute","setting-global-shortcuts","setting-push-to-talk"],
    "updates":["update-beta"],
    "tools":["advanced-ytdlp-state","advanced-models"],
    "diagnostic":["advanced-diagnostic"],
    "storage":["export-preferences","advanced-purge"],
    "layout":["settings-disposition-sidebar-mode-full","module-members","size-right","layout-reset"],
}
SECTIONS=("appearance","layout","language","audio","camera","share","shortcuts",
          "notifications","links","transcription","updates","tools","diagnostic","storage")

def contains(outer,inner):
    return (outer[0]-1<=inner[0] and outer[1]-1<=inner[1]
            and inner[0]+inner[2]<=outer[0]+outer[2]+1
            and inner[1]+inner[3]<=outer[1]+outer[3]+1)

def stable_layout(f,tries=40):
    """Stable image of the trace: record_bounds rewrites the file while painting, a
    lone reading may fall between two keys.
    """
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

def audit_section(f,section):
    """Scrolls the section from top to bottom and checks each recorded control.

    Every rectangle of a control must stay in that of its card and in the
    content column of the window. The keys of another section linger in the
    trace (record_bounds does not purge them): the table above only names those
    of the current section.
    """
    f.click("settings-nav-"+section)
    time.sleep(.35)
    area=f.bounds("settings-scroll-area")
    f.point(area[0]+area[2]/2,area[1]+area[3]/2)
    f.xdo("click","--repeat",40,"--delay",8,4)
    # The trace may keep the rectangles of the previous visit until the new
    # image is painted: let the software rendering finish.
    time.sleep(.8)
    seen=set(); captured=set(); previous=None
    for _ in range(24):
        data=stable_layout(f)
        window=data.get("settings-panel")
        area=data.get("settings-scroll-area")
        content=data.get("settings-content")
        assert window and area and content,"Fenêtre Paramètres absente"
        column=(content[0],content[0]+content[2])
        viewport=(area[1],area[1]+area[3])
        for card_key,specs in CARD_CONTROLS[section].items():
            card=data.get(card_key)
            if card is None:
                continue
            for name,b in data.items():
                if not any(name==s or (s.endswith("*") and name.startswith(s[:-1])) for s in specs):
                    continue
                if name==card_key:
                    continue
                # Card and control entirely visible: a card outside the viewport
                # is no longer repainted and keeps its rectangle from another
                # scroll position, while its visible child is up to date.
                visible=(b[1]>=viewport[0]-1 and b[1]+b[3]<=viewport[1]+1
                         and card[1]>=viewport[0]-1 and card[1]+card[3]<=viewport[1]+1)
                if not visible:
                    continue
                seen.add(name)
                if not contains(card,b):
                    # preview-layout.json is rewritten at each record_bounds: a
                    # reading may mix two images. Try again on a settled image; a
                    # real overflow persists, a mix does not.
                    for _ in range(3):
                        time.sleep(.45)
                        retry=stable_layout(f)
                        b=retry.get(name,b); card=retry.get(card_key,card)
                        if contains(card,b):break
                assert contains(card,b),f"{section}: {name} {b} hors de {card_key} {card}"
                assert b[0]>=column[0]-1 and b[0]+b[2]<=column[1]+1,\
                    f"{section}: {name} {b} hors de la colonne de contenu {column}"
        # Captures of the share cards, entirely visible.
        for key,shot in (("share-settings-card","audit-share"),("share-dock-card","audit-share-dock")):
            if section=="share" and shot not in captured and key in data:
                b=data[key]
                if viewport[0]<b[1] and b[1]+b[3]<viewport[1]:
                    f.capture(shot);captured.add(shot)
        offset=data.get("scroll-offset-settings-"+section,[0,0,0,0])[3]
        if previous is not None and offset==previous:
            break
        previous=offset
        f.point(area[0]+area[2]/2,area[1]+area[3]-40)
        f.xdo("click","--repeat",6,"--delay",8,5);time.sleep(.35)
    missing=[name for name in REQUIRED[section] if name not in seen]
    assert not missing,f"{section}: contrôles absents pendant le défilement : {missing}"

def audit_sections(f,destination):
    for section in CARD_CONTROLS:
        audit_section(f,section)
    print("OK audit : tous les contrôles des rubriques tiennent dans leur carte",flush=True)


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
                b=bounds(name);p=bounds("settings-scroll-area")
            except (FileNotFoundError,KeyError,json.JSONDecodeError):
                time.sleep(.05);continue
            if b[1]>p[1]+4 and b[1]+b[3]<p[1]+p[3]-4:
                # The trace is published at paint: after the last wheel notch,
                # one more image is needed for the rectangle to settle. Without
                # this delay, the click landed 63 px too low and the menu never
                # opened.
                time.sleep(.25)
                try:
                    if bounds(name)==b:return b
                except (FileNotFoundError,KeyError,json.JSONDecodeError):pass
                continue
            point(p[0]+p[2]/2,p[1]+p[3]-40)
            xdo("click",5 if b[1]>p[1]+4 else 4);time.sleep(.08)
        raise AssertionError(f"Contrôle hors du défilement : {name} {bounds(name)}")
    def click(name,scroll=True):
        b=show(name) if scroll else bounds(name)
        point(b[0]+b[2]/2,b[1]+b[3]/2);xdo("click",1);time.sleep(.15)
    def choose(name,steps,expected=None):
        # The synthetic click sometimes misses under Lavapipe (opening image not
        # painted yet when the arrows are sent): three whole attempts, then a
        # named failure. The choice itself is still checked by the remembered
        # state.
        for attempt in range(3):
            click(name)
            time.sleep(.6)
            # The menu of GPUI Kit may open under the pointer (kept inside the
            # window): its hover would move the keyboard selection.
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
    def ensure(name,predicate,message,attempts=3,scroll=True):
        """Clicks until the expected state is remembered (3 attempts at most).

        Under Lavapipe, a synthetic click may leave during a slow image and
        touch nothing; the final failure stays named.
        """
        for _ in range(attempts):
            click(name,scroll)
            deadline=time.monotonic()+2.5
            while time.monotonic()<deadline:
                try:
                    if predicate():time.sleep(.12);return
                except (FileNotFoundError,KeyError,json.JSONDecodeError):pass
                time.sleep(.05)
        raise AssertionError(message)
    def top():
        p=bounds("settings-scroll-area");point(p[0]+p[2]/2,p[1]+p[3]/2)
        xdo("click","--repeat",30,"--delay",8,4);time.sleep(.2)
    def ensure_key(name,keys,predicate,message):
        for _ in range(3):
            click(name)
            time.sleep(.5)
            # Same precaution as `choose` for the menus (no effect on the
            # capture of a shortcut, which keeps the keyboard focus).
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
    def section(name):
        """Opens a section from the navigation, then goes back to the top."""
        for _ in range(3):
            click("settings-nav-"+name,False)
            try:
                wait(lambda:read("preview-interactions.json")["settings"]["section"]==name,"")
                break
            except AssertionError:
                pass
        else:
            raise AssertionError(f"Rubrique non ouverte : {name}")
        time.sleep(.3);top()
    def contains(outer,inner):
        return (outer[0]-1<=inner[0] and outer[1]-1<=inner[1]
                and inner[0]+inner[2]<=outer[0]+outer[2]+1
                and inner[1]+inner[3]<=outer[1]+outer[3]+1)
    def layout():
        """Stable image of the rectangles: record_bounds rewrites the file while
        painting, a lone reading may mix two images.
        """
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
    wait(lambda:read("preview-interactions.json")["settings"]["section"]=="appearance",
         "La fenêtre Paramètres ne s'ouvre pas sur Apparence")
    initial=layout()
    panel=initial["settings-panel"]
    assert 840<=panel[2]<=882,f"Fenêtre Paramètres mal dimensionnée : {panel}"
    assert read("preview-interactions.json")["blocking_overlay"],"La fenêtre Paramètres doit être modale"
    for name in SECTIONS:
        item=initial["settings-nav-"+name]
        assert contains(panel,item),f"Rubrique hors de la fenêtre : {name}"
        assert contains(item,initial["settings-nav-label-"+name]),f"Libellé hors de sa rubrique : {name}"
    tops=[initial["settings-nav-"+name][1] for name in SECTIONS]
    assert tops==sorted(tops),"Ordre de la navigation inattendu"
    content=initial["settings-content"]
    assert initial["settings-nav-appearance"][0]+initial["settings-nav-appearance"][2]<content[0], \
        "Le contenu chevauche la navigation"
    tiles=initial["settings-background-tiles"]
    for scope in ("chat","channels","members","soundboard","memeboard","transcription","pins"):
        assert contains(tiles,initial["bg-tile-"+scope]),f"Vignette hors de sa grille : {scope}"
    assert contains(initial["settings-background-card"],initial["settings-background-row-chat"]), \
        "Détail du fond Conversation hors de son groupe"
    capture("appearance-top")
    # Appearance: theme, accent and text side by side, backgrounds, custom
    # themes; the language and the backup have their own section.
    sections=("settings-theme-grid","settings-text-card","settings-background-card","settings-appearance-card")
    tops=[initial[key][1] for key in sections if key in initial]
    assert len(tops)>=3 and tops==sorted(tops),f"Ordre des blocs d'Apparence : {dict(zip(sections,tops))}"
    accent,text=initial["settings-accent-row"],initial["settings-text-card"]
    assert accent[0]+accent[2]<=text[0] and abs(accent[1]-text[1])<30, \
        f"Accent et texte doivent être côte à côte : {accent} {text}"
    # A background thumbnail chooses the detailed panel below.
    ensure("bg-tile-members",lambda:"settings-background-row-members" in read("preview-layout.json"),
           "La vignette Membres n'affiche pas son détail")
    capture("appearance-background-members")
    ensure("bg-tile-chat",lambda:bounds("settings-background-row-chat")[1]>0,"Retour à la vignette Conversation")
    for name in ("settings-locale-card","settings-profile-card","page-disposition","settings-disposition-card"):
        assert name not in initial,f"{name} ne doit plus être rendu dans Apparence"
    # Hovering the custom colour: the wheel stays whole. The button of the
    # selector, smaller and set at the top left, painted a dark square on it on
    # hover as long as the wheel was underneath.
    wheel=show("accent-custom");point(wheel[0]+wheel[2]*.35,wheel[1]+wheel[3]*.35);time.sleep(.4)
    shot=Image.open(capture("custom-accent-hover")).convert("RGB")
    cx,cy,radius=wheel[0]+wheel[2]/2,wheel[1]+wheel[3]/2,wheel[2]*.3
    dark=[(x,y) for x in range(int(cx-radius),int(cx+radius)+1) for y in range(int(cy-radius),int(cy+radius)+1)
          if (x-cx)**2+(y-cy)**2<=radius**2 and max(shot.getpixel((x,y)))<90]
    assert not dark,f"Zone sombre dans la roue au survol : {len(dark)} pixels"
    click("accent-custom");capture("custom-accent");key("Escape")
    ensure("theme-sion-light",lambda:prefs()["theme_id"]=="sion-light","Le thème clair n’est pas mémorisé")
    capture("appearance-light")
    ensure("theme-sion-dark",lambda:prefs()["theme_id"]=="sion-dark","Le thème sombre n’est pas mémorisé")

    # Search: ignores accents, the navigation only keeps what matches. The
    # rectangles of a hidden section stay in the trace, hence the check by position
    # (the section found moves up under the search).
    search=initial["settings-search"]
    point(search[0]+search[2]/2,search[1]+search[3]/2);xdo("click",1);time.sleep(.2)
    xdo("type","--window",window,"--delay",30,"camera")
    wait(lambda:bounds("settings-nav-camera")[1]<bounds("settings-search")[1]+80,
         "La recherche « camera » ne trouve pas Caméra")
    capture("search-camera")
    key("ctrl+a");key("BackSpace")
    xdo("type","--window",window,"--delay",30,"gif")
    wait(lambda:bounds("settings-nav-links")[1]<bounds("settings-search")[1]+80,
         "La recherche « gif » ne trouve pas Liens et GIF")
    key("ctrl+a");key("BackSpace")
    wait(lambda:abs(bounds("settings-nav-links")[1]-initial["settings-nav-links"][1])<1,
         "La navigation ne revient pas après la recherche")

    # Language and startup: Language → Channel at startup → Join by voice.
    section("language")
    current=layout()
    locale=current["settings-locale-card"]
    assert contains(locale,current["language-selector"]),"Langue hors de sa carte"
    assert contains(locale,current["settings-default-channel"]),"Canal au démarrage hors de sa carte"
    assert current["language-selector"][1] < current["settings-default-channel"][1], \
        "Canal au démarrage doit suivre Langue"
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
    capture("language")
    after=layout()
    assert contains(after["settings-default-channel"],after["settings-default-channel-icon"]), \
        "Le logo du canal choisi sort du champ"
    painted(destination/"settings-language.png",after["settings-default-channel-icon"],3,
            "Le logo du canal choisi n'est pas peint dans le champ")

    # Audio: life cycle of the devices, then remembered settings.
    section("audio");wait(lambda:read("preview-interactions.json")["audio_settings_active"],"Cycle de vie Audio absent")
    capture("audio-top")
    assert "audio-camera" not in read("preview-layout.json"),"Le lien vers Caméra fait doublon avec sa rubrique"
    ensure("audio-test-speaker",lambda:read("preview-settings-action.json")["action"]=="speaker","Test haut-parleur non raccordé")
    b=show("audio-threshold");point(b[0]+b[2]*.65,b[1]+b[3]/2);xdo("click",1)
    wait(lambda:prefs()["mic_threshold"]>.04,"Le seuil micro ne suit pas le curseur")
    choose("settings-audio-quality",3,lambda:prefs()["audio_quality"]=="musicStereo");wait(lambda:prefs()["audio_quality"]=="musicStereo","Qualité audio non mémorisée")
    ensure("setting-join-muted",lambda:prefs()["join_muted"],"Arrivée micro coupé non mémorisée")
    ensure("setting-muted-alert",lambda:not prefs()["muted_speak_alert"],"Alerte micro coupé non mémorisée")
    capture("audio-bottom")

    # Camera: same life cycle as audio (listing of the devices).
    section("camera")
    wait(lambda:read("preview-interactions.json")["settings"]["page"]=="Camera","Caméra ne charge pas sa page")
    capture("camera")

    # Transcription and AI.
    section("transcription");wait(lambda:not read("preview-interactions.json")["audio_settings_active"],"Audio reste actif après changement de rubrique")
    capture("transcription")
    ensure("transcription-model-whisper-base",lambda:prefs()["transcription_preset"]=="whisper-base","Modèle non mémorisé")
    choose("settings-transcription-language",3,lambda:prefs()["transcription_language"]=="en")
    wait(lambda:prefs()["transcription_language"]=="en","Langue parlée non mémorisée")
    button=show("settings-asr-download")
    assert button[2]>=80 and button[3]<=60,f"Bouton Télécharger comprimé : {button}"
    assert contains(button,bounds("settings-asr-download-label")),"Libellé Télécharger hors de son bouton"
    ensure("settings-asr-download",lambda:read("preview-settings-action.json")["action"]=="asr-model","Téléchargement du modèle non raccordé")
    ensure("transcription-model-parakeet-v3",lambda:prefs()["transcription_preset"]=="parakeet-v3","Parakeet non mémorisé")
    # Back to Whisper: the language selector is then rendered, and the
    # containment audit that visits the section later checks a real control
    # instead of a rectangle left by a previous frame.
    ensure("transcription-model-whisper-base",lambda:prefs()["transcription_preset"]=="whisper-base","Retour à Whisper non mémorisé")

    # Links and GIFs: GPUI defaults (server then device, encrypted rooms off),
    # then the three controls.
    section("links")
    assert prefs()["link_previews"] is True,"Aperçus désactivés par défaut"
    assert prefs()["preview_source"]=="server_then_client","Source par défaut inattendue"
    assert prefs()["previews_in_encrypted_rooms"] is False,"Aperçus chiffrés activés par défaut"
    show("settings-link-previews-source");show("setting-link-previews-encrypted")
    capture("links")
    choose("settings-link-previews-source",2,lambda:prefs()["preview_source"]=="server")
    wait(lambda:prefs()["preview_source"]=="server","Source « serveur » non mémorisée")
    choose("settings-link-previews-source",3,lambda:prefs()["preview_source"]=="client")
    wait(lambda:prefs()["preview_source"]=="client","Source « appareil » non mémorisée")
    ensure("setting-link-previews-encrypted",lambda:prefs()["previews_in_encrypted_rooms"],"Aperçus chiffrés non activés")
    ensure("setting-link-previews-encrypted",lambda:not prefs()["previews_in_encrypted_rooms"],"Aperçus chiffrés non désactivés")
    ensure("setting-link-previews",lambda:not prefs()["link_previews"],"Aperçus non désactivés")
    ensure("setting-gifs",lambda:prefs()["enable_gifs"],"GIF non activés")

    # Notifications and sounds.
    section("notifications");capture("notifications-top")
    ensure("notification-mode-all",lambda:prefs()["notification_mode"]=="all","Notifications non mémorisées")
    ensure("cue-preview-join",lambda:read("preview-settings-action.json")=={"action":"cue-preview","key":"join"},"Préécoute mal ciblée")
    ensure_key("cue-source-join",["Down","Down","Return"],
               lambda:"url" in read("preview-interactions.json")["fields"],"Import URL non ouvert")
    key("Escape");wait(lambda:not read("preview-interactions.json")["fields"],"Le formulaire URL ne rend pas les paramètres")
    wait(lambda:read("preview-interactions.json")["settings"]["section"]=="notifications",
         "Après le formulaire URL, la fenêtre ne revient pas sur Notifications")
    show("cue-preview-undeafen");capture("notifications-bottom")

    # Screen share.
    section("share");capture("share")

    # Raccourcis.
    section("shortcuts")
    ensure_key("record-shortcut-mute",["F7"],lambda:prefs()["mute_shortcut"]=="f7","Raccourci non mémorisé")
    capture("shortcuts")

    # Updates, tools, diagnostics, backup: the former Advanced page, split; its
    # data are loaded only once.
    section("updates");capture("updates")
    section("tools");capture("tools")
    data=read("preview-interactions.json")["advanced"]["data"]
    assert set(data["tools"])=={"yt-dlp"},"Outil non supprimé des réglages"
    assert data["video_module"]["ok"],"Module vidéo intégré absent"
    assert "advanced-path-ffmpeg" not in read("preview-layout.json"),"Champ ffmpeg encore présent"
    # Working module: no card (it only appears on a failure).
    assert "advanced-video-module-card" not in read("preview-layout.json"),"Carte du module affichée sans panne"
    card=bounds("advanced-yt-dlp-card")
    assert contains(card,bounds("advanced-ytdlp-state")),"État de yt-dlp hors de sa carte"
    # Manage the models: the Models page opens in the window, with a way back.
    ensure("advanced-models",lambda:read("preview-interactions.json")["settings"]["page"]=="Models",
           "« Gérer les modèles » n'ouvre pas la page Modèles")
    wait(lambda:read("preview-interactions.json")["settings"]["section"]=="tools",
         "La page Modèles doit rester sous « Modèles et outils »")
    capture("models")
    ensure("settings-back",lambda:read("preview-interactions.json")["settings"]["page"]=="About",
           "Le retour ne ramène pas à Modèles et outils",scroll=False)
    section("diagnostic")
    ensure("advanced-diagnostic",lambda:read("preview-settings-action.json")["action"]=="settings-diagnostic-export","Diagnostic non raccordé")
    capture("diagnostic")
    section("storage")
    current=layout()
    assert current["settings-profile-card"][1] < current["advanced-purge-card"][1], \
        "La sauvegarde du profil doit précéder la purge du cache"
    capture("storage")

    # Layout: the three cards are rendered at once, without a folded section.
    section("layout")
    wait(lambda:all(name in read("preview-layout.json") for name in
                    ("settings-disposition-card","settings-modules-card","settings-sizes-card","settings-disposition-advanced-hint")),
         "Les cartes de disposition ne sont pas rendues")
    assert "settings-disposition-advanced" not in read("preview-layout.json"),"Le dépliant « Disposition avancée » est encore rendu"
    capture("layout")
    show("settings-modules-card");capture("layout-modules")
    show("settings-sizes-card");capture("layout-sizes")

    # Generic width audit: each section is scrolled whole and each recorded
    # control must stay in its card and in the column.
    audit_sections(feedback.Fixture(window,process,log,destination),destination)

    # Close with the background, then open again with the gear: Appearance.
    xdo("mousemove","--window",window,40,450);time.sleep(.15);xdo("click",1)
    wait(lambda:read("preview-interactions.json")["settings"] is None,"Un clic hors de la fenêtre ne la ferme pas")
    wait(lambda:not read("preview-interactions.json")["blocking_overlay"],"Le chat reste bloqué après fermeture")
    capture("closed")
    b=bounds("profile-settings");point(b[0]+b[2]/2,b[1]+b[3]/2);xdo("click",1)
    wait(lambda:read("preview-interactions.json")["settings"] is not None,"La roue dentée ne rouvre pas les Paramètres")
    key("Escape")
    wait(lambda:read("preview-interactions.json")["settings"] is None,"Échap ne ferme pas les Paramètres")
    assert "could not find asset" not in log.read_text(),"Icône absente dans les paramètres"
    print("OK paramètres : fenêtre, recherche, thèmes, langue et canal, audio, caméra, transcription, liens, sons, raccourcis, outils, diagnostic, sauvegarde, disposition",flush=True)

def exercise_english(window,process,log,destination):
    """Audit of the sections in English: longer labels, limit case of the
    navigation (228 px) and of the content column.
    """
    f=feedback.Fixture(window,process,log,destination)
    f.xdo("windowactivate","--sync",window)
    f.wait(lambda:"settings-panel" in f.load("preview-layout.json"),"Fenêtre Paramètres absente (EN)")
    time.sleep(.5)
    initial=f.load("preview-layout.json")
    for name in SECTIONS:
        assert contains(initial["settings-nav-"+name],initial["settings-nav-label-"+name]), \
            f"Libellé anglais hors de sa rubrique : {name}"
    f.capture("appearance-en")

    def show(name):
        f.wait(lambda:name in f.load("preview-layout.json"),f"Contrôle absent : {name}")
        for _ in range(200):
            b,p=f.bounds(name),f.bounds("settings-scroll-area")
            if p[1]+4<b[1] and b[1]+b[3]<p[1]+p[3]-4:return b
            f.point(p[0]+p[2]/2,p[1]+p[3]-40)
            f.xdo("click",5 if b[1]>p[1]+4 else 4);time.sleep(.08)
        raise AssertionError(f"Contrôle inaccessible en anglais : {name}")

    f.click("settings-nav-language");time.sleep(.45)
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
    f.capture("language-en")

    f.click("settings-nav-layout")
    f.wait(lambda:all(name in f.load("preview-layout.json") for name in
                      ("settings-disposition-card","settings-modules-card","settings-sizes-card")),
           "Cartes de disposition absentes (EN)")
    f.capture("layout-en")
    show("settings-modules-card")
    f.capture("layout-modules-en")

    audit_sections(f,destination)

    f.click("settings-nav-tools");time.sleep(.45)
    show("advanced-ytdlp-state")
    f.capture("tools-en")
    assert "could not find asset" not in log.read_text(),"Icône absente dans les paramètres EN"
    print("OK paramètres EN : navigation, liste des canaux avec logos, disposition et audit des rubriques",flush=True)

if __name__=="__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination=ROOT/"sion-gpui/artifacts/settings-nov8";destination.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-settings",exercise=exercise)
    english=destination/"en";english.mkdir(parents=True,exist_ok=True)
    ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",english,"parity-settings-en",exercise=exercise_english)
