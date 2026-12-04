#!/usr/bin/env python3
"""Capture the README screenshots from the GPUI showcase fixtures.

The fixtures (`sion-gpui/src/ui/showcase_preview.rs`) only exist in debug
builds and never open a Matrix session. This script draws the pictures they
use (avatars, space logo, generated-voice portraits, meme thumbnails, chat
background), then runs each `showcase-*` scenario on a private Xvfb display
with software Vulkan, like `run-gpui-headless.py`, but on a larger screen so
the window can be rendered at a HiDPI scale.

    python3 build-scripts/capture-readme-screenshots.py [--lang en] [--scale 1.5] [kind ...]

Each language goes to its own folder: docs/screenshots/en and
docs/screenshots/fr. The README shows the English ones.

Requires: a debug build (`build-scripts/run-gpui.sh --build-only`), Pillow,
xdotool, ImageMagick `import`, and Xvfb + a software Vulkan ICD (from PATH,
SION_GPUI_XVFB / SION_GPUI_TEST_VULKAN, or sion-gpui/artifacts/headless-tools).
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
EMOJI_FONT = ROOT / "sion-gpui/assets/fonts/noto-color-emoji.ttf"
TITLE_FONT = ROOT / "sion-gpui/assets/fonts/outfit-bold.ttf"
KINDS = ("hero", "memeboard", "voices", "transcript", "minutes", "share", "appearance")


# ── Pictures ────────────────────────────────────────────────────────────────

def hex_rgb(value):
    value = value.lstrip("#")
    return tuple(int(value[i:i + 2], 16) for i in (0, 2, 4))


def gradient(size, start, end):
    # Top-left to bottom-right: mean of a horizontal and a vertical ramp.
    vertical = Image.linear_gradient("L")
    mask = Image.blend(vertical.rotate(90), vertical, .5).resize(size, Image.Resampling.BICUBIC)
    return Image.composite(Image.new("RGB", size, hex_rgb(end)), Image.new("RGB", size, hex_rgb(start)), mask)


def emoji(char, height):
    font = ImageFont.truetype(str(EMOJI_FONT), 109)
    canvas = Image.new("RGBA", (220, 160), (0, 0, 0, 0))
    ImageDraw.Draw(canvas).text((20, 10), char, font=font, embedded_color=True)
    canvas = canvas.crop(canvas.getbbox())
    width = round(canvas.width * height / canvas.height)
    return canvas.resize((width, height), Image.Resampling.LANCZOS)


def glow(image, strength=0.35):
    """Soft light from the top left, so flat gradients do not look cheap."""
    w, h = image.size
    light = Image.new("L", (w, h), 0)
    ImageDraw.Draw(light).ellipse((-w * .3, -h * .5, w * .8, h * .55), fill=int(255 * strength))
    light = light.filter(ImageFilter.GaussianBlur(w / 6))
    return Image.composite(Image.new("RGB", (w, h), (255, 255, 255)), image, light)


def portrait(char, start, end, size=256, ratio=.62, drop=.06):
    image = glow(gradient((size, size), start, end)).convert("RGBA")
    face = emoji(char, round(size * ratio))
    shadow = Image.new("RGBA", image.size, (0, 0, 0, 0))
    x, y = (size - face.width) // 2, (size - face.height) // 2 + round(size * drop)
    shadow.paste((0, 0, 0, 90), (x, y + size // 40), face)
    image.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(size / 50)))
    image.alpha_composite(face, (x, y))
    return image.convert("RGB")


def meme(char, caption, start, end, size=(480, 270)):
    image = glow(gradient(size, start, end), .25).convert("RGBA")
    face = emoji(char, 130)
    image.alpha_composite(face, ((size[0] - face.width) // 2, 34))
    draw = ImageDraw.Draw(image)
    # The memeboard crops thumbnails to a square: the caption must fit the
    # middle 270 px, so long ones get a smaller size.
    size_px = 40
    while size_px > 22 and draw.textlength(caption, font=ImageFont.truetype(str(TITLE_FONT), size_px)) > 236:
        size_px -= 2
    font = ImageFont.truetype(str(TITLE_FONT), size_px)
    draw.text((size[0] // 2, size[1] - 46), caption, font=font, anchor="mm", fill="white",
              stroke_width=4, stroke_fill=(0, 0, 0))
    return image.convert("RGB")


def chat_background(size=(1920, 1080)):
    image = Image.new("RGB", size, (12, 16, 20))
    layer = Image.new("RGB", size, (0, 0, 0))
    draw = ImageDraw.Draw(layer)
    w, h = size
    for (cx, cy, r, color) in [(.18, .22, .32, "#1f8f55"), (.86, .82, .36, "#1d4fb8"), (.72, .12, .22, "#5b3fd0"),
                               (.30, .95, .25, "#0f6f6a")]:
        draw.ellipse(((cx - r) * w, (cy - r) * w, (cx + r) * w, (cy + r) * w), fill=hex_rgb(color))
    layer = layer.filter(ImageFilter.GaussianBlur(w / 9))
    image = Image.blend(image, layer, .45)
    dots = ImageDraw.Draw(image)
    for x in range(0, w, 36):
        for y in range(0, h, 36):
            dots.point((x, y), fill=(255, 255, 255))
    return image.filter(ImageFilter.GaussianBlur(.6))


def draw_assets(folder):
    people = {
        "noa": ("🦊", "#3ddc84", "#0d5c46"),
        "camille": ("🐱", "#ff7eb3", "#7a5cff"),
        "alex": ("🐼", "#4facfe", "#2346c9"),
        "lou": ("🦉", "#f6d365", "#e8743b"),
        "sam": ("🐸", "#43e97b", "#1f8a83"),
        "mae": ("🐙", "#ff8a9b", "#c2185b"),
        "hugo": ("🐯", "#ffd200", "#f7971e"),
    }
    for name, (char, start, end) in people.items():
        portrait(char, start, end).save(folder / f"avatar-{name}.png")
    portrait("🐺", "#7b2ff7", "#1fa2ff", ratio=.66, drop=.03).save(folder / "space-logo.png")
    for name, (char, start, end) in {
        "narrateur": ("🧙", "#30cfd0", "#330867"),
        "robot": ("🤖", "#89f7fe", "#4a6cf7"),
        "pirate": ("🦜", "#f83600", "#f9d423"),
        "presentatrice": ("👩", "#fa709a", "#fee140"),
    }.items():
        portrait(char, start, end, ratio=.7, drop=.08).save(folder / f"voice-{name}.png")
    for name, (char, caption, caption_en, start, end) in {
        "gg": ("🏆", "GG", "GG", "#f7971e", "#ffd200"),
        "non": ("😱", "NOOON !", "NOOOO!", "#ff416c", "#ff4b2b"),
        "cafe": ("☕", "PAUSE CAFÉ", "COFFEE BREAK", "#8e5b3c", "#d9a066"),
        "twist": ("🎬", "PLOT TWIST", "PLOT TWIST", "#434343", "#7b2ff7"),
        "charge": ("⏳", "ÇA CHARGE…", "LOADING…", "#1fa2ff", "#12d8fa"),
        "danse": ("🕺", "VICTOIRE !", "VICTORY!", "#3ddc84", "#0d5c46"),
    }.items():
        meme(char, caption, start, end).save(folder / f"meme-{name}.png")
        meme(char, caption_en, start, end).save(folder / f"meme-{name}-en.png")
    chat_background().save(folder / "background-chat.png")


# ── Display and window ──────────────────────────────────────────────────────

def private_display(work, width, height):
    cached = ROOT / "sion-gpui/artifacts/headless-tools"
    xvfb = os.environ.get("SION_GPUI_XVFB") or shutil.which("Xvfb") or (
        str(cached / "usr/bin/Xvfb") if (cached / "usr/bin/Xvfb").is_file() else None)
    vulkan = os.environ.get("SION_GPUI_TEST_VULKAN") or (
        str(cached / "lvp.json") if (cached / "lvp.json").is_file() else None)
    if not xvfb or not vulkan:
        raise SystemExit("Xvfb et un ICD Vulkan logiciel sont nécessaires (voir run-gpui-headless.py)")
    display = next(n for n in range(90, 190)
                   if not Path(f"/tmp/.X11-unix/X{n}").exists() and not Path(f"/tmp/.X{n}-lock").exists())
    environment = dict(os.environ, DISPLAY=f":{display}", XDG_SESSION_TYPE="x11", VK_DRIVER_FILES=vulkan,
                       VK_ICD_FILENAMES=vulkan, MANGOHUD="0", ENABLE_VKBASALT="0", DISABLE_LSFGVK="1",
                       SION_GPUI_HEADLESS="1", RUST_LOG="warn")
    environment.pop("WAYLAND_DISPLAY", None)
    log = (work / "xvfb.log").open("w")
    server = subprocess.Popen([xvfb, f":{display}", "-screen", "0", f"{width}x{height}x24", "-nolisten", "tcp",
                               "-noreset"], stdout=log, stderr=log, env=environment, start_new_session=True)
    deadline = time.monotonic() + 10
    while not Path(f"/tmp/.X11-unix/X{display}").exists():
        if time.monotonic() > deadline or server.poll() is not None:
            raise RuntimeError((work / "xvfb.log").read_text())
        time.sleep(.05)
    return server, environment


class Window:
    def __init__(self, process, window, profile, scale, environment):
        self.process, self.window, self.profile, self.scale = process, window, profile, scale
        self.environment = environment

    def xdo(self, *args):
        return subprocess.check_output(["xdotool", *map(str, args)], text=True, timeout=5,
                                       env=self.environment).strip()

    def layout(self):
        try:
            return json.loads((self.profile / "preview-layout.json").read_text())
        except (FileNotFoundError, json.JSONDecodeError):
            return {}

    def click(self, name, timeout=10):
        deadline = time.monotonic() + timeout
        while name not in self.layout():
            if time.monotonic() > deadline:
                raise RuntimeError(f"Contrôle absent : {name}")
            time.sleep(.05)
        x, y, w, h = self.layout()[name]
        self.xdo("mousemove", "--window", self.window, round((x + w / 2) * self.scale),
                 round((y + h / 2) * self.scale))
        time.sleep(.15)
        self.xdo("click", 1)
        time.sleep(.4)

    def rest_pointer(self):
        # Bottom-right corner of the window: no hover state there.
        geometry = dict(line.split("=", 1) for line in self.xdo("getwindowgeometry", "--shell", self.window)
                        .splitlines() if "=" in line)
        self.xdo("mousemove", "--window", self.window, int(geometry["WIDTH"]) - 3, int(geometry["HEIGHT"]) - 3)

    def capture(self, path):
        subprocess.run(["import", "-window", self.window, str(path)], check=True, timeout=20, env=self.environment)


def run(binary, kind, lang, assets, work, environment, scale, output):
    environment = dict(environment, SION_PREVIEW_SHOWCASE_ASSETS=str(assets),
                       GPUI_X11_SCALE_FACTOR=str(scale))
    scenario = f"showcase-{kind}" + ("-en" if lang == "en" else "")
    log_path = work / f"{scenario}.log"
    with log_path.open("w") as log:
        process = subprocess.Popen([str(binary), f"--preview={scenario}"], env=environment, stdout=log,
                                   stderr=log, start_new_session=True)
    try:
        deadline = time.monotonic() + 60
        window = None
        while time.monotonic() < deadline and process.poll() is None:
            found = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
                                   capture_output=True, text=True, env=environment)
            if found.returncode == 0 and found.stdout.strip():
                window = found.stdout.splitlines()[0]
                break
            time.sleep(.2)
        if not window:
            raise RuntimeError(f"Fenêtre absente : {scenario} ; voir {log_path}")
        profile = None
        while profile is None and time.monotonic() < deadline:
            for line in log_path.read_text().splitlines():
                if line.startswith("sion-preview-profile: "):
                    profile = Path(line.split(": ", 1)[1])
            time.sleep(.1)
        w = Window(process, window, profile, scale, environment)
        w.xdo("windowfocus", "--sync", window)
        # Without a window manager the first expose can come before the
        # software Vulkan pipelines are ready: ask for a fresh one.
        geometry = dict(line.split("=", 1) for line in w.xdo("getwindowgeometry", "--shell", window)
                        .splitlines() if "=" in line)
        width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
        w.xdo("windowsize", "--sync", window, width + 1, height + 1)
        w.xdo("windowsize", "--sync", window, width, height)
        w.rest_pointer()
        time.sleep(4)  # local pictures and emoji atlases
        if kind == "share":
            w.click("share-screen")
            w.click("setting-share-auto-quality")
        elif kind == "voices":
            w.click("board-voices-tab")
        elif kind == "minutes":
            w.click("transcript-tab-history")
            w.click("transcript-session-session-yesterday")
            w.click("summarize-transcript")
        w.rest_pointer()
        time.sleep(2.5)
        w.capture(output / f"{kind}.png")
        print(f"OK {scenario} : {output / f'{kind}.png'}", flush=True)
    finally:
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
        if "panicked at" in log_path.read_text(errors="replace"):
            print(log_path.read_text(errors="replace")[-3000:], file=sys.stderr)
            raise RuntimeError(f"Panique : {scenario}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("kinds", nargs="*", default=list(KINDS))
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--output", type=Path, default=ROOT / "docs/screenshots")
    parser.add_argument("--scale", type=float, default=1.5)
    parser.add_argument("--lang", choices=("en", "fr"), action="append",
                        help="language to capture (repeatable); default: both")
    parser.add_argument("--assets-only", action="store_true")
    args = parser.parse_args()
    languages = args.lang or ["en", "fr"]
    with tempfile.TemporaryDirectory(prefix="sion-readme-") as temporary:
        work = Path(temporary)
        assets = work / "assets"
        assets.mkdir()
        draw_assets(assets)
        if args.assets_only:
            target = args.output / "assets"
            shutil.copytree(assets, target, dirs_exist_ok=True)
            print(f"Visuels : {target}")
            return
        server, environment = private_display(work, round(1440 * args.scale) + 200, round(900 * args.scale) + 200)
        try:
            for lang in languages:
                output = args.output / lang
                output.mkdir(parents=True, exist_ok=True)
                for kind in args.kinds:
                    run(args.binary.resolve(), kind, lang, assets, work, environment, args.scale, output)
        finally:
            os.killpg(server.pid, signal.SIGTERM)
            server.wait(timeout=5)


if __name__ == "__main__":
    main()
