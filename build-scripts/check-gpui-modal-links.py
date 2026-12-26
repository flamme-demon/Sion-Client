#!/usr/bin/env python3
"""Check: a click on a dialog does not open the link painted behind.

A text component that opens a link on any MouseUp within the bounds of the text,
without asking the hitbox, would open the URL of the message below when clicking
"Cancel" / "Start" of a dialog above the thread. GPUI Kit 0.12 (`gpui-base`,
`text/inline.rs` and `text/text_view.rs`) asks the hitbox when opening a link and
when starting a selection; this check makes sure it stays so.

Proofs, with real xdotool clicks and without a browser (hook
`SION_GPUI_TEST_OPEN_URL_LOG`, patch `vendor-patches/sion-gpui/gpui-pre-linux`):

a. positive check, dialog closed: a click on the link of the message records
exactly one opening, with the right URL;
b. dialog open (share options, camera): a click on a button whose rectangle
covers this link records no opening and the action of the button does happen
(closed / share started / camera published);
c. click on the veil above the link: the dialog closes, zero openings.

`parity-*` scenarios and fictitious data; no server, no real account.
"""
import importlib.util
import json
import os
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py"
)
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

URL = "https://sion.example.org/lien-sous-modale"
ROW = "message-modal-link-0"
BODY = "message-body-modal-link-0"
VIEWPORT = "chat-message-list"

SCENARIOS = ("parity-share-options", "parity-camera")


def intersection(*rects):
    """Largest common rectangle, or None."""
    left = max(r[0] for r in rects)
    top = max(r[1] for r in rects)
    right = min(r[0] + r[2] for r in rects)
    bottom = min(r[1] + r[3] for r in rects)
    if right <= left or bottom <= top:
        return None
    return (left, top, right - left, bottom - top)


def inside(rect, point):
    return (
        rect[0] <= point[0] <= rect[0] + rect[2]
        and rect[1] <= point[1] <= rect[1] + rect[3]
    )


