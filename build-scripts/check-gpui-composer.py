#!/usr/bin/env python3
"""Check real composer gestures with fake uploads on a private X11 display."""
import argparse
import ctypes as C
import importlib.util
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent


def serve_clipboard(mime, source, ready, alternate=None):
    """Tiny external selection owner: exercise GPUI's actual MIME readers."""
    assert os.environ.get("SION_GPUI_HEADLESS") == "1"
    class Request(C.Structure):
        _fields_ = [("type",C.c_int),("serial",C.c_ulong),("send_event",C.c_int),("display",C.c_void_p),
                    ("owner",C.c_ulong),("requestor",C.c_ulong),("selection",C.c_ulong),("target",C.c_ulong),("property",C.c_ulong),("time",C.c_ulong)]
    class Selection(C.Structure):
        _fields_ = [("type",C.c_int),("serial",C.c_ulong),("send_event",C.c_int),("display",C.c_void_p),
                    ("requestor",C.c_ulong),("selection",C.c_ulong),("target",C.c_ulong),("property",C.c_ulong),("time",C.c_ulong)]
    class Event(C.Union):
        _fields_ = [("request",Request),("selection",Selection),("padding",C.c_long*24)]
    x = C.CDLL("libX11.so.6")
    signatures = {
        "XOpenDisplay":([C.c_char_p],C.c_void_p),"XDefaultRootWindow":([C.c_void_p],C.c_ulong),
        "XCreateSimpleWindow":([C.c_void_p,C.c_ulong,C.c_int,C.c_int,C.c_uint,C.c_uint,C.c_uint,C.c_ulong,C.c_ulong],C.c_ulong),
        "XInternAtom":([C.c_void_p,C.c_char_p,C.c_int],C.c_ulong),
        "XSetSelectionOwner":([C.c_void_p,C.c_ulong,C.c_ulong,C.c_ulong],C.c_int),
        "XNextEvent":([C.c_void_p,C.POINTER(Event)],C.c_int),"XFlush":([C.c_void_p],C.c_int),
        "XChangeProperty":([C.c_void_p,C.c_ulong,C.c_ulong,C.c_ulong,C.c_int,C.c_int,C.c_void_p,C.c_int],C.c_int),
        "XSendEvent":([C.c_void_p,C.c_ulong,C.c_int,C.c_long,C.POINTER(Event)],C.c_int),
    }
    for name,(args,result) in signatures.items():
        fn=getattr(x,name); fn.argtypes=args;fn.restype=result
    display=x.XOpenDisplay(None); assert display
    atom=lambda s:x.XInternAtom(display,s.encode(),0)
    window=x.XCreateSimpleWindow(display,x.XDefaultRootWindow(display),0,0,1,1,0,0,0)
    targets, clipboard=atom("TARGETS"),atom("CLIPBOARD")
    contents={atom(mime):Path(source).read_bytes()}
    if alternate: contents[atom("image/png")]=Path(alternate).read_bytes()
    x.XSetSelectionOwner(display,clipboard,window,0);x.XFlush(display);Path(ready).write_text("ready")
    while True:
        event=Event();x.XNextEvent(display,C.byref(event))
        if event.request.type != 30: continue
        request=event.request
        prop=request.property or request.target
        success=False
        if request.target==targets:
            offered=(C.c_ulong*(len(contents)+1))(targets,*contents)
            x.XChangeProperty(display,request.requestor,prop,4,32,0,C.cast(offered,C.c_void_p),len(offered));success=True
        elif request.target in contents:
            data=contents[request.target];buffer=C.create_string_buffer(data)
            x.XChangeProperty(display,request.requestor,prop,request.target,8,0,C.cast(buffer,C.c_void_p),len(data));success=True
        reply=Event();reply.selection=Selection(31,0,1,display,request.requestor,request.selection,request.target,prop if success else 0,request.time)
        x.XSendEvent(display,request.requestor,0,0,C.byref(reply));x.XFlush(display)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window,process,log,destination)
    manifest=f.load("preview-attachment-manifest.json")
    room="!preview-0:sion.test"; other="!preview-1:sion.test"
    sequence=0
    def command(**value):
        nonlocal sequence
        sequence+=1;value["_sequence"]=sequence
        p=f.profile/"attachment.tmp";p.write_text(json.dumps(value));p.replace(f.profile/"preview-attachment-command.json")
        f.wait(lambda:not (f.profile/"preview-attachment-command.json").exists(),"Commande non traitée")
        f.wait(lambda:f.load("preview-attachment-command-done.json")["sequence"]==sequence,"Commande non achevée")
        frame=f.load("preview-attachment-command-done.json")["frame"]
        f.wait(lambda:f.status()["frame"]>=frame,"Nouveau rendu du brouillon absent")
    def files(): return f.status()["attachments"]["files"]
    def ready(count):
        f.wait(lambda:len(files())==count and all(x["stage"]=="ready" for x in files()),"Pièces jointes non prêtes")
    def select(keys):
        f.click("attach-file");command(op="choose",keys=keys)
    def send():
        f.click("send-message")
        f.wait(lambda:f.status()["attachments"]["busy"],"Envoi non démarré")
        return f.load("preview-draft-send.json")
    def remove(file):
        key="remove-attachment-"+file["id"]
        for _ in range(60):
            data=f.load("preview-layout.json");b,p=data.get(key),data.get("pending-files")
            if b and p and p[1]+1 < b[1]+b[3]/2 < p[1]+p[3]-1:break
            if p:
                f.point(p[0]+p[2]/2,p[1]+p[3]/2);f.xdo("click",5 if not b or b[1]>p[1] else 4)
            else:
                # Tracé réécrit en cours de frame (purge des clés volatiles,
                # puis chaque `record_bounds`) : sans cette attente la boucle
                # épuisait ses essais avant le rendu suivant.
                time.sleep(.05)
        else:raise AssertionError("Retrait inaccessible : "+file["id"])
        f.click(key)
        f.wait(lambda:all(x["id"]!=file["id"] for x in files()),"Retrait sans effet")
    def clear():
        while files():remove(files()[0])
    def verify(name):
        data=f.load("preview-layout.json")
        for file in files():
            box=data.get("pending-file-"+file["id"])
            if box:
                # Une carte en erreur s'élargit pour lire son message en entier.
                wide=file["stage"]=="error"
                assert box[2] <= (281 if wide else 209) and 63 <= box[3] <= (120 if wide else 100),(file,box)
                thumb=data.get("draft-thumbnail-"+file["id"]);meta=data.get("draft-meta-"+file["id"])
                if thumb and meta:assert thumb[2:]==[48.,48.] and meta[0] >= thumb[0]+thumb[2]+9,(thumb,meta)
        f.capture(name)
    def clipboard_paste(mime,data,alternate=None,count=1,click_composer=True,composer=None):
        source=f.profile/"external-clipboard";source.write_bytes(data)
        ready_file=f.profile/"clipboard-ready";ready_file.unlink(missing_ok=True)
        owner=subprocess.Popen([sys.executable,__file__,"--serve-clipboard",mime,str(source),str(ready_file),*([alternate] if alternate else [])],env=os.environ.copy())
        try:
            f.wait(ready_file.exists,"Source du presse-papiers absente")
            if click_composer:
                # `paste_attachment` exige que le composeur détienne le focus
                # (`composer_files.rs:387`) : un clic perdu faisait échouer le
                # collage avec « Pièces jointes non prêtes », ce qui se lisait
                # comme un défaut MIME. Le clic doit donc être suivi d'un rendu
                # puis d'une preuve de focus (frappe XTest, retirée aussitôt).
                frame=f.status()["frame"]
                f.click("composer-input")
                f.wait(lambda:f.status()["frame"]>frame,"Aucun rendu après le clic dans le composeur")
                before=f.status()["composer"]
                f.xdo("type","--clearmodifiers","x")
                f.wait(lambda:f.status()["composer"]==before+"x","Le composeur n’a pas le focus après le clic")
                f.key("BackSpace")
                f.wait(lambda:f.status()["composer"]==before,"Sentinelle de focus non retirée")
            f.key("ctrl+v")
            if composer is not None:
                f.wait(lambda:f.status()["composer"]==composer,
                       "Le composeur a reçu du texte au lieu d’une pièce jointe : "+repr(f.status()["composer"]))
            if count:ready(count)
            else:time.sleep(.6)
        finally:
            owner.terminate();owner.wait(timeout=5)
    def external_clipboard(mime,data,alternate=None,count=1):
        clipboard_paste(mime,data,alternate,count,True)

    f.xdo("windowactivate","--sync",window)
    f.wait(lambda:"attachments" in f.status(),"État du brouillon absent")
    select(["image","document"]);ready(2)
    assert any(x["thumbnail"] and x["width"]==120 and x["height"]==60 for x in files())
    assert not (f.profile/"preview-draft-send.json").exists(),"La sélection envoie immédiatement"
    verify("prepared-files")
    if log.stem.endswith("-en"):
        (destination/"report.json").write_text(json.dumps({"english":True,"prepared":2}))
        return

    first_ids=[x["id"] for x in files()]
    command(op="text",text="Pour l’équipe")
    batch=send();assert batch["ids"]==first_ids and batch["caption"]
    f.key("Return");assert f.load("preview-draft-send.json")["request"]==batch["request"],"Double envoi"
    command(op="text",text="Le prochain brouillon")
    command(op="ack")
    f.wait(lambda:len(files())==1,"Fichier confirmé gardé dans la file")
    assert f.status()["composer"]=="Le prochain brouillon"
    command(op="add",keys=["image"])
    f.wait(lambda:len(files())==2 and any(x["stage"]=="ready" for x in files()),"Ajout pendant l’envoi perdu")
    fresh=next(x for x in files() if x["id"] not in first_ids)
    command(op="ack");command(op="finish",ok=True)
    ready(1);assert files()[0]["id"]==fresh["id"] and f.status()["composer"]=="Le prochain brouillon"
    clear()

    select(["image","document"]);ready(2)
    command(op="text",text="Légende unique")
    failed=send();command(op="ack");command(op="finish",ok=False)
    f.wait(lambda:len(files())==1 and files()[0]["stage"]=="error","Erreur partielle non conservée")
    assert f.status()["composer"]=="","La légende déjà envoyée reste dans le prochain envoi"
    remaining=files()[0];verify("partial-failure")
    f.click("retry-attachment-"+remaining["id"]);ready(1)
    retry=send();assert retry["ids"]==[remaining["id"]] and not retry["caption"]
    command(op="ack",request=failed["request"])
    assert len(files())==1,"Ancien accusé appliqué au nouveau lot"
    command(op="ack");command(op="finish",ok=True);ready(0)
    assert Path(manifest["image"]).exists() and Path(manifest["document"]).exists(),"Un original a été supprimé"

    select(["missing","directory","oversized"])
    f.wait(lambda:len(files())==3 and all(x["stage"]=="error" for x in files()),"Validation de fichier absente")
    assert all(x["error"] for x in files());verify("validation-errors")
    # Trop lourd mais compressible : « Compresser pour l’envoyer » remplace
    # la pièce jointe par une archive .zip, sous le même identifiant, sans
    # toucher au fichier d’origine.
    big=next(x for x in files() if x["name"]=="trop-grand.bin")
    assert big["compression"]=="archive",big
    assert all(x["compression"] is None for x in files() if x["id"]!=big["id"]),files()
    original_size=Path(manifest["oversized"]).stat().st_size
    f.click("compress-attachment-"+big["id"])
    f.wait(lambda:next(x for x in files() if x["id"]==big["id"])["stage"]=="ready","La compression n’aboutit pas")
    done=next(x for x in files() if x["id"]==big["id"])
    assert done["name"]=="trop-grand.bin.zip" and done["mime"]=="application/zip" and done["owned"],done
    assert done["size"]<4*1024*1024 and done["compression"] is None,done
    assert Path(manifest["oversized"]).stat().st_size==original_size,"L’original a été modifié"
    verify("compressed-archive");clear()
    command(op="clipboard-image");f.key("ctrl+v");ready(1)
    pasted=files()[0];assert pasted["owned"] and Path(pasted["path"]).is_file()
    verify("pasted-image");remove(pasted)
    f.wait(lambda:not Path(pasted["path"]).exists(),"Image temporaire non nettoyée")

    command(op="native-files",keys=["document"]);f.key("ctrl+v");ready(1);clear()
    text="Bonjour\n```rust\nfn main() {}\n```"
    command(op="clipboard-text",text=text);f.key("ctrl+v")
    f.wait(lambda:f.status()["composer"]==text,"Collage de texte altéré")
    command(op="text",text="")
    for mime in ["text/uri-list","x-special/gnome-copied-files","application/x-kde4-urilist"]:
        payload=("copy\n" if "gnome" in mime else "")+Path(manifest["document"]).as_uri()+"\r\n"
        external_clipboard(mime,payload.encode(),manifest["image"])
        assert files()[0]["path"]==manifest["document"],"La vignette a remplacé le fichier copié"
        assert f.status()["composer"]=="";clear()
    external_clipboard("image/png",Path(manifest["image"]).read_bytes())
    assert files()[0]["owned"];clear()

    command(op="drop",keys=["image","document"]);ready(2);verify("dropped-files");clear()
    command(op="readonly",enabled=True)
    command(op="drop",keys=["image"]);assert not files()
    command(op="readonly",enabled=False)
    # Panneaux latéraux non modaux (Paramètres, Compte) : Tauri laisse le chat
    # utilisable, donc le dépôt et le collage d'image joignent le fichier au
    # lieu de laisser le presse-papiers retomber sur le collage texte
    # `file:///` du gestionnaire de fichiers. Le composeur est focalisé avant
    # d'ouvrir le panneau : un clic dans le chat refermerait le popover Compte.
    f.click("composer-input")
    f.key("ctrl+comma")
    f.wait(lambda:"settings-panel" in f.load("preview-layout.json"),"Panneau Paramètres absent")
    command(op="drop",keys=["image"],at="center");ready(1)
    assert files()[0]["path"]==manifest["image"],"Dépôt ignoré panneau Paramètres ouvert"
    clear()
    f.click("composer-input")
    clipboard_paste("image/png",Path(manifest["image"]).read_bytes(),count=1,composer="")
    assert files()[0]["owned"],"Image collée refusée panneau Paramètres ouvert"
    clear()
    f.click("composer-input")
    clipboard_paste("text/uri-list",Path(manifest["image"]).as_uri().encode(),count=1,composer="")
    pasted=files()[0]
    assert pasted["path"]==manifest["image"],"URI non jointe panneau Paramètres ouvert"
    # Attendre la carte de *ce* fichier : une clé de pièce jointe effacée reste
    # dans la trace jusqu'à la purge de la frame suivante.
    f.wait(lambda:"pending-file-"+pasted["id"] in f.load("preview-layout.json"),"Pièce jointe non peinte")
    time.sleep(.6)
    f.capture("settings-panel-attachment")
    clear()
    command(op="page",page="close")
    # `settings-panel` n'est pas purgée du fichier de rectangles : la largeur
    # du chat, elle, est peinte à chaque frame (1136 fermé, 844 panneau ouvert).
    f.wait(lambda:f.load("preview-layout.json")["chat"][2]>1000,"Panneau Paramètres toujours affiché")

    # Compte : un clic dans le chat referme le popover, donc le composeur est
    # focalisé avant l'ouverture et le lot de pièces jointes s'accumule pour ne
    # rien cliquer entre l'ouverture et les collages.
    f.click("composer-input")
    command(op="page",page="account")
    f.wait(lambda:"account-popover" in f.load("preview-layout.json"),"Panneau Compte absent")
    command(op="drop",keys=["image"],at="center");ready(1)
    assert files()[0]["path"]==manifest["image"],"Dépôt ignoré panneau Compte ouvert"
    clipboard_paste("image/png",Path(manifest["image"]).read_bytes(),count=2,click_composer=False,composer="")
    assert files()[1]["owned"],"Image collée refusée panneau Compte ouvert"
    clipboard_paste("text/uri-list",Path(manifest["image"]).as_uri().encode(),count=3,click_composer=False,composer="")
    assert files()[2]["path"]==manifest["image"],"URI non jointe panneau Compte ouvert"
    f.wait(lambda:sum(1 for k in f.load("preview-layout.json") if k.startswith("pending-file-"))==3,"Pièces jointes non peintes")
    time.sleep(.6)
    f.capture("account-panel-attachments")
    clear()
    command(op="page",page="close")
    # `account-popover` n'est pas purgée non plus : le clic droit sur la ligne
    # du salon qui suit prouve que le popover ne recouvre plus la colonne.

    # Une vraie modale (Paramètres du salon) bloque toujours : le fond plein
    # écran intercepte le dépôt, et le collage reste dans le champ focalisé de
    # la fenêtre, jamais dans le composeur.
    row=f.bounds(f"channel-row-{room}")
    f.point(row[0]+row[2]/2,row[1]+row[3]/2);f.xdo("click",3)
    f.wait(lambda:"room-menu-settings" in f.load("preview-layout.json"),"Menu contextuel du salon absent")
    f.click("room-menu-settings")
    f.wait(lambda:"roomdlg-dialog" in f.load("preview-layout.json"),"Paramètres du salon absents")
    command(op="drop",keys=["image"],at="center")
    time.sleep(.4);assert not files(),"Dépôt accepté sous une modale"
    composer_before=f.status()["composer"]
    f.click("roomdlg-field-name")
    clipboard_paste("text/uri-list",Path(manifest["image"]).as_uri().encode(),count=0,click_composer=False)
    assert not files(),"Fichier joint sous une modale"
    assert f.status()["composer"]==composer_before,"Collage détourné vers le composeur sous une modale"
    # Le bouton croix n'a pas de sonde de rectangle ; le fond de la modale
    # ferme la fenêtre sur clic gauche (`modal_backdrop`).
    f.point(20,20);f.xdo("click",1)
    f.wait(lambda:"roomdlg-dialog" not in f.load("preview-layout.json"),"Paramètres du salon toujours ouverts")
    select(["video"]);ready(1)
    assert files()[0]["mime"].startswith("video/") and files()[0]["width"]==256 and files()[0]["height"]==128 and files()[0]["thumbnail"]
    verify("prepared-video");clear();assert Path(manifest["video"]).is_file()

    select(["document"]);ready(1);command(op="text",text="Brouillon du premier salon")
    original=files()[0];owner=original["owner"]
    command(op="scope",room=other);ready(0);command(op="add",keys=["image"]);ready(1)
    command(op="text",text="Brouillon du second salon")
    command(op="scope",room=room);ready(1)
    assert files()[0]["id"]==original["id"] and f.status()["composer"]=="Brouillon du premier salon"
    send();command(op="scope",room=other)
    command(op="ack",room=room);command(op="finish",room=room,ok=True)
    ready(1);assert f.status()["composer"]=="Brouillon du second salon"
    command(op="scope",room=room);ready(0);assert f.status()["composer"]==""
    command(op="scope",room=other);ready(1)
    restored=files()[0]
    f.wait(lambda:any(x["id"]==restored["id"] for x in f.load("preferences.json")["draft_files"][other]),"Brouillon non persisté")
    command(op="restore");ready(1)
    assert files()[0]["id"]==restored["id"] and files()[0]["thumbnail"]
    command(op="owner",user="@different:sion.test");ready(0)
    command(op="owner",user=owner);ready(1);clear()

    previous_text=f.status()["composer"]
    external_clipboard("text/uri-list","\r\n".join(Path(p).as_uri() for p in manifest["many"]).encode(),count=20)
    assert f.status()["composer"]==previous_text,"Un lot de fichiers trop long a été collé comme du texte"
    for width,height in [(950,650),(800,650)]:
        f.xdo("windowsize","--sync",window,width,height);time.sleep(.3);verify(f"twenty-files-{width}")
    clear()
    assert Path(manifest["image"]).exists() and Path(manifest["document"]).exists()
    result={"prepare_before_send":True,"bounded_thumbnails":True,"partial_retry":True,"new_draft_preserved":True,
            "stale_ack_ignored":True,"clipboard_image":True,"native_file_mimes":3,"plain_text_preserved":True,
            "native_drop":True,"room_scope":True,"owner_scope":True,"restored":True,"max_files":20,"video_metadata_and_poster":True,
            "settings_side_panel_gestures":True,"account_side_panel_gestures":True,"modal_blocks_gestures":True}
    (destination/"report.json").write_text(json.dumps(result,indent=2)+"\n")
    print("OK composition : "+json.dumps(result,ensure_ascii=False),flush=True)


if __name__=="__main__":
    assert os.environ.get("SION_GPUI_HEADLESS")=="1","Utiliser l’affichage privé"
    if len(sys.argv)>1 and sys.argv[1]=="--serve-clipboard":
        serve_clipboard(*sys.argv[2:]);sys.exit(0)
    spec=importlib.util.spec_from_file_location("feedback",ROOT/"build-scripts/check-gpui-feedback.py")
    feedback=importlib.util.module_from_spec(spec);spec.loader.exec_module(feedback)
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios",nargs="*",default=["parity-composer-files","parity-composer-en"])
    args=parser.parse_args()
    root=ROOT/"sion-gpui/artifacts/composer-nov10";root.mkdir(parents=True,exist_ok=True)
    video=root/"silent.mkv"
    video.write_bytes((ROOT/"build-scripts/fixtures/media/silent-256x128-4s.mkv").read_bytes())
    os.environ["SION_GPUI_TEST_VIDEO"]=str(video)
    for scenario in args.scenarios:
        assert scenario in {"parity-composer-files","parity-composer-en"}
        destination=root/scenario;destination.mkdir(parents=True,exist_ok=True)
        (destination/"report.json").unlink(missing_ok=True)
        feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,scenario,exercise=exercise)
