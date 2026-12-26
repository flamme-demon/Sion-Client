#!/usr/bin/env python3
"""Suspended streams that can be selected, and protected PiP.

The fixture `parity-camera-suspended[-en]` injects nine streams in
`VoiceSnapshot.video_streams` (published local camera + 2 cameras + 6 shares)
and two `VideoSuspended` events: two streams have no picture. The harness checks
that the interface keeps the catalog, the selection, the focus and the PiP tile,
that a frame is not requested again at each frame, and that the 9th item can
still be clicked with its placeholder. No webcam, no account, no LiveKit
session: the fixture does not simulate the budget planner of the engine.
"""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = ("parity-camera-suspended", "parity-camera-suspended-en")
LOCAL = "camera:local-preview"
REMOTE = "camera:@camille:sion.test:APPAREIL"
SUSPENDED_CAMERA = "camera:@sacha:sion.test:APPAREIL"
SHARES = ["@alex:sion.test", "@bruno:sion.test", "@chloe:sion.test",
          "@dina:sion.test", "@elio:sion.test", "@fanny:sion.test"]
CATALOG = [LOCAL, REMOTE, SUSPENDED_CAMERA, *SHARES]
NO_FRAME = (SUSPENDED_CAMERA, SHARES[-1])


def locale_text(language, key):
    path = ROOT / f"public/locales/{language}/translation.json"
    native = ROOT / f"sion-gpui/assets/locales/{language}.json"
    for source in (json.loads(path.read_text()), json.loads(native.read_text())):
        value = source
        for part in key.split("."):
            value = value.get(part) if isinstance(value, dict) else None
        if isinstance(value, str):
            return value
    return None


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    english = destination.name.endswith("-en")
    reports = []

    def report():
        return f.load("preview-suspended-report.json")

    def command(action, key=None):
        sequence = len(reports)
        path = f.profile / "preview-suspended-command.json"
        temp = path.with_suffix(".tmp")
        payload = {"action": action, "id": sequence}
        if key is not None:
            payload["key"] = key
        temp.write_text(json.dumps(payload))
        temp.replace(path)
        f.wait(lambda: report()["id"] == sequence, f"Commande L7b échouée : {action}")
        value = report()
        reports.append(value)
        (destination / "suspended-report.json").write_text(
            json.dumps(reports, indent=2) + "\n")
        return value

    def click_focus(key, retries=3):
        """Real click on the focus label, checked by the state, not by the
        persistence of the probe (a render may purge the key right after).
        """
        name = f"meeting-focus-{key}"
        for attempt in range(retries):
            f.wait(lambda: name in layout(), f"Focus absent : {key}")
            box = f.bounds(name)
            f.point(box[0] + box[2] / 2, box[1] + box[3] / 2)
            time.sleep(.12)
            f.xdo("click", 1)
            time.sleep(.35)
            if report()["focus"] == key:
                return
        raise AssertionError(f"Le clic réel sur {key} n'a pas focalisé le flux")

    def layout():
        return f.load("preview-layout.json")

    def tap(name, retries=2):
        """Real click, rectangle read once (a partial frame is possible)."""
        for attempt in range(retries):
            f.wait(lambda: name in layout(), f"Contrôle absent : {name}")
            box = f.bounds(name)
            f.point(box[0] + box[2] / 2, box[1] + box[3] / 2)
            time.sleep(.12)
            f.xdo("click", 1)
            time.sleep(.3)
            if name in layout():
                return
            if attempt + 1 < retries:
                time.sleep(.2)
        raise AssertionError(f"Le clic réel sur {name} n'a pas abouti")

    f.xdo("windowactivate", "--sync", window)
    f.xdo("windowsize", "--sync", window, 980, 720)
    time.sleep(.6)

    # --- Catalog: nine streams, two without pixels ---
    initial = command("status")
    keys = [stream["key"] for stream in initial["catalog"]]
    assert keys == CATALOG, f"Catalogue L7b inattendu : {keys}"
    assert len(initial["videos"]) == 7, (
        f"La fixture doit avoir sept images, pas {len(initial['videos'])}")
    assert set(initial["suspended"]) == set(NO_FRAME), initial["suspended"]
    # Real admission: reduced budget, snapshot derived from the plan, fake
    # transport applied in the order unsubscribe -> subscribe.
    admission = initial["admission"]
    assert admission["budget"] == 148_000_000, admission
    remote = set(CATALOG) - {LOCAL}
    assert set(initial["receiving"]) == remote - set(NO_FRAME), initial["receiving"]
    assert set(admission["transport"]) == set(initial["receiving"]), admission["transport"]
    initial_plan = admission["plan"]
    subscribed = {entry["subscribe"] for entry in initial_plan if "subscribe" in entry}
    assert set(initial["receiving"]) <= subscribed | set(admission["transport"]), initial_plan
    assert set(initial["receiving"]) == set(admission["transport"]), admission
    assert initial["camera_keys"] == [LOCAL, REMOTE, SUSPENDED_CAMERA], initial["camera_keys"]
    assert initial["share_keys"] == SHARES, initial["share_keys"]
    names = {stream["key"]: stream["name"] for stream in initial["catalog"]}
    assert names[LOCAL] == ("You" if english else "Toi"), names
    assert names[REMOTE] and not names[REMOTE].startswith("@"), names
    assert names[SUSPENDED_CAMERA] and not names[SUSPENDED_CAMERA].startswith("@"), names
    for key in NO_FRAME:
        assert key not in initial["videos"], f"Une image de {key} est encore peinte"
    view = initial["view"]
    assert view["room"] == "!preview-suspended:sion.test", view
    assert view["focus"] in SHARES, view
    for key in NO_FRAME:
        assert key in view["visible"], f"{key} absent de la demande visible : {view}"
    pushes = view["pushes"]
    f.capture("suspended-initial")

    # --- Internal card: 9 items, the 9th without a picture can still be clicked
    # ---
    #
    # It is opened through the command channel of the scenario: the control of
    # the band depends on the hover and is not what is proved here.
    command("open")
    f.wait(lambda: report()["mode"] == "internal", "La carte interne ne s'ouvre pas")
    opened = report()
    assert len(opened["selected"]) == 9, opened["selected"]
    assert len(opened["catalog"]) == 9, opened["catalog"]
    opened_view = opened["view"]
    assert opened_view["focus"] == SHARES[0], opened_view
    assert pushes >= 1, "La demande initiale de vue n'a jamais été poussée"
    assert opened_view["pushes"] == pushes, (
        "L'ouverture a renvoyé une demande identique au moteur")
    pushes = opened_view["pushes"]
    for key in CATALOG:
        f.wait(lambda key=key: f"meeting-tile-{key}" in layout(), f"Tuile absente : {key}")
    for key in NO_FRAME:
        f.wait(lambda key=key: f"meeting-placeholder-{key}" in layout(),
               f"Placeholder absent pour le 9e item : {key}")
    f.wait(lambda: f"meeting-focus-{SHARES[-1]}" in layout(),
           "Le 9e item n'est pas cliquable")
    click_focus(SHARES[-1])
    f.wait(lambda: report()["focus"] == SHARES[-1],
           "Le clic sur le 9e item ne le focalise pas")
    ninth = report()
    assert report()["view"]["focus"] == SHARES[-1], report()["view"]
    # The real click changed the focus of the plan: the 9th stream is admitted
    # again and the share that took the last place is suspended.
    assert SHARES[-1] in ninth["receiving"], ninth["receiving"]
    assert SHARES[4] not in ninth["receiving"], ninth["receiving"]
    assert SUSPENDED_CAMERA not in ninth["receiving"], ninth["receiving"]
    plan = ninth["admission"]["plan"]
    unsubscribes = [index for index, entry in enumerate(plan) if "unsubscribe" in entry]
    subscribes = [index for index, entry in enumerate(plan) if "subscribe" in entry]
    assert unsubscribes and subscribes, plan
    assert max(unsubscribes) < min(subscribes), f"Ordre du plan non libératoire : {plan}"
    assert any(entry.get("unsubscribe") == SHARES[4] for entry in plan), plan
    assert any(entry.get("subscribe") == SHARES[-1] for entry in plan), plan
    assert SHARES[-1] in ninth["admission"]["transport"], ninth["admission"]
    assert SHARES[4] not in ninth["admission"]["transport"], ninth["admission"]
    assert SHARES[-1] in ninth["videos"], "Le flux réadmis n'a pas reçu de pixels"
    assert SHARES[4] not in ninth["videos"], "Les pixels du flux évincé restent"
    for key in NO_FRAME:
        assert key in report()["selected"], report()["selected"]
    # A late picture of a suspended stream is refused by the real guard.
    stale = command("stale", SUSPENDED_CAMERA)
    assert SUSPENDED_CAMERA not in stale["videos"], stale["videos"]
    assert SUSPENDED_CAMERA not in stale["receiving"], stale["receiving"]
    f.capture("suspended-ninth")

    # --- Suspension of a focused stream: pixels gone, selection intact ---
    click_focus(SHARES[1])
    f.wait(lambda: report()["focus"] == SHARES[1], "Focus du partage impossible")
    before = report()
    pushes = before["view"]["pushes"]
    command("suspend", SHARES[1])
    after = report()
    assert SHARES[1] not in after["videos"], "La frame suspendue est encore stockée"
    assert SHARES[1] in after["suspended"], after["suspended"]
    assert after["focus"] == SHARES[1], "La suspension a volé le focus"
    assert SHARES[1] in after["selected"], "La suspension a retiré le flux de la sélection"
    f.wait(lambda: f"meeting-tile-{SHARES[1]}" in layout(),
           "La tuile du flux suspendu a disparu")
    assert report()["view"]["pushes"] == pushes, (
        "La suspension a renvoyé une demande de vue")
    f.capture("suspended-focused")

    # --- PiP: the same window keeps the tile and the focus ---
    command("system")
    f.wait(lambda: report()["mode"] == "system", "Le PiP système ne s'ouvre pas")
    system = report()
    assert set(system["pips"]) == set(CATALOG), system["pips"]
    windows = f.xdo("search", "--name", "incrustation").split()
    assert len(windows) == 1, f"Fenêtres PiP multiples : {windows}"
    suspended_tile = next(
        t for t in system["pips"][SUSPENDED_CAMERA]["tiles"]
        if t["key"] == SUSPENDED_CAMERA)
    assert suspended_tile["has_frame"] is False and suspended_tile["suspended"] is True, suspended_tile
    # The 9th stream, focused, was admitted again: its PiP tile now has a
    # picture.
    ninth_tile = next(
        t for t in system["pips"][SHARES[-1]]["tiles"] if t["key"] == SHARES[-1])
    assert ninth_tile["has_frame"] is True and ninth_tile["suspended"] is False, ninth_tile
    assert system["pips"][SHARES[1]]["focus"] == SHARES[1], system["pips"][SHARES[1]]
    command("suspend", SHARES[1])
    pip = report()["pips"][SHARES[1]]
    tile = next(t for t in pip["tiles"] if t["key"] == SHARES[1])
    assert tile["has_frame"] is False and tile["suspended"] is True, tile
    assert pip["focus"] == SHARES[1], "Le PiP a perdu son focus suspendu"
    assert f.xdo("search", "--name", "incrustation").split() == windows, (
        "La suspension a fermé ou remplacé la fenêtre PiP")
    assert len(report()["selected"]) == 9, "Le PiP suspendu a perdu la sélection"
    f.capture("suspended-pip")
    pip_png = destination / "suspended-pip.png"
    subprocess.run(["import", "-window", windows[0], str(pip_png)], check=True, timeout=10)

    # --- Return, shared panel: tabs and placeholder ---
    command("internal")
    f.wait(lambda: report()["mode"] == "internal", "Le retour dans Sion échoue")
    command("mosaic-off")
    command("close")
    f.wait(lambda: report()["mode"] == "closed", "La fermeture de la réunion échoue")
    closed = report()
    assert closed["camera_keys"] == [LOCAL, REMOTE, SUSPENDED_CAMERA], closed["camera_keys"]
    assert closed["share_keys"] == SHARES, closed["share_keys"]
    f.wait(lambda: f"camera-tile-{SUSPENDED_CAMERA}" in layout(),
           "La caméra suspendue a perdu sa tuile de bande")
    f.wait(lambda: f"share-tab-{SHARES[-1]}" in layout(),
           "Le partage suspendu a perdu son onglet")
    tap(f"share-tab-{SHARES[-1]}")
    f.wait(lambda: report()["view"]["focus"] == SHARES[-1],
           "L'onglet suspendu n'est pas devenu la vue ciblée")
    # Choosing the tab gives the focus to the plan: the suspended stream is
    # admitted again and its pixels replace the placeholder.
    f.wait(lambda: SHARES[-1] in report()["receiving"],
           "L'onglet choisi n'a pas été réadmis")
    assert SHARES[-1] in report()["videos"], "Le flux réadmis n'a pas de pixels"
    f.capture("suspended-share")

    # --- "All" with a real click: explicit state set before the action ---
    command("open")
    command("only", SHARES[0])
    command("pick")
    f.wait(lambda: "meeting-picker-all" in layout(), "La ligne « Tous » n'est pas peinte")
    pushes = report()["view"]["pushes"]

    def click_all():
        f.wait(lambda: "meeting-picker-all" in layout(), "La ligne « Tous » a disparu")
        box = f.bounds("meeting-picker-all")
        f.point(box[0] + box[2] / 2, box[1] + box[3] / 2)
        time.sleep(.12)
        f.xdo("click", 1)
        time.sleep(.35)

    click_all()
    if report()["selection"] is not None:
        # A partial frame may have moved the line: a single bounded new attempt,
        # with the rectangle read again.
        click_all()
    f.wait(lambda: report()["selection"] is None, "« Tous » n'a pas rendu le suivi")
    assert report()["view"]["pushes"] == pushes + 1, (
        f"« Tous » doit pousser une demande, pas {report()['view']['pushes'] - pushes}")
    frozen = report()["view"]["pushes"]
    command("frame", SHARES[0])
    time.sleep(.4)
    assert report()["view"]["pushes"] == frozen, (
        "Une frame a renvoyé une demande de vue")
    f.capture("suspended-all")

    # --- Normal budget: nine cameras in a single window ---
    command("nine-cams")
    nine = report()
    assert nine["mode"] == "internal", nine
    assert len(nine["catalog"]) == 9, nine["catalog"]
    assert len(nine["receiving"]) == 8, nine["receiving"]
    for index in range(1, 9):
        key = f"camera:@u{index}:sion.test:APPAREIL"
        assert key in nine["receiving"], nine["receiving"]
        f.wait(lambda key=key: f"meeting-tile-{key}" in layout(),
               f"Tuile caméra absente au budget normal : {key}")
    assert LOCAL in [stream["key"] for stream in nine["catalog"]], nine["catalog"]
    f.capture("suspended-nine-cameras")

    text = log.read_text()
    assert "[panic]" not in text, "Panique pendant le scénario suspendu"
    assert "could not find asset" not in text, "Icône absente du scénario suspendu"
    print("OK L7b : catalogue 9 flux injecté, 9e item cliquable sans image, "
          "suspension sans perte de sélection/focus/PiP, placeholders FR/EN, "
          "demande de vue poussée par action et jamais par frame ; 980×720", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py")
    fr = locale_text("fr", "gpui.ui.video_suspended")
    en = locale_text("en", "gpui.ui.video_suspended")
    assert fr and en and fr != en, f"Placeholder suspendu non localisé : {fr!r} / {en!r}"
    for scenario in SCENARIOS:
        destination = ROOT / "sion-gpui/artifacts/camera-l7b" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
            exercise=exercise)
