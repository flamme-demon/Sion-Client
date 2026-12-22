#!/usr/bin/env python3
"""Exercise the real native URL import with an offline executable on Xvfb."""
import importlib.util
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import time
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
MEDIA = ROOT/'build-scripts/fixtures/media'
MODULE = ROOT/'src-tauri/target/debug/sion-gpui-libs/libsion_video.so'
spec = importlib.util.spec_from_file_location('feedback', ROOT/'build-scripts/check-gpui-feedback.py')
feedback = importlib.util.module_from_spec(spec); spec.loader.exec_module(feedback)


class _Info(ctypes.Structure):
    _fields_ = [('duration_ms', ctypes.c_uint64), ('width', ctypes.c_uint32),
                ('height', ctypes.c_uint32), ('audio', ctypes.c_uint32)]


def media(path):
    """Durée et types de flux par le module natif, jamais par ffprobe."""
    module = ctypes.CDLL(str(MODULE), mode=os.RTLD_NOW | os.RTLD_LOCAL | os.RTLD_DEEPBIND)
    info = _Info()
    error = ctypes.create_string_buffer(2048)
    module.sion_video_info_v1.argtypes = [ctypes.c_char_p, ctypes.POINTER(_Info),
                                          ctypes.c_char_p, ctypes.c_size_t]
    module.sion_video_info_v1.restype = ctypes.c_int
    if module.sion_video_info_v1(str(path).encode(), ctypes.byref(info), error, len(error)) != 0:
        raise RuntimeError('sion_video_info_v1 : ' + error.value.decode(errors='replace'))
    streams = ({'video'} if info.width else set()) | ({'audio'} if info.audio else set())
    return info.duration_ms / 1000, streams


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.xdo('windowactivate','--sync',window)
    def video(): return f.status()['video_import']
    def files(): return f.status()['attachments']['files']
    def wait(predicate, message, seconds=15):
        deadline=time.monotonic()+seconds
        while time.monotonic()<deadline and f.process.poll() is None:
            try:
                if predicate(): return
            except (FileNotFoundError,KeyError,json.JSONDecodeError):
                pass
            time.sleep(.05)
        try:
            state=json.dumps(video(),ensure_ascii=False,default=str)[:600]
        except (FileNotFoundError,KeyError,json.JSONDecodeError):
            state='indisponible'
        try:
            f.capture('wait-failed')
        except Exception as error:  # fenêtre disparue (plantage) : le message prime
            state+=f' ; capture impossible : {error!r}'
        raise AssertionError(f'{message} ; état : {state}')
    def click(name, parent=None, effect=None, error='Contrôle sans effet : '):
        if not name.startswith('video-'):
            return f.click(name, parent)
        # `preview-layout.json` est réécrit pendant chaque trame : une lecture
        # peut tomber au milieu d'une écriture. Le rectangle d'un contrôle est
        # écrit par sa propre peinture, donc une lecture qui le contient est
        # utilisable même si la trame n'est pas terminée. On clique, puis on
        # vérifie l'effet et on reclique : exiger deux lectures identiques
        # échouait sous Lavapipe (~2 trames/s) parce que la seconde tombait
        # toujours dans la peinture suivante.
        for _ in range(6):
            for _ in range(40):
                try:
                    b=f.load('preview-layout.json')[name]
                    break
                except (FileNotFoundError,KeyError,json.JSONDecodeError):
                    time.sleep(.05)
            else:
                raise AssertionError('Contrôle absent : '+name)
            f.xdo('mousemove','--window',window,round(b[0]+b[2]/2),round(b[1]+b[3]/2))
            f.xdo('click',1)
            time.sleep(.2)
            if effect is None: return
            deadline=time.monotonic()+3
            while time.monotonic()<deadline:
                try:
                    if effect(): return
                except (FileNotFoundError,KeyError,json.JSONDecodeError):
                    pass
                time.sleep(.05)
        raise AssertionError(error+name)
    def analyze_started():
        current=video()
        return bool(current) and (current['request'] is not None
                                  or current['info'] is not None or current['error'] is not None)
    def downloading():
        current=video()
        return current is None or current['phase'] in ('download','convert') or current['error'] is not None
    def focused(field):
        return lambda: bool(video()) and video()['focus'][field] is True
    def switch_auto(enabled):
        # La ligne « video-import-auto » est republiée à chaque trame ; son
        # interrupteur de 44 px occupe son extrémité droite. Attendre deux
        # trames aux mêmes bornes avant de viser : un premier rendu peut
        # précéder le centrage de la modale, et le clic manquerait alors.
        for _ in range(6):
            wait(lambda:video() and video()['request'] is None,'Bascule pendant une requête')
            if video().get('auto_import') == enabled: break
            previous=None
            deadline=time.monotonic()+4
            while time.monotonic()<deadline:
                try:
                    frame=int((f.profile/'preview-frame-count').read_text())
                    row=f.load('preview-layout.json')['video-import-auto']
                except (FileNotFoundError,KeyError,json.JSONDecodeError):
                    time.sleep(.05);continue
                if previous is not None and previous[0]<frame and previous[1]==row: break
                previous=(frame,row)
                time.sleep(.05)
            else:
                raise AssertionError('Interrupteur d’import automatique instable')
            f.xdo('mousemove','--window',window,round(row[0]+row[2]-22),round(row[1]+row[3]/2))
            f.xdo('click',1)
            try:
                wait(lambda:video() and video().get('auto_import') == enabled,'Bascule sans effet',8)
            except AssertionError:
                time.sleep(.2)
        else:
            raise AssertionError('Import automatique non basculé : '+str(enabled))
        deadline=time.monotonic()+4
        while time.monotonic()<deadline:
            try:
                if ('video-analyze' in f.load('preview-layout.json')) == (not enabled): return
            except (FileNotFoundError,json.JSONDecodeError):
                pass
            time.sleep(.05)
        raise AssertionError('Bouton Analyser incohérent avec le mode : '+str(enabled))
    def open_dialog(manual=True):
        click('attach-video')
        wait(lambda:video() and video()['ready'] is True and video()['request'] is None,'Détection indisponible')
        switch_auto(not manual)
    def fill(key, text, closes=False):
        # La modale est repeinte à chaque frappe (~2 trames/s sous Lavapipe) :
        # les touches sont traitées en file et un long URL met plusieurs
        # secondes à apparaître. Attendre la valeur exacte, puis retenter la
        # saisie entière si le champ a perdu le focus ; jamais l'accepter
        # partielle. En automatique, l'import peut fermer la modale avant la
        # trame qui publierait la valeur : la pièce jointe en attente prouve
        # alors que la saisie a bien été prise.
        field={'video-url':'url'}[key]
        for _ in range(4):
            if not focused(field)():
                click(key, effect=focused(field), error='Champ non focalisé : ')
            f.key('ctrl+a')
            f.xdo('type','--clearmodifiers','--delay',20,text)
            deadline=time.monotonic()+15
            while time.monotonic()<deadline and f.process.poll() is None:
                try:
                    current=video()
                    if current and current.get(field)==text: return
                    if closes and current is None and files(): return
                except (FileNotFoundError,KeyError,json.JSONDecodeError):
                    pass
                time.sleep(.05)
            time.sleep(.5)
            try:
                current=video()
                if current and current.get(field)==text: return
                if closes and current is None and files(): return
            except (FileNotFoundError,KeyError,json.JSONDecodeError):
                pass
        try:
            current=video()
        except (FileNotFoundError,KeyError,json.JSONDecodeError):
            current=None
        f.capture('field-not-updated-'+key)
        print('field-not-updated',key,repr(text),json.dumps(current,ensure_ascii=False,default=str),flush=True)
        raise AssertionError('Champ vidéo non mis à jour : '+key)
    def probe(address, enter=False):
        fill('video-url',address)
        if enter: f.key('Return')
        else: click('video-analyze', effect=analyze_started)
        try:
            wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse absente')
        except AssertionError as error:
            # Le texte de la sonde (ex. « Sortie du processus trop
            # volumineuse ») est la cause à rapporter, pas seulement l'absence.
            current=video() or {}
            raise AssertionError(f'{error} : erreur={current.get("error")!r} phase={current.get("phase")!r}') from error
    def geometry(name):
        # Après un redimensionnement, une trame peut être rendue sans la
        # modale : un simple mouvement de souris force un repaint (le fond ne
        # ferme la modale qu'au clic), puis on attend les quatre bornes.
        deadline=time.monotonic()+4
        layout={}
        while time.monotonic()<deadline:
            f.xdo('mousemove','--window',window,8,8)
            time.sleep(.12)
            try:
                layout=f.load('preview-layout.json')
            except (FileNotFoundError,json.JSONDecodeError):
                layout={}
            if all(key in layout for key in ('video-import-dialog','video-import-footer','video-import-body','workspace')):
                break
        time.sleep(.1)
        assert 'video-import-dialog' in layout, ('modale absente', name, sorted(layout)[:12], len(layout))
        missing=[key for key in ('video-cancel','video-download') if key not in layout]
        assert not missing, ('contrôles absents', name, missing)
        # Lecture atomique : la disposition est réécrite à chaque trame, et une
        # trame de redimensionnement peut omettre l'overlay ; mélanger deux
        # lectures donnait des KeyError aléatoires.
        dialog,footer,body=layout['video-import-dialog'],layout['video-import-footer'],layout['video-import-body']
        workspace=layout['workspace']
        assert 490<=dialog[2]<=501 and dialog[3]<=workspace[3]-31,(dialog,workspace)
        assert abs(dialog[0]+dialog[2]/2-workspace[2]/2)<1,dialog
        assert body[1]+body[3]<=footer[1]+1,(body,footer)
        for key in ['video-cancel','video-download']:
            r=layout[key]
            assert r[1]>=footer[1] and r[1]+r[3]<=dialog[1]+dialog[3],(key,r,dialog)
        f.capture(name)
    def close():
        f.key('Escape'); wait(lambda:video() is None,'Fermeture sans effet')
    def command(**value):
        sequence=time.time_ns(); value['_sequence']=sequence
        path=f.profile/'preview-attachment-command.json'; temp=path.with_suffix('.tmp');temp.write_text(json.dumps(value));temp.replace(path)
        wait(lambda:f.load('preview-attachment-command-done.json')['sequence']==sequence,'Commande non traitée')
        frame=f.load('preview-attachment-command-done.json')['frame']
        wait(lambda:f.status()['frame']>=frame,'Rendu non achevé')
    calls_path=Path(os.environ['SION_GPUI_TEST_YTDLP']).with_suffix('.calls')
    def calls(): return [json.loads(x) for x in calls_path.read_text().splitlines()]
    # Le journal du faux yt-dlp est partagé entre les scénarios FR et EN :
    # les gardes « avant consentement » ne regardent que ce scénario.
    session_start=len(calls())
    def is_probe(call):
        args=call.get('args',[])
        return '--print' in args or '--dump-json' in args
    def no_import_work():
        # Brouillons en cours (découpe, conversion) et vidéo téléchargée pour
        # le découpeur, avec son dossier de travail : rien ne doit survivre.
        imports=f.profile/'cache/imports'
        return (not any((f.profile/'drafts').glob('video-import-*'))
                and not (imports.is_dir() and any(imports.iterdir())))
    def trim(): return f.status().get('trim') or {}
    def trimmer_ready():
        current=video()
        return bool(current) and current.get('source') is not None and current['request'] is None
    def drag(record, dx):
        """Glisse une poignée du découpeur par un vrai geste souris, sur un
        rectangle stable (deux lectures identiques)."""
        for _ in range(60):
            try:
                b=f.load('preview-layout.json')[record]
                time.sleep(.25)
                if f.load('preview-layout.json')[record]==b: break
            except (FileNotFoundError,KeyError,json.JSONDecodeError):
                time.sleep(.05)
        else:
            raise AssertionError('Poignée instable : '+record)
        x,y=b[0]+b[2]/2,b[1]+b[3]/2
        f.xdo('mousemove','--window',window,round(x),round(y));f.xdo('mousedown',1);time.sleep(.12)
        for step in range(1,9):
            f.xdo('mousemove','--window',window,round(x+dx*step/8),round(y));time.sleep(.05)
        f.xdo('mouseup',1);time.sleep(.3)
    def attach(tag=None):
        """« Importer » ouvre le découpeur sur la vidéo entière, toute
        sélectionnée ; seul « Joindre » ajoute l'extrait au brouillon."""
        wait(trimmer_ready,'Découpeur absent après le téléchargement',30)
        assert not files(),'Pièce jointe ajoutée avant « Joindre »'
        # La source arrive avant la trame qui peint le découpeur.
        keys=('video-trim-screen','board-trim-overview','board-trim-lane','video-attach','video-excerpt-size')
        def painted():
            layout=f.load('preview-layout.json')
            return all(key in layout for key in keys) and 'video-download' not in layout
        wait(painted,'Découpeur incomplet ou « Importer » encore proposé')
        if tag:
            wait(lambda:trim().get('video_still') and trim().get('frames',0)>0,'Image du découpeur absente')
            f.capture(tag)
        click('video-attach', effect=lambda:video() is None or video()['phase'] in ('prepare','convert') or video()['error'] is not None)
        wait(lambda:video() is None and len(files())==1 and files()[0]['stage']=='ready','Extrait non joint',30)
    instagram='https://www.instagram.com/reels/SyntheticReel1/'
    def cookie_source(call):
        args=call.get('args',[])
        return args[args.index('--cookies-from-browser')+1] if '--cookies-from-browser' in args else None
    def browser_calls():
        return [c for c in calls()[session_start:] if cookie_source(c) is not None]
    def instagram_calls():
        return [c for c in calls() if any(str(a).startswith('https://www.instagram.com/')
                                           for a in c.get('args',[]))]
    def url_arguments(call):
        return [a for a in call.get('args',[]) if str(a).startswith('https://www.instagram.com/')]
    def no_cookie_before_opt_in():
        assert not browser_calls(),('Cookies navigateur avant consentement', browser_calls())
    def descendants_stopped():
        for record in calls():
            for key in ['descendant']:
                if key in record:
                    proc=Path('/proc')/str(record[key])/'stat'
                    if proc.exists() and proc.read_text().split()[2]!='Z': return False
        return True

    open_dialog();probe('https://sion.test/video',enter=True)
    assert video()['height']==720 and video()['info']['options'][-1]['size']==0
    no_cookie_before_opt_in()
    geometry('formats-wide')
    def snapshot(*required):
        deadline=time.monotonic()+4
        layout={}
        while time.monotonic()<deadline:
            try: layout=f.load('preview-layout.json')
            except (FileNotFoundError,json.JSONDecodeError): layout={}
            if all(key in layout for key in required): return layout
            time.sleep(.05)
        raise AssertionError(('Sondes absentes',required,sorted(layout)[:24]))
    def course(key):
        rect=snapshot().get('scroll-'+key+'-video-import-body')
        return 0. if rect is None else rect[3]
    def wheel_body(notches=5):
        body=snapshot('video-import-body')['video-import-body']
        f.xdo('mousemove','--window',window,round(body[0]+body[2]/2),round(body[1]+body[3]/2))
        time.sleep(.15)
        for _ in range(notches):
            f.xdo('click',5); time.sleep(.12)
        time.sleep(.6)
    def bar_ink(png,rect):
        """Pixels de la bande droite du corps qui diffèrent du fond du corps."""
        image=Image.open(png).convert('L');pixels=image.load()
        x0=max(0,int(rect[0]+rect[2]-7));x1=min(image.width,int(rect[0]+rect[2]-1))
        y0=max(0,int(rect[1]+4));y1=min(image.height,int(rect[1]+rect[3]-4))
        background=pixels[max(0,int(rect[0]+2)),int(rect[1]+rect[3]/2)]
        return sum(1 for y in range(y0,y1) for x in range(x0,x1)
                   if abs(pixels[x,y]-background)>6)
    def short_form_does_not_scroll(tag):
        before=snapshot('video-url','video-import-body','video-import-footer')
        assert course('max')<=.5,('course fantôme',tag,before.get('scroll-max-video-import-body'))
        wheel_body()
        after=snapshot('video-url','video-import-body','video-import-footer')
        assert course('max')<=.5 and course('offset')<=.5,(
            'molette sur formulaire court',tag,
            after.get('scroll-max-video-import-body'),after.get('scroll-offset-video-import-body'))
        for key in ('video-url','video-import-body','video-import-footer'):
            assert abs(after[key][1]-before[key][1])<=1 and abs(after[key][3]-before[key][3])<=1,(
                key,'déplacé',tag,before[key],after[key])
        body=after['video-import-body']
        f.xdo('mousemove','--window',window,round(body[0]+body[2]-4),round(body[1]+body[3]/2))
        time.sleep(.8)
        print('barre courte',tag,bar_ink(f.capture('short-no-scroll-'+tag),body),flush=True)
    short_form_does_not_scroll('en' if log.stem.endswith('-en') else 'fr')
    probes=[c for c in calls() if is_probe(c) and str(c.get('args',[])[-1]).endswith('/video')]
    assert probes,('Sonde absente du journal',calls())
    probe_args=probes[-1]['args']
    assert '--simulate' in probe_args and '--print' in probe_args and '--dump-json' not in probe_args,probe_args
    assert '--output-na-placeholder' in probe_args and '--ignore-config' in probe_args,probe_args
    # Erreur courte : vrai clic Analyser sur une source en échec ; 5 crans ne
    # déplacent ni le champ ni l'erreur, le pied reste fixe et la course est nulle.
    fill('video-url','https://sion.test/failure');click('video-analyze', effect=analyze_started)
    wait(lambda:video()['error'] and video()['request'] is None,'Erreur non rendue')
    before=snapshot('video-url','video-error','video-import-footer','video-import-body')
    assert course('max')<=.5,('course fantôme avec erreur',before.get('scroll-max-video-import-body'))
    wheel_body()
    after=snapshot('video-url','video-error','video-import-footer','video-import-body')
    assert course('max')<=.5 and course('offset')<=.5,(
        'molette sur erreur courte',after.get('scroll-max-video-import-body'),
        after.get('scroll-offset-video-import-body'))
    for key in ('video-url','video-error','video-import-footer'):
        assert key in after,(key,'absent')
        assert abs(after[key][1]-before[key][1])<=1,(
            key,'déplacé par la molette',before[key],after[key])
    f.capture('error-no-scroll-'+('en' if log.stem.endswith('-en') else 'fr'))
    probe('https://sion.test/video');assert video()['error'] is None
    if log.stem.endswith('-en'):
        close();(destination/'report.json').write_text(json.dumps({'english':True,'formats':4,'scroll':True}));return
    for width,height in [(950,650),(800,650)]:
        f.xdo('windowsize','--sync',window,width,height)
        # La modale n'est réenregistrée qu'à la trame qui suit le
        # redimensionnement : attendre que la disposition peigne la nouvelle
        # taille avant de lire ses bornes.
        wait(lambda width=width,height=height: f.bounds('workspace')[2:]==[float(width),float(height)], 'Fenêtre non repeinte après redimensionnement')
        geometry(f'formats-{width}')
    f.xdo('windowsize','--sync',window,1440,900)
    wait(lambda: f.bounds('workspace')[2:]==[1440.0,900.0], 'Fenêtre non restaurée')
    # La modale n'est repeinte qu'après le redimensionnement : attendre que sa
    # boîte soit recentrée sur la nouvelle largeur, sinon le clic suivant vise
    # les bornes de l'ancienne trame et peut tomber sur le voile (qui ferme).
    def restored():
        layout=f.load('preview-layout.json')
        dialog,workspace=layout['video-import-dialog'],layout['workspace']
        return ('video-quality-360' in layout
                and abs(dialog[0]+dialog[2]/2-workspace[2]/2)<1)
    wait(restored, 'Modale non repeinte après restauration')
    click('video-quality-360', effect=lambda:(video() or {}).get('height')==360, error='Choix de résolution sans effet : ')
    click('video-download', effect=downloading)
    wait(lambda:video() and video()['phase']=='download' and video()['progress'] is not None,'Progression absente')
    assert not files(),'Envoi ou ajout avant la fin du téléchargement'
    wait(trimmer_ready,'Découpeur absent après le téléchargement',30)
    # Par défaut, toute la vidéo est sélectionnée.
    wait(lambda:trim().get('duration',0)>3,'Découpeur sans durée')
    assert trim()['start']==0 and abs(trim()['end']-trim()['duration'])<0.01,trim()
    assert abs(video()['source']['duration']-trim()['duration'])<0.01,(video()['source'],trim())
    # La source arrive une trame avant que la modale s'élargisse au découpeur.
    wait(lambda:595<=f.load('preview-layout.json')['video-import-dialog'][2]<=601,'Largeur du découpeur')
    attach('trimmer-default')
    imported=files()[0]
    assert imported['owned'] and imported['thumbnail'] and imported['width']==256
    duration,kinds=media(imported['path'])
    assert 'audio' in kinds and abs(duration-4)<0.2,('remux invalide',duration,kinds)
    assert not (f.profile/'preview-draft-send.json').exists(),'Import envoyé automatiquement'
    f.capture('imported-draft')
    click('remove-attachment-'+imported['id']);wait(lambda:not files(),'Retrait sans effet')
    wait(lambda:not Path(imported['path']).exists(),'Fichier privé conservé après retrait')

    # Import automatique : un lien reconnu sonde puis télécharge seul, sans
    # bouton « Analyser » ni confirmation de la liste.
    open_dialog(manual=False)
    assert video()['auto_import'] is True,video()
    assert 'video-analyze' not in f.load('preview-layout.json'),'Bouton Analyser visible en automatique'
    mark=len(calls())
    fill('video-url','https://sion.test/video',closes=True)
    wait(lambda:video() is None and len(files())==1 and files()[0]['stage']=='ready','Import automatique absent',20)
    automatic=calls()[mark:]
    assert len([c for c in automatic if is_probe(c)])==1,('une sonde attendue',automatic)
    assert len([c for c in automatic if not is_probe(c)])==2,('deux flux attendus',automatic)
    auto_file=files()[0]
    assert auto_file['owned'] and auto_file['thumbnail'],auto_file
    duration,kinds=media(auto_file['path'])
    assert 'audio' in kinds and abs(duration-4)<0.2,('remux automatique invalide',duration,kinds)
    assert not (f.profile/'preview-draft-send.json').exists(),'Import automatique envoyé'
    f.capture('auto-imported-draft')
    click('remove-attachment-'+auto_file['id']);wait(lambda:not files(),'Retrait sans effet')

    # Lien saisi aussitôt la modale ouverte, pendant la détection de yt-dlp
    # (lente au premier lancement) : le champ l'accepte, la détection n'est
    # pas annulée, et l'import automatique part dès qu'elle répond.
    config_file=Path(os.environ['SION_GPUI_TEST_YTDLP']).with_suffix('.json')
    config=json.loads(config_file.read_text())
    config_file.write_text(json.dumps({**config,'version_delay':4}))
    try:
        mark=len(calls())
        click('attach-video')
        wait(lambda:video() and video()['phase']=='detect','Détection non lancée')
        fill('video-url','https://sion.test/video',closes=True)
        current=video()
        typed_while_detecting=current is not None and current['ready'] is None
        wait(lambda:video() is None and len(files())==1 and files()[0]['stage']=='ready',
             'Import absent après la détection',30)
    finally:
        config_file.write_text(json.dumps(config))
    assert typed_while_detecting,'Lien saisi seulement après la détection : essai non probant'
    early=calls()[mark:]
    assert len([c for c in early if '--version' in c['args']])==1,('détection relancée ou annulée',early)
    assert len([c for c in early if is_probe(c)])==1,('une sonde attendue',early)
    click('remove-attachment-'+files()[0]['id']);wait(lambda:not files(),'Retrait sans effet')

    # Au-delà du plafond, l'automatique rend la main : la liste reste et aucun
    # téléchargement ne part avant le clic sur « Importer ».
    open_dialog(manual=False)
    mark=len(calls())
    fill('video-url','https://sion.test/oversize')
    wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse automatique absente')
    wait(lambda:'video-quality-360' in f.load('preview-layout.json'),'Liste de qualités absente')
    time.sleep(1.2)
    assert not [c for c in calls()[mark:] if not is_probe(c)],('Téléchargement automatique interdit',calls()[mark:])
    assert video() is not None,('Modale fermée sans confirmation',video())
    f.capture('auto-oversize-list')
    click('video-download', effect=downloading)
    attach()
    oversized=files()[0]
    duration,kinds=media(oversized['path'])
    assert 'audio' in kinds and abs(duration-4)<0.2,('remux confirmé invalide',duration,kinds)
    click('remove-attachment-'+oversized['id']);wait(lambda:not files(),'Retrait sans effet')

    # Instagram : première analyse anonyme, refus réel, puis relance consentie
    # d'un clic sur un navigateur, avec un profil explicite saisi sous
    # « Avancé ». Les deux flux de téléchargement doivent recevoir exactement
    # la même source.
    refusal={'Instagram demande une connexion pour cette publication.',
             'Instagram requires a login for this post.'}
    access_denied={"Ce profil Edge n'est pas connecté à Instagram. Connecte-toi à Instagram dans ce profil puis réessaie, ou choisis-en un autre.",
                   'This Edge profile is not logged in to Instagram. Log in to Instagram in this profile and try again, or choose another one.'}
    open_dialog();fill('video-url',instagram);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus Instagram non rendu')
    assert video()['error'] in refusal,video()['error']
    assert video()['browser_retry'] is True and video()['browser'] is None,video()
    assert video()['browser_authorized'] is False,video()
    no_cookie_before_opt_in()
    assert url_arguments(instagram_calls()[-1])==[instagram],instagram_calls()[-1]
    # Une seule lecture complète (le pied est peint après le corps : une
    # relecture peut tomber au milieu d'une trame).
    layout=snapshot('video-browser-panel','video-browser-chrome','video-browser-advanced','video-attach-local')
    # Un seul message (le titre du panneau), le profil replié sous « Avancé »,
    # et pas de bouton « Importer » sans rien à importer.
    assert 'video-error' not in layout,'Refus affiché deux fois'
    assert 'video-browser-profile' not in layout,'Profil déplié sans « Avancé »'
    assert 'video-download' not in layout,'« Importer » sans analyse'
    assert 'video-attach-local' in layout,'Repli local absent du pied'
    f.capture('instagram-retry')
    click('video-browser-advanced', effect=lambda:'video-browser-profile' in f.load('preview-layout.json'))
    click('video-browser-profile', effect=focused('profile'))
    f.key('ctrl+a');f.xdo('type','--clearmodifiers','--delay',20,'Profil 1')
    wait(lambda:bool(video()) and video()['profile_set'] is True,'Profil navigateur non saisi')
    mark=len(calls())
    # Le clic sur le navigateur est le consentement : il relance aussitôt.
    click('video-browser-chrome', effect=analyze_started)
    assert video()['browser']=='chrome',video()
    wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse navigateur absente')
    assert video()['browser_authorized'] is True,video()
    probes=[c for c in calls()[mark:] if is_probe(c)]
    assert probes and cookie_source(probes[-1])=='chrome:Profil 1',probes
    assert url_arguments(probes[-1])==[instagram],probes[-1]
    args=probes[-1]['args']
    assert '--ignore-config' in args and '--no-cache-dir' in args,args
    assert args.index('--cookies-from-browser')<args.index('--'),args
    assert '--cookies' not in args and '--write-info-json' not in args,args
    mark=len(calls())
    click('video-download', effect=downloading)
    attach()
    downloads=[c for c in calls()[mark:] if not is_probe(c)]
    assert len(downloads)==2,('deux flux attendus',downloads)
    for call in downloads:
        assert cookie_source(call)=='chrome:Profil 1',call
        assert '--no-cache-dir' in call['args'],call
        assert url_arguments(call)==[instagram],call
    assert not (f.profile/'preview-draft-send.json').exists(),'Import envoyé automatiquement'
    chosen=files()[0]
    click('remove-attachment-'+chosen['id']);wait(lambda:not files(),'Retrait sans effet')

    # Paramètres de partage et fragment : seule l'URL canonique validée part
    # vers yt-dlp ; le profil reste facultatif.
    marked='https://www.instagram.com/reels/SyntheticReel2/?igsh=tracking#fragment'
    open_dialog();fill('video-url',marked);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus Instagram non rendu')
    assert video()['error'] in refusal,video()['error']
    mark=len(calls())
    click('video-browser-vivaldi', effect=analyze_started)
    wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse navigateur absente')
    probes=[c for c in calls()[mark:] if is_probe(c)]
    assert probes and cookie_source(probes[-1])=='vivaldi',probes
    assert url_arguments(probes[-1])==['https://www.instagram.com/reels/SyntheticReel2/'],probes[-1]
    assert '#' not in str(probes[-1]['args']) and '?' not in str(probes[-1]['args']),probes[-1]
    close()

    # Refus d'audience même authentifié : message lisible, aucune relance
    # automatique et aucun téléchargement lancé.
    open_dialog();fill('video-url','https://www.instagram.com/reels/denied/')
    click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus Instagram non rendu')
    mark=len(calls())
    click('video-browser-edge', effect=analyze_started)
    wait(lambda:video() and video()['request'] is None and video()['error'] in access_denied,'Échec authentifié illisible')
    assert video()['browser_retry'] is True and video()['browser_authorized'] is False,video()
    attempts=[c for c in calls()[mark:] if is_probe(c)]
    assert len(attempts)==1 and cookie_source(attempts[0])=='edge',attempts
    time.sleep(.6)
    assert video()['request'] is None and video()['error'] in access_denied and not files(),(
        'Relance automatique ou import après refus',video())
    snapshot('video-browser-panel','video-browser-edge')
    f.capture('instagram-browser-denied')
    close()

    # Changer l'URL annule la relance en cours et efface le consentement.
    open_dialog();fill('video-url','https://www.instagram.com/reels/delayed-probe')
    click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus Instagram non rendu')
    click('video-browser-firefox', effect=analyze_started)
    wait(lambda:video() and video()['request'] is not None and video()['phase']=='probe','Relance non démarrée')
    observed=time.monotonic()
    click('video-url', effect=focused('url'));time.sleep(.1);f.key('End');f.xdo('type','--clearmodifiers','--delay',1,'x')
    wait(lambda:video()['url']=='https://www.instagram.com/reels/delayed-probex','URL non changée')
    wait(lambda:video()['request'] is None,'Relance non annulée')
    assert video()['browser_retry'] is False and video()['browser'] is None \
        and video()['browser_authorized'] is False,video()
    remaining=observed+5.2-time.monotonic()
    if remaining>0: time.sleep(remaining)
    assert video()['info'] is None and video()['error'] is None and video()['phase']=='idle' \
        and video()['url']=='https://www.instagram.com/reels/delayed-probex',('Résultat tardif',video())
    close()

    # Rouvrir la même URL ne réutilise jamais le consentement précédent : le
    # dernier navigateur qui a marché pour Instagram (Vivaldi) est seulement
    # présélectionné, rien ne part avant un clic.
    mark=len(calls())
    open_dialog();fill('video-url',instagram);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus Instagram non rendu')
    assert video()['browser_retry'] is True and video()['browser']=='vivaldi',video()
    assert video()['video_sites']=={'instagram':{'browser':'vivaldi','profile':False,'always':False}},video()
    assert not [c for c in calls()[mark:] if cookie_source(c) is not None],'Consentement navigateur réutilisé'
    assert url_arguments(instagram_calls()[-1])==[instagram],instagram_calls()[-1]
    # Repli local : même sélecteur que le trombone, sans envoi ni import.
    picker=f.profile/'preview-attachment-picker.json';picker.unlink(missing_ok=True)
    click('video-attach-local');wait(lambda:video() is None,'Repli local sans fermeture')
    assert picker.is_file(),'Sélecteur de fichiers non ouvert'
    chosen_picker=json.loads(picker.read_text())
    assert chosen_picker['room']=='!preview-0:sion.test',chosen_picker
    assert not files(),'Repli local a ajouté un fichier sans choix'
    f.capture('instagram-attach-local')

    # TikTok, navigateur à plusieurs profils : la liste s'affiche et rien ne
    # part avant le clic sur un profil. Le profil qui marche est retenu pour
    # TikTok seulement, et « Toujours » fait passer la vidéo TikTok suivante
    # directement par lui, sans essai anonyme ni question.
    tiktok='https://www.tiktok.com/@sion.test/video/7300000000000000001'
    tiktok_refusal={'TikTok demande une connexion pour cette publication.',
                    'TikTok requires a login for this post.'}
    travail='brave:/nonexistent-sion-test/brave/Travail'
    open_dialog();fill('video-url',tiktok);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus TikTok non rendu')
    assert video()['error'] in tiktok_refusal,video()['error']
    assert video()['browser_site']=='tiktok' and video()['browser'] is None,video()
    assert video()['browser_always'] is False,video()
    mark=len(calls())
    click('video-browser-brave', effect=lambda:video()['browser']=='brave')
    layout=snapshot('video-browser-profile-0','video-browser-profile-1','video-browser-always')
    assert 'video-browser-profile-2' not in layout,'Profil en trop dans la liste'
    time.sleep(.4)
    assert not [c for c in calls()[mark:] if cookie_source(c) is not None],'Cookies lus avant le choix du profil'
    f.capture('tiktok-profiles')
    click('video-browser-always', effect=lambda:video()['browser_always'] is True)
    click('video-browser-profile-1', effect=analyze_started)
    wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse TikTok absente')
    probes=[c for c in calls()[mark:] if is_probe(c)]
    assert len(probes)==1 and cookie_source(probes[0])==travail,probes
    assert [a for a in probes[0]['args'] if 'tiktok.com' in str(a)]==[tiktok],probes[0]
    assert video()['video_sites']=={'instagram':{'browser':'vivaldi','profile':False,'always':False},
                                   'tiktok':{'browser':'brave','profile':True,'always':True}},video()
    snapshot('video-browser-using','video-browser-change')
    close()
    second='https://www.tiktok.com/@sion.test/video/7300000000000000002'
    mark=len(calls())
    open_dialog();fill('video-url',second);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse « Toujours » absente')
    probes=[c for c in calls()[mark:] if is_probe(c)]
    assert len(probes)==1 and cookie_source(probes[0])==travail,('une seule sonde, avec le profil retenu',probes)
    assert video()['browser_auto'] is True and video()['error'] is None,video()
    layout=snapshot('video-browser-using','video-browser-change')
    assert 'video-browser-panel' not in layout,'Question reposée malgré « Toujours »'
    f.capture('tiktok-always')
    # « Changer » rouvre le choix sans rien relancer.
    mark=len(calls())
    click('video-browser-change', effect=lambda:video()['info'] is None)
    snapshot('video-browser-panel','video-browser-brave')
    time.sleep(.4)
    assert not calls()[mark:],('« Changer » a relancé yt-dlp',calls()[mark:])
    close()
    # Instagram n'a pas « Toujours » : son refus repose la question.
    mark=len(calls())
    open_dialog();fill('video-url',instagram);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus Instagram non rendu')
    assert not [c for c in calls()[mark:] if cookie_source(c) is not None],'Profil TikTok utilisé pour Instagram'
    close()
    # X sert aux visiteurs sans compte une « pierre tombale » muette pour un
    # tweet sensible ou restreint, que yt-dlp traduit en « No video could be
    # found in this tweet » : le choix du navigateur s'ouvre, avec le titre
    # prudent (réservé aux comptes connectés, ou sans vidéo), sans cookies
    # lus ni jargon de yt-dlp affiché.
    tweet='https://x.com/sion_test/status/2134728555065991668?s=20'
    mark=len(calls())
    open_dialog();fill('video-url',tweet);click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['error'] and video()['request'] is None,'Refus X non rendu')
    assert video()['error'] in {'X demande une connexion pour cette publication.',
                                'X requires a login for this post.'},video()['error']
    assert video()['browser_site']=='x' and video()['browser_hidden'] is True,video()
    # (Bornes périmées gardées par preview-layout.json : l'absence du
    # bandeau d'erreur se vérifie sur la capture.)
    snapshot('video-browser-panel','video-browser-title','video-browser-firefox')
    assert not [c for c in calls()[mark:] if cookie_source(c) is not None],'Cookies lus sans choix pour X'
    f.capture('x-hidden-tweet')
    close()
    # Paramètres › Modèles et outils : les deux sites retenus, sans nom ni
    # dossier de profil dans les préférences lisibles. « Toujours » se
    # décoche depuis la ligne, « Oublier » n'efface que son site.
    def sites(): return f.load('preferences.json').get('video_sites',{})
    # (Hors « video-* », `click` ne vérifie pas d'effet : attentes explicites,
    # les préférences s'écrivent 500 ms après le dernier changement.)
    click('profile-settings')
    wait(lambda:'settings-nav-tools' in f.load('preview-layout.json'),'Paramètres non ouverts')
    click('settings-nav-tools')
    snapshot('settings-video-site-instagram-forget','settings-video-site-tiktok-always','settings-video-site-tiktok-forget')
    f.capture('video-sites-settings')
    wait(lambda:sites().get('tiktok',{}).get('always') is True,'TikTok non retenu avec « Toujours »')
    assert sites()['instagram']['always'] is False,sites()
    click('settings-video-site-tiktok-always')
    wait(lambda:sites()['tiktok']['always'] is False,'« Toujours » TikTok non décoché')
    click('settings-video-site-instagram-forget')
    wait(lambda:set(sites())=={'tiktok'},'Instagram non oublié')
    time.sleep(.6)
    f.capture('video-sites-settings-after')
    f.key('Escape');wait(lambda:'settings-nav-tools' not in f.load('preview-layout.json'),'Paramètres non fermés')

    # Vidéo longue : aucune plage à saisir avant le téléchargement ; la vidéo
    # entière s'ouvre dans le découpeur, et l'extrait se choisit au glisser.
    open_dialog();probe('https://sion.test/long')
    layout=f.load('preview-layout.json')
    assert 'video-start' not in layout and 'video-end' not in layout,'Champs Début/Fin encore affichés'
    geometry('long-video-formats')
    click('video-download', effect=downloading)
    wait(trimmer_ready,'Découpeur absent pour la vidéo longue',30)
    wait(lambda:trim().get('wave') is not None,'Forme d’onde absente')
    full=trim()['duration'];assert full>30 and trim()['start']==0 and abs(trim()['end']-full)<0.01,trim()
    wait(lambda:'board-trim-left' in f.load('preview-layout.json'),'Poignées absentes')
    layout=f.load('preview-layout.json')
    assert 'board-trim-zoom' not in layout and 'board-trim-overview' in layout,'Une piste et sa mini-carte attendues'
    lane=layout['board-trim-lane']
    drag('board-trim-left',lane[2]*5/full)
    wait(lambda:trim()['start']>2,'Début non déplacé')
    assert abs(trim()['cursor']-trim()['start'])<.01,('Le curseur ne suit pas le début',trim())
    drag('board-trim-right',-lane[2]*20/full)
    wait(lambda:trim()['end']<full-10,'Fin non déplacée')
    assert abs(trim()['cursor']-trim()['end'])<.01,('Le curseur ne suit pas la fin',trim())
    def point_lane(seconds):
        lane=f.load('preview-layout.json')['board-trim-lane'];view=trim()['view']
        x=lane[0]+lane[2]*(seconds-view[0])/(view[1]-view[0])
        f.xdo('mousemove','--window',window,round(x),round(lane[1]+lane[3]/2))
    # Un clic pose le curseur et rend le clavier au découpeur : I fixe le
    # début, Maj+→ avance d'une seconde, O fixe la fin.
    target=trim()['start']+(trim()['end']-trim()['start'])*.4
    point_lane(target);f.xdo('click',1)
    wait(lambda:abs(trim()['cursor']-target)<.6,'Clic sans curseur')
    cursor=trim()['cursor']
    f.key('i');wait(lambda:abs(trim()['start']-cursor)<.01,'I ne fixe pas le début')
    f.key('shift+Right');f.key('shift+Right')
    wait(lambda:abs(trim()['cursor']-(cursor+2))<.01,'Maj+→ ne déplace pas le curseur')
    f.key('o');wait(lambda:abs(trim()['end']-(cursor+2))<.01,'O ne fixe pas la fin')
    # Molette sur la piste : zoom autour du pointeur et cadre dans la
    # mini-carte ; « Tout voir » revient à toute la vidéo.
    point_lane(cursor+1);f.xdo('click',4);f.xdo('click',4)
    wait(lambda:trim().get('zoomed') is True,'La molette ne zoome pas')
    wait(lambda:'board-trim-viewport' in f.load('preview-layout.json'),'Cadre de la vue absent de la mini-carte')
    f.capture('long-video-zoomed')
    zoomed=trim()['view']
    f.click('board-trim-zoom-all')
    wait(lambda:trim().get('zoomed') is False,'« Tout voir » sans effet')
    # Décoché, « Tout voir » rend le zoom réglé à la molette, tel quel.
    f.click('board-trim-zoom-all')
    wait(lambda:trim().get('zoomed') is True,'« Tout voir » décoché ne rezoome pas')
    assert all(abs(a-b)<.01 for a,b in zip(trim()['view'],zoomed)),('Zoom non conservé',zoomed,trim()['view'])
    f.key('0')
    wait(lambda:trim().get('zoomed') is False,'La touche 0 ne montre pas tout')
    # Depuis la vue entière, un seul + va droit au zoom mémorisé.
    f.click('board-trim-zoom-in')
    wait(lambda:trim().get('zoomed') is True,'Le + ne zoome pas depuis la vue entière')
    assert all(abs(a-b)<.01 for a,b in zip(trim()['view'],zoomed)),('Le + ignore le zoom mémorisé',zoomed,trim()['view'])
    f.key('0')
    wait(lambda:trim().get('zoomed') is False,'La touche 0 ne montre pas tout')
    # Maintenir une poignée sans bouger : loupe de 3 s autour du bord,
    # refermée au relâché, sans rien changer à la sélection.
    before=(trim()['start'],trim()['end'])
    handle=f.load('preview-layout.json')['board-trim-right']
    f.xdo('mousemove','--window',window,round(handle[0]+handle[2]/2),round(handle[1]+handle[3]/2))
    f.xdo('mousedown',1)
    wait(lambda:trim().get('loupe') is True and abs(trim()['view'][1]-trim()['view'][0]-3)<.01,'Loupe absente au maintien')
    f.capture('long-video-loupe')
    f.xdo('mouseup',1)
    wait(lambda:trim().get('loupe') is False and trim().get('zoomed') is False,'Loupe non refermée')
    assert (trim()['start'],trim()['end'])==before,('La loupe a changé la sélection',before,trim())
    # Début tapé dans le relevé (m:ss), appliqué par Entrée.
    f.click('board-trim-start-input');time.sleep(.3);f.key('ctrl+a')
    f.xdo('type','--window',window,'--clearmodifiers','--delay','60','0:03')
    f.key('Return')
    wait(lambda:abs(trim()['start']-3)<.01,'Début tapé non appliqué')
    wait(lambda:(trim().get('inputs') or [None])[0]=='0:03.0','Champ Début non resynchronisé')
    start,end=trim()['start'],trim()['end']
    # « ▶ Lire » part du curseur (posé au début par le temps tapé) jusqu'à la
    # fin de la sélection (intention locale sous Xvfb, sans périphérique).
    audition=f.profile/'preview-sound-audition.json';audition.unlink(missing_ok=True)
    f.click('board-trim-play')
    wait(lambda:json.loads(audition.read_text())['start']==start and json.loads(audition.read_text())['end']==end,'Lecture de la sélection absente')
    attach('long-video-trimmed')
    assert not any('--download-sections' in c.get('args',[]) for c in calls()),'Découpe réseau encore demandée'
    file=files()[0];duration,kinds=media(file['path'])
    assert 'audio' in kinds and abs(duration-(end-start))<0.3,('découpe locale invalide',duration,end-start,kinds)
    click('remove-attachment-'+file['id']);wait(lambda:not files(),'Retrait sans effet')
    wait(no_import_work,'Vidéo du découpeur conservée après « Joindre »')

    # Fermer le découpeur abandonne la vidéo téléchargée.
    open_dialog();probe('https://sion.test/video')
    click('video-download', effect=downloading)
    wait(trimmer_ready,'Découpeur absent',30)
    assert not no_import_work(),'Vidéo du découpeur absente du disque'
    close()
    wait(no_import_work,'Vidéo du découpeur conservée après fermeture')
    assert not files(),'Fermeture du découpeur a ajouté une pièce jointe'


    open_dialog();fill('video-url','https://sion.test/failure');click('video-analyze', effect=analyze_started)
    wait(lambda:video()['error'] and video()['request'] is None,'Erreur non rendue');f.capture('source-error')
    probe('https://sion.test/video');assert video()['error'] is None
    # Edit a URL during an in-flight probe: the probe must have really started,
    # the change must cancel it, and its late result must not repopulate the
    # new address (nor disturb the chat's own URL path exercised after it).
    before_late=video()['late_results']
    mark=len(calls())
    fill('video-url','https://sion.test/delayed-probe')
    click('video-analyze', effect=analyze_started)
    wait(lambda:video() and video()['request'] is not None and video()['phase']=='probe','Sonde non démarrée')
    observed=time.monotonic()
    started=[c for c in calls()[mark:] if is_probe(c)
             and str(c.get('args',[])[-1]).endswith('/delayed-probe')]
    assert started,('Sonde absente du journal',calls()[mark:])
    pid=started[-1]['pid']
    def alive():
        stat=Path('/proc')/str(pid)/'stat'
        return stat.exists() and stat.read_text().split()[2]!='Z'
    assert alive(),'La sonde a déjà rendu son résultat'
    # One real character changes the URL; it must invalidate the running probe.
    click('video-url', effect=focused('url'));time.sleep(.1);f.key('End');f.xdo('type','--clearmodifiers','--delay',1,'x')
    wait(lambda:video()['url']=='https://sion.test/delayed-probex','URL non changée')
    wait(lambda:video()['request'] is None,'Analyse précédente non annulée')
    wait(lambda:not alive(),'Sonde encore active après annulation',10)
    # The cancelled probe would have answered 5 s after it started, i.e. before
    # this observation instant; wait past that and prove no result came back
    # (no state change, no event, address untouched).
    remaining=observed+5.2-time.monotonic()
    if remaining>0: time.sleep(remaining)
    assert video()['late_results']==before_late,('Événement tardif reçu',video())
    assert video()['info'] is None and video()['error'] is None and video()['phase']=='idle' \
        and video()['url']=='https://sion.test/delayed-probex',('Résultat tardif réinjecté',video())
    f.capture('probe-cancelled')
    probe('https://sion.test/video')
    # Slow downloads spawn a child as well: closing and changing scope must reap both.
    for reason in ['close','room','owner']:
        fill('video-url','https://sion.test/slow');
        # Use metadata from a regular probe, then change only the fixture URL via a real probe.
        # The slow branch applies only to download, so analysis remains immediate.
        click('video-analyze', effect=analyze_started);wait(lambda:video() and video()['info'] is not None,'Analyse lente inattendue')
        click('video-download', effect=downloading);wait(lambda:video() and video()['progress']==25,'Téléchargement lent absent')
        f.capture('cancel-'+reason)
        if reason=='close': close()
        elif reason=='room': command(op='scope',room='!preview-1:sion.test')
        else: command(op='owner',user='@other:sion.test')
        wait(lambda:video() is None and no_import_work() and descendants_stopped(),'Import annulé encore actif')
        assert not files(),'Import périmé ajouté à un autre salon/compte'
        if reason=='room':command(op='scope',room='!preview-0:sion.test')
        if reason=='owner':command(op='owner',user=imported['owner'])
        open_dialog();probe('https://sion.test/video')
    close()
    assert no_import_work() and descendants_stopped()
    # Aucune option de navigateur ne doit jamais accompagner un autre hôte :
    # seuls les liens canoniques Instagram et TikTok de ce scénario en portent,
    # les autres URLs restent anonymes.
    def site_url(call):
        return [a for a in call.get('args',[]) if str(a).startswith(
            ('https://www.instagram.com/','https://www.tiktok.com/@'))]
    assert not [c for c in calls() if cookie_source(c) is not None and not site_url(c)],(
        'Option navigateur envoyée hors des sites autorisés',
        [c for c in calls() if cookie_source(c) is not None and not site_url(c)])
    # Fenêtre basse + vrai contenu long : la molette descend, le pied reste
    # fixe, et la barre réelle se peint au survol de sa bande.
    f.xdo('windowsize','--sync',window,800,420)
    wait(lambda: f.bounds('workspace')[2:]==[800.0,420.0], 'Fenêtre non repeinte')
    open_dialog();probe('https://sion.test/long')
    # La sonde remplit la liste après le premier rendu : attendre que la boîte
    # et le pied ne bougent plus, sinon la croissance du corps serait imputée
    # à la molette.
    previous=None
    deadline=time.monotonic()+6
    while time.monotonic()<deadline:
        current=snapshot('video-quality-360','video-import-dialog','video-import-footer')
        state=(current['video-import-dialog'],current['video-import-footer'])
        if state==previous: break
        previous=state
        time.sleep(.35)
    else:
        raise AssertionError(('modale instable',previous))
    before=snapshot('video-url','video-import-body','video-import-footer')
    body=before['video-import-body'];footer=before['video-import-footer']
    wheel_body()
    deadline=time.monotonic()+4
    # Les sondes lisent le handle au rendu : la première trame après la sonde
    # connaît encore l'ancienne géométrie. Un cran de molette force la trame
    # qui publie la course réelle (et c'est le geste testé).
    while time.monotonic()<deadline and course('offset')<=0: time.sleep(.1)
    after=snapshot('video-url','video-import-body','video-import-footer')
    maximum=course('max')
    assert maximum>40,('contenu long sans défilement',maximum,after.get('scroll-max-video-import-body'))
    assert after.get('scroll-offset-video-import-body',[0,0,0,0])[3]>0,(
        'molette sans effet',after.get('scroll-offset-video-import-body'))
    assert 'scroll-thumb-video-import-body' in after,('pouce absent',sorted(after)[:24])
    assert abs(after['video-import-footer'][1]-footer[1])<=1,(
        'pied déplacé',footer,after['video-import-footer'])
    assert after['video-url'][1]<=before['video-url'][1]-2,(
        'contenu non remonté',before['video-url'],after['video-url'])
    f.xdo('mousemove','--window',window,round(body[0]+body[2]-4),round(body[1]+body[3]/2))
    time.sleep(.9)
    ink=bar_ink(f.capture('long-scroll'),body)
    print('barre longue',ink,flush=True)
    assert ink>=20,('barre non peinte',ink,body)
    f.xdo('windowsize','--sync',window,1440,900)
    wait(lambda: f.bounds('workspace')[2:]==[1440.0,900.0], 'Fenêtre non restaurée')
    close()
    report={'formats':True,'unknown_size':True,'native_poster':True,'local_remux':True,'no_auto_send':True,'long_range':True,'error_retry':True,'probe_cancel':True,'download_cancel':True,'room_scope':True,'owner_scope':True,'descendants_reaped':True,'compact_probe':True,'no_phantom_scroll':True,'long_scroll_fixed_footer':True,'instagram_browser_retry':True,'instagram_attach_local':True,'instagram_canonical_url':True,'instagram_browser_denied':True,'site_profile_list':True,'site_always':True,'site_change':True,'site_settings':True,'x_hidden_refusal':True,'auto_import':True,'auto_oversize_confirm':True,'trimmer_full_by_default':True,'trimmer_drag_cut':True,'trimmer_close_cleanup':True}
    (destination/'report.json').write_text(json.dumps(report,indent=2)+'\n')
    print('OK import vidéo : '+json.dumps(report),flush=True)


