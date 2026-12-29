#!/usr/bin/env python3
"""Check the real board Add path: first page (no fields before a source),
single file action, displayed link origin after download, staged source, URL
analysis (install/detection, formats, long range), real download progress/cancel,
ranges, publish that closes, temporary cleanup, and pixel contrast of the accent
actions on hover.

The URL path runs the production backend against the offline yt-dlp fixture
(`chat-video-ytdlp.py`) and the native video module; nothing reaches the network
and no Matrix publication happens.
"""
import importlib.util
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import struct
import time
import wave
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
MEDIA = ROOT/"build-scripts/fixtures/media"
FIXTURES = ROOT/"crates/sion-video/tests/fixtures"
spec = importlib.util.spec_from_file_location("feedback", ROOT/"build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
Fixture, ui = feedback.Fixture, feedback.ui
colored_spec = importlib.util.spec_from_file_location("colored", ROOT/"build-scripts/check-gpui-colored-buttons.py")
assert colored_spec is not None and colored_spec.loader is not None
colored = importlib.util.module_from_spec(colored_spec)
colored_spec.loader.exec_module(colored)
catalog = json.loads((ROOT/"sion-gpui/assets/emoji.json").read_text())
JOY = next(i for i, entry in enumerate(catalog) if entry["emoji"] == "😂")
JOY_MATCHES = sum("joy" in entry["keywords"] for entry in catalog)


def make_fixture(destination):
    """Offline yt-dlp writing the real media fixtures on disk."""
    fake = destination/"yt-dlp.py"
    shutil.copyfile(ROOT/"build-scripts/fixtures/chat-video-ytdlp.py", fake)
    fake.chmod(0o700)
    calls = fake.with_suffix(".calls")
    calls.write_text("")
    fake.with_suffix(".json").write_text(json.dumps({
        "video": str(FIXTURES/"fixture-video-h264-short-gop.mp4"),
        "combined": str(FIXTURES/"fixture-av.mp4"),
        "long_video": str(MEDIA/"long-gop-64x48-40s.mp4"),
        "audio": str(MEDIA/"tone-4s.m4a"),
        "long_audio": str(MEDIA/"tone-40s.m4a"),
        "log": str(calls),
    }))
    return fake


def make_audio(destination, seconds=60, rate=8000):
    """60 s of modulated tone: the trimmer decodes a real waveform."""
    path = destination/f"decoupe-{seconds}s.wav"
    frames = bytearray()
    total = int(seconds*rate)
    for index in range(total):
        t = index/rate
        envelope = .25 + .7*abs(math.sin(math.pi*t/2.))
        frames += struct.pack("<h", max(-32768, min(32767, int(envelope*math.sin(2*math.pi*440*t)*28000))))
    with wave.open(str(path), "wb") as handle:
        handle.setnchannels(1)
        handle.setsampwidth(2)
        handle.setframerate(rate)
        handle.writeframes(bytes(frames))
    return path


def exercise(window, process, log, destination):
    f = Fixture(window, process, log, destination)
    scenario = log.stem
    config_path = Path(os.environ.get("SION_GPUI_TEST_YTDLP_CONFIG", ""))
    call_baseline = 0
    if config_path.is_file():
        calls_path = Path(json.loads(config_path.read_text())["log"])
        if calls_path.exists():
            call_baseline = len(calls_path.read_text().splitlines())
    meme = "meme" in scenario
    panel = "memeboard" if meme else "soundboard"
    url_mode = "url" in scenario
    missing = "missing" in scenario
    trimmer = "trimmer" in scenario
    cancel = "cancel" in scenario
    def layout():
        for _ in range(30):
            try:
                return f.load("preview-layout.json")
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(.03)
        raise AssertionError("Disposition illisible")

    def draft():
        # The file is rewritten during the paint: a reading may fall on a
        # partial write (truncated JSON), never on a wrong state.
        path = f.profile/"preview-import-draft.json"
        for _ in range(30):
            try:
                return json.loads(path.read_text()) if path.exists() else {}
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(.03)
        raise AssertionError("Brouillon illisible")

    def fields():
        for _ in range(30):
            try:
                return f.status()["fields"]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.03)
        raise AssertionError("Interactions illisibles")

    def calls():
        # All the scenarios of the file share the log of the fixture: only count
        # the calls of this one. The path of the log comes from the
        # configuration, not from the program (the "absent" scenario replaces it
        # after installation).
        config_path = Path(os.environ.get("SION_GPUI_TEST_YTDLP_CONFIG", ""))
        if not config_path.is_file():
            return []
        path = Path(json.loads(config_path.read_text())["log"])
        lines = path.read_text().splitlines() if path.exists() else []
        return [json.loads(line) for line in lines[call_baseline:] if line.strip()]

    def probe_calls(url):
        """Metadata probes asked by the client for this address.

        The GPUI client projects (`--simulate --print`) instead of dumping;
        `--dump-json` stays recognised so that it is logged as such, not taken
        for a download.
        """
        return [c for c in calls()
                if ("--dump-json" in c.get("args", []) or "--print" in c.get("args", []))
                and c.get("args") and str(c["args"][-1]).endswith(url)]

    def download_calls(url):
        """yt-dlp downloads (one or two tracks), without the probe."""
        return [c for c in calls()
                if "--dump-json" not in c.get("args", [])
                and "--print" not in c.get("args", [])
                and c.get("args") and str(c["args"][-1]).endswith(url)]

    def trim():
        # Read again as in `fields`: the file is rewritten at each frame.
        for _ in range(30):
            try:
                return f.status().get("trim") or {}
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(.03)
        raise AssertionError("Découpeur illisible")

    def drag(record, dx, dy=0, settle=.3):
        """Drags a handle (or the body) with a real mouse action, on a stable
        rectangle (two identical readings, as in `click`).
        """
        for _ in range(60):
            try:
                b = layout()[record]
                time.sleep(.25)
                if layout()[record] == b:
                    break
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.05)
        else:
            raise AssertionError("Poignée instable : "+record)
        x, y = b[0]+b[2]/2, b[1]+b[3]/2
        f.point(x, y)
        f.xdo("mousedown", 1)
        time.sleep(.12)
        for step in range(1, 9):
            f.point(x+dx*step/8, y+dy*step/8)
            time.sleep(.05)
        f.xdo("mouseup", 1)
        time.sleep(settle)

    def click_track(fraction):
        b = f.bounds("board-trim-lane")
        f.point(b[0]+b[2]*fraction, b[1]+b[3]/2)
        f.xdo("click", 1)
        time.sleep(.25)

    def drag_until(record, dx, predicate, message, attempts=3):
        """A synthetic drag can be lost under Lavapipe: its effect is checked and
        it is repeated when needed, without relaxing the assertion.
        """
        for _ in range(attempts):
            drag(record, dx)
            deadline = time.monotonic() + 2
            while time.monotonic() < deadline:
                try:
                    if predicate():
                        return
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    pass
                time.sleep(.05)
        raise AssertionError(message)

    def click(name, parent=None):
        """Click after a full-frame settle; the URL card repaints while the
        input caret blinks, so two tight reads can straddle two partial frames."""
        for _ in range(80):
            try:
                snapshot = layout()
                b = snapshot[name]
                p = snapshot.get(parent) if parent else None
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.08)
                continue
            if parent and p is None:
                time.sleep(.08)
                continue
            if parent and not (p[1]+12 <= b[1] and b[1]+b[3] <= p[1]+p[3]-12):
                f.point(p[0]+p[2]/2, p[1]+p[3]-35)
                f.xdo("click", 5 if b[1] > p[1]+12 else 4)
                time.sleep(.15)
                continue
            time.sleep(.25)
            try:
                again = layout()[name]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                continue
            if again == b:
                f.point(b[0]+b[2]/2, b[1]+b[3]/2)
                f.xdo("click", 1)
                time.sleep(.2)
                return
        raise AssertionError("Contrôle instable : "+name)

    def stable(name, attempts=40):
        """Rectangle read from a complete frame, as in `click`.

        `preview-layout.json` is rewritten during the paint: a single reading
        right after a `wait` may come before the probe is recorded, then the key
        returns. Two identical readings, the assertion is never relaxed.
        """
        for _ in range(attempts):
            try:
                snapshot = layout()
                b = snapshot[name]
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(.08)
                continue
            time.sleep(.12)
            try:
                if layout().get(name) == b:
                    return b
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                continue
        raise AssertionError("Rectangle instable : "+name)

    def empty_first_page(label):
        """First page: actions alone, no field, sending disabled. The absence is
        read in the painted probes (a field that is not rendered has no
        rectangle), not in the JSON of the interactions.
        """
        # A partial frame would turn an absence into a proof: both original
        # actions must be recorded (stable reading) before concluding that
        # something else is missing.
        for key in ("import-mode-file", "import-mode-url", "publish-import-empty"):
            stable(key)
        absent = [k for k in layout() if k.startswith((
            "board-import-name", "board-import-category", "board-import-emoji",
            "board-import-start", "board-import-end", "board-sound-trimmer",
        )) or k in (
            "board-import-origin", "prepare-import", "publish-import",
            "listen-import", "pick-import-file",
        )]
        assert not absent, (label+" : champs peints avant toute sélection", absent)
        for key in ("import-mode-file", "import-mode-url", "publish-import-empty"):
            assert key in layout(), (label+" : action absente", key, sorted(layout()))
        if meme:
            assert "listen-import-empty" in layout(), label+" : Tester mème absent du pied vide"
        # No action may be hovered during the measure: the previous click leaves
        # the pointer on a button (`high` background).
        f.point(8, 8)
        time.sleep(.3)
        shot = f.capture(label)
        file_bg = colored.background(shot, stable("import-mode-file"))
        link_bg = colored.background(shot, stable("import-mode-url"))
        assert file_bg == link_bg, ("Aucune origine ne doit être présélectionnée", file_bg, link_bg)

    def hover_check(name, label, expect_accent=True):
        """Real contrast on hover: dominant background and label read from the PNG.

        `control()` + `bg(accent)` leaves the `on_accent` label on a grey
        background; >= 3:1 and a background that changes on hover are required.
        """
        bounds = stable(name)
        # The previous action may leave the pointer on the button: the
        # background at rest must be read without a hover, or both measures are
        # identical.
        f.point(8, 8)
        time.sleep(.35)
        rest = f.capture("hover-"+label+"-repos")
        f.point(bounds[0]+bounds[2]/2, bounds[1]+bounds[3]/2)
        time.sleep(.45)
        hovered = f.capture("hover-"+label+"-survol")
        ratio, bg, glyph = colored.measure(hovered, bounds)
        rest_bg = colored.background(rest, bounds)
        assert bg != rest_bg, (label+" : le survol ne change pas le fond", bg, rest_bg)
        assert ratio >= 3.0, (label+f" : contraste {ratio:.2f}:1 au survol", bg, glyph)
        if expect_accent:
            assert not (abs(bg[0]-bg[1]) < 8 and abs(bg[1]-bg[2]) < 8), (
                label+" : le fond du survol est gris neutre", bg)
        f.point(8, 8)
        print(f"OK {scenario} : survol {label} {ratio:.2f}:1 (fond {bg}, libellé {glyph})", flush=True)

    def origin_tooltip(expected_url):
        """The title of the link is on the line of the actions; its tooltip carries
        the full title and the address. The probe is written by the tooltip
        builder on hover, like the `preview-tooltip.json` of the chat.
        """
        bounds = stable("board-import-origin")
        trace = f.profile/"preview-import-origin.json"
        if trace.exists():
            trace.unlink()
        f.point(bounds[0]+bounds[2]/2, bounds[1]+bounds[3]/2)
        f.wait(lambda: trace.exists(), "Le survol de l’origine n’ouvre pas d’infobulle")
        data = f.load("preview-import-origin.json")
        assert expected_url in data["text"], ("URL absente de l’infobulle", data)
        assert data["title"], data
        f.point(8, 8)
        time.sleep(.2)
        return data

    def assert_link_origin(expected_url):
        """After a download the technical mode is a file (a single source), but the
        displayed origin stays the link: active Link button, painted title,
        address in the tooltip.
        """
        f.wait(lambda: draft().get("origin") == "link", "L’origine lien est perdue après téléchargement")
        data = draft()
        assert data.get("url") is None, ("L’URL redevient une source technique", data)
        assert data.get("origin_url") == expected_url, ("Adresse d’origine", data)
        assert data.get("origin_title"), ("Titre d’origine", data)
        f.wait(lambda: "board-import-origin" in layout(), "Titre du lien absent de la ligne des actions")
        shot = f.capture("import-url-origin-"+panel+("-en" if scenario.endswith("-en") else ""))
        link_bg = colored.background(shot, stable("import-mode-url"))
        file_bg = colored.background(shot, stable("import-mode-file"))
        assert link_bg != file_bg, ("Le bouton Lien n’est pas marqué actif", link_bg, file_bg)
        origin_tooltip(expected_url)

    def open_dialog():
        f.wait(lambda: "add-"+panel in layout(), "Le vrai bouton Ajouter est absent")
        click("add-"+panel)
        f.wait(lambda: "board-import-dialog" in layout(), "Ajouter n’ouvre pas la carte d’ajout")
        dialog = stable("board-import-dialog")
        assert abs(dialog[2]-560) <= 2, dialog

    def enter(record, field, value, parent="board-import-dialog"):
        for _ in range(6):
            time.sleep(.35)
            click(record, parent if parent in layout() else None)
            time.sleep(.15)
            f.key("ctrl+a")
            f.xdo("type", "--window", window, "--clearmodifiers", "--delay", "60", value)
            deadline = time.monotonic() + 4.0
            while time.monotonic() < deadline:
                if fields().get(field) == value:
                    return
                time.sleep(.05)
            time.sleep(.5)
            if fields().get(field) == value:
                return
        f.capture("enter-failed-"+field)
        print("enter-failed", field, value, fields(), sorted(k for k in layout() if k.startswith("board")), flush=True)
        raise AssertionError("Saisie absente : "+field)

    def click_if_enabled(record, parent):
        """A disabled control keeps its rect; clicking it must change nothing."""
        click(record, parent)
        time.sleep(.25)

    def to_url_card():
        click("import-mode-url", "board-import-dialog")
        f.wait(lambda: "board-import-url-dialog" in layout(), "Le mode lien n’ouvre pas sa carte")
        f.wait(lambda: "board-import-dialog" not in layout(), "La première page reste peinte sous la carte lien")
        assert "board-import-name" not in layout(), "Des champs restent peints en mode lien"
        card = stable("board-import-url-dialog")
        assert abs(card[2]-500) <= 2, ("carte URL", card)
        # No separate Analyse action, a single button in the footer; the field
        # takes the width and the footer is separated from the body by 12-16 px.
        assert "board-url-analyze" not in layout(), "Le bouton Analyser est encore peint"
        body = stable("board-url-body")
        footer = stable("board-url-footer")
        assert body[3] > 0, ("corps sans hauteur", body)
        if "board-url-input" in layout():
            field = stable("board-url-input")
            assert field[2] >= body[2] - 8, ("le champ URL ne prend pas la largeur", field, body)
            # "From a link" puts the typing directly in the field.
            f.wait(lambda: f.status().get("focused_field") == "url", "Le champ du lien n’a pas le focus")
        else:
            # Without yt-dlp, the card only paints the installation: no field.
            assert draft().get("installed") is False, ("champ URL absent", draft())
        gap = footer[1] - (body[1] + body[3])
        assert 11.5 <= gap <= 16.5, ("séparation corps/pied hors budget", gap, body, footer)
        bottom = card[1] + card[3] - (footer[1] + footer[3])
        assert 19 <= bottom <= 22, ("pied non tenu dans la carte", bottom, card, footer)
        f.wait(lambda: draft().get("installed") is not None, "Détection yt-dlp absente")
        # The link starts by itself: no choice button before the probe.
        assert "board-url-choose-quality" not in layout(), "« Choisir la qualité… » encore peint"
        return "board-import-url-dialog"

    def back_to_file():
        click("board-url-cancel", "board-import-url-dialog")
        f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
               "Annuler ne revient pas à la carte fichier")
        assert draft().get("mode") == "file"
        assert draft().get("origin") in (None, "none")

    def probe_then_stop(url, parent="board-import-url-dialog", key=None):
        """Download (or Enter, same action) probes then stops on a guard (range > 5
        min or track > 40 MB): the information is shown, no intent survives, no
        media is requested.
        """
        enter("board-url-input", "url", url, parent)
        if key:
            f.key(key)
        else:
            click("board-url-download", parent)
        f.wait(lambda: draft().get("info") is not None and draft().get("phase") in ("idle", "ready"),
               "Le geste Télécharger n’a pas sondé le lien")
        f.wait(lambda: draft().get("title"), "Titre analysé absent")

    def instagram_qualities(url, parent="board-import-url-dialog", always=False):
        """Instagram refuses anonymous access: the choice of the browser opens,
        then gives way to the qualities once the analysis succeeds with it (same
        flow as the video import of the chat). `always` ticks "Always use this
        profile for Instagram" before the click.
        """
        enter("board-url-input", "url", url, parent)
        click("board-url-download", parent)
        f.wait(lambda: draft().get("login_required") is True, "Le refus d’Instagram n’ouvre pas le choix du navigateur")
        f.wait(lambda: "board-browser-panel" in layout(), "Choix du navigateur absent")
        assert not any(k.startswith("board-url-quality-") for k in layout()), "Des qualités avant toute analyse"
        assert draft().get("browser_always") is False, ("« Toujours » coché d’office", draft())
        if always:
            click("board-browser-always", parent)
            f.wait(lambda: draft().get("browser_always") is True, "La case « Toujours » ne se coche pas")
        click("board-browser-firefox", parent)
        f.wait(lambda: draft().get("info") is not None and draft().get("phase") in ("idle", "ready"),
               "L’analyse avec le navigateur n’aboutit pas")
        f.wait(lambda: "board-browser-panel" not in layout(), "Le choix du navigateur reste sous les qualités")
        f.wait(lambda: "board-url-browser-using" in layout(), "Le navigateur utilisé n’est pas rappelé")
        # This analysis downloads nothing and writes no intent.
        time.sleep(.4)
        assert not download_calls("SyntheticReel1/"), "L’analyse avec le navigateur a téléchargé"
        assert draft().get("download_intent") is None, ("Analyse et intention", draft())

    def prepare_and_publish(clip_duration="10.5" if meme else "20.5", kept_original=False, hover=False):
        # The accented button of the footer is Send (`publish-import`); the
        # technical way `prepare-import` only exists in the preview and stays a
        # discreet button, without an accent contrast to measure.
        clip = f.profile/"cache/imports"/("preview-clip.mp4" if meme else "preview-clip.ogg")
        published = f.profile/"preview-import-publish.json"
        if meme:
            # A meme has the visual trimmer too: a strip of video frames, the
            # tracks, and a selection limited to 10 s. No numeric fields, nor
            # the volume specific to sounds.
            f.wait(lambda: "board-sound-trimmer" in layout(), "Découpeur du mème absent")
            assert "board-import-start" not in layout() and "board-import-end" not in layout(), \
                "Champs numériques du mème encore visibles"
            assert "board-import-gain" not in layout(), "Le mème montre le volume des sons"
            f.wait(lambda: "board-trim-frames" in layout(), "Frise d’images du mème absente")
            # The video itself: 240 px area, frozen at the start of the
            # selection at rest (the playback paints its frames there).
            f.wait(lambda: "board-meme-video" in layout(), "Zone vidéo du mème absente")
            f.wait(lambda: trim().get("video_still") is True, "Image fixe du mème absente")
            assert trim().get("frames") == 8, ("Frise incomplète", trim())
            # Screen on the left, name and category on the right; widened window
            # that fits whole, footer included, without scrolling.
            screen, name = stable("board-meme-video"), stable("board-import-name")
            assert screen[0] + screen[2] <= name[0] and abs(screen[1] - name[1]) < 40, (screen, name)
            dialog = stable("board-import-dialog")
            assert abs(dialog[2] - 780) <= 2, dialog
            footer = stable("publish-import")
            assert footer[1] + footer[3] <= dialog[1] + dialog[3] + 1, ("Le pied du mème déborde", footer, dialog)
            drag("board-trim-right", 900)
            assert trim()["end"] <= 10.001, ("Sélection au-delà de 10 s", trim())
            time.sleep(.3)
            f.capture("import-memeboard-trimmer")
        else:
            # The trimmer replaces the numeric fields: the selection must be
            # real (decoded waveform) and limited by the handle.
            f.wait(lambda: "board-sound-trimmer" in layout(), "Découpeur son absent")
            f.wait(lambda: trim().get("peaks") == "ready", "Forme d’onde non décodée")
            assert "board-import-start" not in layout() and "board-import-end" not in layout(), \
                "Champs numériques du son encore visibles"
            wave = trim().get("wave") or {}
            assert wave.get("buckets") == 600 and wave.get("loud", 0) > 300, ("Forme d’onde vide", wave)
            drag("board-trim-right", 900)
            assert trim()["end"] <= 20.001, ("Sélection au-delà de 20 s", trim())
            assert trim()["over"] is False
            if kept_original:
                # Whole source ≤ 20 s and ≤ 1 MiB: its bytes are kept.
                click("prepare-import", "board-import-dialog")
                deadline = time.monotonic() + 8
                while time.monotonic() < deadline and draft().get("phase") != "ready":
                    time.sleep(.1)
                assert draft().get("phase") == "ready", "Préparation de la fenêtre complète absente"
                original_clip = Path(draft()["prepared_key"])
                assert original_clip.read_bytes() == Path(draft()["source_staged"]).read_bytes(), \
                    "Un clip complet ≤ 20 s/≤ 1 Mio est réencodé"
            drag_until("board-trim-right", -55,
                       lambda: draft().get("prepared_key") is None,
                       "La sélection garde un clip périmé") if kept_original else drag("board-trim-right", -55)
            if kept_original:
                f.wait(lambda: not original_clip.exists(), "Le clip périmé n’est pas supprimé")
            f.capture("import-"+panel+"-selection")
            time.sleep(.3)
        if meme:
            # "Test for me" first: prepares then plays locally, without ever
            # publishing to Matrix.
            assert not published.exists(), "La modale a publié avant le clic Envoyer"
            click("listen-import", "board-import-dialog")
            f.wait(lambda: f.load("preview-settings-action.json")["action"] == "import-listen",
                   "Tester mème n’écoute pas en local")
            assert not published.exists(), "Tester un mème publie sur Matrix"
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline and not draft().get("prepared_key"):
                time.sleep(.1)
            assert draft().get("prepared_key"), "Tester un mème ne prépare pas son clip"
        else:
            # No clip prepared here: the click on Send prepares AND publishes,
            # in one action (the invalidation has just deleted one).
            assert draft().get("prepared_key") is None, "Un clip périmé survit à la sélection"
        prepared = None
        if draft().get("prepared_key"):
            prepared = Path(draft()["prepared_key"])
        if hover:
            hover_check("publish-import", scenario+"-publish")
        if prepared is not None and meme:
            if "board-meme-video" in layout():
                # The screen of the trimmer already shows the video: no extra
                # thumbnail after "Test for me".
                time.sleep(.3)
                assert "board-import-thumbnail" not in layout(), "La vignette double l’écran du mème"
            else:
                f.wait(lambda: "board-import-thumbnail" in layout(), "La vignette locale ne s’affiche pas")
        stamp = prepared.stat().st_mtime_ns if prepared else None

        def listen():
            if meme:
                click("listen-import", "board-import-dialog")
                f.wait(lambda: f.load("preview-settings-action.json")["action"] == "import-listen", "Préécoute absente")
                click("listen-import", "board-import-dialog")
            else:
                before = trim()
                click("board-trim-play", "board-import-dialog")
                f.wait(lambda: (f.profile/"preview-sound-audition.json").exists(), "Préécoute absente")
                proof = f.load("preview-sound-audition.json")
                assert proof["local"] is True, ("Préécoute non locale", proof)
                assert abs(proof["start"]-before["start"]) < .01 and abs(proof["end"]-before["end"]) < .01, (proof, before)
                click("board-trim-test", "board-import-dialog")
                f.wait(lambda: not trim().get("playing"), "La préécoute continue après arrêt")
            if meme:
                assert prepared is not None and prepared.stat().st_mtime_ns == stamp, "Tester réencode le clip"
        listen()
        enter("board-import-name", "name", "Nom final")
        enter("board-import-category", "category", "Tests/Extraits")
        click("board-import-emoji", "board-import-dialog")
        f.wait(lambda: f.status()["picker"] and f.status()["picker"]["target"] == "board", "Sélecteur emoji absent")
        click("emoji-search")
        f.xdo("type", "--window", window, "--clearmodifiers", ":joy:")
        f.wait(lambda: f.status()["picker"]["matches"] == JOY_MATCHES, "Recherche emoji absente")
        click(f"emoji-item-{JOY}")
        f.wait(lambda: fields()["emoji"] == "😂", "Emoji non conservé")
        if not meme:
            b = f.bounds("board-import-gain")
            f.point(b[0]+b[2]*.18, b[1]+b[3]/2)
            f.xdo("click", 1)
            f.wait(lambda: 0 < float(fields()["gain"]) < 1, "Le gain ne suit pas le curseur")
        gain = fields().get("gain", "1")
        f.capture("import-"+panel+"-ready")
        region = None if meme else trim()
        action_before = f.load("preview-settings-action.json")["action"]
        # A SINGLE click on Send: prepares at most once, then publishes.
        click("publish-import", "board-import-dialog")
        f.wait(lambda: (f.profile/"preview-import-publish.json").exists(), "Envoi préparé non raccordé")
        sent_stat = (f.profile/"preview-import-publish.json").stat().st_mtime_ns
        sent = None
        for _ in range(40):
            try:
                candidate = f.load("preview-import-publish.json")
                if "start" in candidate and "name" in candidate:
                    sent = candidate
                    break
            except (FileNotFoundError, json.JSONDecodeError):
                pass
            time.sleep(.05)
        assert sent is not None, "Payload publié illisible ou incomplet"
        assert sent["board"] == "!preview-board:sion.test"
        assert sent["name"] == "Nom final" and sent["category"] == "Tests/Extraits" and sent["emoji"] == "😂"
        assert sent["meme"] == meme
        if meme:
            # Test then Send reuses the prepared clip: no second preparation in
            # between.
            assert prepared is not None and sent["file"] == str(prepared), (sent, prepared)
            assert f.load("preview-settings-action.json")["action"] == action_before, \
                "Envoyer après Tester réencode le clip au lieu de le réutiliser"
        else:
            assert str(sent["file"]).startswith("cache/imports/") or "cache/imports" in str(sent["file"]), sent
            # The sound had no clip: the click on Send prepared then published.
            assert f.load("preview-settings-action.json")["action"] == "import-stage", \
                "Envoyer n’a pas préparé le clip dans le même geste"
        assert sent["mode"] == "file" and sent["source_staged"], sent
        # A single source in the payload: the staged copy, never the URL.
        assert sent.get("url") in (None, ""), ("URL et copie dans le même payload", sent)
        assert sent["mime"] == ("video/mp4" if meme else "audio/ogg"), sent
        assert sent.get("gain", "1") == gain
        if not meme:
            assert abs(float(sent["start"])-region["start"]) < .002, ("start publié", sent["start"], region)
            assert abs(float(sent["end"])-region["end"]) < .002, ("end publié", sent["end"], region)
            assert float(sent["end"])-float(sent["start"]) <= 20.001, ("clip > 20 s", sent)
        staged = Path(sent["source_staged"])
        f.wait(lambda: "board-import-dialog" not in layout(), "La publication ne ferme pas la modale")
        f.wait(lambda: (f.profile/"preview-import-published.json").exists(), "Succès de publication non tracé")
        # No second action: the payload is not rewritten afterwards.
        time.sleep(1.2)
        assert (f.profile/"preview-import-publish.json").stat().st_mtime_ns == sent_stat, \
            "Un second envoi est parti sans second clic"
        if prepared is not None:
            f.wait(lambda: not prepared.exists(), "Succès : clip préparé conservé")
        f.wait(lambda: not staged.exists(), "Succès : source stagée conservée")
        if meme and prepared is not None:
            assert not (prepared.parent/"preview-clip_apercu.webp").exists(), "Succès : vignette conservée"
        return sent

    def exercise_trimmer():
        """Scenario dedicated to the trimmer: tracks, handle, payload, preview,
        invalidation of the prepared clip, original kept, edges of the window.
        """
        def mmss(seconds):
            tenths = int(round(seconds*10))
            minutes, rest = divmod(tenths, 600)
            return f"{minutes}:{rest//10:02d}.{rest%10}"

        lang = "-en" if scenario.endswith("-en") else ""

        open_dialog()
        click("import-mode-file", "board-import-dialog")
        f.wait(lambda: bool(draft().get("source_staged")), "Choix fichier non stagé")
        original = Path(os.environ["SION_GPUI_TEST_IMPORT_AUDIO"])
        original_hash = hashlib.sha256(original.read_bytes()).hexdigest()
        staged_before = Path(draft()["source_staged"])
        assert staged_before != original and staged_before.exists(), "La copie privée manque"
        f.wait(lambda: trim().get("peaks") == "ready", "Forme d’onde non décodée")
        assert abs(trim()["duration"]-60) < .1, trim()
        assert trim()["start"] == 0 and abs(trim()["end"]-20) < .001, trim()
        # A single track (the whole source) under its mini map, without a fixed
        # zoom.
        f.wait(lambda: "board-trim-lane" in layout() and "board-trim-overview" in layout(), "Piste ou mini-carte absente")
        assert "board-trim-zoom" not in layout(), "Ancienne piste de zoom encore affichée"
        assert trim()["view"] == [0, 60] or abs(trim()["view"][1]-60) < .1, trim()
        assert "board-import-start" not in layout() and "board-import-end" not in layout(), \
            "Champs numériques du son encore visibles"
        lane = f.bounds("board-trim-lane")
        minimap = f.bounds("board-trim-overview")
        assert lane[2] > 300 and abs(minimap[2]-lane[2]) <= 1, (lane, minimap)
        wave = trim()["wave"]
        assert wave["buckets"] == 600 and wave["loud"] > 300 and wave["level"] > .2, wave
        f.capture("import-sound-trimmer"+lang)

        # Edges of the window: the dialog and the track fit in 760 px.
        geometry = dict(line.split("=", 1) for line in f.xdo("getwindowgeometry", "--shell", window).splitlines() if "=" in line)
        width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
        current, dlg = geometry, None
        for _ in range(20):
            f.xdo("windowsize", "--sync", window, "760", "620")
            time.sleep(.4)
            try:
                current = dict(line.split("=", 1) for line in f.xdo("getwindowgeometry", "--shell", window).splitlines() if "=" in line)
                dlg = f.bounds("board-import-dialog")
            except (KeyError, FileNotFoundError, json.JSONDecodeError):
                continue
            # The dialog keeps 560 px; its new centring (x ≈ 100) proves that
            # GPUI handled the resize.
            if int(current["WIDTH"]) <= 800 and dlg[0] < 200:
                break
        else:
            raise AssertionError(("redimensionnement ignoré", current, dlg))
        for _ in range(10):
            dlg = f.bounds("board-import-dialog")
            zone = layout().get("board-sound-trimmer")
            if zone and zone[1] >= dlg[1]+8 and zone[1]+zone[3] <= dlg[1]+dlg[3]-8:
                break
            f.point(dlg[0]+dlg[2]/2, dlg[1]+dlg[3]/2)
            f.xdo("click", 5)
            time.sleep(.25)
        dlg = f.bounds("board-import-dialog")
        window_width = int(current["WIDTH"])
        assert dlg[0] >= 0 and dlg[0]+dlg[2] <= window_width, ("modale hors fenêtre", window_width, dlg)
        lane = f.bounds("board-trim-overview")
        assert lane[0] >= dlg[0]+16 and lane[0]+lane[2] <= dlg[0]+dlg[2]-16+1, ("piste hors modale", dlg, lane)
        f.capture("import-sound-trimmer-narrow"+lang)
        for _ in range(20):
            f.xdo("windowsize", "--sync", window, str(width), str(height))
            time.sleep(.4)
            try:
                if f.bounds("board-import-dialog")[0] > 300:
                    break
            except (KeyError, FileNotFoundError, json.JSONDecodeError):
                continue
        else:
            raise AssertionError("Fenêtre non restaurée")

        # Cursor placed by a click in the track, then "Start here".
        click_track(.25)
        f.wait(lambda: trim().get("cursor") is not None, "Clic zoom sans curseur")
        cursor = trim()["cursor"]
        assert 12 <= cursor <= 18, cursor
        click("board-trim-fix-start", "board-import-dialog")
        f.wait(lambda: trim()["start"] > 10, "Fixer le début sans effet")
        fixed = trim()
        assert fixed["readout"].startswith(mmss(fixed["start"])+"–"), (fixed["readout"], fixed["start"])

        # Drag the left handle: start, readout and payload.
        before = trim()
        drag("board-trim-left", 20)
        after = trim()
        assert after["start"] > before["start"] + 1.0, ("poignée gauche", before, after)
        assert after["readout"] != before["readout"], (before, after)
        assert after["readout"].startswith(mmss(after["start"])+"–"), after["readout"]
        assert abs(float(fields()["start"])-after["start"]) < .0015, (fields().get("start"), after)
        assert abs(float(fields()["end"])-after["end"]) < .0015, (fields().get("end"), after)
        assert after["end"]-after["start"] <= 20.001 and after["over"] is False

        # Local preview BEFORE any encoding: "▶ Play" starts from the cursor,
        # left on the dragged start, to the end of the selection.
        assert abs(after["cursor"]-after["start"]) < .01, ("Le curseur ne suit pas la poignée", after)
        click("board-trim-play", "board-import-dialog")
        f.wait(lambda: (f.profile/"preview-sound-audition.json").exists(), "Préécoute avant encodage absente")
        proof = f.load("preview-sound-audition.json")
        assert proof["local"] is True and abs(proof["gain"]-1.) < .001, proof
        assert abs(proof["start"]-after["start"]) < .01 and abs(proof["end"]-after["end"]) < .01, (proof, after)
        assert not (f.profile/"cache/imports"/"preview-clip.ogg").exists(), "La préécoute a encodé un clip"
        f.wait(lambda: trim().get("playing") is True, "La préécoute ne démarre pas")
        click("board-trim-play", "board-import-dialog")
        f.wait(lambda: trim().get("playing") is False, "Lire/Pause ne coupe pas la préécoute")
        assert f.load("preview-sound-audition-stop.json")["reason"] == "pause"
        f.capture("import-sound-trimmer-audition"+lang)

        # "Test" plays then stops, without encoding.
        click("board-trim-test", "board-import-dialog")
        f.wait(lambda: trim().get("playing") is True, "Tester n’auditionne pas")
        click("board-trim-test", "board-import-dialog")
        f.wait(lambda: trim().get("playing") is False, "Tester ne s’arrête pas")

        # Gain 0–3 applied to the preview (a single layer).
        b = f.bounds("board-import-gain")
        f.point(b[0]+b[2]*.18, b[1]+b[3]/2)
        f.xdo("click", 1)
        f.wait(lambda: 0 < trim().get("gain", 1) < 1, "Le gain ne suit pas le curseur")
        gain = trim()["gain"]
        click("board-trim-test", "board-import-dialog")
        f.wait(lambda: abs(f.load("preview-sound-audition.json")["gain"]-gain) < .001, "Gain non appliqué à la préécoute")
        click("board-trim-test", "board-import-dialog")
        f.wait(lambda: trim().get("playing") is False, "Tester ne s’arrête pas")

        # Prepare (technical way of the preview), then change the selection: the
        # stale clip disappears and Send cannot bring it back.
        click("prepare-import", "board-import-dialog")
        f.wait(lambda: draft().get("phase") == "ready", "Préparation absente")
        prepared = Path(draft()["prepared_key"])
        assert prepared.exists()
        f.capture("import-sound-trimmer-ready"+lang)
        drag_until("board-trim-right", -30,
                   lambda: draft().get("prepared_key") is None,
                   "La sélection garde un clip préparé")
        f.wait(lambda: not prepared.exists(), "Le clip périmé n’est pas supprimé")
        # Send stays offered (one click), but starts a new preparation: no stale
        # clip is reused.
        assert "publish-import" in layout(), "Envoyer disparaît alors qu'une sélection valide existe"
        assert "prepare-import" not in layout() or draft().get("prepared_key") is None

        # Without a name, Send publishes nothing; the field is never prefilled.
        assert fields()["name"] == "", ("Nom prérempli depuis le fichier", fields())
        click("publish-import", "board-import-dialog")
        time.sleep(.8)
        assert not (f.profile/"preview-import-publish.json").exists(), "Publié sans nom"
        enter("board-import-name", "name", "Decoupe")

        # A single click on Send: prepares then publishes. Payload = selection.
        region = trim()
        click("publish-import", "board-import-dialog")
        f.wait(lambda: (f.profile/"preview-import-publish.json").exists(), "Envoi préparé non raccordé")
        sent = f.load("preview-import-publish.json")
        assert abs(float(sent["start"])-region["start"]) < .002, ("start publié", sent["start"], region)
        assert abs(float(sent["end"])-region["end"]) < .002, ("end publié", sent["end"], region)
        assert sent["mode"] == "file" and sent["mime"] == "audio/ogg", sent
        published_clip = Path(sent["file"])
        f.wait(lambda: "board-import-dialog" not in layout(), "La publication ne ferme pas la modale")
        f.wait(lambda: not published_clip.exists() and not Path(sent["source_staged"]).exists(), "Temporaires conservés")
        assert original.exists() and hashlib.sha256(original.read_bytes()).hexdigest() == original_hash, \
            "Le fichier original a été modifié"
        f.capture("import-sound-trimmer-done"+lang)
        print(f"OK {scenario}: découpeur son (pistes, zoom, poignée→payload, préécoute locale, clip périmé, original conservé)", flush=True)

    if scenario.endswith("-auto"):
        # Sound from a link: typing the link is enough, the analysis then the
        # download start by themselves, without a click on "Download". The title
        # of the video is never taken as the name.
        open_dialog()
        card = to_url_card()
        f.wait(lambda: draft().get("installed") is True, "yt-dlp non détecté")
        link = "http://a/oneclick" if meme else "http://a/short"
        enter("board-url-input", "url", link, card)
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline and not draft().get("source_staged"):
            time.sleep(.1)
        assert draft().get("source_staged"), ("Le lien saisi ne s’est pas téléchargé seul", draft())
        probes = probe_calls(link)
        downloads = download_calls(link)
        assert len(probes) == 1 and downloads, ("Une sonde puis le téléchargement", calls())
        if meme:
            assert any("height<=1080" in str(arg) for arg in downloads[0]["args"]), (
                "Le mème automatique ne prend pas la meilleure qualité sous la limite", downloads[0])
        else:
            assert len(downloads) == 1, ("Un seul téléchargement audio", calls())
        assert draft().get("origin") == "link", draft()
        f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
               "La source téléchargée ne revient pas à la carte fichier")
        assert fields()["name"] == "", ("Le titre de la vidéo est repris comme nom", fields())
        time.sleep(.4)
        f.capture("import-url-auto-staged")
        print(f"OK {scenario}: lien saisi → analyse et téléchargement seuls, nom laissé à saisir", flush=True)
        return

    if not url_mode:
        if trimmer:
            exercise_trimmer()
            return
        if cancel:
            # The real picker may return without a file: nothing may change
            # (origin, fields, footer).
            open_dialog()
            empty_first_page("import-cancel-empty")
            click("import-mode-file", "board-import-dialog")
            f.wait(lambda: "publish-import-empty" in layout() and not draft().get("job"),
                   "L’annulation du sélecteur laisse la modale occupée")
            time.sleep(.6)
            assert draft().get("source_staged") is None, draft()
            assert draft().get("origin") in (None, "none"), draft()
            empty_first_page("import-cancel-after-file")
            card = to_url_card()
            click("board-url-cancel", card)
            f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
                   "Annuler la carte lien ne revient pas à la première page")
            assert draft().get("origin") in (None, "none"), draft()
            empty_first_page("import-cancel-after-link")
            print(f"OK {scenario}: annulation fichier et lien sans faux changement", flush=True)
            return
        # First page: two original actions, no field until a source is chosen,
        # sending disabled.
        open_dialog()
        lang = "-en" if scenario.endswith("-en") else ""
        empty_first_page("import-"+panel+"-empty"+lang)
        assert draft().get("origin") in (None, "none"), draft()
        assert draft().get("source_staged") is None
        if scenario == "parity-import-sound":
            geometry = dict(line.split("=", 1) for line in f.xdo("getwindowgeometry", "--shell", window).splitlines() if "=" in line)
            width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
            for _ in range(20):
                f.xdo("windowsize", "--sync", window, "760", "620")
                time.sleep(.4)
                try:
                    dlg = f.bounds("board-import-dialog")
                    current = dict(line.split("=", 1) for line in f.xdo("getwindowgeometry", "--shell", window).splitlines() if "=" in line)
                except (KeyError, FileNotFoundError, json.JSONDecodeError):
                    continue
                if int(current["WIDTH"]) <= 800 and dlg[0] < 200:
                    break
            else:
                raise AssertionError("La première page ignore le redimensionnement")
            assert dlg[0] >= 0 and dlg[0]+dlg[2] <= int(current["WIDTH"]), ("modale hors fenêtre", dlg)
            f.capture("import-sound-empty-narrow")
            for _ in range(20):
                f.xdo("windowsize", "--sync", window, str(width), str(height))
                time.sleep(.4)
                try:
                    if f.bounds("board-import-dialog")[0] > 300:
                        break
                except (KeyError, FileNotFoundError, json.JSONDecodeError):
                    continue
            else:
                raise AssertionError("Fenêtre non restaurée")
        click("import-mode-file", "board-import-dialog")
        f.wait(lambda: bool(draft().get("source_staged")), "Choix fichier non stagé")
        first_staged = draft()["source_staged"]
        assert Path(first_staged).exists(), "La copie stagée n’existe pas"
        assert draft().get("origin") == "file", ("Origine locale non marquée", draft())
        assert draft().get("source_name") == ("controle.mp4" if meme else "controle.wav")
        assert float(fields()["end"]) == (10 if meme else 20)
        assert fields()["category"] == "Jeux", "Ajouter perd la catégorie sélectionnée"
        # The name is never derived from the file: it has to be chosen.
        assert fields()["name"] == "", ("Nom prérempli depuis le fichier", fields())
        f.wait(lambda: "board-import-name-required" in layout(), "Le nom obligatoire n’est pas signalé")
        f.wait(lambda: f.status().get("focused_field") == "name", "Le champ du nom n’a pas le focus")
        f.wait(lambda: "board-import-origin" in layout(), "Le nom de la source locale n’est pas peint")
        assert "pick-import-file" not in layout(), "Le second bouton fichier est encore là"
        # The layout probe is written at prepaint: let the frame be presented
        # before the capture, or the PNG still shows the empty page.
        time.sleep(.6)
        f.capture("import-"+panel+"-local")
        # A real choice replaces the previous source; a typed name survives.
        enter("board-import-name", "name", "Nom avant")
        click("import-mode-file", "board-import-dialog")
        f.wait(lambda: draft().get("source_staged") not in (None, first_staged), "Le second choix ne remplace pas la source")
        second_staged = draft()["source_staged"]
        f.wait(lambda: Path(second_staged).exists() and not Path(first_staged).exists(),
               "L’ancienne copie stagée n’est pas supprimée")
        assert fields()["name"] == "Nom avant", "L’analyse écrase un nom personnalisé"
        assert draft().get("origin") == "file", draft()
        # Link mode: the first page disappears (no fields behind), the staged
        # copy is deleted, the card is 500 px wide, Enter = Download.
        card = to_url_card()
        f.wait(lambda: draft().get("mode") == "url", "Le mode lien n’est pas mémorisé")
        f.wait(lambda: not Path(second_staged).exists(), "Changer de mode conserve la copie stagée")
        assert draft().get("source_staged") is None and draft().get("url") is None
        f.wait(lambda: draft().get("installed") is True,
               f"La détection yt-dlp n’a pas répondu ({draft()})")
        # Enter in the field does exactly what the footer does: the probe
        # starts, the range > 5 min is missing, so nothing is downloaded.
        probe_then_stop("http://a/long", key="Return")
        assert draft()["info"]["duration"] == 400
        assert draft().get("source_staged") is None
        assert not download_calls("/long"), "Entrée a téléchargé malgré la plage obligatoire"
        assert draft().get("download_intent") is None, ("L’intention survit au refus de plage", draft())
        f.wait(lambda: "board-url-start" in layout() and "board-url-end" in layout(),
               "Plage > 5 min absente")
        if not meme:
            assert "board-url-quality-360" not in layout(), "Un son propose des formats vidéo"
        # Changing the URL clears the analysis: no stale metadata.
        enter("board-url-input", "url", "http://a/another", card)
        f.wait(lambda: draft().get("info") is None and draft().get("title") is None,
               "Changer l’URL garde l’ancienne analyse")
        time.sleep(.4)
        assert "board-url-start" not in layout(), "La plage de l’ancienne URL reste visible"
        back_to_file()
        assert draft().get("url") is None and draft().get("title") is None
        assert draft().get("download_range") is None
        empty_first_page("import-"+panel+"-after-link-back"+lang)
        f.wait(lambda: "import-mode-file" in layout() and "board-url-input" not in layout(),
               "Les actions d’origine ne reviennent pas après le lien")
        # Third file: same preparation and publication as before.
        click("import-mode-file", "board-import-dialog")
        f.wait(lambda: bool(draft().get("source_staged")), "Second choix fichier non stagé")
        staged = draft()["source_staged"]
        assert draft().get("url") is None and Path(staged).exists()
        assert draft().get("origin") == "file", draft()
        prepare_and_publish(hover=scenario == "parity-import-sound")
        print(f"OK {scenario}: première page Tauri, action fichier unique, remplacement, origine lien, survol, publication", flush=True)
        return

    # URL: installation/detection, formats, source range, real download,
    # progress, cancellation, 40 MB guard.
    open_dialog()
    card = to_url_card()
    f.wait(lambda: draft().get("installed") is not None, "Détection yt-dlp absente")
    if missing:
        f.wait(lambda: draft().get("installed") is False, "yt-dlp absent n’est pas signalé")
        assert "board-url-install" in layout() and "board-url-analyze" not in layout(), \
            "Le bouton Installer manque quand yt-dlp est absent"
        b = f.bounds("board-url-install")
        click("board-url-install", card)
        f.wait(lambda: draft().get("phase") == "installing", "Installation non lancée")
        f.wait(lambda: "board-url-progress" in layout(), "Progression d’installation absente")
        f.capture("import-url-installing")
        f.wait(lambda: draft().get("installed") is True, "Installation non terminée")
        f.wait(lambda: "board-url-download" in layout() and "board-url-install" not in layout(),
               "Télécharger ne revient pas après installation")
        # After the installation, the footer probes a long source and stops on
        # the mandatory range: no download.
        probe_then_stop("http://a/long")
        assert draft()["info"]["duration"] == 400
        time.sleep(.4)
        assert not download_calls("/long"), "Le geste Télécharger a téléchargé avant la plage"
        assert draft().get("download_intent") is None, ("L’intention survit au refus de plage", draft())
        f.capture("import-url-installed")
        f.key("Escape")
        f.wait(lambda: "board-import-url-dialog" not in layout(), "Échap ne ferme pas la carte lien")
        print(f"OK {scenario}: détection absente, bouton Installer, progression, analyse après installation", flush=True)
        return

    f.wait(lambda: draft().get("installed") is True, "La fixture yt-dlp n’est pas détectée")
    if not meme:
        # A click on Download **without analysing**: the probe starts under the
        # click, then the 40 MB guard refuses the large download. The
        # information and the reason stay visible; no media is requested.
        enter("board-url-input", "url", "http://a/huge-audio", card)
        click("board-url-download", card)
        f.wait(lambda: draft().get("info") is not None and "board-url-too-large" in layout(),
               "Le clic direct n’a pas sondé la garde 40 Mo")
        info = draft()["info"]
        assert info["duration"] == 400 and info["audio_size"] > 40*1024*1024, info
        assert draft().get("source_staged") is None, "Un téléchargement > 40 Mo part quand même"
        assert draft().get("phase") in ("idle", "ready"), draft()
        assert len(probe_calls("/huge-audio")) == 1, ("Une seule sonde par clic", calls())
        assert not download_calls("/huge-audio"), "Le gros média a été téléchargé"
        assert draft().get("download_intent") is None, ("L’intention survit au refus", draft())
        f.capture("import-url-too-large")
        # Same for > 5 min: the probe returns, the card shows the mandatory
        # range, nothing starts before the bounds.
        enter("board-url-input", "url", "http://a/long", card)
        click("board-url-download", card)
        f.wait(lambda: draft().get("info") is not None,
               "Le clic direct n’a pas sondé la source longue")
        assert draft()["info"]["duration"] == 400
        f.wait(lambda: "board-url-start" in layout() and "board-url-end" in layout(),
               "Plage > 5 min absente en mode lien")
        assert draft().get("source_staged") is None, "Un téléchargement long part sans plage"
        assert not download_calls("/long"), "Le média long a été téléchargé sans plage"
        assert draft().get("download_intent") is None, ("L’intention survit au refus de plage", draft())
        f.capture("import-url-oneclick-range" + ("-en" if scenario.endswith("-en") else ""))
        # Valid range then real download: progress, native cut.
        enter("board-url-start", "download_start", "10", card)
        enter("board-url-end", "download_end", "20", card)
        f.wait(lambda: draft().get("download_range") is None, "Le brouillon garde une plage avant l’envoi")
        if scenario == "parity-import-url-sound":
            # Small viewport, longest state (information + range): only the body
            # scrolls, the footer and its separation stay visible in the card.
            geometry = dict(line.split("=", 1) for line in f.xdo("getwindowgeometry", "--shell", window).splitlines() if "=" in line)
            width, height = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
            f.xdo("windowsize", "--sync", window, "760", "620")
            time.sleep(.6)
            small = stable("board-import-url-dialog")
            sbody = stable("board-url-body")
            sfooter = stable("board-url-footer")
            assert small[1] >= 0 and small[1]+small[3] <= 620, ("carte hors fenêtre", small)
            assert sfooter[1]+sfooter[3] <= small[1]+small[3]-19, ("pied rogné en petit", small, sfooter)
            assert 11.5 <= sfooter[1]-(sbody[1]+sbody[3]) <= 16.5, (
                "séparation perdue en petit viewport", sbody, sfooter)
            f.capture("import-url-range-small")
            f.xdo("windowsize", "--sync", window, str(width), str(height))
            time.sleep(.6)
            hover_check("board-url-download", scenario+"-download")
        click("board-url-download", card)
        f.wait(lambda: (draft().get("progress") or 0) > 0 or bool(draft().get("source_staged")),
               "Progression de téléchargement absente")
        assert (draft().get("progress") or 0) > 0 or draft().get("source_staged"), \
            "La barre de progression n’avance jamais"
        f.capture("import-url-progress")
        f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
               "La fin du téléchargement ne revient pas à la carte fichier")
        f.wait(lambda: bool(draft().get("source_staged")), "Aucune source stagée après téléchargement")
        staged = Path(draft()["source_staged"])
        assert staged.exists() and staged.suffix == ".ogg", ("source coupée", staged)
        assert draft().get("source_mime").startswith("audio/"), draft()
        assert 9.5 <= float(draft().get("duration")) <= 10.5, ("durée de la plage", draft().get("duration"))
        assert draft().get("download_range") is None, "La plage source est revalidée contre la source coupée"
        # The long media is downloaded whole (no network section: ffmpeg is
        # forbidden), then cut locally: the staged duration above proves it, the
        # log shows it.
        downloaded=download_calls("/long")
        assert len(downloaded) == 1, ("Téléchargement long attendu une fois", calls())
        assert len(probe_calls("/long")) == 1, ("Le téléchargement a re-sondé l’adresse", calls())
        assert not any("--download-sections" in c.get("args",[]) for c in calls()), \
            "Découpe réseau encore demandée"
        f.capture("import-url-staged")
        assert_link_origin("http://a/long")
    else:
        # Formats of the meme: they appear when the analysis stops before the
        # download, here after the Instagram sign-in through a browser.
        reel = "https://www.instagram.com/reel/SyntheticReel1/"
        instagram_qualities(reel)
        assert draft().get("source_staged") is None, draft()
        info = draft()["info"]
        assert info["duration"] == 102 and len(info["options"]) == 4, info
        for height in (360, 720, 1080, 2160):
            f.wait(lambda height=height: f"board-url-quality-{height}" in layout(),
                   f"Format {height}p absent")
        f.wait(lambda: "board-url-full-download" in layout(), "Le coût du téléchargement complet n’est pas annoncé")
        f.capture("import-url-formats")
        click("board-url-quality-360", card)
        f.wait(lambda: draft().get("height") == 360, "Le choix 360p n’est pas mémorisé")
        # Changing the URL invalidates the analysis and the formats.
        enter("board-url-input", "url", "http://a/another", card)
        f.wait(lambda: draft().get("info") is None, "Changer l’URL garde les formats")
        time.sleep(.4)
        assert "board-url-quality-360" not in layout(), "Les formats de l’ancienne URL restent"
        # Firefox worked for Instagram: it comes back preselected.
        instagram_qualities(reel, always=True)
        click("board-url-quality-360", card)
        f.wait(lambda: draft().get("height") == 360, "Le second choix 360p n’est pas mémorisé")
        click("board-url-download", card)
        f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
               "La vidéo téléchargée ne revient pas à la carte fichier")
        f.wait(lambda: bool(draft().get("source_staged")), "Aucune source vidéo stagée")
        staged = Path(draft()["source_staged"])
        assert staged.exists() and staged.suffix == ".mp4", ("source vidéo", staged)
        assert draft().get("source_mime") == "video/mp4", draft()
        assert any("--cookies-from-browser" in c.get("args", []) for c in download_calls("SyntheticReel1/")), \
            "Le téléchargement n’utilise pas le navigateur choisi"
        f.capture("import-url-video-staged")
        assert_link_origin(reel)

    # Preparation and publication of the downloaded source (same way as above),
    # then closing and cleaning.
    prepare_and_publish(kept_original=not meme)
    f.wait(lambda: "board-import-dialog" not in layout(), "Publication non fermée")
    # ---- Download in one click, without a separate analysis ----
    #
    # The probe starts under the click and is announced as "Analysing…" (no
    # fictitious percentage); its answer goes on with the default download.
    open_dialog()
    card = to_url_card()
    f.wait(lambda: draft().get("installed") is True, "yt-dlp non détecté après publication")
    en = scenario.endswith("-en")
    one_click = "http://a/oneclick" if meme else ("http://a/short" if en else "http://a/delayed-probe")
    enter("board-url-input", "url", one_click, card)
    click("board-url-download", card)
    if not meme and not en:
        f.wait(lambda: draft().get("phase") == "analyzing",
               "Le clic Télécharger ne lance pas la sonde")
        # Let the frame paint the state before reading the label and the pixels.
        time.sleep(.5)
        intent = draft().get("download_intent") or {}
        assert intent.get("url") == one_click and intent.get("job") == draft().get("job"), (
            "L’intention n’est pas corrélée à la sonde", draft())
        assert "board-url-progress" not in layout(), "Pourcentage fictif pendant la sonde"
        f.capture("import-url-oneclick-probe" + ("-en" if en else ""))
    f.wait(lambda: bool(draft().get("source_staged")), "Le clic Télécharger n’a pas téléchargé")
    probes = probe_calls(one_click)
    downloads = download_calls(one_click)
    assert len(probes) == 1, ("La sonde du clic direct n’est pas unique", calls())
    assert downloads, ("Le téléchargement ne suit pas la sonde", calls())
    if meme:
        assert any("height<=1080" in str(arg) for arg in downloads[0]["args"]), (
            "Le format par défaut (Info::preferred) n’est pas choisi", downloads[0])
        expected = ".mp4"
        allowed = (".mp4",)
    else:
        assert len(downloads) == 1, ("Un seul téléchargement audio attendu", calls())
        # Short source without a range: no cut, the original format stays.
        expected = ".m4a"
        allowed = (".m4a", ".ogg")
    staged = Path(draft()["source_staged"])
    assert staged.exists() and staged.suffix in allowed, ("source du clic direct", staged)
    if not meme:
        assert str(draft().get("source_mime") or "").startswith("audio/"), draft()
    assert draft().get("origin") == "link" and draft().get("origin_url") == one_click, draft()
    assert draft().get("url") is None, ("L’URL redevient une source technique", draft())
    # The file card replaces the link card: wait for the frame, not the JSON.
    f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
           "La source adoptée ne revient pas à la carte fichier")
    time.sleep(.4)
    f.capture("import-url-oneclick-staged" + ("-en" if en else ""))
    print(f"OK {scenario}: téléchargement en un clic (une sonde puis {expected[1:]})", flush=True)
    f.key("Escape")
    f.wait(lambda: "board-import-dialog" not in layout(),
           "Échap ne ferme pas la carte après le clic direct")
    if meme:
        # "Always" ticked at the second Instagram analysis: a new Instagram link
        # starts directly with Firefox, without an anonymous probe or a choice,
        # and the click on Download goes on with the same source.
        open_dialog()
        card = to_url_card()
        f.wait(lambda: draft().get("installed") is True, "yt-dlp non détecté pour « Toujours »")
        second = "https://www.instagram.com/reel/SyntheticReel2/"
        enter("board-url-input", "url", second, card)
        click("board-url-download", card)
        f.wait(lambda: bool(draft().get("source_staged")), "« Toujours » n’enchaîne pas le téléchargement")
        probes = probe_calls("SyntheticReel2/")
        assert len(probes) == 1 and "firefox" in probes[0]["args"], ("Une seule sonde, avec Firefox", probes)
        downloads = download_calls("SyntheticReel2/")
        assert downloads and all("firefox" in c["args"] for c in downloads), ("Téléchargement sans le profil", downloads)
        assert "board-browser-panel" not in layout(), "Question reposée malgré « Toujours »"
        f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
               "« Toujours » ne revient pas à la carte fichier")
        print(f"OK {scenario}: « Toujours » Instagram, une sonde avec Firefox puis téléchargement", flush=True)
        f.key("Escape")
        f.wait(lambda: "board-import-dialog" not in layout(), "Échap ne ferme pas après « Toujours »")
    # Real cancellation: closing during a slow download deletes the temporary
    # source, and no late answer fills the draft.
    open_dialog()
    card = to_url_card()
    f.wait(lambda: draft().get("installed") is True, "yt-dlp non détecté à la réouverture")
    # A single action: Download probes then downloads the slow source.
    enter("board-url-input", "url", "http://a/slow", card)
    f.click("board-url-download", card)
    f.wait(lambda: draft().get("progress") == 25, "Téléchargement lent absent")
    f.capture("import-url-cancel")
    f.click("board-url-cancel", card)
    f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
           "Annuler le lien ne revient pas à la carte fichier")
    assert draft().get("source_staged") is None and draft().get("url") is None
    time.sleep(.8)
    assert draft().get("source_staged") is None, "Une réponse tardive remplit le brouillon"
    leftovers = list((f.profile/"cache/imports").glob("board-url-*"))
    assert not leftovers, ("temporaire de téléchargement conservé", leftovers)
    f.key("Escape")
    f.wait(lambda: "board-import-dialog" not in layout(), "Échap ne ferme pas la carte")
    # A failed probe downloads nothing; the next click starts again cleanly.
    if not meme and not en:
        open_dialog()
        card = to_url_card()
        f.wait(lambda: draft().get("installed") is True, "yt-dlp non détecté avant l’échec de sonde")
        enter("board-url-input", "url", "http://a/failure", card)
        click("board-url-download", card)
        f.wait(lambda: "board-url-error" in layout(), "Une sonde en échec ne remonte pas son erreur")
        time.sleep(.6)
        assert draft().get("source_staged") is None, "Une sonde en échec a téléchargé"
        assert not download_calls("/failure"), "Média demandé malgré l’échec de sonde"
        assert draft().get("download_intent") is None, ("L’intention survit à l’échec", draft())
        f.capture("import-url-probe-failed")
        enter("board-url-input", "url", "http://a/retry", card)
        click("board-url-download", card)
        f.wait(lambda: bool(draft().get("source_staged")),
               "Le nouvel essai après échec ne télécharge pas")
        assert len(probe_calls("/retry")) == 1 and len(download_calls("/retry")) == 1, calls()
        f.capture("import-url-probe-retry")
        # Cancelling during the probe: the late answer downloads nothing.
        card = to_url_card()
        before_downloads = len(download_calls("/delayed-probe"))
        enter("board-url-input", "url", "http://a/delayed-probe", card)
        click("board-url-download", card)
        f.wait(lambda: draft().get("phase") == "analyzing", "La sonde d’annulation ne démarre pas")
        f.click("board-url-cancel", card)
        f.wait(lambda: "board-import-dialog" in layout() and "board-import-url-dialog" not in layout(),
               "Annuler pendant la sonde ne revient pas au fichier")
        time.sleep(6.0)
        assert draft().get("source_staged") is None, "Une réponse de sonde tardive a téléchargé"
        assert len(download_calls("/delayed-probe")) == before_downloads, \
            "Le téléchargement a survécu à l’annulation de la sonde"
        assert draft().get("download_intent") is None, ("L’intention survit à l’annulation", draft())
        f.key("Escape")
        f.wait(lambda: "board-import-dialog" not in layout(),
               "Échap ne ferme pas après l’annulation de sonde")
    print(f"OK {scenario}: garde 40 Mo, plage > 5 min, formats, progression, source stagée, annulation, publication", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT/"sion-gpui/artifacts/imports-nov8"
    destination.mkdir(parents=True, exist_ok=True)
    fake = make_fixture(destination)
    audio = make_audio(destination)
    missing = destination/"absent"/"yt-dlp"
    missing.parent.mkdir(parents=True, exist_ok=True)
    os.environ["SION_GPUI_TEST_YTDLP_INSTALL_SOURCE"] = str(fake)
    # Real video for the meme trimmer (strip of frames, 40 s > 10 s).
    os.environ["SION_GPUI_TEST_IMPORT_VIDEO"] = str(ROOT/"build-scripts/fixtures/media/inline-320x180-40s.mkv")
    os.environ["SION_GPUI_TEST_YTDLP_CONFIG"] = str(fake.with_suffix(".json"))
    # Browsers "present" for the choice of the Instagram sign-in.
    os.environ.setdefault("SION_GPUI_TEST_BROWSERS", "firefox,chromium")
    scenarios = [
        "parity-import-sound",
        "parity-import-sound-en",
        "parity-import-meme",
        "parity-import-cancel",
        "parity-import-sound-trimmer",
        "parity-import-sound-trimmer-en",
        "parity-import-url-sound",
        "parity-import-url-sound-en",
        "parity-import-url-meme",
        "parity-import-url-missing",
        "parity-import-url-sound-auto",
        "parity-import-url-meme-auto",
    ]
    for scenario in scenarios:
        # The older runs click "Download" themselves: only the "-auto" scenario
        # lets the automatic download start.
        if scenario.endswith("-auto"):
            os.environ.pop("SION_GPUI_TEST_BOARD_MANUAL", None)
        else:
            os.environ["SION_GPUI_TEST_BOARD_MANUAL"] = "1"
        if "missing" in scenario:
            os.environ["SION_GPUI_TEST_YTDLP"] = str(missing)
        else:
            os.environ["SION_GPUI_TEST_YTDLP"] = str(fake)
        if "cancel" in scenario:
            os.environ["SION_GPUI_TEST_IMPORT_CANCEL"] = "1"
        else:
            os.environ.pop("SION_GPUI_TEST_IMPORT_CANCEL", None)
        if "trimmer" in scenario:
            os.environ["SION_GPUI_TEST_IMPORT_AUDIO"] = str(audio)
        else:
            os.environ.pop("SION_GPUI_TEST_IMPORT_AUDIO", None)
        ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
