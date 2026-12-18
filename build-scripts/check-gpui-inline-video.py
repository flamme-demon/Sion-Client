#!/usr/bin/env python3
"""Exercise the real in-message GPUI player on private Xvfb/software Vulkan.

Local, silent fixture only: no Matrix session, microphone or playback device.
"""
import importlib.util
import argparse
import json
import os
from pathlib import Path
import subprocess
import time
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", choices=["native"], default="native")
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui",
                        help="binaire GPUI à éprouver (archive extraite)")
    parser.add_argument("--fixture", type=Path, help="vidéo fixture déjà produite (défaut : build-scripts/fixtures/media/inline-320x180-40s.mkv)")
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    destination = ROOT / "sion-gpui/artifacts/inline-video-nov9" / args.backend
    destination.mkdir(parents=True, exist_ok=True)
    video = args.fixture or ROOT / "build-scripts/fixtures/media/inline-320x180-40s.mkv"
    if not video.is_file():
        raise SystemExit(f"Fixture vidéo absente : {video}")
    os.environ["SION_GPUI_PREVIEW_VIDEO"] = str(video)
    report = {}

    def exercise(window, process, log, _):
        f = feedback.Fixture(window, process, log, destination)
        def state():
            return f.status()["inline"]
        def playing():
            s = state()
            return s and s["request"] is None and s["frame"] and s["player_id"]==s["frame_player"]
        def command(action, **fields):
            (f.profile/"preview-inline-command.json").write_text(json.dumps({"action":action,**fields}))
        def measured(key):
            """Borne volatile : chat.rs purge `file-`/`message-` à chaque frame."""
            for _ in range(80):
                try:
                    return f.bounds(key)
                except (KeyError, FileNotFoundError, json.JSONDecodeError):
                    time.sleep(.05)
            raise AssertionError(f"Borne volatile absente : {key}")
        f.wait(lambda: "video-inline-file" in f.load("preview-layout.json"), "Video attachment missing")
        f.wait(lambda: "file-inline-48" in f.load("preview-layout.json"), "Attachment row missing")
        before = measured("file-inline-48")
        f.click("video-inline-file")
        f.wait(playing, "Video did not open inside its message")
        assert not state()["popup_player"] and state()["native"] is True, state()
        assert state()["visible"] and not state()["fullscreen"]
        assert measured("file-inline-48") == before, "Starting playback changed the virtual row height"
        assert measured("message-inline-49")[1] >= before[1]+before[3], "Next message overlaps the video"
        report["initial"] = state()
        pictures = []
        for i in range(3):
            path = f.capture(f"playing-{i}")
            x,y,w,h = f.bounds("inline-surface-row")
            with Image.open(path) as image:
                pictures.append(image.convert("RGB").crop((int(x+10),int(y+40),int(x+w-10),int(y+h-65))).tobytes())
            time.sleep(.15)
        assert len(set(pictures)) > 1, "The displayed frames do not change"
        f.click("inline-pause-row")
        f.wait(lambda:state()["paused"], "Pause did not apply")
        f.key("space")
        f.wait(lambda:not state()["paused"],"Space did not resume the focused video")
        f.key("space")
        f.wait(lambda:state()["paused"],"Space did not pause the focused video")
        position = state()["position"]
        time.sleep(.4)
        f.click("inline-mute-row")
        assert state()["gain"] == 0 and abs(state()["position"]-position) <= 40, state()
        f.click("inline-mute-row")
        assert state()["gain"] == 1, "Mute did not restore the previous volume"
        b = f.bounds("inline-volume-row")
        f.point(b[0]+b[2]*.4,b[1]+b[3]/2)
        f.xdo("mousedown",1)
        f.xdo("mouseup",1)
        f.wait(lambda:abs(state()["gain"]-.6)<.08,"Volume slider did not apply")
        b = f.bounds("inline-seek-row")
        previous_player = state()["player_id"]
        f.point(b[0]+b[2]*.5,b[1]+b[3]/2)
        f.wait(lambda:state()["thumbnail"],"Silent hover thumbnail missing")
        f.capture("hover-thumbnail")
        f.xdo("mousedown",1)
        f.point(b[0]+b[2]*.7,b[1]+b[3]/2)
        assert state()["player_id"] == previous_player, "Dragging restarted the decoder before release"
        f.xdo("mouseup",1)
        f.wait(lambda:playing() and state()["player_id"] != previous_player,"Seek did not restart at the committed position")
        assert state()["paused"] and 26500 < state()["position"] < 29500, state()
        report["paused_seek"] = state()
        f.capture("paused-seek")
        b=f.bounds("inline-seek-row")
        previous_player=state()["player_id"]
        f.point(b[0]+b[2]*.9,b[1]+b[3]/2)
        f.xdo("mousedown",1)
        f.point(b[0]+b[2]+30,b[1]+b[3]/2)
        f.xdo("mouseup",1)
        f.wait(lambda:playing() and state()["player_id"]!=previous_player,"Seek to the final frame did not produce an image")
        assert state()["paused"] and state()["position"]>39500,state()
        report["last_frame_seek"]=state()
        f.capture("end-paused")
        f.click("inline-pause-row")
        # Fin de la vidéo : retour à l'aperçu et à son ▶ rond, sans croix.
        f.wait(lambda:state() is None,"The finished video did not go back to its poster")
        f.wait(lambda:"video-inline-file" in f.load("preview-layout.json"),"Poster play button missing after the end")
        f.capture("ended-poster")
        f.click("video-inline-file")
        f.wait(lambda:playing() and state()["position"]<2000 and not state()["ended"],"Replay did not restart the finished video")
        f.click("inline-pause-row")
        f.wait(lambda:state()["paused"],"Pause after replay failed")
        f.click("inline-fullscreen-row")
        f.wait(lambda:state()["fullscreen"],"Fullscreen did not open")
        f.capture("fullscreen")
        full = f.bounds("inline-surface-full")
        workspace = f.bounds("workspace")
        assert full[2:] == workspace[2:], (full,workspace)
        f.key("Escape")
        f.wait(lambda:not state()["fullscreen"],"Escape did not restore the message player")
        f.xdo("windowsize","--sync",window,760,560)
        f.wait(lambda:f.bounds("workspace")[2:]==[760.,560.],"Small window did not resize")
        f.capture("small")
        area=f.bounds("chat-message-list")
        video_bounds=measured("file-inline-48")
        assert video_bounds[0]+video_bounds[2] <= area[0]+area[2]+1,("Video exceeds its narrow chat pane",video_bounds,area)
        c=f.bounds("inline-controls-row")
        assert 25.<=c[3]<=38.5,("Sion control strip height",c)
        for control in ("inline-pause-row","inline-mute-row","inline-fullscreen-row"):
            b=f.bounds(control)
            assert c[0]<=b[0] and b[0]+b[2]<=c[0]+c[2]+1,(control,b,c)
        # Under 1100 px, Sion intentionally overlays side panels. Use a wide
        # sidebar on a 1200 px window to exercise an actual narrow docked chat.
        f.xdo("windowsize","--sync",window,1200,900)
        command("wide-sidebar")
        f.wait(lambda:f.bounds("workspace")[2]==1200. and f.bounds("channels")[2]>=420.,"Wide sidebar fixture did not apply")
        header=f.bounds("header")
        # Le bouton « membres » n'est plus le dernier de l'en-tête : le menu du
        # salon (⋯) occupe le bord droit. On vise l'icône par sa distance au
        # bord et on vérifie que le panneau s'ouvre, au lieu d'un -22 qui
        # tombait sur le menu.
        for offset in (40, 56, 72):
            f.point(header[0]+header[2]-offset,header[1]+header[3]/2)
            f.xdo("click",1)
            time.sleep(.4)
            try:
                if "zone-right" in f.load("preview-layout.json"):
                    break
            except (FileNotFoundError, json.JSONDecodeError):
                pass
        f.wait(lambda:f.bounds("chat-message-list")[2]<450,"Members did not leave a narrow chat pane")
        f.capture("narrow-pane")
        area=f.bounds("chat-message-list")
        video_bounds=measured("file-inline-48")
        assert video_bounds[0]+video_bounds[2]<=area[0]+area[2]+1,(video_bounds,area)
        c=f.bounds("inline-controls-row")
        for control in ("inline-pause-row","inline-mute-row","inline-fullscreen-row"):
            b=f.bounds(control)
            assert c[0]<=b[0] and b[0]+b[2]<=c[0]+c[2]+1,(control,b,c)
        header=f.bounds("header")
        # Refermer : même icône (le ⋯ occupe le bord droit, comme à l'ouverture).
        for offset in (40, 56, 72):
            f.point(header[0]+header[2]-offset,header[1]+header[3]/2)
            f.xdo("click",1)
            time.sleep(.3)
            try:
                if f.bounds("chat-message-list")[2] > 600:
                    break
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                pass
        f.wait(lambda:f.bounds("chat-message-list")[2]>600,"The member pane did not close")
        command("restore-sidebar")
        f.xdo("windowsize","--sync",window,1440,900)
        f.wait(lambda:f.bounds("workspace")[2:]==[1440.,900.],"Normal window did not restore")
        time.sleep(.3)
        f.click("inline-pause-row")
        f.wait(lambda:not state()["paused"],"Playback did not resume")
        # Move the message out of the virtual viewport; playback has one owner.
        area = f.bounds("chat-message-list")
        f.point(area[0]+area[2]/2,area[1]+area[3]/2)
        f.xdo("click","--repeat",22,"--delay",40,4)
        f.wait(lambda:not state()["visible"],"The offscreen player did not become mini")
        f.wait(lambda:"inline-surface-mini" in f.load("preview-layout.json"),"Mini player missing")
        f.capture("mini")
        assert f.bounds("inline-surface-mini")[2:] == [320.,280.]
        report["mini"] = state()
        f.click("inline-pause-mini")
        f.wait(lambda:state()["paused"],"Mini player controls do not work")
        f.click("channel-row-!preview-1:sion.test")
        f.wait(lambda:state() is None,"Changing channels retained the decoder/session")
        f.click("channel-row-!preview-0:sion.test")
        f.wait(lambda:"video-inline-file" in f.load("preview-layout.json"),"The initial channel did not restore its attachment")
        f.click("video-inline-file")
        f.wait(playing,"Second playback did not start")
        assert abs(state()["gain"]-.6)<.08,"Video volume did not persist"
        # Typing in the composer keeps normal spaces/letters, without video shortcuts.
        c = f.bounds("composer")
        f.point(c[0]+100,c[1]+28)
        f.xdo("click",1)
        f.xdo("type","--window",window,"--clearmodifiers","f m space")
        f.wait(lambda:f.status()["composer"]=="f m space","Video shortcuts intercepted normal typing")
        assert not state()["fullscreen"] and not state()["paused"]
        f.click("inline-close-row")
        f.wait(lambda:state() is None,"Closing retained the player")
        # La trace est republiée à chaque frame : attendre la ligne avant de
        # comparer sa hauteur, sinon une lecture en pleine purge la croit absente.
        f.wait(lambda:"file-inline-48" in f.load("preview-layout.json"),"Attachment row missing after closing")
        assert measured("file-inline-48") == before,"Closing changed the attachment height"
        f.capture("closed")
        command("error")
        f.wait(lambda:state() and state()["error"],"Loading error is not shown inside the message")
        f.capture("loading-error")
        f.click("inline-close-row")
        command("pending")
        f.wait(lambda:state() and state()["request"] is not None,"Pending download fixture missing")
        pending = state()["request"]
        f.click("inline-close-row")
        f.wait(lambda:state() is None,"Closing a pending download did not clear its session")
        command("late",request=pending)
        time.sleep(.4)
        assert state() is None,"Late file response reopened a cancelled player"
        command("late-player",request=pending)
        f.wait(lambda:f.load("preview-inline-stale.json")["released"],"Late opened player retained its paused decoder/clock")
        assert state() is None,"Late player response reopened a cancelled session"
        report["late_file_and_player_ignored"]=True
        f.click("video-inline-file")
        f.wait(playing,"Playback after cancellation failed")
        command("decode-error")
        f.wait(lambda:state()["error"] and state()["player_id"] is None,"Decoder failure did not release the player")
        f.capture("decoder-error")
        report["loading_and_decoder_errors"]=True
        f.click("inline-close-row")
        f.click("video-inline-file")
        f.wait(playing,"Playback after error failed")
        command("redact")
        f.wait(lambda:state() is None,"Removing the attachment retained playback")
        report["closed"] = True
        (destination/"report.json").write_text(json.dumps(report,indent=2)+"\n")
        print("OK in-message playback, frame changes, pause/seek, hover preview, volume/mute, fullscreen, mini, channel change and close",flush=True)

    feedback.ui.run_scenario(args.binary,destination,"parity-inline-video",exercise=exercise)


if __name__ == "__main__":
    main()