if __name__=='__main__':
    assert os.environ.get('SION_GPUI_HEADLESS')=='1','Utiliser l’affichage privé'
    binary=Path(os.environ.get('SION_GPUI_BINARY') or ROOT/'src-tauri/target/debug/sion-gpui')
    assert binary.is_file(),f'Binaire absent : {binary}'
    root=ROOT/'sion-gpui/artifacts/video-import-nov10';root.mkdir(parents=True,exist_ok=True)
    source=root/'silent.mkv';shutil.copyfile(MEDIA/'silent-256x128-4s.mkv',source)
    source_vp9=root/'silent-vp9.mkv';shutil.copyfile(MEDIA/'silent-256x128-4s-vp9.mkv',source_vp9)
    long=root/'long.mp4';shutil.copyfile(MEDIA/'long-gop-64x48-40s.mp4',long)
    tone=root/'tone-4s.m4a';shutil.copyfile(MEDIA/'tone-4s.m4a',tone)
    long_tone=root/'tone-40s.m4a';shutil.copyfile(MEDIA/'tone-40s.m4a',long_tone)
    fake=root/'yt-dlp.py';shutil.copyfile(ROOT/'build-scripts/fixtures/chat-video-ytdlp.py',fake);fake.chmod(0o700)
    calls=fake.with_suffix('.calls');calls.write_text('')
    fake.with_suffix('.json').write_text(json.dumps({'video':str(source_vp9),'audio':str(tone),'long_video':str(long),'long_audio':str(long_tone),'log':str(calls)}))
    os.environ['SION_GPUI_TEST_VIDEO']=str(source);os.environ['SION_GPUI_TEST_YTDLP']=str(fake)
    # Tous les navigateurs « présents », quelle que soit la machine de test.
    # (Une valeur vide déjà posée garde la vraie détection, pour une capture.)
    os.environ.setdefault('SION_GPUI_TEST_BROWSERS','firefox,chrome,brave,vivaldi,chromium,edge')
    # Profils fictifs pour Brave seulement : les autres partent d'un clic.
    os.environ.setdefault('SION_GPUI_TEST_BROWSER_PROFILES','brave=Perso,Travail')
    for scenario in ['parity-video-import','parity-video-import-en']:
        destination=root/scenario;destination.mkdir(parents=True,exist_ok=True)
        (destination/'report.json').unlink(missing_ok=True)
        feedback.ui.run_scenario(binary,destination,scenario,exercise=exercise)
