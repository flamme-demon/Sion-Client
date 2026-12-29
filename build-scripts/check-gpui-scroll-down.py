#!/usr/bin/env python3
"""Checks the round "go to the bottom" arrow of the chat.

Scenarios: `parity-history-scroll` (FR) and `parity-history-scroll-en` (EN), a
long history of 80 messages. Proves: no button at loading (view at the bottom),
present after the wheel, placed 12 px / 24 px from the edges and above the
composer, localised tooltip, red dot when a message from someone else arrives
while the history is being read (the view does not move), a click that puts the
last message back at the bottom (±1 px), turns the dot off and hides the button.
FR and EN captures.
"""
import importlib.util
import json
import math
import time
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

TOOLTIP = {"fr": "Aller tout en bas", "en": "Go to the bottom"}
UNREAD_BELOW = {"fr": "Nouveaux messages plus bas", "en": "New messages below"}


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    language = "en" if log.stem.endswith("-en") else "fr"

    def layout():
        try:
            return f.load("preview-layout.json")
        except (FileNotFoundError, ValueError):
            return {}

    def snapshot(*keys):
        """A single frame: `preview-layout.json` is rewritten during the paint, a
        volatile key may be missing between the purge and its `record_bounds`.
        It is read again until one frame carries all the requested keys.
        """
        captured = {}

        def complete():
            nonlocal captured
            captured = layout()
            return all(key in captured for key in keys)

        f.wait(complete, "Trace incomplète : " + ", ".join(keys))
        return captured

    def scroll_state():
        return f.load("preview-chat-scroll.json")

    def settle_scroll(tries=40):
        """GPUI keeps scrolling for a few frames: a reading right after the last
        notch describes a position that still moves. Wait for two identical
        readings (line and distance) before measuring.
        """
        previous = None
        for _ in range(tries):
            state = scroll_state()
            current = (state["item_ix"], round(state["distance_from_bottom"]))
            if current == previous:
                return state
            previous = current
            time.sleep(0.1)
        raise AssertionError("Le défilement ne se stabilise pas")

    def absent(key, reads=6):
        """An absence is proved over several consecutive readings."""
        for _ in range(reads):
            assert key not in layout(), f"{key} devrait être absent"
            time.sleep(0.12)

    def assert_geometry(geometry, label):
        chat, view, composer = geometry["chat"], geometry["chat-message-list"], geometry["composer"]
        button = geometry["chat-scroll-down"]
        assert chat[0] - 1 <= button[0] and button[0] + button[2] <= chat[0] + chat[2] + 1, (
            f"{label}: flèche hors du chat {button} / {chat}")
        assert view[0] - 1 <= button[0] and button[0] + button[2] <= view[0] + view[2] + 1, (
            f"{label}: flèche hors de la vue des messages {button} / {view}")
        assert abs((view[0] + view[2] - 24) - (button[0] + button[2])) <= 2, (
            f"{label}: marge droite de 24 px absente {button} / {view}")
        assert abs((view[1] + view[3] - 12) - (button[1] + button[3])) <= 2, (
            f"{label}: marge basse de 12 px absente {button} / {view}")
        assert button[1] + button[3] <= composer[1] + 1, (
            f"{label}: la flèche empiète sur la zone de saisie {button} / {composer}")
        assert abs(button[2] - 36) <= 1 and abs(button[3] - 36) <= 1, f"{label}: diamètre {button}"

    def assert_painted(capture, geometry, label):
        shot = Image.open(capture).convert("RGB")
        button = geometry["chat-scroll-down"]
        left, top = round(button[0]), round(button[1])
        width, height = round(button[2]), round(button[3])
        assert 0 <= left and 0 <= top and left + width <= shot.width and top + height <= shot.height
        crop = shot.crop((left, top, left + width, top + height))
        data = crop.tobytes()

        def at(index):
            return (data[3 * index], data[3 * index + 1], data[3 * index + 2])

        def near(pixel, reference, tolerance):
            return all(abs(pixel[k] - reference[k]) <= tolerance for k in range(3))

        # The fill is sampled above the chevron, in the disc.
        fill = crop.getpixel((width // 2, round(height * 0.22)))
        total = width * height

        def filled(pixel):
            return near(pixel, fill, 10)

        rows = [sum(1 for x in range(width) if filled(crop.getpixel((x, y))))
                for y in range(height)]
        disc = sum(rows)
        # Area of a 36 px disc: 1018 px. A rounded square would count 1296, a
        # full rectangle more: the range proves the circle.
        expected = math.pi * (width / 2) ** 2
        assert 0.82 * expected <= disc <= 1.10 * expected, (
            f"{label}: le bouton n'est pas rond ({disc} px de fond pour {expected:.0f} attendus)")
        widest = max(rows)
        # A full 36 px disc measures 34-35 px wide to the pixel (antialiased
        # edges); a square would keep 36 over its whole height.
        assert widest >= 0.9 * width, f"{label}: disque trop étroit ({widest} px sur {width})"
        # Fill relative to the frame of the disc: π/4 ≈ 0.79 for a circle, ~1.0
        # for a square, even with rounded corners. The measure does not depend
        # on how the recorded rectangle is aligned with the painted pixel.
        filled_rows = [count for count in rows if count > 0]
        ratio = disc / (widest * len(filled_rows))
        assert ratio <= 0.90, (
            f"{label}: le bouton est carré, pas rond (remplissage {ratio:.2f} du cadre)")
        # Chevron: clear stroke (18 px wide, 3 thick) on the disc.
        mark = sum(1 for index in range(total)
                   if max(abs(at(index)[k] - fill[k]) for k in range(3)) >= 40)
        assert mark >= 25, f"{label}: chevron absent ou trop fin ({mark} pixels)"

    f.xdo("windowactivate", "--sync", window)
    initial = snapshot("chat", "chat-message-list", "composer", "message-documents-79")
    last = initial["message-documents-79"]
    assert scroll_state()["at_bottom"] is True, "La vue ne s'ouvre pas collée au bas"
    absent("chat-scroll-down")
    absent("chat-scroll-dot")
    f.capture(f"scroll-down-hidden-{language}")

    view = initial["chat-message-list"]
    f.point(view[0] + view[2] / 2, view[1] + 180)
    f.xdo("click", "--repeat", 6, "--delay", 45, 4)
    f.wait(lambda: "chat-scroll-down" in layout(), "La flèche n'apparaît pas après la molette")
    f.wait(lambda: scroll_state()["distance_from_bottom"] >= 50,
           "La distance au bas reste sous le seuil de 50 px")
    settle_scroll()
    geometry = snapshot("chat", "chat-message-list", "composer", "chat-scroll-down")
    assert_geometry(geometry, language)
    scrolled = geometry["chat-scroll-down"]
    assert_painted(f.capture(f"scroll-down-{language}"), geometry, language)

    # Reading anchor: the visible line closest to the top of the view, read
    # again just before the event. The last line is no longer painted once
    # scrolled up (the list is virtualised), so a visible line is what proves
    # that nothing moves.
    rows = {key: rect for key, rect in geometry.items() if key.startswith("message-documents-")}
    assert rows, "Aucune ligne de message peinte"
    anchor_key = min(rows, key=lambda key: abs(rows[key][1] - (view[1] + 60)))
    assert view[1] - 1 <= rows[anchor_key][1] < view[1] + view[3] - 1, (
        f"Ancre hors de la vue {anchor_key} {rows[anchor_key]}")

    # Localised tooltip: the builder is only called once the hover is recognised
    # (GPUI delay), the probe writes the expected text.
    f.point(scrolled[0] + scrolled[2] / 2, scrolled[1] + scrolled[3] / 2)
    f.wait(lambda: f.load("preview-chat-scroll-tooltip.json")["text"] == TOOLTIP[language],
           "Infobulle absente ou non traduite : " + TOOLTIP[language])
    time.sleep(0.35)
    f.capture(f"scroll-down-tooltip-{language}")

    # New message while reading the history: the view stays where it is, the
    # arrow keeps its place and carries the red dot. The reference position is
    # read again just before the command: the wheel of GPUI keeps applying for a
    # few frames and the hover lets time pass.
    f.point(view[0] + view[2] / 2, view[1] + 120)
    settle_scroll()
    before = snapshot("chat-message-list", anchor_key)
    anchor = before[anchor_key]
    # F8 is the default mute shortcut and, without a focused field, it is
    # consumed before the preview shortcuts: the command channel of the scenario
    # injects the message instead.
    (f.profile / "preview-chat-command.json").write_text(json.dumps({"action": "incoming"}))
    f.wait(lambda: (f.profile / "preview-chat-incoming").exists(),
           "Le message entrant de test n'a pas été publié")
    f.wait(lambda: "chat-scroll-dot" in layout(), "Le point rouge n'apparaît pas")
    after = snapshot("chat", "chat-message-list", "composer", "chat-scroll-down", "chat-scroll-dot")
    (destination / f"anchor-before-{language}.json").write_text(json.dumps(before, indent=2) + "\n")
    (destination / f"anchor-after-{language}.json").write_text(json.dumps(after, indent=2) + "\n")
    try:
        assert abs(after[anchor_key][1] - anchor[1]) <= 3
    except AssertionError:
        # The anchor trace explains the jump: target line, offset and line
        # resolved by `receive` (the diagnosis stays in the assertion).
        raise AssertionError(
            f"Le message entrant déplace la vue : {anchor_key} passe de {anchor[1]} à "
            f"{after[anchor_key][1]} ; ancre={f.load('preview-chat-anchor.json')}") from None
    assert_geometry(after, language + "-entrant")
    dot = after["chat-scroll-dot"]
    button = after["chat-scroll-down"]
    assert dot[0] >= button[0] and dot[1] <= button[1] + 6 and dot[0] + dot[2] <= button[0] + button[2] + 1, (
        f"Le point rouge n'est pas dans le coin du bouton {dot} / {button}")
    incoming = after.get("message-incoming-80")
    if incoming is not None:
        assert incoming[1] >= after["chat-message-list"][1] + after["chat-message-list"][3] - 1, (
            "Le nouveau message est visible alors qu'on lit l'historique")
    f.point(scrolled[0] + scrolled[2] / 2, scrolled[1] + scrolled[3] / 2)
    f.wait(lambda: f.load("preview-chat-scroll-tooltip.json")["text"] == UNREAD_BELOW[language],
           "L'infobulle ne signale pas les nouveaux messages plus bas")
    f.point(view[0] + view[2] / 2, view[1] + 120)
    time.sleep(0.3)
    f.capture(f"scroll-down-new-{language}")

    # Click: the last message comes back against the bottom (±1 px), the arrow
    # and its dot disappear.
    f.point(button[0] + button[2] / 2, button[1] + button[3] / 2)
    f.wait(lambda: "chat-scroll-down" in layout(), "La flèche a disparu avant le clic")
    f.xdo("click", 1)
    f.wait(lambda: "chat-scroll-down" not in layout(), "La flèche reste après le clic")
    absent("chat-scroll-down")
    absent("chat-scroll-dot")
    f.wait(lambda: scroll_state()["distance_from_bottom"] == 0, "La vue n'est pas revenue au bas")
    settled = snapshot("message-incoming-80", "chat-message-list", "composer")
    bottom = settled["message-incoming-80"]
    assert abs((bottom[1] + bottom[3]) - (last[1] + last[3])) <= 1, (
        f"Le dernier message n'est pas au bas de la vue {bottom} / {last}")
    assert bottom[1] + bottom[3] <= settled["composer"][1] + 1
    f.capture(f"scroll-down-clicked-{language}")
    print(f"OK flèche « aller tout en bas » ({language}) : apparition, placement 12/24, "
          f"infobulle, point rouge, clic au bas ±1 px", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/scroll-down"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ["parity-history-scroll", "parity-history-scroll-en"]:
        feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination,
                                 scenario, exercise=exercise)
