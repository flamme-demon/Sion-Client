#!/usr/bin/env python3
"""Contrôle le rendu des `formatted_body` Matrix (parité MarkdownRenderer.tsx).

Scénarios `parity-chat-formatted` (FR) et `parity-chat-formatted-en` (EN) :
- message 0 : le texte brut dit « @picsou : … » mais le HTML Element porte un
  lien `matrix.to` — la pastille est peinte et le texte brut n'est pas rendu ;
- message 1 : le texte brut n'a aucun bloc de code, le HTML en porte un —
  sa présence prouve que le HTML prime ;
- message 2 : `formatted_body` vide → repli sur le markdown du texte ;
- message 3 : `mx-reply` avec une mention → aucune pastille (citation retirée) ;
- message 4 : citation, liste et lien ;
puis, dans une exécution à part, un message envoyé avec du code en ligne :
son fond entoure tout le texte.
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

    # Le fil s'ouvre en bas : le premier message peut être hors de vue, et sa
    # pastille n'est lisible à la capture qu'une fois remontée.
    x, y, width, height = geometry["chat-message-list"]
    f.point(x + width / 2, y + height / 2)
    f.xdo("click", "--repeat", 20, "--delay", 20, 4)
    time.sleep(.6)

    # 1. Mention Element : pastille dans la bulle du message 0. La clé porte
    #    l'index du segment (le texte qui précède la mention en occupe un).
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
    # Le fond de la pastille n'est pas celui de la bulle (accent-container).
    bubble_fill = dominant(crop(capture, (bubble[0] + 4, bubble[1] + 4, 12, max(2, bubble[3] - 8))))
    assert distance(fill, bubble_fill) >= 20, (
        f"la pastille ne se distingue pas de la bulle : {fill} / {bubble_fill}")

    def with_prefix(prefix):
        """Frame complète portant au moins un bloc du préfixe : `geometry` est
        réécrit pendant la peinture et un instantané pris entre la purge et le
        `record_bounds` des blocs n'en contient aucun."""
        captured = {}
        def ready():
            nonlocal captured
            captured = layout()
            return any(key.startswith(prefix) for key in captured)
        f.wait(ready, "Bloc absent : " + prefix)
        return captured

    # 2. Bloc de code HTML : le texte brut n'en a pas, donc sa présence prouve
    #    que `formatted_body` prime (règle de Tauri).
    geometry = with_prefix("markdown-code-message-content-formatted-1-")
    codes = {key: rect for key, rect in geometry.items()
             if key.startswith("markdown-code-message-content-formatted-1-")}
    assert codes, "bloc de code du formatted_body absent (le texte brut a été rendu)"
    code = max(codes.values(), key=lambda rect: rect[3])
    assert code[3] >= 40, f"bloc de code trop court : {code}"
    assert code[2] >= 80, f"bloc de code trop étroit : {code}"

    # 3. `formatted_body` vide : le markdown du texte reste peint.
    geometry = with_prefix("markdown-message-content-formatted-2-")
    fallback = {key for key in geometry if key.startswith("markdown-message-content-formatted-2-")}
    assert fallback, "le repli sur le texte d'un HTML vide manque"

    # 4. `mx-reply` retiré : la mention de la citation ne doit pas exister.
    assert not [key for key in layout() if key.startswith("mention-") and "formatted-3" in key], (
        "la citation mx-reply est encore rendue (pastille trouvée)")

    # 5. Citation, liste et paragraphe final du message 4 : trois blocs.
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
    """Envoie un message avec du code en ligne et mesure la hauteur de son fond.

    Quand le thème de base de GPUI Kit n'était pas resynchronisé, le code en
    ligne gardait sa police à chasse fixe par défaut (DejaVu Sans Mono sous
    Linux, sans hauteur de capitales) et son fond n'était plus qu'une bande
    d'environ 6 px sous la ligne de base.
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
    # La trace précède la frame à l'écran : on recapture jusqu'à voir le texte.
    deadline = time.monotonic() + 5
    while True:
        subprocess.run(["import", "-window", window, str(path)], check=True, timeout=10)
        region = crop(path, rect)
        bubble = dominant(region)
        if any(distance(pixel, bubble) >= 40 for pixel in region.getdata()):
            break
        assert time.monotonic() < deadline, "message avec du code en ligne jamais peint"
        time.sleep(.2)
    # La pastille est la couleur unie, autre que celle de la bulle, qui forme
    # les plus longs segments horizontaux. Les lettres coupent ces segments à
    # hauteur du texte : on mesure donc l'écart entre la première et la
    # dernière rangée qui en ont un.
    # Elle est proche de la bulle (surface sombre sur accent sombre) : on
    # compare à la couleur exacte de la bulle, pas à sa classe de `dominant`.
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
