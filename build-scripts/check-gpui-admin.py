#!/usr/bin/env python3
"""Check Sion administration on private Xvfb/Lavapipe, using fictitious data.

No account, server mutation, real device or desktop interaction.
"""
import importlib.util
import json
import os
from pathlib import Path
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import time

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def logo_png() -> bytes:
    """Logo de fixture : quatre quadrants, jamais uni (donc « peint »)."""
    image = Image.new("RGB", (64, 64))
    pixels = image.load()
    assert pixels is not None
    for y in range(64):
        for x in range(64):
            pixels[x, y] = (
                (220, 60, 40) if x < 32 and y < 32 else
                (40, 160, 90) if x >= 32 and y < 32 else
                (40, 80, 200) if x < 32 else
                (230, 200, 40)
            )
    from io import BytesIO
    buffer = BytesIO()
    image.save(buffer, "PNG")
    return buffer.getvalue()


class Logos(BaseHTTPRequestHandler):
    def do_GET(self):
        body = logo_png()
        self.send_response(200)
        self.send_header("Content-Type", "image/png")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        pass


def write_admin_fixtures(f):
    """Hiérarchie et liste de salons fictives, identiques en FR et en EN."""
    (f.profile / "preview-admin-hierarchy-!preview-space:sion.test.json").write_text(json.dumps({
        "rooms": [
            {"room_id": "!preview-space:sion.test", "name": "La communauté"},
            # Nom distinct du salon réel « Annonces » (!preview-1) : deux
            # lignes homonymes rendraient la capture illisible et feraient
            # croire à un doublon.
            {"room_id": "!unknown:sion.test", "name": "Salon non rejoint"},
        ]
    }))
    # Liste de salons : espaces et salons locaux, espace fédéré (matrix.org),
    # salon version 12 sans domaine, ancien identifiant fédéré, origine
    # inconnue. Les logos sont servis par le serveur d'images du harnais.
    logos = os.environ.get("SION_GPUI_ADMIN_IMAGES", "")
    if not logos:
        raise AssertionError("Serveur d'images de fixture absent")
    (f.profile / "preview-admin-rooms.json").write_text(json.dumps({"rooms": [
        {"id": "!preview-space:sion.test", "name": "La communauté", "room_type": "m.space",
         "creator": "@apercu:sion.test", "avatar_url": f"{logos}/space-local.png"},
        {"id": "!preview-1:sion.test", "name": "Annonces", "room_type": "",
         "creator": "@apercu:sion.test", "avatar_url": f"{logos}/channel-local.png"},
        {"id": "!HPbvQlLpHJZbLdmiHm:matrix.org", "name": "Manjaro Linux Community Space",
         "room_type": "m.space", "creator": "@manjaro:matrix.org",
         "avatar_url": f"{logos}/space-federated.png"},
        # Version 12 : l'identifiant ne porte plus de domaine ; seul le
        # créateur permet de dire que la salle est locale.
        {"id": "!78kroCmLxZ5pFBQUyo2cyo8tol7TOo35PmNufY9VLZU", "name": "Salon v12 local",
         "creator": "@apercu:sion.test"},
        # Ancien identifiant : le domaine suffit quand le créateur est inconnu.
        {"id": "!legacy:matrix.org", "name": "Salon historique fédéré"},
        {"id": "!unknown:sion.test", "avatar_url": f"{logos}/unknown.png"},
        # Ni domaine dans l'identifiant ni créateur : classé local, marqué
        # « origine inconnue » — jamais fédéré par supposition.
        {"id": "!v12inconnu", "name": "Origine inconnue"},
        {"id": "!library:sion.test", "name": "Bibliothèque commune",
         "room_type": "com.sion.board", "creator": "@apercu:sion.test"},
        {"id": "!preview-dm:sion.test", "name": "Conversation privée"},
    ]}))


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    large = "large" in log.stem
    def state():
        return f.status()["admin_state"]
    def command(action, **fields):
        (f.profile / "preview-admin-command.json").write_text(json.dumps({"action":action, **fields}))
    def type_into(name, text):
        f.click(name)
        f.key("ctrl+a")
        f.xdo("type", "--window", window, "--clearmodifiers", text)
        time.sleep(.15)
    def stable():
        time.sleep(.3)
        return f.load("preview-layout.json")

    def section(name):
        """Ouvre une rubrique de la fenêtre ; un clic synthétique peut se perdre."""
        for _ in range(3):
            f.click(f"admin-nav-{name}")
            try:
                f.wait(lambda: state()["section"] == name, "retry")
                return
            except AssertionError:
                continue
        raise AssertionError(f"Rubrique {name} non ouverte")

    def ensure_visible(key):
        """Fait défiler la rubrique jusqu'à ce que `key` soit dans sa zone."""
        for _ in range(40):
            panel_rect = f.bounds("admin-scroll-area")
            rect = f.load("preview-layout.json").get(key)
            if rect is not None and panel_rect[1] <= rect[1] and rect[1] + rect[3] <= panel_rect[1] + panel_rect[3]:
                return
            f.point(panel_rect[0] + panel_rect[2] / 2, panel_rect[1] + panel_rect[3] * 0.75)
            f.xdo("click", 5)
            time.sleep(.12)
        raise AssertionError(f"Élément hors du panneau : {key}")

    def panel_home():
        """Remonte la rubrique en tête (les boutons de légende sont au-dessus)."""
        for _ in range(60):
            if state()["admin_scroll"] == 0:
                return
            before = state()["admin_scroll"]
            for ratio in (0.2, 0.5, 0.75):
                if state()["admin_scroll"] == 0:
                    break
                rect = f.bounds("admin-scroll-area")
                f.point(rect[0] + rect[2] / 2, rect[1] + rect[3] * ratio)
                f.xdo("click", 4)
                time.sleep(.12)
                if state()["admin_scroll"] != before:
                    break
        f.wait(lambda: state()["admin_scroll"] == 0, "Admin panel did not scroll back to top")

    def select_mode(key, mode):
        """Clique un segment ; un clic synthétique peut se perdre."""
        ensure_visible(key)
        for _ in range(3):
            f.click(key)
            try:
                f.wait(lambda: state()["token_mode"] == mode, "retry")
                return
            except AssertionError:
                continue
        raise AssertionError(f"Mode {mode} not selected")

    def submit_token(command, message):
        """Clique « Créer » et attend la commande exacte consignée."""
        ensure_visible("admin-token-submit")
        for _ in range(3):
            f.click("admin-token-submit")
            try:
                f.wait(lambda: f.load("preview-admin-token-action.json")["command"] == command, "retry")
                return
            except AssertionError:
                continue
        raise AssertionError(message)

    def set_token_field(key, text, expected_summary):
        """Saisit un champ et attend le résumé ; la frappe peut se perdre."""
        ensure_visible(key)
        for _ in range(3):
            type_into(key, text)
            try:
                f.wait(lambda: state()["token_summary"] == expected_summary, "retry")
                return
            except AssertionError:
                continue
        raise AssertionError(f"Field {key} did not update: {state()['token_summary']!r}")

    def open_token_form():
        """Ouvre le formulaire ; un clic sur « + » peut se perdre."""
        for _ in range(3):
            if state()["token_form"]:
                return
            panel_home()
            ensure_visible("admin-token-create")
            f.click("admin-token-create")
            try:
                f.wait(lambda: state()["token_form"], "retry")
                return
            except AssertionError:
                continue
        raise AssertionError("Token form did not reopen")

    def read(key):
        """Rectangle d'une clé volatile, sans lecture en pleine frame.

        `preview-layout.json` est réécrit pendant la peinture : une clé purgée
        puis réinscrite (`admin-server-room-*`) peut manquer sur une lecture
        unique. Ce n'est pas un contrôle absent — attendre sa présence.
        """
        f.wait(lambda: key in f.load("preview-layout.json"), f"Élément absent : {key}")
        return f.bounds(key)

    # Admissions vivantes : la pastille du bouton serveur existe avant toute
    # ouverture, et un avis d'inscription la fait monter sans ouvrir le panneau.
    f.wait(lambda: state()["live_pending"] == 2, "Global pending badge missing")
    assert "header-admin-badge" in f.load("preview-layout.json")
    f.capture("badge")
    write_admin_fixtures(f)
    if not large:
        (f.profile / "preview-admin-accounts.json").write_text(json.dumps({
            "accounts": [
                {"id": "@apercu:sion.test", "admin": True, "inactive": False, "suspended": False, "isolated": False},
                {"id": "@membre0001:sion.test", "admin": True, "inactive": False, "suspended": False, "isolated": False},
                {"id": "@membre0002:sion.test", "admin": False, "inactive": False, "suspended": True, "isolated": False},
                {"id": "@membre0003:sion.test", "admin": False, "inactive": False, "suspended": False, "isolated": True},
                {"id": "@membre-nouveau:sion.test", "admin": False, "inactive": False, "suspended": True, "isolated": False},
                # Compte réel du rapport : non administrateur, il doit rester
                # proposé à la promotion quel que soit l'ordre des réponses.
                {"id": "@flammemob:sion.test", "admin": False, "inactive": False, "suspended": False, "isolated": False},
            ]
        }))
        command("notice", user="@membre-nouveau:sion.test")
        f.wait(lambda: state()["live_pending"] == 3, "Registration notice did not raise the badge")
        assert not state()["open"], "The notice opened the admin panel"
        f.capture("badge-notice")

    f.click("header-admin")
    expected_accounts = 1512 if large else 6
    f.wait(lambda: state()["open"] and state()["accounts"] == expected_accounts, "Admin data did not load")
    overview_keys = ("admin-server-card", "admin-stats", "admin-todo", "admin-tools", "admin-nav-overview", "admin-nav-registrations", "admin-nav-accounts", "admin-nav-rooms", "admin-create", "admin-command")
    f.wait(lambda: all(key in f.load("preview-layout.json") for key in overview_keys), "Admin overview missing")
    # Fenêtre centrée de 880 × 720 (comme les Paramètres), rubrique d'accueil.
    panel=f.bounds("admin-panel")
    # Mesure intérieure : la bordure de 1 px est hors du rectangle relevé.
    assert abs(panel[2] - 880.) <= 2 and abs(panel[3] - 720.) <= 2 and state()["section"] == "overview", (panel, state()["section"])
    workspace = f.bounds("workspace")
    assert abs((panel[0] + panel[2] / 2) - (workspace[0] + workspace[2] / 2)) <= 1, (panel, workspace)
    for key in ("admin-server-card", "admin-stats", "admin-todo", "admin-tools"):
        bounds=f.bounds(key)
        assert panel[0] <= bounds[0] and bounds[0]+bounds[2] <= panel[0]+panel[2]+1,(key,bounds,panel)
    # Pastille de la rubrique Inscriptions : comptes en attente.
    if not large:
        f.wait(lambda: "admin-nav-badge" in f.load("preview-layout.json"), "Pending badge missing from the navigation")
    time.sleep(.4)
    f.capture("overview")
    section("registrations")
    assert state()["tokens"] == ["r10tL4u3PLUsmZQd", "yRxjBs3nJegeaXFy"], state()["tokens"]
    # Métadonnées du vrai format 26.9.1 : créateur, 0 usage, plafond 1.
    assert state()["tokens_state"] == "limited", state()["tokens_state"]
    token_info = state()["tokens_info"]
    assert token_info[0] == {
        "token": "r10tL4u3PLUsmZQd",
        "creator": "@flamme:sionchat.fr",
        "uses": 0,
        "max_uses": 1,
        "single_use": True,
        "expires": None,
    }, token_info[0]
    assert "admin-token-0" in f.load("preview-layout.json")
    f.wait(lambda: "admin-tokens-limit" in f.load("preview-layout.json"), "Limited banner missing")
    # Explication du régime d'inscription toujours visible.
    explanation = f.bounds("admin-token-explanation")
    assert explanation[3] > 0, explanation
    # Molette dans la rubrique : le fil derrière ne bouge pas, la rubrique
    # défile. Le formulaire de token rend la rubrique plus haute que sa zone.
    open_token_form()
    chat_before = state()["chat_top"]
    tokens_rect = read("admin-scroll-area")
    f.point(tokens_rect[0] + tokens_rect[2] / 2, tokens_rect[1] + tokens_rect[3] / 2)
    for _ in range(6):
        f.xdo("click", 5)
        time.sleep(.05)
    time.sleep(.4)
    assert state()["chat_top"] == chat_before, ("Wheel leaked behind the admin panel", chat_before, state()["chat_top"])
    assert state()["admin_scroll"] < 0, ("The registrations section did not scroll", state()["admin_scroll"])
    # La sonde de la barre lit la course au rendu : elle n'est publiée qu'au
    # rendu qui suit la mise en page, donc après le premier cran.
    f.wait(lambda: "scroll-thumb-admin" in f.load("preview-layout.json"), "Registrations section has no scrollbar")
    f.capture("panel-scroll")
    # Remonter : repointer à chaque cran, la carte sous le curseur change en
    # défilant (une liste virtualisée ne propage pas la molette, et le point à
    # 75 % du panneau tombe dedans dès que le contenu a une hauteur stable).
    for _ in range(60):
        if state()["admin_scroll"] == 0:
            break
        before = state()["admin_scroll"]
        for ratio in (0.2, 0.5, 0.75):
            if state()["admin_scroll"] == 0:
                break
            rect = f.bounds("admin-scroll-area")
            f.point(rect[0] + rect[2] / 2, rect[1] + rect[3] * ratio)
            f.xdo("click", 4)
            time.sleep(.12)
            if state()["admin_scroll"] != before:
                break
    f.wait(lambda: state()["admin_scroll"] == 0, "Admin panel did not scroll back to top")
    f.capture("panel")
    ensure_visible("admin-token-cancel")
    f.click("admin-token-cancel")
    f.wait(lambda: not state()["token_form"], "Token form did not close")
    if not large:
        # États de la carte : liste explicitement vide -> « ouverte » ;
        # réponse illisible -> « inconnue » (jamais « ouverte »).
        tokens_file = f.profile / "preview-admin-tokens.txt"
        tokens_file.write_text("Found 0 registration tokens:\n")
        for _ in range(3):
            f.click("admin-tokens-refresh")
            try:
                f.wait(lambda: state()["tokens_state"] == "open" and not state()["tokens"], "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError("Empty token list not read as open")
        f.wait(lambda: "admin-tokens-open" in f.load("preview-layout.json"), "Open banner missing")
        time.sleep(.5)
        f.capture("tokens-open")
        tokens_file.write_text("Failed to fetch the registration token list: upstream timeout\n")
        for _ in range(3):
            f.click("admin-tokens-refresh")
            try:
                f.wait(lambda: state()["tokens_state"] == "unknown", "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError("Unreadable reply was not flagged unknown")
        f.wait(lambda: "admin-tokens-unknown" in f.load("preview-layout.json"), "Unknown banner missing")
        # `tokens_state` est calculé comme la branche du bandeau : inconnu ne
        # peut pas peindre « ouverte ». Les clés de disposition, elles,
        # persistent d'un état à l'autre (elles ne servent qu'à la présence).
        assert state()["tokens_unknown"] is True and state()["tokens"] == [], state()
        f.click("admin-tokens-raw-toggle")
        f.wait(lambda: "admin-tokens-raw-reply" in f.load("preview-layout.json"), "Raw reply not shown")
        time.sleep(.5)
        f.capture("tokens-unknown")
        tokens_file.unlink()
        for _ in range(3):
            f.click("admin-tokens-refresh")
            try:
                f.wait(lambda: state()["tokens_state"] == "limited" and len(state()["tokens"]) == 2, "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError("Real token list was not restored")
        # Tokens : le serveur n'accepte qu'un mode d'expiration ; le formulaire
        # le choisit explicitement et n'affiche que le champ de ce mode.
        def missing(key, reads=3):
            return all(key not in f.load("preview-layout.json") for _ in range(reads))

        open_token_form()
        f.wait(lambda: state()["token_mode"] == "uses", "Default token mode is not uses")
        assert state()["token_summary"] == "Le token sera valable pour 1 inscription.", state()["token_summary"]
        f.wait(lambda: "admin-token-uses" in f.load("preview-layout.json"), "Uses field missing")
        f.wait(lambda: missing("admin-token-expiry", reads=1), "Expiry field visible in uses mode")
        time.sleep(.25)
        set_token_field("admin-token-uses", "3", "Le token sera valable pour 3 inscriptions.")
        time.sleep(.4)
        f.capture("token-form-uses")
        submit_token("!admin token issue --max-uses 3", "Wrong max-uses command")
        f.wait(lambda: "previewToken42" in state()["tokens"], "Issued token not listed")
        assert state()["token_copied"] == "previewToken42" and not state()["token_form"], state()
        f.capture("token-created")
        # Usage unique : aucun champ, commande --once (raccourci officiel de
        # --max-uses 1, exposé par Continuwuity 26.9.1).
        panel_home()
        open_token_form()
        select_mode("admin-token-mode-once", "once")
        assert state()["token_summary"] == "Le token sera valable pour une seule inscription.", state()["token_summary"]
        f.wait(lambda: missing("admin-token-uses", reads=1) and missing("admin-token-expiry", reads=1), "A field is visible in single-use mode")
        time.sleep(.4)
        f.capture("token-form-once")
        submit_token("!admin token issue --once", "Wrong --once command")
        f.wait(lambda: not state()["token_form"], "Token form stayed open after --once")
        # Une durée : seul le champ durée est visible, résumé en minutes.
        panel_home()
        open_token_form()
        select_mode("admin-token-mode-duration", "duration")
        f.wait(lambda: "admin-token-expiry" in f.load("preview-layout.json"), "Duration field missing")
        f.wait(lambda: missing("admin-token-uses", reads=1), "Uses field visible in duration mode")
        assert state()["token_summary"] == "", "Invalid empty duration should not promise anything"
        set_token_field("admin-token-expiry", "30m", "Le token sera valable pendant 30 min, sans limite d'utilisations.")
        ensure_visible("admin-token-summary")
        time.sleep(.4)
        f.capture("token-form-duration")
        submit_token("!admin token issue --max-age 30m", "Wrong --max-age command")
        f.wait(lambda: not state()["token_form"], "Token form stayed open after --max-age")
        # Jamais : aucun champ, avertissement court, commande --immortal.
        panel_home()
        open_token_form()
        select_mode("admin-token-mode-immortal", "immortal")
        assert state()["token_summary"] == "Le token n'expirera jamais, sans limite d'utilisations.", state()["token_summary"]
        f.wait(lambda: missing("admin-token-uses", reads=1) and missing("admin-token-expiry", reads=1), "A field is visible in immortal mode")
        time.sleep(.4)
        f.capture("token-form-immortal")
        submit_token("!admin token issue --immortal", "Wrong --immortal command")
        f.wait(lambda: not state()["token_form"], "Token form stayed open after --immortal")
        panel_home()
        ensure_visible("admin-token-copy-0")
        f.click("admin-token-copy-0")
        f.wait(lambda: state()["token_copied"] == state()["tokens"][0], "Token copy failed")
        assert state()["token_notice"], state()["token_notice"]
        token0 = state()["tokens"][0]
        f.click("admin-token-revoke-0")
        f.wait(lambda: state()["token_confirm"] == token0, "Revoke confirmation missing")
        f.wait(lambda: "admin-token-confirmation" in f.load("preview-layout.json"), "Revoke confirmation not rendered")
        # Trois jetons et leur ligne de métadonnées peuvent placer le bouton
        # de confirmation sous la fenêtre : défiler jusqu'à ce qu'il soit
        # entièrement visible avant de cliquer.
        ensure_visible("admin-token-revoke-confirm")
        f.capture("token-confirm")
        f.click("admin-token-revoke-confirm")
        f.wait(lambda: token0 not in state()["tokens"], "Token was not removed")
        f.wait(lambda: f.load("preview-admin-token-action.json")["command"] == f"!admin token revoke {token0}", "Wrong revoke command")
        # Vérité serveur : trois lignes réelles (usage unique, sans limite,
        # expiration datée) et des unités insécables qui ne se coupent
        # qu'entre elles.
        from datetime import datetime, timezone
        expires_at = datetime(2026, 11, 16, 16, 38, tzinfo=timezone.utc).astimezone()
        fr_date = f"{expires_at.day:02d}/{expires_at.month:02d} à {expires_at.hour:02d}:{expires_at.minute:02d}"
        tokens_file.write_text(
            "Found 3 registration tokens:\n"
            "- `r10tL4u3PLUsmZQd` --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.\n"
            "- `yRxjBs3nJegeaXFy` --- Token created by @flamme:sionchat.fr and used 0 times. Never expires.\n"
            "- `zQwErTy98765` --- Token created by @flamme:sionchat.fr and used 2 times. Expires in 30 minutes (2026-11-16T16:38:00Z).\n"
        )
        # Après la confirmation de suppression, le panneau est défilé : revenir
        # à la carte avant de cliquer l'actualisation.
        expected_detail = [
            ["créé par @flamme:sionchat.fr", "0/1 · usage unique", "N'expire pas"],
            ["créé par @flamme:sionchat.fr", "Utilisations : 0 · sans limite", "N'expire pas"],
            ["créé par @flamme:sionchat.fr", "Utilisations : 2 · sans limite", f"Expire le {fr_date}"],
        ]
        panel_home()
        ensure_visible("admin-tokens-refresh")
        for _ in range(3):
            f.click("admin-tokens-refresh")
            try:
                f.wait(lambda: state()["tokens_detail"] == expected_detail, "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError(("Token detail is not the server truth", state()["tokens_detail"]))
        panel_home()
        ensure_visible("admin-token-0")
        time.sleep(.35)
        f.capture("token-lines-top")
        for token_index, parts in enumerate(expected_detail):
            detail_layout = f.load("preview-layout.json")
            row = detail_layout.get(f"admin-token-{token_index}")
            if row is None:
                ensure_visible(f"admin-token-{token_index}")
                time.sleep(.35)
                detail_layout = f.load("preview-layout.json")
                row = detail_layout[f"admin-token-{token_index}"]
            part_keys = sorted(
                (key for key in detail_layout if key.startswith(f"admin-token-{token_index}-detail-")),
                key=lambda key: int(key.rsplit("-", 1)[1]),
            )
            assert len(part_keys) == len(parts), ("Detail units missing", token_index, part_keys, parts)
            rects = [detail_layout[key] for key in part_keys]
            for key, rect in zip(part_keys, rects):
                # Une unité tient sur une seule ligne : la coupure au milieu
                # de « 0/illimité » n'existe plus.
                assert rect[3] <= 18., ("Detail unit wrapped", key, rect)
                assert rect[0] >= row[0] - 1 and rect[0] + rect[2] <= row[0] + row[2] + 1, ("Detail unit overflows", key, rect, row)
            for left, right in zip(rects, rects[1:]):
                if abs(left[1] - right[1]) < 1.:
                    assert left[0] + left[2] <= right[0] + .5, ("Detail units overlap", left, right)
                else:
                    assert right[1] >= left[1] + left[3] - 1, ("Detail wrap cuts a line", left, right)
        # Dernière ligne (expiration datée) entièrement visible pour la
        # capture : le détail du troisième jeton est sous le pli initial.
        panel_rect = f.bounds("admin-scroll-area")
        f.point(panel_rect[0] + panel_rect[2] / 2, panel_rect[1] + panel_rect[3] * 0.7)
        for _ in range(3):
            f.xdo("click", 5)
            time.sleep(.08)
        f.wait(lambda: "admin-token-2-detail-2" in f.load("preview-layout.json"), "Expiring token detail is not visible")
        time.sleep(.4)
        f.capture("token-lines")
        tokens_file.unlink()
        panel_home()
        ensure_visible("admin-tokens-refresh")
        for _ in range(3):
            f.click("admin-tokens-refresh")
            try:
                f.wait(lambda: state()["tokens_state"] == "limited" and len(state()["tokens"]) == 2, "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError("Real token list was not restored after the detail check")
        # Revenir en haut : les boutons du panneau (Actualiser, création) sont
        # hors écran après le défilement de la confirmation. Repointer à
        # chaque cran, la carte sous le curseur change en défilant.
        for _ in range(60):
            if state()["admin_scroll"] == 0:
                break
            before = state()["admin_scroll"]
            for ratio in (0.2, 0.5, 0.75):
                if state()["admin_scroll"] == 0:
                    break
                rect = f.bounds("admin-scroll-area")
                f.point(rect[0] + rect[2] / 2, rect[1] + rect[3] * ratio)
                f.xdo("click", 4)
                time.sleep(.12)
                if state()["admin_scroll"] != before:
                    break
        f.wait(lambda: state()["admin_scroll"] == 0, "Admin panel did not scroll back after tokens")
    # Vue d'ensemble : la carte du serveur porte l'actualisation.
    section("overview")
    refresh = read("admin-refresh")
    f.point(refresh[0]+refresh[2]/2, refresh[1]+refresh[3]/2)
    time.sleep(1.2)
    f.capture("tooltip-refresh")

    if not large:
        # Menu d'un membre : la fenêtre Administration est modale, elle se
        # ferme d'abord. L'état de suspension est lu à l'ouverture, donc
        # « Réactiver » remplace « Suspendre ».
        f.key("Escape")
        f.wait(lambda: not state()["open"], "Escape did not close the admin window")
        (f.profile / "preview-admin-suspensions.json").write_text(json.dumps({"@membre0002:sion.test": True}))
        command("member-menu", user="@membre0002:sion.test")
        # La suspension vit dans le sous-menu Modération du menu.
        f.wait(lambda:"member-moderation" in f.load("preview-layout.json"),"Moderation entry missing")
        time.sleep(.3)
        f.click("member-moderation")
        f.wait(lambda:"member-resume" in f.load("preview-layout.json"),"Suspend/Reactivate toggle missing")
        assert "member-suspend" not in f.load("preview-layout.json")
        f.capture("member-resume")
        f.click("member-resume")
        time.sleep(.4)
        f.capture("member-form")
        f.wait(lambda:state()["form"] is not None,"Resume form missing")
        f.wait(lambda:f.status()["fields"].get("target")=="@membre0002:sion.test", f"Resume form target: {f.status()['fields']}")
        f.key("Escape")
        f.wait(lambda:state()["form"] is None,"Resume form did not close")
        f.click("header-admin")
        f.wait(lambda: state()["open"] and "admin-create" in f.load("preview-layout.json"), "Admin window did not reopen")

    if not large:
        # Des Espaces existent mais aucun n'est actif : refus explicite, pas de
        # salon détaché.
        command("no-space")
        f.wait(lambda: state()["scope"] == "", "Active Space was not cleared")
        f.click("admin-create")
        f.wait(lambda: state()["form"] is not None and state()["form"]["error"], "Missing-Space refusal absent")
        assert "Espace" in state()["form"]["error"], state()["form"]
        f.capture("create-needs-space")
        f.key("Escape")
        f.wait(lambda: state()["form"] is None, "Refusal form did not close")
        command("restore-space")
        f.wait(lambda: state()["scope"] == "!preview-space:sion.test", "Active Space was not restored")

        f.click("admin-create")
        f.wait(lambda:state()["form"] is not None,"Create dialog missing")
        assert state()["form"]["flags"] == {"voice":False,"public":True,"encrypted":False}
        assert state()["form"]["room"] == "!preview-space:sion.test", "Server creation is not attached to the active Space"
        # Le formulaire de création tient sans barre de défilement inutile.
        assert "scroll-thumb-admin-form-fields" not in f.load("preview-layout.json"), "Create form has a useless scrollbar"
        type_into("admin-field-name","Validation admin")
        type_into("admin-field-topic","Annonces et vie du serveur")
        f.click("admin-choice-voice-true")
        f.click("admin-choice-encrypted-true")
        # Icône : choisie sans éditeur de recadrage, appliquée après création.
        f.click("admin-avatar-pick")
        f.wait(lambda: state()["form_avatar"] == "logo-preview.png", "Room icon was not picked")
        f.wait(lambda: "admin-avatar-preview" in f.load("preview-layout.json"), "Room icon preview missing")
        # Molette dans la fenêtre de création : les vues derrière ne bougent pas.
        chat_before = state()["chat_top"]
        panel_before = state()["admin_scroll"]
        dialog = f.bounds("admin-dialog")
        f.point(dialog[0]+dialog[2]/2, dialog[1]+dialog[3]/2)
        for _ in range(5):
            f.xdo("click", 5)
            time.sleep(.05)
        time.sleep(.3)
        assert state()["chat_top"] == chat_before and state()["admin_scroll"] == panel_before, ("Wheel leaked behind the create dialog", state())
        f.capture("create")
        f.click("admin-form-submit")
        f.wait(lambda:(f.profile/"preview-admin-action.json").exists(),"Create action missing")
        action=f.load("preview-admin-action.json")
        assert action["action"]=="create-room" and action["room"]=="!preview-space:sion.test",action
        assert action["fields"]["name"]=="Validation admin" and action["fields"]["voice"] and action["fields"]["encrypted"],action
        assert action["fields"]["topic"]=="Annonces et vie du serveur",action
        assert action["fields"]["avatar_mime"]=="image/png" and action["fields"]["avatar"],action
        f.wait(lambda:state()["form"] is None and state()["open"],"Creating a room closed the admin window")

    started=time.monotonic()
    section("accounts")
    f.wait(lambda:"admin-account-1" in f.load("preview-layout.json"),"Accounts missing")
    elapsed=time.monotonic()-started
    bounds=None
    for _ in range(80):
        candidate=f.load("preview-layout.json")
        if "admin-account-0" in candidate and "admin-account-1" in candidate and "admin-accounts-scrollbar" in candidate:
            bounds=candidate
            break
        time.sleep(.05)
    assert bounds, "Account rows never appeared"
    visible=[k for k in bounds if k.startswith("admin-account-")]
    assert 1<=len(visible)<35,("Account list is not virtualized",len(visible))
    assert "admin-admin-badge-0" in bounds and "admin-admin-badge-1" in bounds, "ADMIN badge missing from accounts"
    assert "admin-accounts-scrollbar" in bounds, "Account list has no scrollbar area"
    account_bar = bounds["admin-accounts-scrollbar"]
    assert abs(account_bar[2]-8.) < .5, account_bar
    row = bounds["admin-account-1"]
    f.point(account_bar[0]+account_bar[2]/2, row[1]+row[3]/2)
    time.sleep(.6)
    f.capture("permissions")
    if not large:
        f.click("admin-promote-2")
        f.wait(lambda:state()["form"] is not None,"Permission confirmation missing")
        assert f.status()["fields"]["target"]=="@membre0002:sion.test"
        f.click("admin-form-submit")
        f.wait(lambda:state()["form"]["done"],"Permission result missing")
        assert f.load("preview-admin-action.json")["action"]=="promote"
        f.click("admin-form-cancel")
        f.wait(lambda:state()["form"] is None and state()["section"]=="accounts","Closing confirmation lost the accounts section")
        # Le compte à promouvoir reste proposé quel que soit l'ordre d'arrivée
        # des réponses : trois rafraîchissements complets le gardent en liste.
        f.wait(lambda: "admin-account-5" in f.load("preview-layout.json"), "flammemob missing from permissions")
        for _ in range(3):
            command("hold")
            f.wait(lambda: len(state()["requests"]) >= 3, "Held queries missing during permissions")
            command("release")
            f.wait(lambda: state()["accounts"] == 6 and not state()["requests"], "Account list changed on refresh")
            f.wait(lambda: "admin-account-5" in f.load("preview-layout.json"), "flammemob disappeared after a refresh")
        # Molette dans la liste des comptes : le fil derrière ne bouge pas.
        chat_before = state()["chat_top"]
        accounts_rect = f.bounds("admin-accounts-list")
        f.point(accounts_rect[0]+accounts_rect[2]/2, accounts_rect[1]+accounts_rect[3]/2)
        for _ in range(5):
            f.xdo("click", 5)
            time.sleep(.05)
        time.sleep(.3)
        assert state()["chat_top"] == chat_before, ("Wheel leaked behind the accounts list", state())
        type_into("admin-search","flammemob")
        f.wait(lambda: "admin-account-5" in f.load("preview-layout.json") and "admin-account-0" not in f.load("preview-layout.json"), "flammemob search failed")
        f.capture("permissions-flammemob")
        f.click("admin-search")
        f.key("ctrl+a")
        f.key("BackSpace")
        f.wait(lambda: "admin-account-0" in f.load("preview-layout.json"), "Search did not clear")
        # Filtre « Suspendus » : seuls les comptes suspendus restent, et leur
        # ligne propose « Réactiver » au lieu de « Suspendre ».
        for _ in range(3):
            f.click("admin-accounts-filter-suspended")
            try:
                f.wait(lambda: state()["account_filter"] == "suspended", "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError("Suspended filter not selected")
        f.wait(lambda: "admin-resume-2" in f.load("preview-layout.json") and "admin-account-1" not in f.load("preview-layout.json"), "Suspended filter did not apply")
        time.sleep(.3)
        f.capture("accounts-suspended")
        f.click("admin-resume-2")
        f.wait(lambda: state()["form"] is not None, "Resume confirmation missing")
        assert f.status()["fields"]["target"] == "@membre0002:sion.test", f.status()["fields"]
        f.key("Escape")
        f.wait(lambda: state()["form"] is None and state()["open"], "Resume confirmation did not close")
        for _ in range(3):
            f.click("admin-accounts-filter-all")
            try:
                f.wait(lambda: state()["account_filter"] == "all", "retry")
                break
            except AssertionError:
                continue
        else:
            raise AssertionError("All-accounts filter not restored")
    type_into("admin-search","membre1511" if large else "membre0003")
    target="admin-account-1511" if large else "admin-account-3"
    f.wait(lambda:target in f.load("preview-layout.json"),"Account search failed")
    f.capture("search")

    section("rooms")
    f.wait(lambda:"admin-filter-dm" in f.load("preview-layout.json"),"Room manager missing")
    f.wait(lambda:state()["hierarchy"].get("!unknown:sion.test",{}).get("name")=="Salon non rejoint","Unjoined room name missing from the hierarchy")
    f.wait(lambda:"admin-rooms-scrollbar" in f.load("preview-layout.json"), "Room list has no scrollbar area")
    dialog_bounds = f.bounds("admin-panel")
    room_bar = f.bounds("admin-rooms-scrollbar")
    assert abs(room_bar[2]-8.) < .5 and room_bar[0] >= dialog_bounds[0] and room_bar[0]+room_bar[2] <= dialog_bounds[0]+dialog_bounds[2], (room_bar, dialog_bounds)
    # Les logos viennent du serveur d'images local : attendre leur chargement
    # avant de mesurer les pixels.
    f.wait(lambda: f.load("preview-images.json")["requests"] >= 3, "Logos de salon non demandés")
    time.sleep(1.2)
    first_room = read("admin-server-room-0")
    f.point(room_bar[0]+room_bar[2]/2, first_room[1]+first_room[3]/2)
    time.sleep(.6)
    f.capture("rooms")
    # Anatomie de ligne : pleine largeur, hauteur fixe, « Supprimer » à un x
    # unique et contenu dans sa ligne, logo peint. La trace est réécrite à
    # chaque frame : attendre un instantané qui contient toutes les clés.
    def private_rows(layout):
        """Lignes du groupe « Messages privés » : elles n'ont pas de
        « Supprimer » (on ne supprime pas une conversation privée)."""
        header = layout.get("admin-room-group-dm")
        if not header:
            return set()
        below = [rect[1] for key, rect in layout.items() if key.startswith("admin-room-group-") and rect[1] > header[1]]
        end = min(below) if below else float("inf")
        return {
            int(key.rsplit("-", 1)[1])
            for key, rect in layout.items()
            if key.startswith("admin-server-room-") and header[1] < rect[1] < end
        }

    geometry = None
    for _ in range(80):
        candidate = f.load("preview-layout.json")
        indices = {
            int(key.rsplit("-", 1)[1])
            for key in candidate
            if key.startswith("admin-server-room-")
        } - private_rows(candidate)
        # Toutes les lignes visibles doivent avoir leur logo et leur bouton :
        # une frame intermédiaire peut n'avoir peint que les lignes.
        if (
            "admin-rooms-list" in candidate
            and len(indices) >= 5
            and all(
                f"admin-delete-{index}" in candidate and f"admin-room-logo-{index}" in candidate
                for index in indices
            )
        ):
            geometry = candidate
            break
        time.sleep(.05)
    assert geometry, "La trace de disposition des salons n'a jamais été complète"
    list_rect = geometry["admin-rooms-list"]
    rows = sorted(
        (int(key.rsplit("-", 1)[1]), rect)
        for key, rect in geometry.items()
        if key.startswith("admin-server-room-")
    )
    assert len(rows) >= 5, f"Lignes visibles : {len(rows)}"
    for index, rect in rows:
        assert abs(rect[0] - list_rect[0]) <= 1 and abs(rect[2] - list_rect[2]) <= 1, ("Ligne pas pleine largeur", index, rect, list_rect)
        assert abs(rect[3] - 64.) <= .5, ("Hauteur de ligne variable", index, rect)
    deletes = sorted(
        (int(key.rsplit("-", 1)[1]), rect)
        for key, rect in geometry.items()
        if key.startswith("admin-delete-")
    )
    assert deletes, "Aucun bouton Supprimer"
    xs = [rect[0] for _, rect in deletes]
    assert max(xs) - min(xs) <= 1, ("Supprimer n'est pas aligné", deletes)
    by_row = dict(rows)
    for index, rect in deletes:
        row = by_row[index]
        assert row[0] <= rect[0] and rect[0] + rect[2] <= row[0] + row[2] + 1, ("Supprimer déborde de sa ligne", index, rect, row)
        assert row[1] <= rect[1] and rect[1] + rect[3] <= row[1] + row[3] + 1, ("Supprimer hors de sa ligne", index, rect, row)
    assert "admin-space-0" in geometry, "Bouton « Gérer et explorer l'Espace » absent"
    shot = Image.open(f.capture("rooms-rows")).convert("RGB")
    for index, _ in rows:
        logo = geometry.get(f"admin-room-logo-{index}")
        assert logo, ("Logo absent", index)
        assert abs(logo[2] - 36.) <= .5 and abs(logo[3] - 36.) <= .5, ("Logo pas carré 36 px", index, logo)
        crop = shot.crop((round(logo[0]), round(logo[1]), round(logo[0] + logo[2]), round(logo[1] + logo[3])))
        colors = crop.getcolors(maxcolors=4096)
        assert colors and len(colors) >= 3, ("Logo non peint", index, colors)
    summary = state()["rooms_summary"]
    assert summary["server"] == "sion.test", summary
    assert summary["all"] == 9, summary
    assert summary["counts"] == {"spaces": 1, "channels": 4, "dm": 1, "libraries": 1, "other": 0, "federated": 2}, summary
    assert [entry["id"] for entry in summary["federated"]] == ["!HPbvQlLpHJZbLdmiHm:matrix.org", "!legacy:matrix.org"], summary
    assert summary["federated"][0]["server"] == "matrix.org", summary
    # Version 12 sans domaine ni créateur : local, origine inconnue assumée.
    assert summary["unknown_origin"] == ["!v12inconnu"], summary
    # Sous « Tous », le groupe fédéré ferme la marche.
    list_rect = read("admin-rooms-list")
    f.point(list_rect[0] + list_rect[2] / 2, list_rect[1] + list_rect[3] / 2)
    for _ in range(14):
        f.xdo("click", 5)
        time.sleep(.06)
    f.wait(lambda: "admin-room-group-federated" in f.load("preview-layout.json"), "Federated group missing under All")
    time.sleep(.3)
    groups = None
    for _ in range(60):
        layout = f.load("preview-layout.json")
        found = {
            key: rect
            for key, rect in layout.items()
            if key.startswith("admin-room-group-")
        }
        if "admin-room-group-federated" in found and len(found) >= 2:
            groups = found
            break
        time.sleep(.05)
    assert groups, "Federated group never settled next to another group under All"
    assert groups["admin-room-group-federated"][1] == max(rect[1] for rect in groups.values()), ("Federated group is not last", groups)
    f.capture("rooms-bottom")
    # Remonter jusqu'en haut, quel que soit le nombre de crans nécessaires.
    for _ in range(40):
        if "admin-server-room-0" in f.load("preview-layout.json"):
            break
        f.xdo("click", 4)
        time.sleep(.05)
    f.wait(lambda: "admin-server-room-0" in f.load("preview-layout.json"), "Room list did not scroll back to top")
    f.click("admin-filter-federated")
    f.wait(lambda: state()["filter"] == "federated", "Federated filter failed")
    f.wait(lambda: "admin-room-group-federated" in f.load("preview-layout.json"), "Federated group missing")
    time.sleep(.3)
    absent = [
        all(key not in f.load("preview-layout.json") for _ in range(3))
        for key in ("admin-room-group-spaces", "admin-room-group-channels")
    ]
    assert all(absent), "Federated rooms stayed in the local groups"
    federated_layout = f.load("preview-layout.json")
    f.wait(lambda: len([key for key in f.load("preview-layout.json") if key.startswith("admin-server-room-")]) == 2, "Federated list does not hold two rows")
    f.capture("rooms-federated")
    # Suppression d'une salle fédérée : confirmation propre, sous la ligne.
    f.click("admin-delete-0")
    f.wait(lambda: state()["confirm"] is not None, "Federated confirmation missing")
    assert state()["rooms_summary"]["confirm_federated"], state()["rooms_summary"]
    f.wait(lambda: "admin-room-confirmation" in f.load("preview-layout.json"), "Federated confirmation not rendered")
    row = read("admin-server-room-0")
    confirmation = f.bounds("admin-room-confirmation")
    assert confirmation[1] >= row[1] + row[3] - 1, ("Confirmation is not below the room row", row, confirmation)
    assert confirmation[0] >= row[0] and confirmation[0] + confirmation[2] <= row[0] + row[2] + 1, ("Confirmation overflows the row", row, confirmation)
    f.capture("federated-confirm")
    f.click("admin-room-cancel")
    f.wait(lambda: state()["confirm"] is None, "Federated cancellation failed")
    # Un clic synthétique peut se perdre pendant une repeinte : réessayer.
    for _ in range(3):
        f.click("admin-filter-")
        time.sleep(.2)
        if state()["filter"] == "":
            break
    f.wait(lambda: state()["filter"] == "", "All-rooms filter did not restore")
    f.click("admin-filter-dm")
    f.wait(lambda:state()["filter"]=="dm","DM filter failed")
    time.sleep(.3)
    assert not any(k.startswith("admin-delete-") for k in stable()),"Delete exposed for direct messages"
    f.capture("direct-messages")
    f.click("admin-filter-channels")
    f.wait(lambda:state()["filter"]=="channels","Channel filter failed")
    f.click("admin-delete-0")
    f.wait(lambda:state()["confirm"] is not None,"Room confirmation missing")
    f.wait(lambda:"admin-room-confirmation" in f.load("preview-layout.json"),"Room confirmation not rendered")
    row = read("admin-server-room-0")
    confirmation = f.bounds("admin-room-confirmation")
    assert confirmation[1] >= row[1]+row[3]-1 and confirmation[0] >= row[0] and confirmation[0]+confirmation[2] <= row[0]+row[2]+1, ("Confirmation is not below the room row", row, confirmation)
    f.capture("room-confirm")
    f.click("admin-room-cancel")
    f.wait(lambda:state()["confirm"] is None,"Room cancellation failed")
    f.click("admin-delete-0")
    f.wait(lambda: state()["confirm"] is not None, "Room confirmation missing before deletion")
    f.click("admin-room-confirm")
    f.wait(lambda: state()["confirm"] is None and not state()["deleting"], "Room removal did not finish")
    # Un clic synthétique peut se perdre pendant une repeinte : rejouer la
    # confirmation tant que l'action consignée n'est pas la suppression.
    for _ in range(3):
        if f.load("preview-admin-action.json")["action"] == "delete-room":
            break
        f.click("admin-delete-0")
        f.wait(lambda: state()["confirm"] is not None, "Room confirmation missing on retry")
        f.click("admin-room-confirm")
        f.wait(lambda: state()["confirm"] is None and not state()["deleting"], "Room removal retry did not finish")
    assert f.load("preview-admin-action.json")["action"]=="delete-room", f.load("preview-admin-action.json")
    f.xdo("windowsize","--sync",window,950,650)
    f.wait(lambda:f.bounds("workspace")[2:]==[950.,650.],"Small window not ready")
    # La fenêtre modale se remesure après le redimensionnement : attendre sa
    # géométrie peinte, pas l'ancienne.
    def dialog_fits():
        d = f.load("preview-layout.json").get("admin-panel")
        return d is not None and 0 <= d[0] and d[0] + d[2] <= 950 and 0 <= d[1] and d[1] + d[3] <= 650 and d[3] < 720
    f.wait(dialog_fits, "Admin window overflows the small window")
    dialog=f.bounds("admin-panel")
    assert 0<=dialog[0] and dialog[0]+dialog[2]<=950 and 0<=dialog[1] and dialog[1]+dialog[3]<=650,dialog
    f.capture("small")
    small_layout = f.load("preview-layout.json")
    close = small_layout["close-admin"]
    assert 0 <= close[0] and close[0]+close[2] <= 950 and 0 <= close[1] and close[1]+close[3] <= 650, close
    assert "admin-rooms-scrollbar" in small_layout, "Rooms list lost its scrollbar at 950x650"
    f.xdo("windowsize","--sync",window,1440,900)
    f.wait(lambda:f.bounds("workspace")[2:]==[1440.,900.],"Window not restored")
    section("overview")

    command("hold")
    f.wait(lambda:len(state()["requests"])==3,"Held queries missing")
    old=list(state()["requests"])
    command("scope")
    f.wait(lambda:state()["scope"]=="!preview-secondary:sion.test","Admin scope did not change")
    retired=next(i for i in old if i not in state()["requests"])
    command("late-error",request=retired)
    time.sleep(.3)
    assert state()["global_error"] is None,"An old Space request surfaced a global error"
    command("fail-accounts")
    f.wait(lambda:"accounts" in state()["errors"],"Account error missing")
    f.capture("accounts-error")
    command("release")
    f.wait(lambda:not state()["requests"],"Held requests did not finish")
    f.click("admin-refresh")
    f.wait(lambda:not state()["errors"] and state()["accounts"]>0,"Refresh did not recover")
    f.capture("recovered")
    command("revoke")
    f.wait(lambda:not state()["open"] and not f.status()["server_admin"],"Revocation left admin controls active")
    f.wait(lambda:state()["live_pending"] == 0,"Revocation left the global pending badge")
    (destination/"report.json").write_text(json.dumps({"accounts":1512 if large else 6,"visible_account_rows":len(visible),"permissions_open_observed_s":elapsed,"search":True,"room_confirmation":True,"room_rows_full_width":True,"delete_buttons_aligned":True,"room_logos_painted":True,"federated_filter":True,"unknown_origin":True,"stale_scope_result_ignored":True,"revocation":True,"live_badge":True,"notice_badge":not large,"tokens":True,"token_actions":not large,"token_modes":not large,"token_detail_units":not large,"hierarchy_name":True,"inline_confirmation":True,"scrollbars":True,"wheel_occlusion":True,"create_topic_icon":not large,"permissions_stable":not large},indent=2)+"\n")
    print(f"OK administration: window with sections, {1512 if large else 6} accounts, {len(visible)} rendered rows, live badge, tokens (create/copy/revoke), account filters, hierarchy, full-width room rows, aligned delete, painted logos, federated filter, scrolling, wheel occlusion and revocation",flush=True)


def english(window, process, log, destination):
    """Même anatomie de liste et même filtre, catalogues anglais."""
    f = feedback.Fixture(window, process, log, destination)
    write_admin_fixtures(f)
    def state():
        return f.status()["admin_state"]
    f.click("header-admin")
    f.wait(lambda: state()["open"] and "admin-server-card" in f.load("preview-layout.json"), "Admin window did not open (EN)")
    time.sleep(.8)
    f.capture("en-overview")
    for _ in range(3):
        f.click("admin-nav-registrations")
        try:
            f.wait(lambda: state()["section"] == "registrations", "retry")
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("Registrations section not opened (EN)")
    # Carte des tokens complète en anglais : bouton de création et explication.
    f.wait(lambda: "admin-token-create" in f.load("preview-layout.json") and "admin-token-explanation" in f.load("preview-layout.json"), "Token card incomplete (EN)")
    assert f.bounds("admin-token-explanation")[3] > 0
    # Ligne de token anglaise : mêmes unités insécables, date locale anglaise.
    assert state()["tokens_detail"][0] == ["created by @flamme:sionchat.fr", "0/1 · single use", "Never expires"], state()["tokens_detail"]
    # Le panneau vient d'être ouvert : laisser la frame logicielle peindre
    # avant de capturer (les clés de disposition précèdent le pixel).
    time.sleep(.8)
    f.capture("en-panel")
    def ensure_visible(key):
        for _ in range(20):
            panel_rect = f.bounds("admin-scroll-area")
            rect = f.load("preview-layout.json").get(key)
            if rect is not None and panel_rect[1] <= rect[1] and rect[1] + rect[3] <= panel_rect[1] + panel_rect[3]:
                return
            f.point(panel_rect[0] + panel_rect[2] / 2, panel_rect[1] + panel_rect[3] * 0.75)
            f.xdo("click", 5)
            time.sleep(.12)
        raise AssertionError(f"Élément hors du panneau (EN) : {key}")
    f.click("admin-token-create")
    f.wait(lambda: state()["token_form"], "Token form missing (EN)")
    assert state()["token_summary"] == "The token will be valid for 1 registration.", state()["token_summary"]
    ensure_visible("admin-token-mode-once")
    for _ in range(3):
        f.click("admin-token-mode-once")
        try:
            f.wait(lambda: state()["token_mode"] == "once", "retry")
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("Single-use mode not selected (EN)")
    f.wait(lambda: state()["token_summary"] == "The token will be valid for a single registration.", "Single-use summary missing (EN)")
    assert state()["token_mode"] == "once"
    f.capture("en-token-form")
    ensure_visible("admin-token-cancel")
    f.click("admin-token-cancel")
    f.wait(lambda: not state()["token_form"], "Token form did not close (EN)")
    for _ in range(3):
        f.click("admin-nav-rooms")
        try:
            f.wait(lambda: state()["section"] == "rooms", "retry")
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("Rooms section missing (EN)")
    f.wait(lambda: "admin-filter-federated" in f.load("preview-layout.json"), "Federated filter missing (EN)")
    f.wait(lambda: f.load("preview-images.json")["requests"] >= 3, "Room logos not requested (EN)")
    time.sleep(1.0)
    chat_before = state()["chat_top"]
    panel_before = state()["admin_scroll"]
    rooms_before = state()["rooms_top"]
    dialog = f.bounds("admin-panel")
    # Au-dessus de la liste (en-tête de la fenêtre) : rien ne doit défiler,
    # ni la liste, ni le panneau, ni le fil derrière.
    f.point(dialog[0] + dialog[2] / 2, dialog[1] + 40)
    for _ in range(4):
        f.xdo("click", 5)
        time.sleep(.05)
    time.sleep(.3)
    assert state()["chat_top"] == chat_before and state()["admin_scroll"] == panel_before and state()["rooms_top"] == rooms_before, ("Wheel leaked behind the rooms dialog (EN)", state())
    f.capture("en-rooms")
    layout = None
    rows = {}
    deletes = []
    for _ in range(80):
        candidate = f.load("preview-layout.json")
        rows = {int(key.rsplit("-", 1)[1]): rect for key, rect in candidate.items() if key.startswith("admin-server-room-")}
        deletes = [(int(key.rsplit("-", 1)[1]), rect) for key, rect in candidate.items() if key.startswith("admin-delete-")]
        if rows and 0 in rows and deletes and "admin-space-0" in candidate:
            layout = candidate
            break
        time.sleep(.05)
    assert layout, ("Room rows or delete buttons missing (EN)", rows, deletes)
    xs = [rect[0] for _, rect in deletes]
    assert max(xs) - min(xs) <= 1, ("Delete buttons are not aligned (EN)", deletes)
    assert all(abs(rect[3] - 64.) <= .5 for rect in rows.values()), ("Row heights differ (EN)", rows)
    # « Manage and explore the Space » tient dans la colonne d'actions.
    manage = layout["admin-space-0"]
    row = rows[0]
    assert row[0] <= manage[0] and manage[0] + manage[2] <= row[0] + row[2] + 1, ("Manage button overflows (EN)", manage, row)
    assert state()["rooms_summary"]["counts"]["federated"] == 2, state()["rooms_summary"]
    f.click("admin-filter-federated")
    f.wait(lambda: state()["filter"] == "federated", "Federated filter failed (EN)")
    f.capture("en-federated")
    f.click("admin-delete-0")
    f.wait(lambda: state()["confirm"] is not None, "Federated confirmation missing (EN)")
    f.capture("en-federated-confirm")
    (destination / "report.json").write_text(json.dumps({
        "english": True,
        "federated_filter": True,
        "delete_buttons_aligned": True,
        "row_heights_equal": True,
        "manage_fits": True,
    }, indent=2) + "\n")
    print("OK administration EN : « Other servers » filter, aligned rows and federated confirmation", flush=True)


if __name__=="__main__":
    assert os.environ.get("SION_GPUI_HEADLESS")=="1","Use run-gpui-headless.py"
    images = ThreadingHTTPServer(("127.0.0.1", 0), Logos)
    threading.Thread(target=images.serve_forever, daemon=True).start()
    os.environ["SION_GPUI_ADMIN_IMAGES"] = f"http://127.0.0.1:{images.server_port}"
    try:
        for case in ("authorized","large"):
            destination=ROOT/"sion-gpui/artifacts/admin-nov9"/case
            destination.mkdir(parents=True,exist_ok=True)
            feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,f"parity-admin-{case}",exercise=exercise)
        destination=ROOT/"sion-gpui/artifacts/admin-nov9/en"
        destination.mkdir(parents=True,exist_ok=True)
        feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,"parity-admin-en",exercise=english)
    finally:
        images.shutdown()
        images.server_close()
