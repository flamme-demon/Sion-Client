#!/usr/bin/env python3
"""Exercise incoming screen frames in each real window, on private software Vulkan."""
import argparse
import importlib.util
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", action="store_true")
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    destination = ROOT / "sion-gpui/artifacts/share-stream-nov10" / ("baseline" if args.baseline else "fixed")
    destination.mkdir(parents=True, exist_ok=True)

    def exercise(window, process, log, _):
        f = feedback.Fixture(window, process, log, destination)
        reports = []

        def command(action, **kwargs):
            sequence = len(reports)
            path = f.profile / "preview-share-command.json"
            temp = path.with_suffix(".tmp")
            temp.write_text(json.dumps(dict(action=action, id=sequence, **kwargs)))
            temp.replace(path)
            f.wait(lambda: f.load("preview-share-report.json")["id"] == sequence, action + " failed")
            report = f.load("preview-share-report.json")
            reports.append(report)
            (destination / "report.json").write_text(json.dumps(reports, indent=2) + "\n")
            return report

        if args.baseline:
            # Before the fix the window tables are crossed: exercise each
            # opening path separately so that defect cannot mask the leak.
            for action, name in (("detach", "pip"), ("pip", "popout")):
                command("frame")
                command(action)
                time.sleep(.3)
                before = command("status")
                assert before["windows"] == 2 and before[name], before
                for index in range(16):
                    command("frame", red=bool(index % 2))
                    time.sleep(.06)
                after = command("status")
                assert after[name]["keys"] >= before[name]["keys"] + 12, (before, after)
                print(f"Baseline {action}: 16 frames, atlas keys {before[name]['keys']} -> {after[name]['keys']}", flush=True)
                command("remove")
                time.sleep(.2)
            (destination / "report.json").write_text(json.dumps(reports, indent=2) + "\n")
            return

        def click_fraction(name, fraction):
            f.wait(lambda: name in f.load("preview-layout.json"), f"Curseur absent : {name}")
            b = f.bounds(name)
            f.point(b[0] + b[2] * fraction, b[1] + b[3] / 2)
            f.xdo("click", 1)
            time.sleep(.25)

        def volume(share="Partage fictif"):
            state = f.load("preferences.json")["share_volumes"].get(share, {})
            return state.get("volume", 1.), state.get("muted", False)

        # --- Volume slider of the share (tile, then full screen) ---
        #
        # The gain is real (preference → engine); the click places the cursor,
        # zero mutes the sound.
        click_fraction("share-volume-tab-Partage fictif", 0.25)
        f.wait(lambda: abs(volume()[0] - 0.25) < 0.06 and not volume()[1],
               f"Le curseur de volume de la tuile ne suit pas : {volume()}")
        f.capture("tile-volume")
        f.click("share-mute-tab-Partage fictif")
        f.wait(lambda: volume()[1], f"Le bouton son ne coupe pas : {volume()}")
        f.click("share-mute-tab-Partage fictif")
        f.wait(lambda: not volume()[1], f"Le bouton son ne réactive pas : {volume()}")
        click_fraction("share-volume-tab-Partage fictif", 0.5)
        f.wait(lambda: abs(volume()[0] - 0.5) < 0.06, f"Volume tuile non rétabli : {volume()}")
        command("fullscreen")
        time.sleep(.3)
        click_fraction("share-volume-fs-Partage fictif", 0.75)
        f.wait(lambda: abs(volume()[0] - 0.75) < 0.06 and not volume()[1],
               f"Le curseur de volume du plein écran ne suit pas : {volume()}")
        f.click("share-mute-fs-Partage fictif")
        f.wait(lambda: volume()[1], f"Le bouton son du plein écran ne coupe pas : {volume()}")
        f.click("share-mute-fs-Partage fictif")
        f.wait(lambda: not volume()[1], f"Le bouton son du plein écran ne réactive pas : {volume()}")
        f.capture("fullscreen-volume")
        command("fullscreen")
        time.sleep(.3)
        print("OK: volume du partage dans la tuile et le plein écran (0, 25, 50, 75 %, coupure)", flush=True)

        # --- Shared mouse: common guard for the position and the click ---
        #
        # Log recorded at the border of VoiceService, AFTER the guard: an entry
        # proves a real sending, its absence a refusal. The actions are real X11
        # moves and clicks, not method calls.
        def cursor_events():
            return command("status")["cursor"]

        def media_point(fx, fy):
            name = "share-media-Partage fictif"
            f.wait(lambda: name in f.load("preview-layout.json"), f"Surface vidéo absente : {name}")
            b = f.bounds(name)
            f.point(b[0] + b[2] * fx, b[1] + b[3] * fy)
            time.sleep(.3)
            return b

        def normalised(fx, fy, rect, fw=1280., fh=720.):
            tw, th = rect[2], rect[3]
            scale = min(tw / fw, th / fh, 1.)
            iw, ih = fw * scale, fh * scale
            return ((rect[2] * fx - (tw - iw) / 2.) / iw,
                    (rect[3] * fy - (th - ih) / 2.) / ih)

        share = "Partage fictif"
        # The volume test has just closed the full screen: wait until the panel
        # is really back before aiming at the tile.
        for _ in range(20):
            if command("status")["fullscreen"] is False:
                break
            time.sleep(.1)
        else:
            raise AssertionError("Le plein écran du volume reste ouvert")
        assert f.load("preferences.json")["layout"]["share_cursor"] is True, \
            "Le défaut Tauri « souris partagée » doit être actif"
        start = len(cursor_events())
        tile = media_point(.5, .5)
        f.xdo("click", 1)
        time.sleep(.35)
        events = cursor_events()
        moved = [e for e in events[start:] if e["kind"] == "position" and e["source"] == "share"]
        clicked = [e for e in events[start:] if e["kind"] == "click" and e["source"] == "share"]
        assert moved and clicked, f"ON : position et clic attendus à la frontière : {events[start:]}"
        ex, ey = normalised(.5, .5, tile)
        assert abs(moved[-1]["x"] - ex) < .03 and abs(moved[-1]["y"] - ey) < .03, \
            f"Normalisation ON : {moved[-1]} != ({ex:.3}, {ey:.3})"
        assert clicked[-1]["t"] == share, clicked

        # Suspended picture (network budget): the tile stays, no more pixels or
        # coordinates to publish, even with the setting on.
        command("suspend")
        time.sleep(.3)
        suspended = len(cursor_events())
        media_point(.45, .55)
        f.xdo("click", 1)
        time.sleep(.3)
        assert len(cursor_events()) == suspended, "Une image suspendue ne publie ni position ni clic"
        command("frame")
        time.sleep(.3)

        # Off with a real click on the button of the panel. The pointer has left
        # the tile: its hover expiry is already gone, measure afterwards.
        button = f.bounds("share-cursor")
        f.point(button[0] + button[2] / 2, button[1] + button[3] / 2)
        time.sleep(.3)
        before_off = len(cursor_events())
        f.xdo("click", 1)
        f.wait(lambda: f.load("preferences.json")["layout"]["share_cursor"] is False,
               "Le bouton ne coupe pas « souris partagée »")
        time.sleep(.35)
        delta = cursor_events()[before_off:]
        assert not [e for e in delta if e["kind"] in ("position", "click")], \
            f"OFF ne doit publier ni position ni clic : {delta}"
        expires = [e for e in delta if e["kind"] == "expire" and e["source"] == "share"]
        assert len(expires) == 1 and expires[0]["t"] == share, \
            f"Un expire ciblé attendu au passage OFF : {delta}"
        off = len(cursor_events())
        media_point(.35, .65)
        f.xdo("click", 1)
        time.sleep(.3)
        media_point(.7, .25)
        f.xdo("click", 1)
        time.sleep(.3)
        assert len(cursor_events()) == off, "Rester OFF ne publie rien, pas même un expire"

        # Off also applies in full screen, and Escape keeps its local role.
        command("fullscreen")
        time.sleep(.35)
        assert command("status")["fullscreen"] is True
        geometry = dict(line.split("=", 1) for line in
                        f.xdo("getwindowgeometry", "--shell", f.window).splitlines() if "=" in line)
        width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
        f.point(width / 2, height / 2)
        f.xdo("click", 1)
        time.sleep(.35)
        assert len(cursor_events()) == off, "OFF ne publie pas non plus en plein écran"
        f.key("Escape")
        time.sleep(.3)
        assert command("status")["fullscreen"] is False, "Échap ne ferme pas le plein écran"

        # On again: same real action, position and click go out, and the
        # normalisation holds for the full screen as for the tile.
        f.click("share-cursor")
        f.wait(lambda: f.load("preferences.json")["layout"]["share_cursor"] is True,
               "Le bouton ne réactive pas « souris partagée »")
        command("fullscreen")
        time.sleep(.35)
        on_start = len(cursor_events())
        f.point(width / 2, height / 2)
        f.xdo("click", 1)
        time.sleep(.4)
        delta = cursor_events()[on_start:]
        moved = [e for e in delta if e["kind"] == "position" and e["source"] == "share"]
        clicked = [e for e in delta if e["kind"] == "click" and e["source"] == "share"]
        assert moved and clicked, f"Plein écran ON : position et clic attendus : {delta}"
        assert abs(moved[-1]["x"] - .5) < .03 and abs(moved[-1]["y"] - .5) < .03, moved[-1]

        # Black bars of the full screen: no coordinate invented outside the
        # picture.
        scale = min(width / 1280., height / 720., 1.)
        off_x, off_y = (width - 1280. * scale) / 2., (height - 720. * scale) / 2.
        assert off_x > 8 or off_y > 8, "Le plein écran ne laisse pas de barres à tester"
        bx, by = (off_x / 2., height / 2.) if off_x > 8 else (width / 2., off_y / 2.)
        f.point(bx, by)
        time.sleep(.4)
        bar_start = len(cursor_events())
        f.xdo("click", 1)
        time.sleep(.25)
        f.point(bx + 2, by + 2)
        time.sleep(.3)
        assert len(cursor_events()) == bar_start, "Les barres noires ne publient ni position ni clic"
        f.key("Escape")
        time.sleep(.3)
        assert command("status")["fullscreen"] is False, "Échap ne rend pas le panneau après ON"
        print("OK: souris partagée ON/OFF (tuile, plein écran, suspendu, barres) et expire ciblé", flush=True)

        command("detach")
        time.sleep(.3)
        # Repeated clicks must reuse the same window and preserve its type.
        assert command("detach")["windows"] == 2
        command("pip")
        time.sleep(.3)
        before = command("status")
        assert before["windows"] == 3 and before["popout"] and before["pip"], before
        for index in range(120):
            report = command("frame", red=bool(index % 2))
            # Allow every frame to reach the real image atlas before replacing it.
            time.sleep(.04)
            for name in ("popout", "pip"):
                assert report[name]["keys"] <= before[name]["keys"] + 2, report
                assert report[name]["textures"] <= before[name]["textures"] + 2, report
        assert command("detach")["windows"] == 3
        assert command("pip")["windows"] == 3
        for width, height in ((1920, 1080), (640, 360), (1280, 720)):
            command("frame", width=width, height=height, red=True, count=200)
            time.sleep(.2)
            report = command("status")
            for name in ("popout", "pip"):
                assert report[name]["size"] == [width, height], report
                assert report[name]["keys"] <= before[name]["keys"] + 2, report
                assert report[name]["textures"] <= before[name]["textures"] + 2, report
        windows = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)], text=True).splitlines()
        assert len(windows) == 3, windows
        for secondary in windows:
            if secondary == window:
                continue
            path = destination / ("last-frame-" + secondary + ".png")
            subprocess.run(["import", "-window", secondary, str(path)], check=True, timeout=10)
            with Image.open(path).convert("RGB") as image:
                r, g, b = image.getpixel((image.width // 2, image.height // 2))
                assert r > b + 100, (secondary, r, g, b)

        # --- Commands of the system picture-in-picture ---
        #
        # The badge and the shared mouse are driven by the same methods as the
        # clicks; the fixtures prove neither Wayland nor a real peer receiving
        # the pointer.
        pip = before["pip"]
        assert before["pip_open"] is True, before
        assert pip["cursor_enabled"] is False, pip
        assert pip["muted"] is False, pip
        assert pip["large"] is False, pip
        assert pip["window"] == [480, 270], pip
        assert pip["last_cursor"] is None, pip

        # Mouse off by default: a move publishes nothing.
        assert command("pip-move", x=0.5, y=0.5)["pip"]["last_cursor"] is None
        # On: the centre of the tile falls at the centre of the stream.
        assert command("pip-cursor")["pip"]["cursor_enabled"] is True
        moved = command("pip-move", x=0.5, y=0.5)
        last = moved["pip"]["last_cursor"]
        assert last and last != "hide", moved
        px_x, px_y = (float(value) for value in last.split(","))
        assert abs(px_x - 0.5) < 0.02 and abs(px_y - 0.5) < 0.02, last
        # The PiP has its own option: it publishes through its source,
        # independently of the setting of the panel. The publication is
        # asynchronous: read the report again until the border of the service
        # has recorded it.
        published = []
        for _ in range(15):
            published = command("status")["cursor"]
            if any(entry["kind"] == "position" and entry["source"] == "pip"
                   for entry in published):
                break
            time.sleep(.1)
        else:
            raise AssertionError(f"Le PiP ne publie pas par sa propre source : {published}")

        # Capture of the visible badge (back, sound, mouse, full screen).
        # `xdotool --name` matches all the Sion windows under Xvfb; the PiP is
        # the last one opened, so the largest identifier.
        all_windows = subprocess.check_output(
            ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
            text=True,
        ).splitlines()
        secondaires = [ident for ident in all_windows if ident != window]
        assert len(secondaires) == 2, secondaires
        pip_window = max(secondaires, key=int)
        pip_png = destination / "pip-controls.png"
        subprocess.run(["import", "-window", pip_window, str(pip_png)], check=True, timeout=10)
        with Image.open(pip_png).convert("RGB") as image:
            assert image.width >= 480 and image.height >= 270, image.size

        # Off: a last `hide` leaves only once.
        off = command("pip-cursor")
        assert off["pip"]["cursor_enabled"] is False, off
        assert off["pip"]["last_cursor"] == "hide", off
        assert command("pip-cursor")["pip"]["cursor_enabled"] is True
        assert command("pip-cursor")["pip"]["cursor_enabled"] is False

        # Sound of the share: same preference as the tile of the panel.
        assert command("pip-mute")["pip"]["muted"] is True
        assert command("pip-mute")["pip"]["muted"] is False

        # Double click: enlarged to 768×432, then normal size remembered.
        assert command("pip-dblclick")["pip"]["large"] is True
        time.sleep(.35)
        grand = command("status")
        assert grand["pip"]["large"] is True and grand["pip"]["window"] == [768, 432], grand
        assert command("pip-dblclick")["pip"]["large"] is False
        time.sleep(.35)
        normal = command("status")
        assert normal["pip"]["window"] == [480, 270], normal

        # Back to Sion: the PiP closes and its keys leave `pips`. The cleaning
        # of `pips` is deferred to the next effect cycle (the harness holds
        # SionApp during the command): read the state again afterwards.
        command("pip-back")
        time.sleep(.2)
        back = command("status")
        assert back["pip_open"] is False, back
        assert back["pip"] is None, back

        # Geometry restored: normal, then enlarged after a double click
        # remembered at closing.
        command("pip")
        time.sleep(.3)
        restored = command("status")
        assert restored["pip"]["large"] is False, restored
        assert restored["pip"]["window"] == [480, 270], restored
        command("pip-dblclick")
        time.sleep(.35)
        command("pip-back")
        time.sleep(.2)
        command("pip")
        time.sleep(.3)
        restored_large = command("status")
        assert restored_large["pip"]["large"] is True, restored_large
        assert restored_large["pip"]["window"] == [768, 432], restored_large
        # Back to the normal size before the rest of the scenario.
        command("pip-dblclick")
        time.sleep(.35)
        command("pip-back")
        time.sleep(.2)
        assert command("status")["pip_open"] is False
        print(f"OK: PiP buttons, cursor throttle, mute, double-click and remembered geometry ({pip_png})", flush=True)

        removed = command("remove")
        assert removed["streams"] == 0 and removed["windows"] == 1, removed
        # Leave must close both kinds, including after a new subscription.
        command("frame")
        command("detach")
        command("pip")
        time.sleep(.2)
        left = command("leave")
        assert left["streams"] == 0 and left["windows"] == 1, left
        command("join")
        command("frame", red=True)
        command("pip")
        time.sleep(.2)
        assert command("status")["windows"] == 2
        command("leave")
        print("OK: 120 painted frames, 600 queued/resized frames, pixels, window reuse, removal and rejoin", flush=True)

    feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-share-stream", exercise=exercise)


if __name__ == "__main__":
    main()
