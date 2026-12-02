#!/usr/bin/env python3
"""Contrôle : un clic sur une modale n'ouvre pas le lien peint derrière.

Le défaut (gpui-component 0.5.1, `src/text/inline.rs`) ouvrait un lien sur tout
MouseUp dans les bornes du texte, sans consulter la hitbox : cliquer sur
« Annuler » / « Démarrer » d'une modale ouverte au-dessus du fil ouvrait l'URL
du message situé dessous. Sion le corrigeait par un patch ; GPUI Kit 0.12
(`gpui-base`, `text/inline.rs` et `text/text_view.rs`) consulte maintenant la
hitbox à l'ouverture d'un lien comme au début d'une sélection, et ce contrôle
vérifie que la correction amont tient.

Preuves, par de vrais clics xdotool, sans navigateur (hook
`SION_GPUI_TEST_OPEN_URL_LOG`, patch `vendor-patches/sion-gpui/gpui-pre-linux`) :

a. témoin positif, modale fermée : un clic sur le lien du message enregistre
   exactement une ouverture, la bonne URL ;
b. modale ouverte (options de partage, caméra) : un clic sur un bouton dont le
   rectangle recouvre ce lien n'enregistre aucune ouverture et l'action du
   bouton a bien lieu (fermeture / partage démarré / caméra publiée) ;
c. clic sur le voile au-dessus du lien : la modale se ferme, zéro ouverture.

Scénarios `parity-*` et données fictives ; aucun serveur, aucun compte réel.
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
    """Plus grand rectangle commun, ou None."""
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

    # ── Journal des ouvertures d'URL ──────────────────────────────────────
    def opens(self):
        try:
            lines = self.log.read_text().splitlines()
        except FileNotFoundError:
            return []
        return [line for line in lines if line.strip()]

    def ouvertures(self, attendues, label):
        """Compare le journal à `attendues` et le relit après stabilisation :
        une seconde ouverture tardive doit aussi faire échouer le contrôle."""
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

    # ── Lecture et gestes ─────────────────────────────────────────────────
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
        """Rectangle relu à l'instant du geste (la trace suit la peinture)."""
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
        """Clique sous le texte pour effacer la sélection du message.

        Un clic sur le texte démarre une sélection (comportement normal) ; le
        `Inline` ne pose alors plus son gestionnaire de lien. Sans ce clic,
        chaque étape passerait sans rien prouver."""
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

    # ── Cible : le lien du message ────────────────────────────────────────
    def lien(self, viewport="chat-message-list"):
        """Rectangle du lien : tout le corps du message est un seul lien."""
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
        """Point du bouton qui tombe aussi sur le lien derrière.

        Le bouton doit être recouvert sur toute sa hauteur : un recouvrement
        partiel placerait le clic sur la marge de la liste, pas sur le texte,
        et le contrôle passerait sans rien prouver."""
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
        """Point du lien visible hors du panneau de la modale (le voile)."""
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
        """Point du panneau sans contrôle (bande de titre) posé sur le lien.

        C'est la zone où le défaut se reproduisait : aucun gestionnaire ne
        consomme le relâchement, donc l'`Inline` du message le recevait."""
        for dy in (10, 14, 18, 24, 30):
            point = (panneau[0] + panneau[2] / 2, panneau[1] + dy)
            if inside(body, point) and inside(zone, point):
                return point
        raise AssertionError(
            "Aucun point du panneau ne recouvre le lien", panneau, body, zone
        )

    def temoin(self):
        """Témoin positif, deux fois : la sélection entre les deux est effacée,
        sinon le second clic passerait sans gestionnaire de lien et toutes les
        étapes suivantes seraient vides."""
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
    """Ouvre les options de partage et replie « Réglages avancés ».

    Déplié, le panneau rend la fenêtre trop haute pour que son pied recouvre
    le fil : le clic tomberait sur la marge de la liste. On le replie par un
    vrai clic sur son en-tête."""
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

    # (b) Zone du panneau sans contrôle, posée sur le lien : le défaut
    # d'origine ouvrait l'URL ici (le relâchement atteignait l'`Inline`).
    ouvrir_options(p)
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    panneau = p.point_stable("share-options-dialog")
    libre = p.point_zone_modale(panneau, body, zone)
    p.capture("zone-modale-sur-lien")
    p.clic(libre, "clic-zone-modale")
    p.ouvertures([URL, URL], "clic sur le panneau au-dessus du lien")
    print(f"OK zone modale : point {libre} sur le lien, aucune ouverture", flush=True)

    # (b bis) Annuler, dont le rectangle recouvre le lien.
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    bouton, point = p.point_sur_controle("share-options-cancel", body, zone)
    p.capture("annuler-sur-lien")
    p.clic(point, "clic-annuler")
    p.attendre(lambda: not p.status()["share_options"]["open"],
               "Annuler ne ferme pas les options de partage")
    p.ouvertures([URL, URL], "clic sur Annuler au-dessus du lien")
    print(f"OK annuler : bouton {bouton} sur le lien, aucune ouverture", flush=True)

    # (c) Voile au-dessus du lien : la modale se ferme, zéro ouverture.
    ouvrir_options(p)
    body = p.point_stable(BODY)
    zone = p.point_stable(VIEWPORT)
    panneau = p.point_stable("share-options-dialog")
    voile = p.point_voile(body, zone, panneau)
    p.clic(voile, "clic-voile")
    p.attendre(lambda: not p.status()["share_options"]["open"],
               "Le clic sur le voile ne referme pas les options")
    p.ouvertures([URL, URL], "clic sur le voile au-dessus du lien")

    # (b ter) Démarrer, s'il recouvre aussi le lien.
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

    # (b) Zone du panneau sans contrôle, posée sur le lien.
    body, zone, panneau = ouvrir()
    libre = p.point_zone_modale(panneau, body, zone)
    p.capture("zone-modale-sur-lien")
    p.clic(libre, "clic-zone-modale")
    p.ouvertures([URL, URL], "clic sur le panneau caméra au-dessus du lien")
    assert p.camera()["open"], "Le clic sur le panneau a fermé la modale"
    print(f"OK zone modale caméra : point {libre} sur le lien, aucune ouverture", flush=True)

    # (b bis) Annuler de la modale caméra.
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

    # (b ter) Activer, s'il recouvre le lien.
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
