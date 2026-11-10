#!/usr/bin/env python3
"""Exercise the real native URL import with an offline executable on Xvfb."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location('feedback', ROOT/'build-scripts/check-gpui-feedback.py')
feedback = importlib.util.module_from_spec(spec); spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.xdo('windowactivate','--sync',window)
    def video(): return f.status()['video_import']
    def files(): return f.status()['attachments']['files']
    def open_dialog():
        f.click('attach-video')
        f.wait(lambda:video() and video()['ready'] is True and video()['request'] is None,'Détection indisponible')
    def fill(key, text):
        f.click(key); f.key('ctrl+a'); f.xdo('type','--clearmodifiers','--delay',1,text)
        field={'video-url':'url','video-start':'start','video-end':'end'}[key]
        f.wait(lambda:video() and video()[field]==text,'Champ vidéo non mis à jour : '+key)
    def probe(address, enter=False):
        fill('video-url',address)
        if enter: f.key('Return')
        else: f.click('video-analyze')
        f.wait(lambda:video() and video()['info'] is not None and video()['request'] is None,'Analyse absente')
    def geometry(name):
        time.sleep(.3)
        dialog,footer,body=f.bounds('video-import-dialog'),f.bounds('video-import-footer'),f.bounds('video-import-body')
        workspace=f.bounds('workspace')
        assert 490<=dialog[2]<=501 and dialog[3]<=workspace[3]-31,(dialog,workspace)
        assert abs(dialog[0]+dialog[2]/2-workspace[2]/2)<1,dialog
        assert body[1]+body[3]<=footer[1]+1,(body,footer)
        for key in ['video-cancel','video-download']:
            r=f.bounds(key)
            assert r[1]>=footer[1] and r[1]+r[3]<=dialog[1]+dialog[3],(key,r,dialog)
        f.capture(name)
    def close():
        f.key('Escape'); f.wait(lambda:video() is None,'Fermeture sans effet')
    def command(**value):
        sequence=time.time_ns(); value['_sequence']=sequence
        path=f.profile/'preview-attachment-command.json'; temp=path.with_suffix('.tmp');temp.write_text(json.dumps(value));temp.replace(path)
        f.wait(lambda:f.load('preview-attachment-command-done.json')['sequence']==sequence,'Commande non traitée')
        frame=f.load('preview-attachment-command-done.json')['frame']
        f.wait(lambda:f.status()['frame']>=frame,'Rendu non achevé')
    calls_path=Path(os.environ['SION_GPUI_TEST_YTDLP']).with_suffix('.calls')
    def calls(): return [json.loads(x) for x in calls_path.read_text().splitlines()]
    def no_import_work(): return not any((f.profile/'drafts').glob('video-import-*'))
    def descendants_stopped():
        for record in calls():
            for key in ['descendant']:
                if key in record:
                    proc=Path('/proc')/str(record[key])/'stat'
                    if proc.exists() and proc.read_text().split()[2]!='Z': return False
        return True

    open_dialog();probe('https://sion.test/video',enter=True)
    assert video()['height']==720 and video()['info']['options'][-1]['size']==0
    geometry('formats-wide')
    if log.stem.endswith('-en'):
        close();(destination/'report.json').write_text(json.dumps({'english':True,'formats':4}));return
    for width,height in [(950,650),(800,650)]:
        f.xdo('windowsize','--sync',window,width,height);geometry(f'formats-{width}')
    f.xdo('windowsize','--sync',window,1440,900)
    f.click('video-quality-360');f.wait(lambda:video()['height']==360,'Choix de résolution sans effet')
    f.click('video-download')
    f.wait(lambda:video() and video()['phase']=='download' and video()['progress'] is not None,'Progression absente')
    assert not files(),'Envoi ou ajout avant la fin du téléchargement'
    f.wait(lambda:video() is None and len(files())==1 and files()[0]['stage']=='ready','Vidéo non ajoutée au brouillon')
    imported=files()[0]
    assert imported['owned'] and imported['thumbnail'] and imported['width']==256
    assert Path(imported['path']).read_bytes()==Path(os.environ['SION_GPUI_TEST_VIDEO']).read_bytes(),'Réencodage inutile'
    assert not (f.profile/'preview-draft-send.json').exists(),'Import envoyé automatiquement'
    f.capture('imported-draft')
    f.click('remove-attachment-'+imported['id']);f.wait(lambda:not files(),'Retrait sans effet')
    f.wait(lambda:not Path(imported['path']).exists(),'Fichier privé conservé après retrait')

    open_dialog();probe('https://sion.test/long')
    f.click('video-download');f.wait(lambda:video()['error'] is not None,'Plage invalide acceptée')
    fill('video-start','10:00');fill('video-end','10:35');geometry('long-video-range')
    f.click('video-download');f.wait(lambda:video() is None and len(files())==1 and files()[0]['stage']=='ready','Extrait non importé')
    assert any('*600-635' in c.get('args',[]) for c in calls()),'Plage perdue dans la commande'
    file=files()[0];f.click('remove-attachment-'+file['id']);f.wait(lambda:not files(),'Retrait sans effet')

    open_dialog();fill('video-url','https://sion.test/failure');f.click('video-analyze')
    f.wait(lambda:video()['error'] and video()['request'] is None,'Erreur non rendue');f.capture('source-error')
    probe('https://sion.test/video');assert video()['error'] is None
    # Edit a URL during an in-flight probe; its result cannot repopulate the new URL.
    fill('video-url','https://sion.test/delayed-probe');f.click('video-analyze')
    fill('video-url','https://sion.test/another')
    f.wait(lambda:video()['request'] is None,'Analyse précédente non annulée')
    time.sleep(2.2);assert video()['info'] is None
    probe('https://sion.test/video')
    # Slow downloads spawn a child as well: closing and changing scope must reap both.
    for reason in ['close','room','owner']:
        fill('video-url','https://sion.test/slow');
        # Use metadata from a regular probe, then change only the fixture URL via a real probe.
        # The slow branch applies only to download, so analysis remains immediate.
        f.click('video-analyze');f.wait(lambda:video() and video()['info'] is not None,'Analyse lente inattendue')
        f.click('video-download');f.wait(lambda:video() and video()['progress']==25,'Téléchargement lent absent')
        f.capture('cancel-'+reason)
        if reason=='close': close()
        elif reason=='room': command(op='scope',room='!preview-1:sion.test')
        else: command(op='owner',user='@other:sion.test')
        f.wait(lambda:video() is None and no_import_work() and descendants_stopped(),'Import annulé encore actif')
        assert not files(),'Import périmé ajouté à un autre salon/compte'
        if reason=='room':command(op='scope',room='!preview-0:sion.test')
        if reason=='owner':command(op='owner',user=imported['owner'])
        open_dialog();probe('https://sion.test/video')
    close()
    assert no_import_work() and descendants_stopped()
    report={'formats':True,'unknown_size':True,'native_poster':True,'fitting_bytes_unchanged':True,'no_auto_send':True,'long_range':True,'error_retry':True,'probe_cancel':True,'download_cancel':True,'room_scope':True,'owner_scope':True,'descendants_reaped':True}
    (destination/'report.json').write_text(json.dumps(report,indent=2)+'\n')
    print('OK import vidéo : '+json.dumps(report),flush=True)


if __name__=='__main__':
    assert os.environ.get('SION_GPUI_HEADLESS')=='1','Utiliser l’affichage privé'
    root=ROOT/'sion-gpui/artifacts/video-import-nov10';root.mkdir(parents=True,exist_ok=True)
    source=root/'silent.mkv'
    subprocess.run(['ffmpeg','-v','error','-nostdin','-threads','1','-filter_threads','1','-f','lavfi','-i','testsrc2=size=256x128:rate=12','-t','4','-an','-c:v','ffv1','-threads','1','-y',str(source)],check=True,timeout=30)
    fake=root/'yt-dlp.py';shutil.copyfile(ROOT/'build-scripts/fixtures/chat-video-ytdlp.py',fake);fake.chmod(0o700)
    calls=fake.with_suffix('.calls');calls.write_text('')
    fake.with_suffix('.json').write_text(json.dumps({'source':str(source),'log':str(calls)}))
    os.environ['SION_GPUI_TEST_VIDEO']=str(source);os.environ['SION_GPUI_TEST_YTDLP']=str(fake)
    for scenario in ['parity-video-import','parity-video-import-en']:
        destination=root/scenario;destination.mkdir(parents=True,exist_ok=True)
        (destination/'report.json').unlink(missing_ok=True)
        feedback.ui.run_scenario(ROOT/'src-tauri/target/debug/sion-gpui',destination,scenario,exercise=exercise)
