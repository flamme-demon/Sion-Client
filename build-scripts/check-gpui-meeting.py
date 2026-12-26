#!/usr/bin/env python3
"""Meeting with cameras and shares: real internal card, selector and PiP.

The fixture `parity-camera-meeting[-en]` publishes two cameras and four shares.
All the actions are real X clicks on the painted surface; the report
`preview-meeting-report.json` gives the mode, the selection, the focus, the
catalog and the PiP handles. No real webcam or session.

The message of the thread is replaced by a long link (`SION_PREVIEW_MODAL_LINK`)
to prove that the floating card captures the click and the wheel: a click on its
video does not open the URL painted below (`SION_GPUI_TEST_OPEN_URL_LOG`) and
the wheel does not scroll the chat. The home button of the system PiP is really
clicked in the second window (badge at the top right).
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

SCENARIOS = ("parity-camera-meeting", "parity-camera-meeting-en")
LOCAL = "camera:local-preview"
REMOTE = "camera:@camille:sion.test:APPAREIL"
SHARES = ["@alex:sion.test", "@bruno:sion.test", "@chloe:sion.test", "@dina:sion.test"]
# Long link painted under the card: any click that goes through the card opens
# it.
URL = "https://sion.example.org/lien-sous-carte"
BODY = "message-body-modal-link-0"


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    english = destination.name.endswith("-en")
    reports = []

    def report():
        return f.load("preview-meeting-report.json")

    def command(action, key=None):
        sequence = len(reports)
        path = f.profile / "preview-meeting-command.json"
        temp = path.with_suffix(".tmp")
        payload = {"action": action, "id": sequence}
        if key is not None:
            payload["key"] = key
        temp.write_text(json.dumps(payload))
        temp.replace(path)
        f.wait(lambda: report()["id"] == sequence, f"Commande réunion échouée : {action}")
        value = report()
        reports.append(value)
        (destination / "meeting-report.json").write_text(
            json.dumps(reports, indent=2) + "\n")
        return value

    def layout():
        return f.load("preview-layout.json")

    def bounds(name):
        """Rectangle of a key, tolerating a partial frame of the trace."""
        for _ in range(40):
            try:
                return f.bounds(name)
            except (KeyError, FileNotFoundError, json.JSONDecodeError):
                time.sleep(.05)
        raise AssertionError(f"Rectangle illisible : {name}")

    def captured(name):
        return f.capture(f"meeting-{name}")

    def tap(name):
        """Real click on a control of the card.

        The trace `preview-layout.json` is rewritten in pieces during a frame; a
        pointer move starts a new one and may publish a partial card. The
        rectangle is therefore read once, its centre is targeted and clicked,
        without reading again in between.
        """
        f.wait(lambda: name in layout(), f"Contrôle absent : {name}")
        box = bounds(name)
        f.point(box[0] + box[2] / 2, box[1] + box[3] / 2)
        time.sleep(.12)
        f.xdo("click", 1)
        time.sleep(.25)

    def selected():
        return report()["selected"]

    # --- Log of the opened URLs and raw actions ---
    def opens():
        try:
            lines = (destination / "url-opens.log").read_text().splitlines()
        except FileNotFoundError:
            return []
        return [line for line in lines if line.strip()]

    def intersection(*rects):
        left = max(r[0] for r in rects)
        top = max(r[1] for r in rects)
        right = min(r[0] + r[2] for r in rects)
        bottom = min(r[1] + r[3] for r in rects)
        if right <= left or bottom <= top:
            return None
        return (left, top, right - left, bottom - top)

    def inside(rect, point):
        return (rect[0] <= point[0] <= rect[0] + rect[2]
                and rect[1] <= point[1] <= rect[1] + rect[3])

    def drag(x, y, dx, dy, steps=6):
        """Real drag: button held, six moves, release right after the last one.

        The button is released without leaving a frame between the last move and
        the `mouseup`: the release must apply its own position, or the card
        stays 12-20 px behind.
        """
        # A small move then back: the pointer moved before the button, so the
        # window knows its position.
        f.point(x - 4, y - 4)
        time.sleep(.08)
        f.point(x, y)
        time.sleep(.1)
        chain = ["mousemove", "--window", window, round(x), round(y),
                 "sleep", ".05", "mousedown", "1", "sleep", ".05"]
        for index in range(1, steps + 1):
            chain += ["mousemove", "--window", window,
                      round(x + dx * index / steps),
                      round(y + dy * index / steps), "sleep", ".03"]
        subprocess.run(["xdotool", *map(str, chain + ["mouseup", "1"])],
                       check=True, timeout=10)
        time.sleep(.35)

    def wheel(notches, point):
        f.point(*point)
        f.xdo("click", "--repeat", str(abs(notches)), "--delay", "60",
              "5" if notches > 0 else "4")
        time.sleep(.45)

    def click(point):
        f.point(*point)
        f.xdo("click", 1)
        time.sleep(.3)

    def pip_windows():
        """Visible picture-in-picture windows (xdotool fails without a result)."""
        result = subprocess.run(["xdotool", "search", "--name", "incrustation"],
                                capture_output=True, text=True, timeout=5)
        return result.stdout.split()

    def house(pip_window):
        """Real click on the home button of the PiP: badge at the top right.

        `popout::pip_controls` puts the badge 8 px from the edge, with 24 px
        buttons: the home button is always followed by the full screen one only,
        so its centre is at `width - 52`, `24` (with or without share controls).
        """
        shell = f.xdo("getwindowgeometry", "--shell", pip_window)
        geometry = dict(line.split("=", 1) for line in shell.splitlines() if "=" in line)
        width = int(geometry["WIDTH"])
        f.xdo("windowraise", pip_window)
        time.sleep(.2)
        f.xdo("mousemove", "--window", pip_window, width - 52, 24)
        time.sleep(.2)
        f.xdo("click", 1)
        time.sleep(.4)

    def contained(box, width, height):
        return (box[0] >= -1 and box[1] >= -1
                and box[0] + box[2] <= width + 1
                and box[1] + box[3] <= height + 1)

    f.xdo("windowactivate", "--sync", window)
    f.xdo("windowsize", "--sync", window, 760, 620)
    time.sleep(.6)

    # --- Catalog: six streams, never the unpublished private preview ---
    initial = command("status")
    assert [s["key"] for s in initial["catalog"]] == [LOCAL, REMOTE, *SHARES], (
        f"Catalogue instable : {initial['catalog']}")
    assert initial["camera_keys"] == [LOCAL, REMOTE], initial["camera_keys"]
    assert initial["share_keys"] == SHARES, initial["share_keys"]
    assert initial["mode"] == "closed", initial
    names = {s["key"]: s["name"] for s in initial["catalog"]}
    assert names[LOCAL] == ("You" if english else "Toi"), names
    assert names[REMOTE] == "Camille", names
    assert names[SHARES[0]].lower() == "alex", names
    f.wait(lambda: f"camera-meeting-{LOCAL}" in layout(), "Bouton réunion absent de la bande")
    f.wait(lambda: "share-meeting" in layout(), "Bouton réunion absent du partage")
    shot = captured("initial")

    # --- Enlarged camera: detaching closes the enlargement ---
    #
    # Otherwise the same camera stays painted large.
    for bouton, mode in (("camera-expanded-meeting", "internal"),
                         ("camera-expanded-pip", "pip")):
        f.wait(lambda: f"camera-enlarge-{REMOTE}" in layout(), "Tuile caméra absente")
        tap(f"camera-enlarge-{REMOTE}")
        f.wait(lambda: "camera-expanded" in layout(), "L'agrandissement ne s'ouvre pas")
        assert bounds("camera-expanded")[2] > 4, "Agrandissement vide"
        f.wait(lambda: bouton in layout(), f"Contrôle absent de l'agrandissement : {bouton}")
        tap(bouton)
        f.wait(lambda: "camera-expanded" not in layout(),
               f"{bouton} laisse l'agrandissement ouvert")
        if mode == "internal":
            f.wait(lambda: report()["mode"] == "internal", "La carte interne ne s'ouvre pas")
            f.wait(lambda: "meeting-card" in layout(), "Carte interne absente")
            shot = captured("expanded-vers-carte")
            tap("meeting-close")
            f.wait(lambda: report()["mode"] == "closed", "La carte ne se referme pas")
            print("OK agrandissement : carte interne ouverte, agrandissement refermé",
                  flush=True)
        else:
            f.wait(lambda: REMOTE in report()["pips"], "Le PiP caméra ne s'ouvre pas")
            windows = pip_windows()
            assert len(windows) == 1, f"Une seule fenêtre PiP attendue : {windows}"
            shot = captured("expanded-vers-pip")
            house(windows[0])
            f.wait(lambda: not report()["pips"], "Le retour dans Sion ne referme pas le PiP")
            f.wait(lambda: f"camera-tile-{REMOTE}" in layout(),
                   "La tuile caméra ne revient pas après le PiP")
            print("OK agrandissement : PiP système ouvert, agrandissement refermé, "
                  "tuile rendue par la maison", flush=True)

    # --- Opened from the camera tile: 560×370 card, streams rendered ---
    tap(f"camera-meeting-{LOCAL}")
    f.wait(lambda: report()["mode"] == "internal", "La carte interne ne s'ouvre pas")
    opened = report()
    f.wait(lambda: "meeting-card" in layout(), "Carte absente de la trace")
    card = bounds("meeting-card")
    assert abs(card[2] - 560) <= 2 and abs(card[3] - 370) <= 2, (
        f"Taille initiale inattendue : {card}")
    assert contained(card, 760, 620), f"Carte hors fenêtre : {card}"
    assert len(opened["selected"]) == 6, opened["selected"]
    assert opened["camera_keys"] == [], "Une caméra reste peinte dans la bande pendant la réunion"
    assert opened["share_keys"] == [], "Un partage reste peint dans le panneau pendant la réunion"
    # One tile per stream, in the card.
    for key in (LOCAL, REMOTE, *SHARES):
        f.wait(lambda key=key: f"meeting-tile-{key}" in layout(), f"Tuile absente : {key}")
        assert bounds(f"meeting-tile-{key}")[2] > 4, f"Tuile minuscule : {key}"
    shot = captured("internal")
    # The automatic focus prefers a screen share.
    assert opened["focus"] is None, opened

    # --- The card captures the click and wheel of the thread ---
    #
    # It is a real panel above the content: touching its video must neither open
    # the link painted below nor scroll the chat.
    f.wait(lambda: BODY in layout() and "chat-message-list" in layout(),
           "Message-lien absent du fil")
    card = bounds("meeting-card")
    zone = bounds("chat-message-list")
    body = bounds(BODY)
    lien = intersection(body, zone)
    assert lien, f"Le message-lien ne recouvre pas la liste : {body} / {zone}"
    # Centre of the area common to the card and the text: many link lines, not
    # the last one (a click under the last line opens nothing, even without a
    # card), and under the header (no control).
    commun = intersection(card, body, zone)
    assert commun, f"La carte ne recouvre pas le lien : {card} / {lien}"
    point = (commun[0] + commun[2] / 2, commun[1] + commun[3] / 2)
    assert point[1] > card[1] + 46, f"Le point tombe dans l'en-tête : {point} / {card}"
    assert point[1] < min(body[1] + body[3], zone[1] + zone[3]) - 12, (
        f"Le point tombe sous la dernière ligne du lien : {point}")
    controles = [name for name in layout()
                 if name.startswith(("meeting-drag", "meeting-resize", "meeting-choose",
                                     "meeting-system", "meeting-close", "meeting-grid",
                                     "meeting-focus-", "meeting-placeholder-"))]
    assert not any(inside(layout()[name], point) for name in controles if name in layout()), (
        f"Le point tombe sur un contrôle : {point}")
    click(point)
    assert opens() == [], f"Un clic sur la carte a ouvert le lien du fil : {opens()}"
    shot = captured("carte-clic")

    # Positive check: the same link, outside the card, does open.
    temoin = (lien[0] + lien[2] / 2, lien[1] + 18)
    assert not inside(card, temoin), f"Le témoin lien tombe sur la carte : {temoin}"
    click(temoin)
    f.wait(lambda: opens() == [URL], f"Le lien du fil ne s'ouvre pas hors carte : {opens()}")

    # Wheel on the card: the thread does not move; outside the card, it scrolls.
    # The thread rests on the last message: scrolled up (button 4).
    avant = bounds(BODY)[1]
    wheel(-3, point)
    apres = bounds(BODY)[1]
    assert abs(apres - avant) <= 1, (
        f"La molette sur la carte a défilé le chat : {avant} -> {apres}")
    wheel(-3, temoin)
    f.wait(lambda: abs(f.bounds(BODY)[1] - avant) > 4,
           "La molette hors carte ne défile pas le chat (mesure insensible)")
    defile = bounds(BODY)[1]
    f.capture("meeting-carte-molette")
    print(f"OK carte : clic {tuple(round(v) for v in point)} sans ouverture, molette sur "
          f"la carte sans défilement ({avant:.0f} px), témoin hors carte ouvert puis "
          f"défilé ({avant:.0f} -> {defile:.0f} px)", flush=True)

    # --- Dragging and resizing still work ---
    avant = bounds("meeting-card")
    # Draggable header: above the title, outside the buttons on the right.
    drag(avant[0] + 30, avant[1] + 20, -40, -30)
    deplacee = bounds("meeting-card")
    assert abs(deplacee[0] - (avant[0] - 40)) <= 1, f"Glisser horizontal : {avant} -> {deplacee}"
    assert abs(deplacee[1] - (avant[1] - 30)) <= 1, f"Glisser vertical : {avant} -> {deplacee}"
    assert abs(deplacee[2] - avant[2]) <= 1 and abs(deplacee[3] - avant[3]) <= 1, (
        f"Glisser a changé la taille : {avant} -> {deplacee}")
    # Resize handle: 16 px at the bottom right corner of the card (without a
    # rectangle of its own, the identifier is enough for the click).
    drag(deplacee[0] + deplacee[2] - 8, deplacee[1] + deplacee[3] - 8, 40, 30)
    redimensionnee = bounds("meeting-card")
    assert abs(redimensionnee[2] - (deplacee[2] + 40)) <= 1, (
        f"Redimensionnement horizontal : {deplacee} -> {redimensionnee}")
    assert abs(redimensionnee[3] - (deplacee[3] + 30)) <= 1, (
        f"Redimensionnement vertical : {deplacee} -> {redimensionnee}")
    assert abs(redimensionnee[0] - deplacee[0]) <= 1, (
        f"Redimensionner a déplacé la carte : {deplacee} -> {redimensionnee}")
    f.capture("meeting-card-deplacee")
    print(f"OK carte : glisser {avant[:2]} -> {deplacee[:2]}, redimensionner "
          f"{deplacee[2:]} -> {redimensionnee[2:]}", flush=True)

    # --- Selector: untick, "Only", never zero ---
    tap("meeting-choose")
    f.wait(lambda: "meeting-picker" in layout(), "Le sélecteur ne s'ouvre pas")
    tap(f"meeting-pick-{SHARES[1]}")
    f.wait(lambda: len(selected()) == 5, "Décocher ne retire pas le flux")
    assert SHARES[1] not in selected(), selected()
    # "Only", then an attempt to untick the single stream: refused.
    tap(f"meeting-only-{REMOTE}")
    f.wait(lambda: selected() == [REMOTE], "« Seul » ne garde pas un flux")
    f.wait(lambda: report()["focus"] == REMOTE, "« Seul » n'agrandit pas le flux")
    tap(f"meeting-pick-{REMOTE}")
    time.sleep(.4)
    assert selected() == [REMOTE], f"La sélection a été vidée : {selected()}"
    # Back to following the arrivals, then an arrival must be kept.
    command("all")
    f.wait(lambda: report()["selection"] is None, "« Tous » ne reprend pas le suivi")
    command("arrival")
    assert len(selected()) == 7, f"Une arrivée n'est pas suivie : {selected()}"
    shot = captured("picker")

    # --- Departure and mute: no stale picture stays ---
    command("grid")
    f.wait(lambda: report()["focus"] == "", "La grille explicite n'est pas posée")
    command("depart")
    assert REMOTE not in [s["key"] for s in report()["catalog"]], report()["catalog"]
    f.wait(lambda: f"meeting-tile-{REMOTE}" not in layout(), "La tuile du flux parti reste peinte")
    command("mute-share")
    assert SHARES[0] not in [s["key"] for s in report()["catalog"]]
    f.wait(lambda: f"meeting-tile-{SHARES[0]}" not in layout(),
           "La tuile du partage muet reste peinte")
    command("late-frame")
    time.sleep(.4)
    assert f"meeting-tile-{REMOTE}" not in layout(), (
        "Une frame tardive a repeint la caméra partie")

    # --- System PiP: same window, dynamic selection, return ---
    before = report()
    tap("meeting-system")
    f.wait(lambda: report()["mode"] == "system", "Le PiP système ne s'ouvre pas")
    system = report()
    assert len(system["pips"]) == len(system["selected"]), system["pips"]
    windows = pip_windows()
    assert len(windows) == 1, f"Plusieurs fenêtres PiP pour une seule réunion : {windows}"
    first_handles = windows
    # Arrival during the system mode: the same window is synchronised again.
    command("arrival")
    f.wait(lambda: len(report()["pips"]) == len(report()["selected"]),
           "La même fenêtre n'est pas resynchronisée à l'arrivée")
    assert set(report()["pips"]) == set(report()["selected"]), (
        "Le routage par clé ne suit pas la sélection")
    assert pip_windows() == first_handles, (
        "La fenêtre PiP a été remplacée au lieu d'être resynchronisée")
    shot = captured("system")
    # The PiP window itself: a focused camera has neither share sound nor share
    # mouse; a share keeps both.
    pip_png = destination / "meeting-system-pip.png"
    subprocess.run(["import", "-window", first_handles[0], str(pip_png)], check=True, timeout=10)
    command("focus", LOCAL)
    time.sleep(.5)
    camera_pip = report()["pips"][LOCAL]
    assert camera_pip["focus"] == LOCAL and camera_pip["share_controls"] is False, camera_pip
    pip_png = destination / "meeting-system-pip-camera.png"
    subprocess.run(["import", "-window", first_handles[0], str(pip_png)], check=True, timeout=10)
    command("focus", SHARES[1])
    time.sleep(.5)
    screen_pip = report()["pips"][SHARES[1]]
    assert screen_pip["focus"] == SHARES[1] and screen_pip["share_controls"] is True, screen_pip
    pip_png = destination / "meeting-system-pip-screen.png"
    subprocess.run(["import", "-window", first_handles[0], str(pip_png)], check=True, timeout=10)
    tap("meeting-in-app")
    f.wait(lambda: report()["mode"] == "internal", "Le retour dans Sion échoue")
    assert not report()["pips"], "Le PiP reste ouvert après le retour dans Sion"

    # Closing the PiP from the system (WM_DELETE) cannot be reproduced under
    # Xvfb without a window manager: the fallback probe at render
    # (`meeting_prune_dead_pips`) is not proved graphically here.

    # --- Home button of the PiP opened from the card: the meeting closes ---
    #
    # In system mode, without any PiP source, the meeting closes and the cameras
    # return to the band (no internal fallback, no system mode without a
    # window).
    tap("meeting-system")
    f.wait(lambda: report()["mode"] == "system", "Le PiP système ne s'ouvre pas")
    windows = pip_windows()
    assert len(windows) == 1, f"Une seule fenêtre PiP attendue : {windows}"
    pip_png = destination / "meeting-system-pip-maison.png"
    subprocess.run(["import", "-window", windows[0], str(pip_png)], check=True, timeout=10)
    house(windows[0])
    f.wait(lambda: report()["mode"] == "closed",
           "La maison du PiP ne referme pas la réunion (mode resté système)")
    maison = report()
    assert not maison["pips"], f"Un handle PiP survit à la maison : {maison['pips']}"
    assert not maison["pip_keys"], f"`pip_keys` survit à la maison : {maison['pip_keys']}"
    assert maison["camera_keys"] == [LOCAL], maison["camera_keys"]
    f.wait(lambda: "meeting-controller" not in layout() and "meeting-card" not in layout(),
           "La barre de contrôle survit à la fermeture")
    f.wait(lambda: f"camera-meeting-{LOCAL}" in layout(),
           "Les tuiles caméra ne reviennent pas dans la bande")
    assert not pip_windows(), "Une fenêtre PiP subsiste"
    shot = captured("maison-refermee")
    print(f"OK maison : clic réel dans {windows[0]}, mode {maison['mode']}, "
          f"pip_keys {maison['pip_keys']}, caméras {maison['camera_keys']}", flush=True)

    # Opened again from the camera tile: the final closing keeps its purpose.
    tap(f"camera-meeting-{LOCAL}")
    f.wait(lambda: report()["mode"] == "internal", "La carte ne se rouvre pas")

    # --- Closing: the streams return to the panels ---
    tap("meeting-close")
    f.wait(lambda: report()["mode"] == "closed", "La croix ne ferme pas la réunion")
    closed = report()
    assert closed["share_keys"] == [SHARES[1], SHARES[2], SHARES[3], "@elio:sion.test"], (
        f"Les partages vivants ne reviennent pas au panneau : {closed['share_keys']}")
    assert closed["camera_keys"] == [LOCAL], closed["camera_keys"]
    f.wait(lambda: "share-meeting" in layout(), "Le panneau ne revient pas")
    shot = captured("closed")

    text = log.read_text()
    assert "[panic]" not in text, "Panique pendant la réunion"
    assert "could not find asset" not in text, "Icône absente de la réunion"
    print("OK réunion L7a : catalogue six flux stable, carte interne 560×370, "
          "décocher/« Seul »/jamais zéro/« Tous » + arrivée, départ et mute "
          "sans image obsolète, PiP système unique resynchronisé, retour "
          "interne, clic/molette de la carte sans effet sur le fil, glisser "
          "et redimensionner, agrandissement refermé par les deux PiP, "
          "maison du PiP fermant la réunion, flux rendus aux panneaux, "
          "760×620 ; FR/EN", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py")
    for scenario in SCENARIOS:
        destination = ROOT / "sion-gpui/artifacts/camera-l7a" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        # A long link replaces the thread: a click through the card would open
        # it, and the log says so without a browser.
        journal = destination / "url-opens.log"
        if journal.exists():
            journal.unlink()
        os.environ["SION_PREVIEW_MODAL_LINK"] = "1"
        os.environ["SION_PREVIEW_MODAL_LINK_URL"] = URL
        os.environ["SION_GPUI_TEST_OPEN_URL_LOG"] = str(journal)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario,
            exercise=exercise)