class Probe:
    def __init__(self, f, destination):
        self.f = f
        self.nom = None
        self.log = destination / "url-opens.log"

    # --- Log of the opened URLs ---
    def opens(self):
        try:
            lines = self.log.read_text().splitlines()
        except FileNotFoundError:
            return []
        return [line for line in lines if line.strip()]

    def ouvertures(self, attendues, label):
        """Compares the log with `attendues` and reads it again once settled: a
        late second opening must also fail the check.
        """
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            if self.opens() == attendues:
                time.sleep(0.5)
                if self.opens() == attendues:
                    return
            time.sleep(0.05)
        raise AssertionError(
            f"{label} : ouvertures {self.opens()} != {attendues} attendues"
        )

    # --- Reading and actions ---
    def layout(self):
        return self.f.load("preview-layout.json")

    def bounds(self, key):
        self.f.wait(lambda: key in self.layout(), f"Élément absent : {key}")
        return self.f.bounds(key)

    def status(self):
        return self.f.status()

    def camera(self):
        return self.f.load("preview-camera.json")

    def point_stable(self, key):
        """Rectangle read at the time of the action (the trace follows the paint)."""
        previous = None
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline:
            try:
                current = self.f.bounds(key)
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(0.05)
                continue
            if previous == current:
                return current
            previous = current
            time.sleep(0.08)
        raise AssertionError(f"Géométrie instable : {key}")

    def clic(self, point, label):
        self.f.point(*point)
        self.f.xdo("click", 1)
        time.sleep(0.5)
        if self.nom:
            self.f.capture(f"{self.nom}-{label}")

    def desel(self):
        """Clicks under the text to clear the selection of the message.

        A click on the text starts a selection (normal behaviour); the `Inline`
        then no longer sets its link handler. Without this click, each step
        would pass without proving anything.
        """
        body = self.point_stable(BODY)
        zone = self.point_stable(VIEWPORT)
        y = body[1] + body[3] + 8
        assert y < zone[1] + zone[3], ("Aucune zone libre sous le texte", body, zone)
        self.f.point(zone[0] + 60, y)
        self.f.xdo("click", 1)
        time.sleep(0.4)

    def capture(self, label):
        assert self.nom, "nom de scénario absent"
        time.sleep(0.2)
        return self.f.capture(f"{self.nom}-{label}")

    # --- Target: the link of the message ---
    def lien(self, viewport="chat-message-list"):
        """Rectangle of the link: the whole body of the message is a single link."""
        body = self.point_stable(BODY)
        zone = self.point_stable(viewport)
        rect = intersection(body, zone)
        assert rect, (
            "Le message-lien ne recouvre pas la liste visible",
            body,
            zone,
        )
        return body, zone, rect

    def point_sur_lien(self, rect):
        return (rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)

    def point_sur_controle(self, controle, body, zone):
        """Point of the button that also falls on the link behind.

        The button must be covered over its full height: a partial overlap would
        put the click on the margin of the list, not on the text, and the check
        would pass without proving anything.
        """
        bouton = self.point_stable(controle)
        rect = intersection(bouton, body, zone)
        assert rect, (
            f"{controle} ne recouvre pas le lien derrière : "
            f"bouton {bouton}, lien {body}, liste {zone}"
        )
        assert rect[3] >= bouton[3] - 1, (
            f"{controle} n'est recouvert que sur {rect[3]:.0f} px de haut "
            f"({bouton[3]:.0f}) : le clic tomberait sur la marge de la liste",
            bouton,
            body,
            zone,
        )
        point = (rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
        assert inside(bouton, point), (controle, point)
        return bouton, point

    def point_voile(self, body, zone, panneau):
        """Point of the visible link outside the panel of the dialog (the veil)."""
        rect = intersection(body, zone)
        assert rect, ("Le lien ne recouvre pas la liste visible", body, zone)
        for ratio in (0.02, 0.1, 0.25, 0.5, 0.75, 0.9, 0.98):
            point = (rect[0] + rect[2] * ratio, rect[1] + rect[3] / 2)
            if not inside(panneau, point):
                return point
        raise AssertionError(
            "Aucun point du lien hors du panneau : le voile est inatteignable",
            rect,
            panneau,
        )

    def point_zone_modale(self, panneau, body, zone):
        """Point of the panel without a control (title band) placed on the link.

        No handler consumes the release there, so the `Inline` of the message
        could receive it.
        """
        for dy in (10, 14, 18, 24, 30):
            point = (panneau[0] + panneau[2] / 2, panneau[1] + dy)
            if inside(body, point) and inside(zone, point):
                return point
        raise AssertionError(
            "Aucun point du panneau ne recouvre le lien", panneau, body, zone
        )

    def temoin(self):
        """Positive check, twice: the selection in between is cleared, or the
        second click would have no link handler and all the next steps would
        prove nothing.
        """
        body, zone, rect = self.lien()
        self.clic(self.point_sur_lien(rect), "lien-temoin")
        self.ouvertures([URL], "témoin positif du lien")
        self.desel()
        body, zone, rect = self.lien()
        self.clic(self.point_sur_lien(rect), "lien-temoin-2")
        self.ouvertures([URL, URL], "second témoin, sélection effacée")

    def attendre(self, predicate, message):
        self.f.wait(predicate, message)


def ouvrir_options(p):
    """Opens the share options and folds "Advanced settings".

    Unfolded, the panel makes the window too tall for its footer to cover the
    thread: the click would fall on the margin of the list. It is folded with a
    real click on its header.
    """
    p.f.click("share-screen")
    p.attendre(lambda: "share-options-dialog" in p.layout(), "Options de partage absentes")
    if p.status()["share_options"]["advanced"]:
        p.f.click("share-options-advanced")
        p.attendre(
            lambda: not p.status()["share_options"]["advanced"],
            "« Réglages avancés » ne se replie pas",
        )
    time.sleep(0.3)


def case_share(p):
    f = p.f
    p.temoin()

    # (b) Area of the panel without a control, on the link.
    ouvrir_options(p)
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    panneau = p.point_stable("share-options-dialog")
    libre = p.point_zone_modale(panneau, body, zone)
    p.capture("zone-modale-sur-lien")
    p.clic(libre, "clic-zone-modale")
    p.ouvertures([URL, URL], "clic sur le panneau au-dessus du lien")
    print(f"OK zone modale : point {libre} sur le lien, aucune ouverture", flush=True)

    # (b 2) Cancel, whose rectangle covers the link.
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    bouton, point = p.point_sur_controle("share-options-cancel", body, zone)
    p.capture("annuler-sur-lien")
    p.clic(point, "clic-annuler")
    p.attendre(lambda: not p.status()["share_options"]["open"],
               "Annuler ne ferme pas les options de partage")
    p.ouvertures([URL, URL], "clic sur Annuler au-dessus du lien")
    print(f"OK annuler : bouton {bouton} sur le lien, aucune ouverture", flush=True)

    # (c) Veil above the link: the dialog closes, zero openings.
    ouvrir_options(p)
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    panneau = p.point_stable("share-options-dialog")
    voile = p.point_voile(body, zone, panneau)
    p.clic(voile, "clic-voile")
    p.attendre(lambda: not p.status()["share_options"]["open"],
               "Le clic sur le voile ne referme pas les options")
    p.ouvertures([URL, URL], "clic sur le voile au-dessus du lien")

    # (b 3) Start, when it also covers the link.
    ouvrir_options(p)
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    bouton = p.point_stable("share-options-confirm")
    rect = intersection(bouton, body, zone)
    if rect is None or rect[3] < bouton[3] - 1:
        print(f"note : « Démarrer » {bouton} ne recouvre pas le lien, non cliqué", flush=True)
    else:
        point = (rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
        p.clic(point, "clic-demarrer")
        p.attendre(lambda: p.status()["share_options"]["confirmed"] == 1,
                   "« Démarrer » n'a pas démarré le partage")
        p.attendre(lambda: p.status()["share_options"]["sharing"],
                   "Le partage n'est pas actif après « Démarrer »")
        p.ouvertures([URL, URL], "clic sur Démarrer au-dessus du lien")
        print(f"OK démarrer : bouton {bouton} sur le lien, partage lancé", flush=True)


def case_camera(p):
    f = p.f
    p.temoin()

    def ouvrir():
        f.click("share-camera")
        p.attendre(lambda: p.camera()["open"], "La modale caméra ne s'ouvre pas")
        p.attendre(lambda: p.camera()["phase"] == "ready", "L'aperçu caméra n'est pas prêt")
        return (
            p.point_stable(BODY),
            p.point_stable(VIEWPORT),
            p.point_stable("camera-dialog"),
        )

    # (b) Area of the panel without a control, on the link.
    body, zone, panneau = ouvrir()
    libre = p.point_zone_modale(panneau, body, zone)
    p.capture("zone-modale-sur-lien")
    p.clic(libre, "clic-zone-modale")
    p.ouvertures([URL, URL], "clic sur le panneau caméra au-dessus du lien")
    assert p.camera()["open"], "Le clic sur le panneau a fermé la modale"
    print(f"OK zone modale caméra : point {libre} sur le lien, aucune ouverture", flush=True)

    # (b 2) Cancel of the camera dialog.
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    bouton, point = p.point_sur_controle("camera-cancel", body, zone)
    p.capture("annuler-sur-lien")
    p.clic(point, "clic-annuler")
    p.attendre(lambda: not p.camera()["open"], "Annuler ne ferme pas la modale caméra")
    p.attendre(lambda: p.camera()["stops"] == 1, "Annuler n'arrête pas l'aperçu caméra")
    p.ouvertures([URL, URL], "clic sur Annuler caméra au-dessus du lien")
    print(f"OK annuler caméra : bouton {bouton} sur le lien, aperçu arrêté", flush=True)

    # (c) Voile.
    body, zone, panneau = ouvrir()
    voile = p.point_voile(body, zone, panneau)
    p.clic(voile, "clic-voile")
    p.attendre(lambda: not p.camera()["open"], "Le voile ne referme pas la modale caméra")
    p.ouvertures([URL, URL], "clic sur le voile caméra au-dessus du lien")

    # (b 3) Enable, when it covers the link.
    body, zone, panneau = ouvrir()
    bouton = p.point_stable("camera-activate")
    rect = intersection(bouton, body, zone)
    if rect is None or rect[3] < bouton[3] - 1:
        print(f"note : « Activer » {bouton} ne recouvre pas le lien, non cliqué", flush=True)
    else:
        point = (rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
        p.clic(point, "clic-activer")
        p.attendre(lambda: p.camera()["published"], "« Activer » n'a pas publié la caméra")
        p.attendre(lambda: not p.camera()["open"], "La modale ne se ferme pas après activation")
        p.ouvertures([URL, URL], "clic sur Activer au-dessus du lien")
        print(f"OK activer : bouton {bouton} sur le lien, caméra publiée", flush=True)


def exercise(window, process, log, destination):
    scenario = log.stem
    f = feedback.Fixture(window, process, log, destination)
    p = Probe(f, destination)
    p.nom = scenario
    f.xdo("windowsize", "--sync", f.window, 1440, 1050)
    time.sleep(0.6)
    p.bounds(ROW)
    p.attendre(lambda: f.bounds(ROW)[3] > 200, "Le message-lien n'a pas plusieurs lignes")
    if scenario == "parity-share-options":
        case_share(p)
    elif scenario == "parity-camera":
        case_camera(p)
    else:
        raise AssertionError(f"Scénario sans contrôle de lien : {scenario}")


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py (SION_GPUI_HEADLESS=1)")
    import sys

    scenarios = sys.argv[1:] or list(SCENARIOS)
    for scenario in scenarios:
        assert scenario in SCENARIOS, f"Scénario inconnu : {scenario}"
        destination = ROOT / "sion-gpui/artifacts/modal-links" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        journal = destination / "url-opens.log"
        if journal.exists():
            journal.unlink()
        os.environ["SION_PREVIEW_MODAL_LINK"] = "1"
        os.environ["SION_PREVIEW_MODAL_LINK_URL"] = URL
        os.environ["SION_GPUI_TEST_OPEN_URL_LOG"] = str(journal)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui",
            destination,
            scenario,
            exercise=exercise,
        )
        print(f"OK {scenario} : lien sous modale, aucune ouverture parasite", flush=True)
