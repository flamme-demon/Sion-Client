#!/usr/bin/env python3
"""Offline yt-dlp substitute for native import tests; no network or audio."""
import json
from pathlib import Path
import os
import shutil
import subprocess
import sys
import time

config = json.loads(Path(__file__).with_suffix('.json').read_text())
args = sys.argv[1:]
record = {'pid': os.getpid(), 'args': args}
log = Path(config['log'])
def note(value):
    with log.open('a') as stream:
        stream.write(json.dumps(value)+'\n')
note(record)
if '--version' in args:
    print('2026.11.10-test')
    sys.exit(0)
url = args[-1]
if 'failure' in url:
    print('Offline fixture: unavailable source', file=sys.stderr)
    sys.exit(1)
if 'slow' in url and '--dump-json' not in args:
    child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])
    note({'parent': os.getpid(), 'descendant': child.pid})
    print('SION_PROGRESS:'+json.dumps({'bytes': 250, 'total':1000, 'estimate':None}), flush=True)
    time.sleep(60)
if '--dump-json' in args:
    if 'delayed-probe' in url:
        time.sleep(2)
    print(json.dumps({'title':'Voyage et lumière — vidéo de contrôle', 'duration':900 if 'long' in url else 102,
                     'formats':[
                         {'height':360,'vcodec':'avc1','acodec':'aac','filesize':2_000_000,'ext':'mp4'},
                         {'height':720,'vcodec':'vp9','acodec':'opus','filesize':8_000_000,'ext':'webm'},
                         {'height':1080,'vcodec':'av01','acodec':'aac','filesize':250_000_000,'ext':'mp4'},
                         {'height':2160,'vcodec':'av01','acodec':'aac','ext':'mp4'},
                     ]}))
    sys.exit(0)
output = Path(args[args.index('-o')+1].replace('%(ext)s','mkv'))
output.parent.mkdir(parents=True,exist_ok=True)
for percent in [0,25,50,75,100]:
    print('SION_PROGRESS:'+json.dumps({'bytes':percent*10,'total':1000,'estimate':None}),flush=True)
    time.sleep(.12)
shutil.copyfile(config['source'],output)
print('SION_FILE:'+json.dumps(str(output)),flush=True)
