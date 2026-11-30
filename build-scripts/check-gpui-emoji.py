#!/usr/bin/env python3
"""Exercise native color popovers and their actual field/reaction targets.

Only isolated previews are used. Reactions, GIF sends and local sound tests
write their intent to the preview profile, without Matrix or audio output.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import subprocess
import time
from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui",ROOT/"build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)
CATALOG = json.loads((ROOT/"sion-gpui/assets/emoji.json").read_text())
JOY = next(i for i,e in enumerate(CATALOG) if e["emoji"]=="😂")


def exercise(window,process,log,destination):
    profile = Path(next(line.split(": ",1)[1] for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")
    def read(name): return json.loads((profile/name).read_text())
    def state(): return read("preview-interactions.json")
    def layout(): return read("preview-layout.json")
    def bounds(key): return layout()[key]
    def wait(predicate,message):
        deadline=time.monotonic()+6
        while time.monotonic()<deadline and process.poll() is None:
            try:
                if predicate(): return
            except (FileNotFoundError,KeyError,TypeError,json.JSONDecodeError): pass
            time.sleep(.05)
        raise AssertionError(message)
    def xdo(*args): subprocess.run(["xdotool",*map(str,args)],check=True,capture_output=True,timeout=5)
    def key(keys): xdo("key","--window",window,"--clearmodifiers",keys)
    def point(x,y):
        xdo("mousemove","--window",window,round(x),round(y));time.sleep(.10)
        assert subprocess.check_output(["xdotool","getwindowfocus"],text=True).strip()==window,"Focus perdu pendant le contrôle"
    def click(name):
        b=bounds(name);point(b[0]+b[2]/2,b[1]+b[3]/2)
        with (destination/"pointer-check.jsonl").open("a") as trace:
            trace.write(json.dumps({"key":name,"bounds":b,"pointer":subprocess.check_output(["xdotool","getmouselocation","--shell"],text=True),"window":subprocess.check_output(["xdotool","getwindowgeometry","--shell",window],text=True)})+"\n")
        xdo("click",1);time.sleep(.12)
    def text(value): xdo("type","--window",window,"--clearmodifiers",value)
    def capture(name):
        path=destination/f"emoji-{name}.png"
        time.sleep(.15);subprocess.run(["import","-window",window,str(path)],check=True,timeout=8)
        return path
    def geometry(width,height,border=0):
        wait(lambda:"emoji-popover" in layout(),"Le panneau n’a pas terminé sa première mise en page")
        b=bounds("emoji-popover")
        assert abs(b[2]+2*border-width)<2 and abs(b[3]+2*border-height)<2,("Dimensions du panneau",b)
        image=Image.open(capture(log.stem+"-opened"))
        assert 6<=b[0] and 6<=b[1] and b[0]+b[2]<=image.width-6 and b[1]+b[3]<=image.height-6,"Panneau hors de la fenêtre"
    def pick_joy():
        click("emoji-search");key("ctrl+a");text(":joy:")
        wait(lambda:state()["picker"]["matches"]<10,"Le filtre des shortcodes n’est pas appliqué")
        wait(lambda:f"emoji-item-{JOY}" in layout(),"Emoji cherché absent")
        capture(log.stem+"-joy-search")
        click(f"emoji-item-{JOY}")
        wait(lambda:state()["picker"] is None,"Le choix ne ferme pas le panneau")
    xdo("windowactivate","--sync",window)
    scenario=log.stem
    if scenario=="parity-emoji-composer":
        b=bounds("composer");point(b[0]+65,b[1]+24);xdo("click",1);text("avant apres");key("Home")
        for _ in range(6): key("Right")
        click("emoji-picker")
        wait(lambda:state()["picker"]["target"]=="composer","Le sélecteur de saisie ne s’ouvre pas")
        geometry(352,400)
        wait(lambda:read("preview-emoji-cache.json")["decodes"]>10,"Aucun emoji rendu")
        assert read("preview-emoji-cache.json")["decodes"]<120,"La grille décode aussi les rangées invisibles"
        image=Image.open(capture("color-grid")).convert("RGB")
        b=bounds("emoji-item-0");crop=image.crop(tuple(round(v) for v in (b[0],b[1],b[0]+b[2],b[1]+b[3])))
        colored=sum(r>150 and g>100 and blue<120 for r,g,blue in crop.get_flattened_data())
        assert colored>35,"Le premier emoji n’a pas ses pixels jaunes"
        before=read("preview-emoji-cache.json")["decodes"];time.sleep(.6)
        assert read("preview-emoji-cache.json")["decodes"]==before,"Le cache emoji redécode au repos"
        click("emoji-group-1");wait(lambda:state()["picker"]["matches"]>300,"Une partie de la catégorie reste inaccessible")
        b=bounds("emoji-popover");point(b[0]+80,b[1]+b[3]-35)
        for _ in range(12): xdo("click",5)
        time.sleep(.2);capture("people-scrolled")
        assert read("preview-emoji-cache.json")["bytes"]<=8*1024*1024,"Le cache dépasse sa borne"
        pick_joy()
        wait(lambda:state()["composer"]=="avant 😂apres","L’emoji n’est pas inséré à la position du curseur")
        wait(lambda:"😂" in read("preferences.json")["recent_emojis"],"Les récents ne sont pas enregistrés")
        click("emoji-picker");click("gif-tab")
        assert not read("preferences.json")["enable_gifs"]
        assert state()["picker"]["gifs"]==0,"Les GIF sont chargés sans activation"
        click("gif-enable");wait(lambda:state()["picker"]["gifs"]==6,"Les résultats fictifs ne s’affichent pas")
        wait(lambda:read("preferences.json")["enable_gifs"],"L’activation des GIF n’est pas enregistrée")
        capture("gifs")
        click("gif-result-0")
        wait(lambda:(profile/"preview-gif-send.json").exists(),"Le GIF choisi n’est pas envoyé au parcours prévu")
        assert read("preview-gif-send.json")=={"room":"!preview-0:sion.test","url":"https://fixture.sion.test/gif-0.gif"}
        assert state()["composer"]=="avant 😂apres","Envoyer un GIF a effacé le brouillon"
        print("OK saisie: couleur, grille virtualisée, cache, curseur, récents et GIF explicitement activés",flush=True)
    elif scenario in ("parity-emoji-reaction-authors","parity-emoji-reaction-authors-album"):
        base="preview-4" if scenario=="parity-emoji-reaction-authors" else "album-1"
        event=f"${base}"
        if base=="album-1":
            # Même saut que `check-gpui-albums.py` : garantit que la tuile
            # qui porte les deux pastilles est peinte dans la vue.
            key("F2")
            wait(lambda:"reaction-authors-album-1-🎉" in layout(),"Tuile d’album non peinte")
        trace=profile/"preview-reaction-tooltip.json"
        expected=[("🎉","Camille, @fantome:sion.test"),("🤣","Aperçu, @inconnu:sion.test")]
        wait(lambda:f"reaction-{base}" in layout() and all(f"reaction-authors-{base}-{emoji}" in layout() for emoji,_ in expected),"Pastilles de réaction non peintes")
        for index,(emoji,text_value) in enumerate(expected):
            bounds_key=f"reaction-authors-{base}-{emoji}"
            def settled():
                first=layout().get(bounds_key)
                time.sleep(.12)
                return first is not None and layout().get(bounds_key)==first
            wait(settled,f"Pastille {emoji} non stabilisée")
            b=bounds(bounds_key)
            # Même scène, souris au repos juste sous la rangée : la référence
            # ne contient ni survol de la pastille ni infobulle.
            point(max(20,b[0]-60),b[1]+b[3]+60)
            time.sleep(.3)
            before=capture(f"tooltip-{base}-{index}-baseline")
            if trace.exists(): trace.unlink()
            # Vraie souris au centre de la pastille : l'infobulle n'est
            # construite qu'après le délai de survol de GPUI.
            point(b[0]+b[2]/2,b[1]+b[3]/2)
            want={"key":f"{base}-{emoji}","message":base,"emoji":emoji,"text":text_value}
            wait(lambda:read("preview-reaction-tooltip.json")==want,f"Pas d’infobulle exacte pour {emoji}")
            data=read("preview-reaction-tooltip.json")
            assert data==want,("Texte d’infobulle inattendu",emoji,data)
            # Preuve pixel : le constructeur peut écrire sa sonde une frame
            # avant que la bulle soit peinte. On compare la même scène avec et
            # sans bulle jusqu'à voir une différence large et proche de la
            # pastille ; une capture trop précoce ne prouverait rien.
            after=None
            diff=None
            for _ in range(8):
                time.sleep(.25)
                after=capture(f"tooltip-{base}-{index}")
                scene=ImageChops.difference(
                    Image.open(before).convert("RGB"),Image.open(after).convert("RGB")
                )
                # Restreint la comparaison à la zone de la pastille : le survol
                # d'une tuile d'album révèle aussi ses actions en haut à droite,
                # qui ne sont pas l'infobulle.
                left=max(0,int(b[0]-120)); top=max(0,int(b[1]-20))
                local=scene.crop((
                    left,top,
                    min(scene.width,int(b[0]+b[2]+260)),
                    min(scene.height,int(b[1]+b[3]+100)),
                ))
                box=local.getbbox()
                diff=None if box is None else (box[0]+left,box[1]+top,box[2]+left,box[3]+top)
                if diff and diff[2]-diff[0]>=80 and diff[3]-diff[1]>=18:
                    break
            assert diff is not None,("Infobulle non peinte dans la capture",base,emoji)
            assert diff[2]-diff[0]>=80 and diff[3]-diff[1]>=18,("Infobulle trop petite ou absente",base,emoji,diff)
            assert diff[0]<=b[0]+b[2]+8 and diff[1]>=b[1]-6,("Infobulle loin de la pastille",base,emoji,diff,b)
            # Le clic reste celui de la pastille : même événement, même emoji.
            xdo("click",1);time.sleep(.12)
            wait(lambda:(profile/"preview-reaction.json").exists(),f"Clic non dispatché pour {emoji}")
            assert read("preview-reaction.json")=={"room":"!preview-0:sion.test","event":event,"emoji":emoji},("Dispatch inattendu",emoji,read("preview-reaction.json"))
            (profile/"preview-reaction.json").unlink()
        if trace.exists(): trace.unlink()
        print(f"OK {scenario}: deux infobulles exactes au survol réel, clic inchangé",flush=True)
    elif scenario=="parity-emoji-reaction":
        trigger="emoji-reaction-$preview-4"
        click(trigger);wait(lambda:state()["picker"]["target"]=="reaction","La réaction n’ouvre pas son sélecteur")
        geometry(320,360)
        assert state()["picker"]["reaction"]=={"room":"!preview-0:sion.test","event":"$preview-4"}
        # Right-clicking the popover must never target a hidden chat message.
        b=bounds("emoji-popover");point(b[0]+b[2]/2,b[1]+15);xdo("click",3);time.sleep(.1)
        assert not (profile/"preview-chat-menu-opened").exists(),"Le clic traverse le panneau"
        pick_joy();wait(lambda:(profile/"preview-reaction.json").exists(),"La réaction est perdue")
        assert read("preview-reaction.json")=={"room":"!preview-0:sion.test","event":"$preview-4","emoji":"😂"}
        click("emoji-picker");key("Escape");wait(lambda:state()["picker"] is None,"Échap laisse le panneau ouvert")
        print("OK réaction: ancrage, clic sans traversée, bon message et bon salon, fermeture",flush=True)
    elif scenario=="parity-emoji-edges":
        xdo("windowsize","--sync",window,700,460);time.sleep(.3)
        click("emoji-picker");wait(lambda:state()["picker"] is not None,"Panneau absent dans la petite fenêtre")
        wait(lambda:"emoji-popover" in layout(),"Petite fenêtre : mise en page absente")
        b=bounds("emoji-popover");image=Image.open(capture("small-window"))
        assert 6<=b[0] and 6<=b[1] and b[0]+b[2]<=image.width-6 and b[1]+b[3]<=image.height-6,"Panneau coupé dans la petite fenêtre"
        point(20,20);xdo("click",1);wait(lambda:state()["picker"] is None,"Le clic extérieur ne ferme pas le panneau")
        print("OK petite fenêtre: bornes et clic extérieur",flush=True)
    else:
        assert scenario in ("parity-edit-sound","parity-edit-meme")
        initial=state()["fields"]
        click("board-edit-emoji");wait(lambda:state()["picker"]["target"]=="board","Le champ Emoji n’ouvre pas son sélecteur")
        geometry(320,300,1);pick_joy()
        assert state()["fields"]["emoji"]=="😂"
        assert state()["fields"]["name"]==initial["name"]
        assert state()["fields"]["category"]==initial["category"]
        click("board-edit-emoji");key("Escape")
        wait(lambda:state()["picker"] is None,"Échap n’a pas fermé le sélecteur enfant")
        assert state()["fields"]["name"]==initial["name"],"Le formulaire parent a été fermé"
        click("board-emoji-clear");wait(lambda:state()["fields"]["emoji"]=="","L’emoji ne s’efface pas")
        click("board-category-options");key("Down");key("Return")
        wait(lambda:state()["fields"]["category"]!=initial["category"],"Choisir une catégorie existante ne modifie pas le champ")
        if scenario.endswith("sound"):
            click("board-test-sound");wait(lambda:(profile/"preview-board-test.json").exists(),"Tester n’atteint pas la préécoute locale")
            test=read("preview-board-test.json")
            assert test["local"] is True and abs(test["gain"]-.35)<.001,"Tester perd le volume ou diffuse le son"
            assert abs(float(state()["fields"]["gain"])-.35)<.001
        capture(scenario+"-edited")
        click("save-board-edit");wait(lambda:(profile/"preview-submission.json").exists(),"Les champs modifiés ne sont pas sauvegardés")
        assert read("preview-submission.json")["emoji"]==""
        print(f"OK {scenario}: choix/effacement emoji, parent conservé, catégories et préécoute locale",flush=True)


if __name__=="__main__":
    cases=["parity-emoji-composer","parity-emoji-reaction","parity-emoji-reaction-authors","parity-emoji-reaction-authors-album","parity-emoji-edges","parity-edit-sound","parity-edit-meme"]
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument("scenarios",nargs="*",choices=cases,default=cases);args=parser.parse_args()
    destination=ROOT/"sion-gpui/artifacts/emoji";destination.mkdir(parents=True,exist_ok=True)
    for scenario in args.scenarios:
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,scenario,exercise=exercise)
