#!/usr/bin/env python3
"""Exercise native meme windows with local media; never open a Matrix profile."""
import argparse
import ctypes as ct
import ctypes.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from PIL import Image, ImageDraw, ImageChops

ROOT = Path(__file__).resolve().parent.parent


class Attributes(ct.Structure):
    _fields_ = [(name, kind) for name, kind in [
        ("x", ct.c_int), ("y", ct.c_int), ("width", ct.c_int), ("height", ct.c_int),
        ("border_width", ct.c_int), ("depth", ct.c_int), ("visual", ct.c_void_p),
        ("root", ct.c_ulong), ("window_class", ct.c_int), ("bit_gravity", ct.c_int),
        ("win_gravity", ct.c_int), ("backing_store", ct.c_int),
        ("backing_planes", ct.c_ulong), ("backing_pixel", ct.c_ulong),
        ("save_under", ct.c_int), ("colormap", ct.c_ulong),
        ("map_installed", ct.c_int), ("map_state", ct.c_int),
        ("all_event_masks", ct.c_long), ("your_event_mask", ct.c_long),
        ("do_not_propagate_mask", ct.c_long), ("override_redirect", ct.c_int),
        ("screen", ct.c_void_p),
    ]]


def inspect_x11(window):
    xlib = ct.CDLL(ct.util.find_library("X11"))
    shape = ct.CDLL(ct.util.find_library("Xext"))
    xlib.XOpenDisplay.argtypes = [ct.c_char_p]
    xlib.XOpenDisplay.restype = ct.c_void_p
    xlib.XCloseDisplay.argtypes = [ct.c_void_p]
    xlib.XFree.argtypes = [ct.c_void_p]
    xlib.XGetWindowAttributes.argtypes = [ct.c_void_p, ct.c_ulong, ct.POINTER(Attributes)]
    shape.XShapeGetRectangles.argtypes = [ct.c_void_p, ct.c_ulong, ct.c_int,
                                         ct.POINTER(ct.c_int), ct.POINTER(ct.c_int)]
    shape.XShapeGetRectangles.restype = ct.c_void_p
    display = xlib.XOpenDisplay(None)
    assert display, "Connexion X11 absente"
    try:
        attributes = Attributes()
        assert xlib.XGetWindowAttributes(display, int(window), ct.byref(attributes))
        assert attributes.override_redirect == 1, "La fenêtre est gérée par le bureau"
        assert attributes.map_state == 2, "La fenêtre n'est pas visible"
        assert 32 < attributes.width <= 452 and 32 < attributes.height <= 352
        count, order = ct.c_int(), ct.c_int()
        rectangles = shape.XShapeGetRectangles(display, int(window), 2,
                                               ct.byref(count), ct.byref(order))
        if rectangles:
            xlib.XFree(rectangles)
        assert count.value == 0, "La fenêtre bloque les clics"
        return {"width": attributes.width, "height": attributes.height,
                "click_through": True, "override_redirect": True}
    finally:
        xlib.XCloseDisplay(display)


def window_for(pid):
    result = subprocess.run(["xdotool", "search", "--pid", str(pid), "--name", "^Sion meme$"],
                            capture_output=True, text=True, timeout=3)
    return result.stdout.splitlines()[0] if result.returncode == 0 else None


