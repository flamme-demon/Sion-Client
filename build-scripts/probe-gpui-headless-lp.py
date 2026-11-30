#!/usr/bin/env python3
"""Run GUI checks on a private X server with software Vulkan.

Xvfb and the Lavapipe ICD may be installed or supplied through
SION_GPUI_XVFB / SION_GPUI_TEST_VULKAN. Nothing is installed by this runner.
The test mouse and focus belong to this server, independently of the desktop.
"""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

ROOT=Path(__file__).resolve().parent.parent

def main():
    command=sys.argv[1:]
    if command[:1]==["--"]:command=command[1:]
    if not command:raise SystemExit("Commande de contrôle manquante")
    cached=ROOT/"sion-gpui/artifacts/headless-tools"
    xvfb=os.environ.get("SION_GPUI_XVFB") or shutil.which("Xvfb") or (str(cached/"usr/bin/Xvfb") if (cached/"usr/bin/Xvfb").is_file() else None)
    vulkan=os.environ.get("SION_GPUI_TEST_VULKAN") or (str(cached/"lvp.json") if (cached/"lvp.json").is_file() else None)
    if not xvfb or not vulkan:raise SystemExit("Fournir Xvfb et un ICD Vulkan logiciel pour isoler les contrôles")
    with tempfile.TemporaryDirectory(prefix="sion-gpui-display-") as temporary:
        directory=Path(temporary);(directory/"bin").mkdir()
        # A private server needs no window manager. Direct focus provides the
        # same foreground-key checks without EWMH's windowactivate request.
        wrapper=directory/"bin/xdotool"
        real_xdotool=shutil.which("xdotool")
        wrapper.write_text("#!/usr/bin/env python3\nimport os,sys\na=sys.argv[1:]\nif a and a[0]=='windowactivate':a[0]='windowfocus'\nos.execv("+repr(real_xdotool)+",['xdotool',*a])\n")
        wrapper.chmod(0o755)
        # Priorité normale : le harnais officiel lance `nice -n 15` ; sous
        # charge, cela affame le processus et gonfle toutes les durées.
        if os.environ.get("SION_PROBE_NICE") == "0":
            shim = directory/"bin/nice"
            shim.write_text("#!/bin/sh\nwhile [ \"$1\" = \"-n\" ]; do shift 2; done\nexec \"$@\"\n")
            shim.chmod(0o755)
        display=next(n for n in range(90,190) if not Path(f"/tmp/.X11-unix/X{n}").exists() and not Path(f"/tmp/.X{n}-lock").exists())
        environment=dict(os.environ,DISPLAY=f":{display}",XDG_SESSION_TYPE="x11",VK_DRIVER_FILES=vulkan,VK_ICD_FILENAMES=vulkan,LP_NUM_THREADS=os.environ.get("SION_PROBE_LP_THREADS","1"),MANGOHUD="0",ENABLE_VKBASALT="0",DISABLE_LSFGVK="1",PATH=str(directory/"bin")+os.pathsep+os.environ["PATH"],SION_GPUI_HEADLESS="1")
        environment.pop("WAYLAND_DISPLAY",None)
        with (directory/"xvfb.log").open("w") as log:
            server=subprocess.Popen([xvfb,f":{display}","-screen","0","1920x1080x24","-nolisten","tcp","-noreset"],stdout=log,stderr=log,env=environment,start_new_session=True)
            try:
                deadline=time.monotonic()+10
                while time.monotonic()<deadline and server.poll() is None:
                    if Path(f"/tmp/.X11-unix/X{display}").exists():break
                    time.sleep(.05)
                else:raise RuntimeError((directory/"xvfb.log").read_text())
                print(f"Affichage de test isolé : :{display} ; rendu logiciel",flush=True)
                return subprocess.call(command,env=environment,cwd=ROOT)
            finally:
                if server.poll() is None:
                    os.killpg(server.pid,signal.SIGTERM)
                    try:server.wait(timeout=5)
                    except subprocess.TimeoutExpired:server.kill();server.wait()

if __name__=="__main__":raise SystemExit(main())
