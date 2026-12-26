#!/usr/bin/env python3
"""Checks the rendering of the Matrix `formatted_body`.

Scenarios `parity-chat-formatted` (FR) and `parity-chat-formatted-en` (EN):
- message 0: the plain text says "@picsou: …" but the HTML of Element carries a
  `matrix.to` link: the badge is painted and the plain text is not rendered;
- message 1: the plain text has no code block, the HTML has one: its presence
  proves that the HTML wins;
- message 2: empty `formatted_body` → falls back to the markdown of the text;
- message 3: `mx-reply` with a mention → no badge (quote removed);
- message 4: quote, list and link; then, in a separate run, a sent message with
  inline code: its background surrounds the whole text.
"""
import importlib.util
import json
import subprocess
import sys
import time
from collections import Counter
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

PILL_PREFIX = "mention-message-content-formatted-0-"


def crop(path, bounds):
    x, y, width, height = bounds
    with Image.open(path) as frame:
        shot = frame.convert("RGB")
    assert 0 <= x and 0 <= y and x + width <= shot.width and y + height <= shot.height, (
        f"rectangle hors de la capture : {bounds}")
    return shot.crop((round(x), round(y), round(x + width), round(y + height)))


def dominant(image):
    pixels = list(image.getdata())
    bins = Counter((r // 16 * 16, g // 16 * 16, b // 16 * 16) for r, g, b in pixels)
    return bins.most_common(1)[0][0]


def distance(a, b):
    return sum((a[i] - b[i]) ** 2 for i in range(3)) ** 0.5


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    language = "en" if log.stem.endswith("-en") else "fr"

    def layout():
        try:
            return f.load("preview-layout.json")
        except (FileNotFoundError, ValueError):
            return {}

    def complete(*keys):
        captured = {}
        def ready():
            nonlocal captured
            captured = layout()
            return all(key in captured for key in keys)
        f.wait(ready, "Trace incomplète : " + ", ".join(keys))
        return captured

    rows = [f"message-formatted-{index}" for index in range(5)]
    geometry = complete(*rows, "chat", "chat-message-list")

    # The thread opens at the bottom: the first message may be out of sight, and
    # its badge can only be read in the capture once scrolled up.
    x, y, width, height = geometry["chat-message-list"]
    f.point(x + width / 2, y + height / 2)
    f.xdo("click", "--repeat", 20, "--delay", 20, 4)
    time.sleep(.6)

    # 1. Element mention: badge in the bubble of message 0. The key carries the
    #    index of the segment (the text before the mention takes one).
    geometry = complete("bubble-formatted-0")
    keys = [key for key in geometry if key.startswith(PILL_PREFIX)]
    assert keys, "aucune pastille de mention dans le message 0 (texte brut rendu ?)"
    complete(*keys)
    pill = complete(*keys, "bubble-formatted-0")
    key = keys[0]
    pill_bounds = pill[key]
    bubble = pill["bubble-formatted-0"]
    assert bubble[0] - 1 <= pill_bounds[0] and pill_bounds[0] + pill_bounds[2] <= bubble[0] + bubble[2] + 1, (
        f"pastille hors de la bulle : {pill_bounds} / {bubble}")
    assert 14 <= pill_bounds[3] <= 30, f"hauteur de pastille inattendue : {pill_bounds}"
    assert pill_bounds[2] >= 24, f"pastille trop étroite : {pill_bounds}"
    capture = f.capture(f"formatted-{language}")
    shot = crop(capture, pill_bounds)
    fill = dominant(shot)
    glyphs = [pixel for pixel in shot.getdata() if distance(pixel, fill) >= 40]
    assert len(glyphs) >= 8, f"aucun nom peint dans la pastille ({len(glyphs)} pixels)"
    # The background of the badge is not that of the bubble (accent-container).
    bubble_fill = dominant(crop(capture, (bubble[0] + 4, bubble[1] + 4, 12, max(2, bubble[3] - 8))))
    assert distance(fill, bubble_fill) >= 20, (
        f"la pastille ne se distingue pas de la bulle : {fill} / {bubble_fill}")

    def with_prefix(prefix):
        """Complete frame with at least one block of the prefix: `geometry` is
        rewritten during the paint and a snapshot taken between the purge and
        the `record_bounds` of the blocks holds none.
        """
        captured = {}
        def ready():
            nonlocal captured
            captured = layout()
            return any(key.startswith(prefix) for key in captured)
        f.wait(ready, "Bloc absent : " + prefix)
        return captured

    # 2. HTML code block: the plain text has none, so its presence proves that
    #    `formatted_body` wins.
    geometry = with_prefix("markdown-code-message-content-formatted-1-")
    codes = {key: rect for key, rect in geometry.items()
             if key.startswith("markdown-code-message-content-formatted-1-")}
    assert codes, "bloc de code du formatted_body absent (le texte brut a été rendu)"
    code = max(codes.values(), key=lambda rect: rect[3])
    assert code[3] >= 40, f"bloc de code trop court : {code}"
    assert code[2] >= 80, f"bloc de code trop étroit : {code}"

    # 3. Empty `formatted_body`: the markdown of the text stays painted.
    geometry = with_prefix("markdown-message-content-formatted-2-")
    fallback = {key for key in geometry if key.startswith("markdown-message-content-formatted-2-")}
    assert fallback, "le repli sur le texte d'un HTML vide manque"

    # 4. `mx-reply` removed: the mention of the quote must not exist.
    assert not [key for key in layout() if key.startswith("mention-") and "formatted-3" in key], (
        "la citation mx-reply est encore rendue (pastille trouvée)")

    # 5. Quote, list and final paragraph of message 4: three blocks.
    geometry = with_prefix("markdown-message-content-formatted-4-")
    blocks = [key for key in geometry if key.startswith("markdown-message-content-formatted-4-")]
    assert any(key.startswith("markdown-message-content-formatted-4-0-") for key in blocks), (
        f"citation absente : {blocks}")
    assert any(key.startswith("markdown-message-content-formatted-4-1-") for key in blocks), (
        f"liste absente : {blocks}")
    assert "markdown-message-content-formatted-4-2" in blocks, (
        f"paragraphe final absent : {blocks}")

    print(f"OK formatted_body ({language}) : pastille {pill_bounds}, bloc de code {code}, "
          f"repli texte, mx-reply retiré, citation/liste peintes", flush=True)


def inline_code(window, process, log, destination):
    """Sends a message with inline code and measures the height of its background.

    When the base theme of GPUI Kit is not synchronised, inline code keeps its
    default monospace font (DejaVu Sans Mono on Linux, without a capital height)
    and its background becomes a band of about 6 px under the baseline.
    """
    f = feedback.Fixture(window, process, log, destination)
    f.click("composer-input")
    f.xdo("type", "--window", window, "--delay", "20", "openssh en `ECDSA P-384`")
    f.key("Return")
    prefix = "markdown-root-message-content-pending-"
    f.wait(lambda: any(key.startswith(prefix) for key in f.load("preview-layout.json")),
           "message avec du code en ligne absent")
    rect = next(rect for key, rect in f.load("preview-layout.json").items()
                if key.startswith(prefix))
    path = destination / f"{log.stem}-inline-code.png"
    # The trace comes before the frame on screen: captured again until the text
    # shows.
    deadline = time.monotonic() + 5
    while True:
        subprocess.run(["import", "-window", window, str(path)], check=True, timeout=10)
        region = crop(path, rect)
        bubble = dominant(region)
        if any(distance(pixel, bubble) >= 40 for pixel in region.getdata()):
            break
        assert time.monotonic() < deadline, "message avec du code en ligne jamais peint"
        time.sleep(.2)
    # The badge is the plain colour, other than that of the bubble, that forms
    # the longest horizontal segments. The letters cut these segments at text
    # height: the distance between the first and the last row that have one is
    # therefore measured. It is close to the bubble (dark surface on dark
    # accent), so it is compared with the exact colour of the bubble, not with
    # its `dominant` class.
    width, height = region.size
    pixels = region.load()
    bubble = Counter(pixels[x, y] for x in range(width) for y in range(height)).most_common(1)[0][0]
    def runs(color=None):
        for y in range(height):
            start = 0
            for x in range(1, width + 1):
                if x == width or distance(pixels[x, y], pixels[start, y]) > 12:
                    if x - start >= 12 and (color is None or distance(pixels[start, y], color) <= 12):
                        yield y, pixels[start, y], x - start
                    start = x
    lengths = Counter()
    for _, color, length in runs():
        if distance(color, bubble) > 10:
            lengths[color] += length
    assert lengths, "aucun fond de code en ligne dans le message"
    pill = lengths.most_common(1)[0][0]
    rows = [y for y, _, _ in runs(pill)]
    pill_height = max(rows) - min(rows) + 1
    assert pill_height >= 12, f"fond du code en ligne écrasé : {pill_height} px de haut"
    print(f"OK code en ligne : fond de {pill_height} px de haut", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/formatted"
    destination.mkdir(parents=True, exist_ok=True)
    scenarios = sys.argv[1:] or ["parity-chat-formatted", "parity-chat-formatted-en"]
    for scenario in scenarios:
        feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination,
                                 scenario, exercise=exercise)
    inline = destination / "inline-code"
    inline.mkdir(exist_ok=True)
    feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", inline,
                             "parity-chat-formatted", exercise=inline_code)