def exercise(binary, source, destination, name, wayland, cancel=None, has_audio=True, require_native=False, slow=False):
    environment = dict(os.environ)
    environment["RUST_LOG"] = "sion_gpui::meme_overlay=info"
    environment.pop("DISPLAY" if wayland else "WAYLAND_DISPLAY", None)
    arguments = [str(binary), f"--check-meme-overlay={source}"]
    if cancel is not None:
        arguments.append(f"--cancel-meme-after={cancel}")
    details = {}
    observed_children = set()
    def check_children(pid):
        for path in Path(f"/proc/{pid}/task").glob("*/children"):
            try:
                for child in path.read_text().split():
                    observed_children.add(Path(f"/proc/{child}/comm").read_text().strip())
            except (FileNotFoundError, ProcessLookupError, PermissionError):
                pass
        if require_native:
            assert not observed_children & {"ffmpeg", "ffprobe"}, observed_children
    with (destination / f"{name}.log").open("w") as log:
        process = subprocess.Popen(arguments, env=environment, stdout=subprocess.PIPE,
                                   stderr=log, text=True)
        try:
            if not wayland:
                deadline = time.monotonic() + 5
                window = None
                while time.monotonic() < deadline and process.poll() is None:
                    check_children(process.pid)
                    window = window_for(process.pid)
                    if window:
                        break
                    time.sleep(0.02)
                assert window, f"{name}: fenêtre native absente"
                details = inspect_x11(window)
                time.sleep(0.35)
                capture = destination / f"{name}.png"
                subprocess.run(["import", "-window", window, str(capture)], check=True, timeout=5)
                picture = Image.open(capture).convert("RGB")
                colors = picture.getcolors(picture.width * picture.height)
                assert len(colors) > 40, f"{name}: aucune image/cadre décodé visible"
                if slow:
                    assert sum(count for count, (red, green, blue) in colors if red > 100 and red > green*1.4 and red > blue*1.4) > 80, "Première image lente invisible après le fondu"
                details["capture_colors"] = len(colors)
                time.sleep(0.40 if slow else 0.17)
                next_capture = destination / f"{name}-next.png"
                subprocess.run(["import", "-window", window, str(next_capture)], check=True, timeout=5)
                next_picture = Image.open(next_capture).convert("RGB")
                assert ImageChops.difference(picture, next_picture).getbbox(), f"{name}: image figée"
                details["animated"] = True
            deadline = time.monotonic() + 12
            while True:
                check_children(process.pid)
                try:
                    stdout, _ = process.communicate(timeout=.05)
                    break
                except subprocess.TimeoutExpired:
                    assert time.monotonic() < deadline, "Lecture trop longue"
            assert process.returncode == 0, f"{name}: code {process.returncode}"
            result = json.loads(stdout.strip().splitlines()[-1])
            assert result["ok"], f"{name}: {result['error']}"
            if require_native:
                assert result["native"], result
            details["observed_children"] = sorted(observed_children)
            assert (result["audio_samples"] > 0) == has_audio, "Bande-son manquante ou inattendue"
            if cancel is None:
                minimum = 2900 if has_audio else 650
                assert minimum <= result["elapsed_ms"] <= 7000, result
            else:
                assert cancel <= result["elapsed_ms"] < 2200, "Annulation trop lente"
            if not wayland:
                assert window_for(process.pid) is None, "Fenêtre non fermée"
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=5)
    assert f"overlay {'Wayland' if wayland else 'X11'}" in (destination / f"{name}.log").read_text()
    print(f"OK {name}: {result['elapsed_ms']} ms, {result['audio_samples']} échantillons décodés (silencieux)", flush=True)
    return {**result, **details}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--wayland", action="store_true", help="Tester layer-shell sans repli X11")
    parser.add_argument("--require-native", action="store_true")
    parser.add_argument("--destination", type=Path, default=ROOT / "sion-gpui/artifacts/memes")
    args = parser.parse_args()
    destination = args.destination
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="sion-meme-check-") as temporary:
        video = Path(temporary) / "source.mkv"
        subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-threads", "1", "-filter_threads", "1",
                        "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12:duration=3",
                        "-f", "lavfi", "-i", "sine=frequency=800:duration=3",
                        "-c:v", "ffv1", "-threads", "1", "-c:a", "pcm_s16le", "-y", str(video)],
                       check=True, timeout=20)
        gif = Path(temporary) / "transparent.gif"
        frames = []
        for offset in range(6):
            frame = Image.new("RGBA", (160, 90))
            ImageDraw.Draw(frame).ellipse((10+offset*12, 12, 60+offset*12, 65), fill=(240, 60, 100))
            frames.append(frame)
        frames[0].save(gif, save_all=True, append_images=frames[1:], duration=120,
                       loop=0, disposal=2)
        mode = "wayland" if args.wayland else "x11"
        slow = Path(temporary) / "slow.gif"
        frames[0].save(slow, save_all=True, append_images=[frames[-1]], duration=[600,800], loop=0, disposal=2)
        report = {}
        for name, source, cancel, audio in [("video", video, None, True),
                                             ("cancel", video, 1200, True),
                                             ("gif", gif, None, False),
                                             ("slow", slow, None, False)]:
            report[name] = exercise(args.binary.resolve(), source, destination,
                                    f"{mode}-{name}", args.wayland, cancel, audio, args.require_native, name == "slow")
        (destination / f"{mode}.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
