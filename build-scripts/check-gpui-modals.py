#!/usr/bin/env python3
"""Generic occlusion check of the GPUI modal windows.

An overlay must own the window: neither the hover, nor the clicks, nor the wheel
may reach the content painted behind (thread of the room, rail, Account panel).
For each dialog, the check opens the window with the real action when it exists
(right click on a room, share button, phone card…), then checks:

a. wheel above the panel AND above the background: the offset of the thread (or
of the list of the Account panel) behind does not move; the content of the
dialog still scrolls when it is longer;
b. hover of a room line behind: the capture of the line is identical before and
after the cursor moves (the positive check, dialog closed, proves that the line
does change colour on hover);
c. click on a room (or a space) behind: the active room/space does not change
and the dialog closes, so the veil absorbed the click;
d. the PNGs are kept under `sion-gpui/artifacts/modals/<scénario>/`.

No real server or account: `parity-*` scenarios and fictitious data.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py"
)
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

SCENARIOS = (
    "parity-room-settings",
    "parity-viewer-portrait",
    "parity-spaces",
    "parity-share-options",
    "parity-account",
)


class Modal:
    """Common probe: offsets, actions, captures and proofs of occlusion."""

    def __init__(self, f, destination):
        self.f = f
        self.destination = destination
        self.nom = None

    # --- Reading of the state ---
    def layout(self):
        return self.f.load("preview-layout.json")

    def has(self, key):
        return key in self.layout()

    def bounds(self, key):
        self.f.wait(lambda: key in self.layout(), f"Élément absent : {key}")
        return self.f.bounds(key)

    def instantane(self, *keys, timeout=6.0):
        """Rectangles published at paint, read together: the trace is rewritten key
        by key at each frame, and a lone reading may fall between two.
        """
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                layout = self.layout()
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(0.05)
                continue
            if all(key in layout for key in keys):
                return {key: layout[key] for key in keys}
            time.sleep(0.05)
        raise AssertionError(f"Rectangles absents : {keys}")

    def scroll(self):
        self.f.wait(lambda: "scroll" in self.f.status(), "Sondes d'occlusion absentes")
        return self.f.status()["scroll"]

    def active_room(self):
        return self.f.load("preferences.json")["active_room"]

    def active_space(self):
        return self.f.load("preferences.json")["active_space"]

    def attendre(self, predicate, message):
        self.f.wait(predicate, message)

    def absent(self, key, message, lectures=5):
        """An absence is proved over several readings: the trace is rewritten key
        by key at each frame.
        """
        for _ in range(lectures):
            assert key not in self.layout(), message
            time.sleep(0.08)

    # ── Gestes ────────────────────────────────────────────────────────────
    def resize(self, width, height):
        self.f.xdo("windowsize", "--sync", self.f.window, width, height)
        time.sleep(0.4)
        geometry = self.f.xdo("getwindowgeometry", "--shell", self.f.window)
        values = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
        assert abs(int(values["WIDTH"]) - width) <= 2, geometry
        assert abs(int(values["HEIGHT"]) - height) <= 2, geometry

    def point(self, x, y):
        self.f.point(x, y)

    def wheel(self, x, y, button, times=3):
        for _ in range(times):
            self.f.point(x, y)
            self.f.xdo("click", button)
            time.sleep(0.07)
        time.sleep(0.35)

    def click_at(self, x, y):
        self.f.point(x, y)
        self.f.xdo("click", 1)
        time.sleep(0.45)

    def capture(self, label):
        assert self.nom, "nom de scénario absent"
        time.sleep(0.2)
        return self.f.capture(f"{self.nom}-{label}")

    def crop(self, path, rect):
        image = Image.open(path).convert("RGB")
        box = (
            max(0, round(rect[0])),
            max(0, round(rect[1])),
            min(image.width, round(rect[0] + rect[2])),
            min(image.height, round(rect[1] + rect[3])),
        )
        return image.crop(box)

    def meme(self, a, b, rect):
        return ImageChops.difference(self.crop(a, rect), self.crop(b, rect)).getbbox() is None

    def capture_autour(self, neutral, target, label):
        self.point(*neutral)
        time.sleep(0.3)
        avant = self.capture(f"{label}-avant")
        self.point(*target)
        time.sleep(0.3)
        apres = self.capture(f"{label}-apres")
        return avant, apres

    # --- Targets behind ---
    def ligne_salon(self, panel_rect=None):
        """Inactive room line, entirely on the left of the panel."""
        active = self.active_room()
        lignes = [
            (key, rect)
            for key, rect in self.layout().items()
            if key.startswith("channel-row-")
        ]
        lignes.sort(key=lambda item: item[1][1])
        for key, rect in lignes:
            if key.removeprefix("channel-row-") == active:
                continue
            x = rect[0] + 10
            if panel_rect is not None and x >= panel_rect[0] - 2:
                # The visible band on the left of the panel is too narrow to be
                # clicked without touching the panel.
                continue
            return key, rect, (x, rect[1] + rect[3] / 2)
        raise AssertionError("Aucune ligne de salon derrière la modale")

    def bande_visible(self, rect, panel_rect):
        """Part of the line not covered by the opaque panel."""
        droite = rect[0] + rect[2]
        if panel_rect is not None:
            droite = min(droite, panel_rect[0] - 4)
        return (rect[0], rect[1], max(1, droite - rect[0]), rect[3])

    def point_fil(self, panel_rect=None):
        """Point of the thread behind, outside the panel of the dialog."""
        chat = self.bounds("chat")
        x = chat[0] + chat[2] - 24
        y = chat[1] + chat[3] / 2
        if panel_rect is not None and panel_rect[0] <= x <= panel_rect[0] + panel_rect[2]:
            x = panel_rect[0] - 24
        assert chat[0] <= x <= chat[0] + chat[2], (chat, panel_rect)
        return x, y

    # ── Preuves ──────────────────────────────────────────────────────────
    def amorcer_fil(self, panel_rect=None):
        """Puts the thread away from its limits before opening the dialog: a thread
        already at a limit would prove nothing, since a leaking wheel would have
        no effect. The list is aligned at the bottom; depending on the state,
        the wheel up or down moves it.
        """
        x, y = self.point_fil(panel_rect)
        avant = self.scroll()
        avant_cle = (avant["chat_top"], avant["chat_offset"])
        for button in (4, 5):
            for _ in range(10):
                self.f.point(x, y)
                self.f.xdo("click", button)
                time.sleep(0.05)
            time.sleep(0.4)
            apres = self.scroll()
            if (apres["chat_top"], apres["chat_offset"]) != avant_cle:
                return apres
        raise AssertionError(
            "Le fil derrière ne défile pas : la preuve d'occlusion serait vide",
            avant_cle,
            self.scroll(),
        )

    def molette_bloquee(self, point, label, panneau=None):
        """Wheel on a point of the background: the thread and the Account list
        behind do not move, nor does the panel of the dialog.
        """
        avant = self.scroll()
        self.wheel(point[0], point[1], 4)
        self.wheel(point[0], point[1], 5)
        apres = self.scroll()
        assert (apres["chat_top"], apres["chat_offset"]) == (
            avant["chat_top"],
            avant["chat_offset"],
        ), (f"{label}: la molette atteint le fil derrière", avant, apres)
        assert apres["account"] == avant["account"], (
            f"{label}: la molette atteint la liste Compte derrière",
            avant["account"],
            apres["account"],
        )
        if panneau:
            for cle in panneau:
                if avant.get(cle) is not None:
                    assert apres[cle] == avant[cle], (
                        f"{label}: la molette sur le fond déplace {cle}",
                        avant[cle],
                        apres[cle],
                    )
        # The background does not scroll the panel: the state is returned so
        # that the next check starts from the same offset.
        return apres

    def contenu_defile(self, prefixe, zone_rect, label):
        """The content of the dialog still scrolls (wheel inside).

        The probes `scroll-max-*` / `scroll-offset-*` are painted in the same
        frame as the content: unlike the offset of the handle read at the start
        of the render, they cannot be one frame late.
        """
        course = f"scroll-max-{prefixe}"
        position = f"scroll-offset-{prefixe}"
        maximum = self.instantane(course)[course][3]
        if maximum <= 1:
            return False
        avant = self.instantane(position)[position][3]
        avant_fil = self.scroll()
        x = zone_rect[0] + zone_rect[2] / 2
        y = zone_rect[1] + zone_rect[3] / 2
        change = False
        for button in (5, 4):
            self.wheel(x, y, button)
            apres = self.instantane(position)[position][3]
            if apres != avant:
                change = True
                break
        assert change, (
            f"{label}: le contenu interne ne défile plus",
            avant,
            self.instantane(position)[position][3],
        )
        apres_fil = self.scroll()
        assert (apres_fil["chat_top"], apres_fil["chat_offset"]) == (
            avant_fil["chat_top"],
            avant_fil["chat_offset"],
        ), f"{label}: la molette interne déplace aussi le fil derrière"
        return True

    def survol_bloque(self, rect, panel_rect, label, neutral):
        """The line behind does not take the hover state under the dialog."""
        bande = self.bande_visible(rect, panel_rect)
        avant, apres = self.capture_autour(
            neutral, (rect[0] + 10, rect[1] + rect[3] / 2), f"{label}-survol"
        )
        assert self.meme(avant, apres, bande), (
            f"{label}: la ligne derrière réagit au survol à travers le voile",
            bande,
        )

    def survol_temoin(self, rect, neutral, label):
        """Positive check: dialog closed, the same line changes on hover."""
        avant, apres = self.capture_autour(
            neutral, (rect[0] + 10, rect[1] + rect[3] / 2), f"{label}-temoin"
        )
        assert not self.meme(avant, apres, rect), (
            f"{label}: le témoin de survol ne change pas de pixels ; le test "
            "de survol derrière ne prouverait rien",
        )

    def clic_bloque(self, point, label, espace=False):
        """Click on a control behind: the veil absorbs it."""
        avant = self.active_space() if espace else self.active_room()
        self.click_at(*point)
        apres = self.active_space() if espace else self.active_room()
        assert apres == avant, (
            f"{label}: le clic a atteint le contrôle derrière ({avant} -> {apres})"
        )


def open_room_dialog(m, room="!preview-0:sion.test"):
    """Real right click on the line of the room, then "Room settings"."""
    ligne = m.bounds(f"channel-row-{room}")
    m.f.point(ligne[0] + ligne[2] / 2, ligne[1] + ligne[3] / 2)
    m.f.xdo("click", 3)
    time.sleep(0.5)
    m.attendre(lambda: m.has("room-menu-settings"), "Menu contextuel du salon absent")
    m.f.click("room-menu-settings")
    m.attendre(lambda: m.has("roomdlg-dialog"), "Paramètres du salon absents")


def open_space_dialog(m, space="!preview-space:sion.test"):
    """Right click on the icon of the space, then "Manage the space"."""
    icone = m.bounds(f"space-{space}")
    m.f.point(icone[0] + icone[2] / 2, icone[1] + icone[3] / 2)
    m.f.xdo("click", 3)
    time.sleep(0.5)
    m.attendre(lambda: m.has("space-menu-space-manage"), "Menu contextuel d'espace absent")
    m.f.click("space-menu-space-manage")
    m.attendre(lambda: m.has("space-dialog"), "Gérer l'Espace absent")


def case_room(m):
    m.resize(1440, 650)
    _, rect, point = m.ligne_salon()
    m.survol_temoin(rect, m.point_fil(), "salon")
    m.amorcer_fil()
    open_room_dialog(m)
    panneau = m.bounds("roomdlg-dialog")
    point_fil = m.point_fil(panneau)
    m.molette_bloquee(point_fil, "salon-fond")
    m.molette_bloquee(
        (panneau[0] + panneau[2] / 2, panneau[1] + 40), "salon-panneau"
    )
    zone = m.bounds("roomdlg-content-general")
    contenu = m.contenu_defile("roomdlg-content-general", zone, "salon")
    if not contenu:
        # General may fit in height: the Members tab is longer.
        m.f.click("roomdlg-tab-members")
        time.sleep(0.5)
        m.contenu_defile(
            "roomdlg-content-members", m.bounds("roomdlg-content-members"), "salon-membres"
        )
    m.survol_bloque(rect, panneau, "salon", point_fil)
    _, rect, point = m.ligne_salon(panneau)
    m.clic_bloque(point, "salon")
    m.absent("roomdlg-dialog", "La fenêtre du salon survit au clic sur le voile")
    m.attendre(
        lambda: not (m.f.profile / "preview-room-dialog.json").exists(),
        "L'état de la fenêtre du salon n'est pas refermé",
    )
    print("OK Paramètres du salon : molette, survol et clic bloqués, contenu interne défilable", flush=True)


def case_viewer(m):
    m.resize(1440, 650)
    m.attendre(lambda: m.has("viewer-picture"), "Visionneuse absente")
    footer = m.bounds("viewer-footer")
    backdrop = m.bounds("viewer-backdrop")
    assert abs(backdrop[0]) < 1 and abs(backdrop[1]) < 1, backdrop
    # The thread is already at its lower limit; the wheel up would move it if
    # the veil let it through. The final assertion checks that the thread can
    # scroll once the viewer is closed.
    point_fil = m.point_fil()
    m.molette_bloquee(point_fil, "visionneuse-fond")
    m.molette_bloquee(
        (footer[0] + footer[2] / 2, footer[1] + footer[3] / 2), "visionneuse-pied"
    )
    # Zoom then wheel: the viewport of the viewer must scroll.
    image = m.bounds("viewer-picture")
    cadre = m.bounds("viewer-frame")
    m.click_at(image[0] + image[2] / 2, image[1] + image[3] / 2)
    time.sleep(0.5)
    etat = m.scroll()["viewer"]
    cadre = m.bounds("viewer-frame")
    m.wheel(cadre[0] + cadre[2] / 2, cadre[1] + cadre[3] / 2, 5, times=3)
    assert m.scroll()["viewer"][1] != etat[1], "Le zoom de la visionneuse ne défile plus"
    _, rect, point = m.ligne_salon()
    m.survol_bloque(rect, None, "visionneuse", point_fil)
    # Same line: `preview-layout.json` may be between two frames at the second
    # lookup, and the click point stays valid after the hover.
    m.clic_bloque(point, "visionneuse")
    m.absent("viewer-frame", "La visionneuse survit au clic sur le voile")
    m.attendre(lambda: m.f.status()["image_viewer"] is None, "La visionneuse reste ouverte")
    # Scroll check: with the viewer closed, the same wheel moves the thread.
    # Without it, the check above would prove nothing.
    m.amorcer_fil()
    print("OK visionneuse : molette, survol et clic bloqués, zoom défilable", flush=True)


def case_space(m):
    # The scenario opens the window at startup; it is closed for the hover
    # check, then opened again from the real context menu.
    (m.f.profile / "preview-spaces-command.json").write_text(json.dumps({"action": "close"}))
    m.attendre(lambda: m.f.status()["space"] is None, "La fenêtre d'espace ne se referme pas")
    temoin = m.bounds("profile-settings")
    _, rect, point = m.ligne_salon() if any(
        key.startswith("channel-row-") for key in m.layout()
    ) else (None, None, None)
    if rect is None:
        m.survol_temoin(temoin, m.point_fil(), "espace")
    else:
        m.survol_temoin(rect, m.point_fil(), "espace")
    open_space_dialog(m)
    panneau = m.bounds("space-dialog")
    point_fil = m.point_fil(panneau)
    if rect is not None:
        m.survol_bloque(rect, panneau, "espace", point_fil)
    else:
        m.survol_bloque(temoin, panneau, "espace", point_fil)
    # Click on the icon of another space, visible under the window.
    icone = m.bounds("space-!preview-space-member:sion.test")
    m.clic_bloque((icone[0] + icone[2] / 2, icone[1] + icone[3] / 2), "espace", espace=True)
    m.absent("space-dialog", "Gérer l'Espace survit au clic sur le voile")
    m.attendre(lambda: m.f.status()["space"] is None, "L'état de la fenêtre d'espace reste ouvert")
    # Open again for the wheel: first close, shrink the window (the thread
    # behind must then scroll, which makes a leak visible), prepare the thread,
    # then open again from the real context menu.
    (m.f.profile / "preview-spaces-command.json").write_text(json.dumps({"action": "close"}))
    m.attendre(lambda: m.f.status()["space"] is None, "La fenêtre d'espace ne se referme pas")
    m.resize(1440, 650)
    m.amorcer_fil()
    open_space_dialog(m)
    panneau = m.bounds("space-dialog")
    point_fil = m.point_fil(panneau)
    m.molette_bloquee(point_fil, "espace-fond")
    m.molette_bloquee(
        (panneau[0] + panneau[2] / 2, panneau[1] + 40), "espace-panneau"
    )
    for onglet in ("general", "rooms", "members"):
        m.f.click(f"space-tab-{onglet}")
        time.sleep(0.5)
        if m.contenu_defile(
            f"space-content-{onglet}",
            m.bounds(f"space-content-{onglet}"),
            f"espace-{onglet}",
        ):
            break
    print("OK Gérer l'Espace : molette, survol et clic bloqués, contenu interne défilable", flush=True)


def case_share(m):
    m.resize(1440, 650)
    _, rect, point = m.ligne_salon()
    m.survol_temoin(rect, m.point_fil(), "partage")
    m.amorcer_fil()
    m.f.click("share-screen")
    m.attendre(lambda: m.has("share-options-dialog"), "Options de partage absentes")
    panneau = m.bounds("share-options-dialog")
    point_fil = m.point_fil(panneau)
    m.molette_bloquee(point_fil, "partage-fond")
    m.molette_bloquee(
        (panneau[0] + panneau[2] / 2, panneau[1] + 40), "partage-panneau"
    )
    m.survol_bloque(rect, panneau, "partage", point_fil)
    _, rect, point = m.ligne_salon(panneau)
    m.clic_bloque(point, "partage")
    m.absent("share-options-dialog", "Les options de partage survivent au clic sur le voile")
    m.attendre(lambda: not m.f.status()["share_options"]["open"], "L'état des options reste ouvert")
    print("OK options de partage : molette, survol et clic bloqués", flush=True)


def case_account(m):
    # Wide window: full rail (room lines behind) and thread tall enough to
    # scroll after the QR code is generated.
    m.resize(1440, 760)
    # Account panel (popover): serves as the list behind for the crop editor.
    profil = m.bounds("profile")
    m.click_at(profil[0] + profil[2] / 2, profil[1] + 20)
    m.attendre(lambda: m.has("account-popover"), "Panneau Compte absent")
    popover = m.bounds("account-popover")
    sonde_compte = m.scroll().get("account") or {}
    compte_defilable = sonde_compte.get("max", 0) > 1
    m.amorcer_fil()
    # Target behind: the profile settings icon (the rail has no room lines in
    # this scenario with a low window). The direct messages menu serves as the
    # clickable control behind, outside the panel.
    temoin = m.bounds("profile-settings")
    m.survol_temoin(temoin, m.point_fil(), "compte")

    # --- Crop editor ---
    m.f.click("account-avatar")
    m.attendre(lambda: m.has("image-cropper-dialog"), "Éditeur de recadrage absent")
    panneau = m.bounds("image-cropper-dialog")
    avant_compte = m.scroll()["account"]
    avant_fil = (m.scroll()["chat_top"], m.scroll()["chat_offset"])
    point_compte = (popover[0] + popover[2] / 2, popover[1] + popover[3] / 2)
    assert not (
        panneau[0] <= point_compte[0] <= panneau[0] + panneau[2]
        and panneau[1] <= point_compte[1] <= panneau[1] + panneau[3]
    ), "Le point du panneau Compte tombe sous la fenêtre de recadrage"
    if compte_defilable:
        m.wheel(point_compte[0], point_compte[1], 5)
        apres = m.scroll()
        assert apres["account"] == avant_compte, (
            "Recadreur : la molette atteint la liste Compte derrière",
            avant_compte,
            apres["account"],
        )
    apres = m.scroll()
    assert (apres["chat_top"], apres["chat_offset"]) == avant_fil, (
        "Recadreur : la molette atteint le fil derrière"
    )
    point_fil = m.point_fil(panneau)
    m.molette_bloquee(point_fil, "recadreur-fond")
    m.survol_bloque(temoin, panneau, "recadreur", point_fil)
    mp = m.bounds("direct-messages")
    m.clic_bloque(
        (mp[0] + mp[2] / 2, mp[1] + mp[3] / 2), "recadreur", espace=False
    )
    m.absent("image-cropper-dialog", "Le recadreur survit au clic sur le voile")
    m.absent("room-menu", "Le clic derrière a ouvert le menu des MP")

    # --- Sign-in QR code (generic dialog) ---
    if not m.has("account-popover"):
        m.f.click("profile")
        m.attendre(lambda: m.has("account-popover"), "Panneau Compte non rouvert")
    m.f.click("account-phone")
    m.attendre(
        lambda: "password" in m.f.status()["fields"], "Formulaire téléphone absent"
    )
    m.f.xdo("type", "--window", m.f.window, "--clearmodifiers", "motdepasse")
    time.sleep(0.2)
    m.f.key("Return")
    m.attendre(
        lambda: (m.f.status()["account"]["login_qr"] or {}).get("qr") is True,
        "Le QR n'est pas généré",
    )
    m.attendre(lambda: m.has("dialog"), "Dialogue QR absent")
    panneau = m.bounds("dialog")
    point_fil = m.point_fil(panneau)
    m.molette_bloquee(point_fil, "qr-fond")
    m.molette_bloquee(
        (panneau[0] + panneau[2] / 2, panneau[1] + 40), "qr-panneau"
    )
    # The QR dialog has the height of its content (code and steps side by side):
    # it has no inner scrolling area.
    assert not m.has("overlay-content"), "Le QR téléphone a retrouvé une zone défilante"
    m.survol_bloque(temoin, panneau, "qr", point_fil)
    mp = m.bounds("direct-messages")
    m.clic_bloque(
        (mp[0] + mp[2] / 2, mp[1] + mp[3] / 2), "qr", espace=False
    )
    m.absent("dialog", "Le QR survit au clic sur le voile")
    m.absent("room-menu", "Le clic derrière le QR a ouvert le menu des MP")
    m.attendre(
        lambda: m.f.status()["account"]["login_qr"] is None,
        "L'état du QR reste ouvert",
    )
    print("OK QR et recadreur : molette, survol et clic bloqués", flush=True)


def exercise(window, process, log, destination):
    scenario = log.stem
    f = feedback.Fixture(window, process, log, destination)
    m = Modal(f, destination)
    m.nom = scenario
    if scenario == "parity-room-settings":
        case_room(m)
    elif scenario == "parity-viewer-portrait":
        case_viewer(m)
    elif scenario == "parity-spaces":
        case_space(m)
    elif scenario == "parity-share-options":
        case_share(m)
    elif scenario == "parity-account":
        case_account(m)
    else:
        raise AssertionError(f"Scénario sans contrôle modal : {scenario}")


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py (SION_GPUI_HEADLESS=1)")
    import sys

    scenarios = sys.argv[1:] or list(SCENARIOS)
    for scenario in scenarios:
        assert scenario in SCENARIOS, f"Scénario inconnu : {scenario}"
        destination = ROOT / "sion-gpui/artifacts/modals" / scenario
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui",
            destination,
            scenario,
            exercise=exercise,
        )
