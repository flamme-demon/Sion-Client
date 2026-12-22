#!/usr/bin/env python3
"""Offline yt-dlp substitute for native import tests; no network or audio.

The production probe asks for a compact projection (`--simulate --print`) so a
real run stays far below the 8 MiB output cap; the old `--dump-json` form is
still answered, padded past the cap unless SION_GPUI_TEST_YTDLP_DUMP=compact,
so a build that regressed to the full dump fails the same way the user's Short
did. The client now downloads each stream separately and joins them itself, so
the substitute writes the real fixture files on disk (never a merged path) and
answers both invocations: `video.%(ext)s` and `audio.%(ext)s`.

The same substitute simulates Instagram's and TikTok's anonymous login
refusals, X's silent tombstone for a tweet hidden from logged-out visitors, a synthetic `/reel/denied/` refusal even with browser cookies, and a
successful probe when `--cookies-from-browser` is present. No real cookie, profile or network access
is involved.
"""
import json
from pathlib import Path
import os
import shutil
import subprocess
import sys
import time
from urllib.parse import urlsplit

config_path = Path(os.environ.get('SION_GPUI_TEST_YTDLP_CONFIG') or Path(__file__).with_suffix('.json'))
config = json.loads(config_path.read_text())
args = sys.argv[1:]


def option(name):
    return args[args.index(name) + 1] if name in args else None


browser = option('--cookies-from-browser')
record = {'pid': os.getpid(), 'args': args, 'browser': browser,
          'no_cache_dir': '--no-cache-dir' in args}
log = Path(config['log'])
if browser is not None:
    browser_id = browser.split(':', 1)[0]
    if browser_id not in {'firefox', 'chrome', 'brave', 'vivaldi', 'chromium', 'edge'}:
        print('Offline fixture: unexpected browser identifier', file=sys.stderr)
        sys.exit(2)
def note(value):
    with log.open('a') as stream:
        stream.write(json.dumps(value)+'\n')
note(record)
if '--version' in args:
    # Premier lancement réel de yt-dlp : 1 à 2 s avant de répondre.
    time.sleep(float(config.get('version_delay', 0)))
    print('2026.11.10-test')
    sys.exit(0)
url = args[-1]
parts = urlsplit(url)
instagram = (parts.scheme == 'https'
             and parts.hostname in {'instagram.com', 'www.instagram.com', 'm.instagram.com'}
             and parts.path.startswith(('/p/', '/reel/', '/reels/')))
segments = [part for part in parts.path.split('/') if part]
shortcode = segments[1] if len(segments) > 1 else 'SyntheticReel1'
if instagram and browser is None:
    # Première sonde anonyme : texte exact du refus d'audience observé.
    # Aucun cookie ni profil réel n'intervient ici.
    print(f"ERROR: [Instagram] {shortcode}: This content isn't available to everyone: "
          "It can't be seen by certain audiences.", file=sys.stderr)
    sys.exit(1)
if instagram and 'denied' in url:
    # Même avec navigateur, l'extracteur refuse : le client ne doit jamais
    # afficher ce stderr ni la valeur sentinelle.
    print(f"ERROR: [Instagram] {shortcode}: This content isn't available to everyone: "
          "It can't be seen by certain audiences. cookie=SION_COOKIE_SECRET_9f3a",
          file=sys.stderr)
    sys.exit(1)
tiktok = (parts.scheme == 'https'
          and parts.hostname in {'tiktok.com', 'www.tiktok.com', 'vm.tiktok.com', 'vt.tiktok.com'})
if tiktok and browser is None:
    # Refus TikTok tel que le formule yt-dlp (`raise_login_required`), avec
    # l'indice de cookies qu'il ajoute toujours.
    print(f"ERROR: [TikTok] {segments[-1] if segments else '0'}: This post may not be comfortable "
          "for some audiences. Log in for access. Use --cookies-from-browser or --cookies for the "
          "authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp"
          "  for how to manually pass cookies", file=sys.stderr)
    sys.exit(1)
x_status = (parts.scheme == 'https'
            and parts.hostname in {'x.com', 'www.x.com', 'twitter.com', 'www.twitter.com'}
            and '/status/' in parts.path)
if x_status and browser is None:
    # Pierre tombale muette que X sert aux visiteurs sans compte pour un
    # tweet sensible ou restreint : yt-dlp ne cite ni connexion ni cookies.
    print(f"ERROR: [twitter] {segments[-1] if segments else '0'}: No video could be found in this tweet",
          file=sys.stderr)
    sys.exit(1)
if 'failure' in url:
    print('Offline fixture: unavailable source', file=sys.stderr)
    sys.exit(1)
probe = '--simulate' in args and '--print' in args
if 'slow' in url and not probe and '--dump-json' not in args:
    child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])
    note({'parent': os.getpid(), 'descendant': child.pid})
    print('SION_PROGRESS:'+json.dumps({'bytes': 250, 'total':1000, 'estimate':None}), flush=True)
    time.sleep(60)


def formats():
    """The five formats the checks rely on, in yt-dlp's least-to-most order."""
    audio_size = 50_000_000 if 'huge-audio' in url else 1_500_000
    entries = [
        {'height':360,'vcodec':'avc1','acodec':'aac','filesize':2_000_000,'ext':'mp4'},
        {'height':720,'vcodec':'vp9','acodec':'opus','filesize':8_000_000,'ext':'webm'},
        {'height':1080,'vcodec':'av01','acodec':'aac','filesize':250_000_000,'ext':'mp4'},
        # Unknown size: yt-dlp omits the fields, or prints null with
        # --output-na-placeholder. Both must read as "unknown", never as 0-byte
        # media that would be preferred.
        {'height':2160,'vcodec':'av01','acodec':'aac','ext':'mp4','filesize':None,'filesize_approx':None},
        {'vcodec':'none','acodec':'opus','filesize':audio_size,'ext':'webm'},
    ]
    for index, entry in enumerate(entries):
        entry['url'] = f'https://media.sion.test/format-{index}'
    if 'oversize' in url:
        # Tous les formats connus dépassent le plafond de 20 Mio du contrôle :
        # l'import automatique doit rendre la main à la liste de qualités.
        for entry in entries:
            if entry.get('filesize'):
                entry['filesize'] = 250_000_000
    if 'noheight' in url:
        entries = [
            {'vcodec':'vp9','acodec':'none','tbr':900,'ext':'webm','url':'https://media.sion.test/noheight-video'},
            {'vcodec':'none','acodec':'opus','filesize':400_000,'ext':'webm','url':'https://media.sion.test/noheight-audio'},
        ]
    return entries


def metadata():
    value = {'title':'Voyage et lumière — vidéo de contrôle',
             'duration':400 if ('long' in url or 'huge-audio' in url) else 102,
             'formats':formats()}
    if 'noduration' in url:
        value['duration'] = None
    return value


if probe:
    template = args[args.index('--print')+1]
    expected = '"formats":%(formats.:.{height,vcodec,acodec,ext,filesize,filesize_approx,abr,tbr,vbr,url})j'
    if '--simulate' not in args or expected not in template \
            or '"title":%(title)j' not in template \
            or '--output-na-placeholder' not in args \
            or args[args.index('--output-na-placeholder')+1] != 'null':
        print('Offline fixture: unexpected probe projection', file=sys.stderr)
        sys.exit(2)
    if 'delayed-probe' in url:
        # Long enough that the URL change in the check happens while the probe
        # is still running; cancellation must kill it.
        time.sleep(5)
    if 'warn' in url:
        # yt-dlp can precede the payload with a warning line; the client must
        # find the JSON line rather than fail on the first one.
        print('WARNING: [sion-test] synthetic extractor warning')
    print(json.dumps(metadata()))
    sys.exit(0)
if '--dump-json' in args:
    if 'delayed-probe' in url:
        # Long enough that the URL change in the check happens while this
        # probe is still running; cancellation must kill it.
        time.sleep(5)
    value = metadata()
    if 'noheight' in url:
        value['formats'] = formats()
    if os.environ.get('SION_GPUI_TEST_YTDLP_DUMP', 'padded') != 'compact':
        # A real Short dumps 11.6 MB of formats and automatic captions, over
        # the client's 8 MiB cap: reproduce that shape instead of a small dump.
        value['automatic_captions'] = {'en': [{'ext': 'json3', 'data': 'x' * (9 * 1024 * 1024)}]}
    print(json.dumps(value))
    sys.exit(0)
template = Path(args[args.index('-o')+1])
prefix = template.name.split('.')[0]
if prefix == 'audio':
    source = Path(config['long_audio'] if 'long' in url else config['audio'])
else:
    source = Path(config['combined']) if 'combined' in url else Path(config['long_video'] if 'long' in url else config['video'])
output = template.with_name(template.name.replace('%(ext)s', source.suffix.lstrip('.')))
output.parent.mkdir(parents=True, exist_ok=True)
for percent in [0,25,50,75,100]:
    print('SION_PROGRESS:'+json.dumps({'bytes':percent*10,'total':1000,'estimate':None}),flush=True)
    time.sleep(.12)
shutil.copyfile(source, output)
