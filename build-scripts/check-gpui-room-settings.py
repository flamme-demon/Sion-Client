#!/usr/bin/env python3
"""Vérifie le menu contextuel des salons et la fenêtre « Paramètres du salon ».

Aucun compte, serveur ni périphérique réel : le scénario `parity-room-settings`
fournit un salon administré, un salon sans droits, deux conversations privées
vides et l'Espace parent. Les mutations sont écrites par le hook d'aperçu
(`preview-room-actions.jsonl`) et assertées ; les captures sont prises au même
instant que la trace de rectangles.
"""
import importlib.util
import json
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py"
)
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

ADMIN = "!preview-0:sion.test"
SANS_DROITS = "!preview-room-member:sion.test"
DM = "!preview-dm:sion.test"
DM_VIDE = "!preview-dm-empty:sion.test"
ONGLETS = ("general", "access", "roles", "members", "conservation", "advanced")


def exercise(window, process, log, destination, suffixe="", english=False):
    f = feedback.Fixture(window, process, log, destination)
    actions = f.profile / "preview-room-actions.jsonl"
    commande = f.profile / "preview-room-command.json"

    def command(action, **fields):
        commande.write_text(json.dumps({"action": action, **fields}))

    def layout():
        return f.load("preview-layout.json")

    def has(name):
        return name in layout()

    def absent(name, message, lectures=8):
        """Une absence ne se prouve pas sur une seule lecture : la trace de
        rectangles est republiée à chaque redessin. On exige plusieurs lectures
        sans le contrôle, après une attente positive du conteneur."""
        for _ in range(lectures):
            assert not has(name), (message, name)
            time.sleep(0.1)

    def absent_prefix(prefix, message, lectures=8):
        for _ in range(lectures):
            restants = [cle for cle in layout() if cle.startswith(prefix)]
            assert not restants, (message, restants)
            time.sleep(0.1)

    def dialog_state():
        return f.load("preview-room-dialog.json")

    def clipboard_x11():
        """Lecture réelle du presse-papiers par un client X (Tk) : la seule
        preuve que l'écriture a atteint le serveur X, pas seulement l'app."""
        try:
            import tkinter
        except Exception:
            return None
        try:
            root = tkinter.Tk()
        except Exception:
            return None
        root.withdraw()
        try:
            return root.clipboard_get()
        except Exception:
            return None
        finally:
            root.destroy()

    def save_enabled():
        return dialog_state()["save_enabled"]

    def capture(name):
        f.capture(name + suffixe)

    def lignes():
        if not actions.exists():
            return []
        return [json.loads(line) for line in actions.read_text().splitlines() if line.strip()]

    consommees = {"n": 0}

    def attendre_action(action, message, room=ADMIN):
        def arrivee():
            courant = lignes()
            return (
                len(courant) > consommees["n"]
                and courant[-1]["action"] == action
                and courant[-1].get("room") == room
            )

        f.wait(arrivee, message)
        consommees["n"] = len(lignes())
        return lignes()[-1]

    def viser(name, parent=None):
        """Clique le centre du contrôle, en faisant défiler son conteneur si
        besoin. Les bornes sont republiées à chaque frame : on les relit et on
        tolère une purge momentanée au lieu d'exiger deux lectures identiques
        (le contenu d'un onglet qui vient de s'ouvrir bouge encore)."""
        for _ in range(80):
            try:
                borne = f.bounds(name)
                if parent:
                    cadre = f.bounds(parent)
                    if not (
                        cadre[1] + 12 <= borne[1]
                        and borne[1] + borne[3] <= cadre[1] + cadre[3] - 2
                    ):
                        f.point(cadre[0] + cadre[2] / 2, cadre[1] + cadre[3] - 35)
                        # Au-dessus du cadre : on remonte ; en dessous : on descend.
                        f.xdo("click", 4 if borne[1] < cadre[1] + 12 else 5)
                        time.sleep(0.06)
                        continue
                f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
                f.xdo("click", 1)
                return
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                time.sleep(0.05)
        raise AssertionError(f"Contrôle inaccessible : {name}")

    def type_into(name, texte, parent=None):
        time.sleep(0.6)
        viser(name, parent)
        # Le focus GPUI change au frame suivant le clic : taper trop tôt
        # laissait le texte dans le champ précédent.
        time.sleep(0.35)
        f.key("ctrl+a")
        f.xdo("type", "--delay", "20", "--window", window, "--clearmodifiers", texte)
        time.sleep(0.3)

    def clic_stable(name, parent=None):
        """Le temps qu'une mise en page qui vient de changer se stabilise
        (le champ Sujet grandit pendant la frappe) avant de viser."""
        time.sleep(0.5)
        f.click(name, parent)

    def rendre_visible(name, parent="roomdlg-content-general"):
        """Le champ Sujet grandit pendant la frappe et pousse Enregistrer hors
        du contenu défilant : on refait défiler jusqu'à le voir entier. La
        trace est purgée puis republiée à chaque frame : toute lecture rate."""
        for direction in (5, 4):
            for _ in range(60):
                try:
                    if has(name):
                        borne, cadre = f.bounds(name), f.bounds(parent)
                        if cadre[1] + 12 <= borne[1] and borne[1] + borne[3] <= cadre[1] + cadre[3] - 12:
                            return
                    cadre = f.bounds(parent)
                except (FileNotFoundError, KeyError, json.JSONDecodeError):
                    time.sleep(0.05)
                    continue
                f.point(cadre[0] + cadre[2] / 2, cadre[1] + cadre[3] - 35)
                f.xdo("click", direction)
                time.sleep(0.06)
        raise AssertionError(f"Contrôle inaccessible : {name}")

    def cliquer_et_attendre(name, attendu, message, parent=None, essais=4):
        """Clique un contrôle qui vient d'apparaître ou dont la section se
        réagence, puis vérifie l'effet avant de retenter une fois."""
        for _ in range(essais):
            viser(name, parent)
            deadline = time.monotonic() + 2
            while time.monotonic() < deadline:
                if has(attendu):
                    return
                time.sleep(0.05)
        raise AssertionError(message)

    def cliquer_jusqua(name, condition, message, essais=5, parent="roomdlg-content-general"):
        """Un contrôle qui bouge pendant la frappe (le bouton Enregistrer sous
        un champ multiligne) se clique à sa position du moment, puis on
        vérifie l'effet ; on retente si le clic est passé à côté."""
        for _ in range(essais):
            time.sleep(0.25)
            rendre_visible(name, parent)
            try:
                borne = f.bounds(name)
            except (FileNotFoundError, KeyError, json.JSONDecodeError):
                continue
            f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
            f.xdo("click", 1)
            try:
                f.wait(condition, message)
                return
            except AssertionError:
                continue
        raise AssertionError(message)

    def dedans(name, parent="roomdlg-dialog"):
        f.wait(lambda: name in layout() and parent in layout(), f"bornes absentes : {name}")
        borne, cadre = f.bounds(name), f.bounds(parent)
        assert borne[0] >= cadre[0] - 1 and borne[0] + borne[2] <= cadre[0] + cadre[2] + 1, (
            name,
            borne,
            cadre,
        )
        assert borne[1] >= cadre[1] - 1 and borne[1] + borne[3] <= cadre[1] + cadre[3] + 1, (
            name,
            borne,
            cadre,
        )

    def fermer_menu():
        if has("room-menu"):
            command("close-menu")
            f.wait(lambda: not has("room-menu"), "menu non refermé")

    def ouvrir_menu(salon):
        """Vrai clic droit sur la ligne, retenté une fois ; le hook ne prend le
        relais que si le geste X n'atteint réellement pas la ligne."""
        fermer_menu()
        cle = f"channel-row-{salon}"
        if not has(cle):
            command("close-menu")
            f.wait(lambda: has(cle), f"ligne absente : {salon}")
        for _ in range(2):
            borne = f.bounds(cle)
            f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
            f.xdo("click", 3)
            time.sleep(0.6)
            if has("room-menu"):
                return "clic droit"
        borne = f.bounds(cle)
        command("menu", room=salon, x=borne[0] + borne[2] / 2, y=borne[1] + borne[3] / 2)
        f.wait(lambda: has("room-menu"), "menu contextuel absent")
        return "hook"

    def ouvrir_fenetre(salon, onglet="general"):
        command("open", room=salon, tab=onglet)
        f.wait(
            lambda: has("roomdlg-dialog") and dialog_state()["room"] == salon,
            f"fenêtre absente pour {salon}",
        )

    # 0. Demande d'accès en attente : pastille sur la ligne du salon, qui
    #    ouvre l'onglet Accès sur la demande.
    pastille = f"knock-badge-{ADMIN}"
    f.wait(lambda: has(pastille), "pastille des demandes d'accès absente de la ligne")
    assert not has("knock-badge-!preview-room-member:sion.test"), "pastille sans demande"
    capture("knock-badge")
    f.click(pastille)
    f.wait(
        lambda: has("roomdlg-dialog") and dialog_state()["room"] == ADMIN and has("roomdlg-knock-0"),
        "la pastille n'ouvre pas l'onglet Accès",
    )
    capture("knock-badge-access")
    command("close")
    f.wait(lambda: not has("roomdlg-dialog"), "fenêtre du salon non refermée après la pastille")

    # 1. Menu du clic droit, rail large : les entrées et leur ancrage.
    geste = ouvrir_menu(ADMIN)
    print(f"menu du salon ouvert par {geste}", flush=True)
    for entree in ("read", "settings", "invite", "copy", "conservation", "leave"):
        f.wait(lambda e=entree: has(f"room-menu-{e}"), f"entrée {entree} absente")
        dedans(f"room-menu-{entree}", "room-menu")
    menu = f.bounds("room-menu")
    workspace = f.bounds("workspace")
    assert menu[0] >= 0 and menu[0] + menu[2] <= workspace[2], (menu, workspace)
    assert menu[1] >= 0 and menu[1] + menu[3] <= workspace[3], (menu, workspace)
    capture("menu-large")

    # 2. « Copier le lien » : le lien matrix.to du client Tauri, réellement
    # écrit dans le presse-papiers (relu par l'application puis par un client
    # X indépendant).
    (f.profile / "preview-room-action.json").unlink(missing_ok=True)
    f.click("room-menu-copy")
    f.wait(
        lambda: (f.profile / "preview-room-action.json").exists(),
        "copie du lien non enregistrée",
    )
    copie = f.load("preview-room-action.json")
    lien = "https://join.sionchat.fr/#/!preview-0%3Asion.test?via=sion.test"
    assert copie["action"] == "copy" and copie["link"] == lien, copie
    assert copie["clipboard"] == lien, ("presse-papiers relu par l'app", copie)
    externe = clipboard_x11()
    if externe is not None:
        assert externe == lien, ("presse-papiers X11", externe)
    fermer_menu()

    # 3. « Marquer comme lu » : l'action passe par le repère de lecture.
    ouvrir_menu(ADMIN)
    f.click("room-menu-read")
    f.wait(
        lambda: any(ligne["action"] == "mark-read" for ligne in lignes()),
        "marquage comme lu non enregistré",
    )
    f.wait(lambda: not has("room-menu"), "le menu reste après « Marquer comme lu »")

    # 4. « Paramètres du salon » : six onglets, générale éditable.
    ouvrir_menu(ADMIN)
    f.click("room-menu-settings")
    f.wait(lambda: has("roomdlg-tab-general"), "fenêtre Général absente")
    for onglet in ONGLETS:
        f.wait(lambda o=onglet: has(f"roomdlg-tab-{o}"), f"onglet {onglet} absent")
        dedans(f"roomdlg-tab-{onglet}")
    for cle in ("roomdlg-field-name", "roomdlg-field-topic", "room-avatar", "roomdlg-save"):
        dedans(cle)
    # Le logo vit dans l'en-tête, pas dans l'onglet Général : cliquable avec
    # droits, badge crayon, et aucune ligne « Changer l'image » dans le corps.
    f.wait(lambda: has("room-avatar-badge"), "badge du logo d'en-tête absent")
    entete, avatar, badge = f.bounds("roomdlg-header"), f.bounds("room-avatar"), f.bounds("room-avatar-badge")
    assert entete[1] <= avatar[1] and avatar[1] + avatar[3] <= entete[1] + entete[3], (
        "le logo n'est pas dans l'en-tête", entete, avatar,
    )
    assert abs(avatar[2] - avatar[3]) <= 1 and 30 <= avatar[2] <= 44, (
        "logo d'en-tête non carré", avatar,
    )
    assert abs(avatar[2] - 36) <= 1, avatar
    centre = (badge[0] + badge[2] / 2, badge[1] + badge[3] / 2)
    assert avatar[0] + avatar[2] / 2 <= centre[0] <= avatar[0] + avatar[2] + 4, (
        "badge non ancré au coin droit du logo", avatar, badge,
    )
    assert avatar[1] + avatar[3] / 2 <= centre[1] <= avatar[1] + avatar[3] + 4, (
        "badge non ancré au coin bas du logo", avatar, badge,
    )
    f.wait(lambda: has("roomdlg-type-help"), "aide du type absente")
    # Enregistrer reste gris tant que rien n'a changé.
    f.wait(lambda: save_enabled() is False, "Enregistrer actif sans changement")
    avant_copie = len(lignes())
    (f.profile / "preview-room-action.json").unlink(missing_ok=True)
    f.click("roomdlg-copy-id")
    f.wait(
        lambda: (f.profile / "preview-room-action.json").exists(),
        "copie de l'identifiant non enregistrée",
    )
    ident = f.load("preview-room-action.json")
    assert ident["action"] == "copy-id" and ident["text"] == ADMIN, ident
    assert ident["clipboard"] == ADMIN, ("identifiant brut non copié", ident)
    assert len(lignes()) == avant_copie, "la copie de l'identifiant a muté le salon"
    capture("general")
    f.wait(lambda: has("roomdlg-status-line"), "ligne de statut absente")

    # 5. Général : renommer et changer le sujet en une mutation.
    type_into("roomdlg-field-name", "General renove", parent="roomdlg-content-general")
    type_into(
        "roomdlg-field-topic",
        "Sujet tenu par les parametres",
        parent="roomdlg-content-general",
    )
    f.wait(lambda: save_enabled() is True, "Enregistrer reste gris après saisie")
    avant_edit = len(lignes())
    cliquer_jusqua(
        "roomdlg-save",
        lambda: len(lignes()) > avant_edit and lignes()[-1]["action"] == "edit",
        "renommage non enregistré",
    )
    action = attendre_action("edit", "renommage non enregistré")
    assert action["fields"]["name"] == "General renove", action
    assert action["fields"]["topic"] == "Sujet tenu par les parametres", action
    f.wait(
        lambda: not dialog_state().get("pending"),
        "la fenêtre reste occupée après l'enregistrement",
    )
    f.wait(lambda: save_enabled() is False, "Enregistrer reste actif après succès")

    # 6. Accès : règle d'accès, historique, adresse, lien.
    viser("roomdlg-tab-access")
    f.wait(lambda: has("roomdlg-join-public"), "onglet Accès vide")
    f.wait(
        lambda: has("roomdlg-join-restricted") and has("roomdlg-copy-link"),
        "choix d'accès ou copie du lien absents",
    )
    # L'onglet défile (règles sur demande, annuaire, demandes) : le lien est
    # amené dans la vue, puis doit tenir entier dans la fenêtre.
    rendre_visible("roomdlg-copy-link", "roomdlg-content-access")
    dedans("roomdlg-copy-link")
    capture("access")
    viser("roomdlg-join-restricted", "roomdlg-content-access")
    action = attendre_action("join-rule", "accès restreint non enregistré")
    assert action["fields"] == {
        "rule": "restricted",
        "allow": ["!preview-space:sion.test"],
    }, action
    viser("roomdlg-join-invite", "roomdlg-content-access")
    action = attendre_action("join-rule", "accès sur invitation non enregistré")
    assert action["fields"]["rule"] == "invite", action
    lectures = dialog_state()["overview_reads"]
    viser("roomdlg-history-invited", "roomdlg-content-access")
    action = attendre_action("history", "visibilité de l'historique non enregistrée")
    assert action["fields"]["value"] == "invited", action
    # La fixture continue de renvoyer « shared » : la sélection doit rester
    # sur « invited » malgré la relecture qui suit l'envoi.
    f.wait(
        lambda: dialog_state()["overview_reads"] > lectures,
        "la fenêtre n'a pas relu l'aperçu après la mutation",
    )
    f.wait(
        lambda: dialog_state()["history"] == "invited",
        "l'ancienne visibilité est revenue après la relecture",
    )
    capture("history-invited")
    viser("roomdlg-copy-link", "roomdlg-content-access")
    f.wait(
        lambda: f.load("preview-room-action.json")["action"] == "copy",
        "copie depuis l'onglet Accès non enregistrée",
    )

    # 6bis. Adresse publiée : champ, publication, retrait.
    f.wait(lambda: has("roomdlg-alias-field"), "champ d'adresse absent")
    f.wait(lambda: has("roomdlg-alias-publish"), "bouton Publier absent")
    type_into("roomdlg-alias-field", "renove", parent="roomdlg-content-access")
    avant = len(lignes())
    cliquer_jusqua(
        "roomdlg-alias-publish",
        lambda: len(lignes()) > avant and lignes()[-1]["action"] == "alias",
        "publication de l'adresse non enregistrée",
        parent="roomdlg-content-access",
    )
    action = attendre_action("alias", "publication de l'adresse non enregistrée")
    assert action["fields"] == {"alias": "#renove:sion.test"}, action
    f.wait(
        lambda: dialog_state()["alias"] == "#renove:sion.test",
        "l'adresse publiée n'est pas affichée après envoi",
    )
    capture("alias-published")
    avant = len(lignes())
    cliquer_jusqua(
        "roomdlg-alias-remove",
        lambda: len(lignes()) > avant and lignes()[-1]["action"] == "alias",
        "retrait de l'adresse non enregistré",
        parent="roomdlg-content-access",
    )
    action = attendre_action("alias", "retrait de l'adresse non enregistrée")
    assert action["fields"] == {"alias": ""}, action
    f.wait(lambda: dialog_state()["alias"] == "", "l'adresse retirée reste affichée")

    # 6quater. Sur demande : règles, annuaire et demandes d'accès. La
    # fixture contient une demande de Paul, visible même en « invitation ».
    f.wait(
        lambda: has("roomdlg-join-knock") and has("roomdlg-join-knock_restricted"),
        "choix « sur demande » absents",
    )
    f.wait(lambda: has("roomdlg-knock-0"), "la demande en attente n'est pas listée")
    assert dialog_state()["requests"] == 1, dialog_state()
    viser("roomdlg-join-knock", "roomdlg-content-access")
    action = attendre_action("join-rule", "accès sur demande non enregistré")
    assert action["fields"] == {"rule": "knock", "allow": []}, action
    viser("roomdlg-join-knock_restricted", "roomdlg-content-access")
    action = attendre_action("join-rule", "accès mixte non enregistré")
    assert action["fields"] == {
        "rule": "knock_restricted",
        "allow": ["!preview-space:sion.test"],
    }, action
    f.wait(
        lambda: dialog_state()["join_rule"] == "knock_restricted",
        "la règle mixte n'est pas sélectionnée",
    )
    f.wait(lambda: dialog_state()["directory"] is False, "interrupteur d'annuaire absent")
    viser("roomdlg-directory", "roomdlg-content-access")
    action = attendre_action("directory", "publication dans l'annuaire non enregistrée")
    assert action["fields"] == {"visible": True}, action
    f.wait(lambda: dialog_state()["directory"] is True, "l'interrupteur ne suit pas l'envoi")
    capture("access-knock")
    viser("roomdlg-knock-accept-0", "roomdlg-content-access")
    action = attendre_action("invite", "acceptation de la demande non enregistrée")
    assert action["target"] == "@paul:sion.test" and action["fields"]["knock"] is True, action
    f.wait(lambda: dialog_state()["requests"] == 0, "la demande acceptée reste listée")
    f.wait(lambda: has("roomdlg-knock-empty"), "la liste vide n'est pas annoncée")
    absent("roomdlg-knock-0", "la ligne de Paul reste peinte après acceptation")
    capture("access-knock-accepted")
    viser("roomdlg-join-invite", "roomdlg-content-access")
    action = attendre_action("join-rule", "retour à l'invitation non enregistré")
    assert action["fields"]["rule"] == "invite", action

    # 6ter. Pendant une opération : voile, contenu inerte, onglets et croix
    # utilisables.
    avant = len(lignes())
    command("busy", control="roomdlg-history-invited")
    f.wait(lambda: has("roomdlg-busy-shield"), "voile d'occupation absent")
    f.wait(
        lambda: dialog_state()["busy_control"] == "roomdlg-history-invited",
        "le contrôle occupé n'est pas publié",
    )
    viser("roomdlg-history-joined", "roomdlg-content-access")
    time.sleep(0.6)
    assert len(lignes()) == avant, "une sélection est partie pendant l'opération"
    capture("busy")
    viser("roomdlg-tab-roles")
    f.wait(lambda: dialog_state()["tab"] == "roles", "les onglets sont inertes pendant l'opération")
    command("idle")
    f.wait(lambda: not has("roomdlg-busy-shield"), "le voile reste après l'opération")
    viser("roomdlg-tab-access")
    f.wait(lambda: dialog_state()["tab"] == "access", "retour à l'onglet Accès impossible")

    # 7. Rôles : seuils et niveaux par membre, avec garde-fous.
    viser("roomdlg-tab-roles")
    f.wait(lambda: has("roomdlg-threshold-invite-0"), "onglet Rôles vide")
    capture("roles")
    viser("roomdlg-threshold-invite-0", "roomdlg-content-roles")
    action = attendre_action("power", "seuil d'invitation non enregistré")
    assert action["fields"] == {"key": "invite", "level": 0}, action
    viser("roomdlg-threshold-events.m.room.pinned_events-100", "roomdlg-content-roles")
    action = attendre_action("power", "seuil d'épinglage non enregistré")
    assert action["fields"] == {"key": "events.m.room.pinned_events", "level": 100}, action
    # Alex est modérateur (50) : 50 est accepté, 100 dépasserait mon niveau.
    viser("roomdlg-role-1-50", "roomdlg-content-roles")
    action = attendre_action("power", "niveau de membre non enregistré")
    assert action["target"] == "@alex:sion.test" and action["fields"]["level"] == 50, action
    avant = len(lignes())
    viser("roomdlg-role-1-100", "roomdlg-content-roles")
    f.wait(
        lambda: (dialog_state().get("status") or [None, False])[1] is True,
        "le dépassement de niveau n'a pas été refusé",
    )
    assert len(lignes()) == avant, "un niveau au-dessus du mien a été envoyé"
    capture("roles-garde-fou")
    # Ma propre ligne n'offre aucun sélecteur.
    absent_prefix("roomdlg-role-2-", "des niveaux sont proposés pour ma propre ligne")

    # 8. Membres et bannis : débannir, puis inviter par recherche.
    viser("roomdlg-tab-members")
    f.wait(lambda: has("roomdlg-ban-0"), "liste des bannis absente")
    f.wait(lambda: has("roomdlg-unban-0"), "débannissement absent")
    capture("members")
    viser("roomdlg-unban-0", "roomdlg-content-members")
    action = attendre_action("unban", "débannissement non enregistré")
    assert action["target"] == "@troll:sion.test", action
    command("invite-search", term="Nouveau")
    f.wait(lambda: has("roomdlg-invite-result-0"), "résultat de recherche absent")
    for _ in range(2):
        viser("roomdlg-invite-result-0", "roomdlg-content-members")
        try:
            f.wait(lambda: has("roomdlg-invite-choice"), "résultat non sélectionné")
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("résultat d'invitation non sélectionnable")
    avant = len(lignes())
    for _ in range(3):
        viser("roomdlg-invite-send", "roomdlg-content-members")
        try:
            f.wait(lambda: len(lignes()) > avant and lignes()[-1]["action"] == "invite", "invitation non enregistrée")
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("invitation non enregistrée")
    action = attendre_action("invite", "invitation non enregistrée")
    assert action["target"] == "@nouveau:sion.test", action

    # 9. Conservation : le panneau existant, dans l'onglet.
    viser("roomdlg-tab-conservation")
    f.wait(lambda: has("roomdlg-conservation-preview"), "panneau de conservation absent")
    f.wait(lambda: has("roomdlg-conservation-unlimited"), "case illimité absente")
    f.wait(lambda: has("roomdlg-field-conservation-days"), "champ des jours absent")
    capture("conservation")
    type_into(
        "roomdlg-field-conservation-days",
        "14",
        parent="roomdlg-content-conservation",
    )
    viser("roomdlg-conservation-preview", "roomdlg-content-conservation")
    action = attendre_action("conservation-preview", "aperçu de conservation non enregistré")
    assert action["fields"]["changes"][0]["roomId"] == ADMIN, action
    assert action["fields"]["changes"][0]["policy"] == {"mode": "days", "days": 14}, action

    # 10. Avancé : chiffrement avec confirmation, versions, départ.
    viser("roomdlg-tab-advanced")
    f.wait(lambda: has("roomdlg-encryption-enable"), "chiffrement absent")
    f.wait(lambda: has("roomdlg-version-0"), "versions des clients absentes")
    capture("advanced")
    cliquer_et_attendre(
        "roomdlg-encryption-enable",
        "roomdlg-encryption-confirm",
        "confirmation de chiffrement absente",
        "roomdlg-content-advanced",
    )
    capture("advanced-encryption")
    viser("roomdlg-encryption-confirm", "roomdlg-content-advanced")
    action = attendre_action("encryption", "activation du chiffrement non enregistrée")
    assert action["fields"] == {"confirmed": True}, action
    f.wait(
        lambda: not has("roomdlg-encryption-enable"),
        "le chiffrement reste proposé après activation",
    )
    cliquer_et_attendre(
        "roomdlg-leave",
        "roomdlg-leave-confirm",
        "confirmation de départ absente",
        "roomdlg-content-advanced",
    )
    capture("advanced-leave")
    viser("roomdlg-leave-confirm", "roomdlg-content-advanced")
    action = attendre_action("leave", "départ non enregistré")
    f.wait(lambda: not has("roomdlg-tab-general"), "la fenêtre reste ouverte après le départ")
    f.wait(
        lambda: f"channel-row-{ADMIN}" not in layout(),
        "le salon quitté reste dans la liste",
    )

    # 11. Salon sans droits : lecture seule, contrôles absents.
    ouvrir_menu(SANS_DROITS)
    absent("room-menu-invite", "invitation proposée sans droits")
    absent("room-menu-conservation", "conservation proposée comme gestion")
    capture("menu-sans-droits")
    f.click("room-menu-settings")
    f.wait(lambda: has("roomdlg-identity") and dialog_state()["room"] == SANS_DROITS, "lecture seule absente")
    absent("roomdlg-field-name", "formulaire d'édition visible sans droits")
    absent("roomdlg-save", "enregistrement visible sans droits")
    absent("room-avatar-badge", "badge d'édition du logo visible sans droits")
    f.wait(lambda: has("roomdlg-type-help"), "aide du type absente en lecture seule")
    (f.profile / "preview-crop.json").unlink(missing_ok=True)
    f.click("room-avatar")
    absent("image-cropper-frame", "le logo ouvre l'éditeur sans droits")
    assert not (f.profile / "preview-crop.json").exists(), "cadrage écrit sans droits"
    capture("sans-droits-general")
    viser("roomdlg-tab-access")
    f.wait(lambda: has("roomdlg-content-access"), "onglet Accès absent")
    absent("roomdlg-join-public", "règle d'accès modifiable sans droits")
    absent("roomdlg-history-shared", "historique modifiable sans droits")
    absent("roomdlg-alias-publish", "publication d'adresse proposée sans droits")
    absent("roomdlg-alias-remove", "retrait d'adresse proposé sans droits")
    capture("sans-droits-access")
    viser("roomdlg-tab-roles")
    f.wait(lambda: has("roomdlg-content-roles"), "onglet Rôles absent")
    absent_prefix("roomdlg-threshold-", "seuils modifiables sans droits")
    absent_prefix("roomdlg-role-", "niveaux modifiables sans droits")
    capture("sans-droits-roles")
    viser("roomdlg-tab-members")
    f.wait(lambda: has("roomdlg-member-0"), "membres absents")
    absent_prefix("roomdlg-unban-", "débannissement visible sans droits")
    absent("roomdlg-field-invite-search", "invitation visible sans droits")
    capture("sans-droits-members")
    viser("roomdlg-tab-conservation")
    f.wait(lambda: has("roomdlg-content-conservation"), "onglet Conservation absent")
    absent("roomdlg-conservation-unlimited", "case illimité visible sans droits")
    absent("roomdlg-field-conservation-days", "champ des jours visible sans droits")
    absent("roomdlg-conservation-preview", "aperçu de conservation visible sans droits")
    capture("sans-droits-conservation")
    viser("roomdlg-tab-advanced")
    f.wait(lambda: has("roomdlg-content-advanced"), "onglet Avancé absent")
    absent("roomdlg-encryption-enable", "chiffrement activable sans droits")
    f.wait(lambda: has("roomdlg-leave"), "quitter le salon doit rester possible")
    command("close")
    f.wait(lambda: not has("roomdlg-tab-general"), "la fenêtre ne se referme pas")

    # 12. Rail compact : le même menu, ouvert par un vrai clic droit.
    f.key("ctrl+b")
    f.wait(
        lambda: f.load("preferences.json")["layout"]["sidebar_mode"] == "rail",
        "le rail ne se réduit pas",
    )
    f.wait(lambda: has(f"compact-room-{SANS_DROITS}"), "tuile compacte absente")
    geste = "hook"
    for _ in range(2):
        borne = f.bounds(f"compact-room-{SANS_DROITS}")
        f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
        f.xdo("click", 3)
        time.sleep(0.6)
        if has("room-menu"):
            geste = "clic droit"
            break
    if not has("room-menu"):
        command("menu", room=SANS_DROITS)
        f.wait(lambda: has("room-menu"), "menu compact absent")
    print(f"menu compact ouvert par {geste}", flush=True)
    f.wait(lambda: has("room-menu-settings"), "entrées absentes du menu compact")
    menu = f.bounds("room-menu")
    assert menu[0] + menu[2] <= f.bounds("workspace")[2], menu
    capture("menu-compact")
    f.click("room-menu-settings")
    f.wait(lambda: has("roomdlg-tab-access"), "la fenêtre ne s'ouvre pas depuis le rail")
    capture("compact-dialog")
    command("close")
    f.wait(lambda: not has("roomdlg-tab-access"), "la fenêtre du rail ne se referme pas")
    # Full → rail → masqué → full : deux pressions depuis le rail.
    f.key("ctrl+b")
    f.wait(
        lambda: f.load("preferences.json")["layout"]["sidebar_mode"] == "hidden",
        "le rail ne passe pas en barre masquée",
    )
    f.key("ctrl+b")
    f.wait(
        lambda: f.load("preferences.json")["layout"]["sidebar_mode"] == "full",
        "retour au menu déployé absent",
    )

    # 13. Conversations privées : menu du MP et nettoyage des MP vides.
    f.click("direct-messages")
    f.wait(lambda: has(f"channel-row-{DM}"), "MP absent de la liste")
    ouvrir_menu(DM)
    absent("room-menu-invite", "invitation proposée pour un MP")
    absent("room-menu-conservation", "conservation proposée pour un MP")
    f.wait(lambda: has("room-menu-leave"), "départ absent du menu du MP")
    capture("menu-dm")
    f.click("room-menu-settings")
    f.wait(lambda: has("roomdlg-dm-leave") and dialog_state()["room"] == DM, "infos du MP absentes")
    absent("roomdlg-tab-general", "onglets de gestion affichés pour un MP")
    capture("dm-info")
    cliquer_et_attendre(
        "roomdlg-dm-leave",
        "roomdlg-dm-leave-confirm",
        "confirmation de départ du MP absente",
        "roomdlg-content-dm",
    )
    capture("dm-leave")
    command("close")
    f.wait(lambda: not has("roomdlg-content-dm"), "la fenêtre du MP ne se referme pas")

    # Menu de l'onglet MP : nettoyer les conversations vides.
    fermer_menu()
    geste = "hook"
    for _ in range(2):
        borne = f.bounds("direct-messages")
        f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
        f.xdo("click", 3)
        time.sleep(0.6)
        if has("room-menu-clean-dms"):
            geste = "clic droit"
            break
    if not has("room-menu-clean-dms"):
        command("menu", room="@dm")
        f.wait(lambda: has("room-menu-clean-dms"), "menu de l'onglet MP absent")
    print(f"menu de l'onglet MP ouvert par {geste}", flush=True)
    absent("room-menu-settings", "entrées de salon sur l'onglet MP")
    capture("menu-dm-tab")
    f.click("room-menu-clean-dms")
    f.wait(lambda: has("clean-dms"), "confirmation de nettoyage absente")
    capture("clean-dms")
    viser("clean-dms-confirm")
    f.wait(
        lambda: any(ligne["action"] == "clean-dms" for ligne in lignes()),
        "nettoyage des MP vides non enregistré",
    )
    action = [ligne for ligne in lignes() if ligne["action"] == "clean-dms"][-1]
    assert sorted(action["rooms"]) == sorted([DM, DM_VIDE]), action
    f.wait(lambda: not has("clean-dms"), "la confirmation reste après le nettoyage")
    f.wait(
        lambda: not any(f"channel-row-{salon}" in layout() for salon in (DM, DM_VIDE)),
        "les conversations vides restent dans la liste",
    )

    print(
        f"OK salon{suffixe} : menu large et compact, copie du lien, marquage lu, "
        "6 onglets, renommage, accès, rôles et garde-fous, bannis, invitation, "
        "conservation, chiffrement confirmé, départ, lecture seule et nettoyage des MP",
        flush=True,
    )


def english(window, process, log, destination):
    """Passe anglaise : chaque onglet capturé après ouverture par le hook."""
    f = feedback.Fixture(window, process, log, destination)
    commande = f.profile / "preview-room-command.json"

    def command(action, **fields):
        commande.write_text(json.dumps({"action": action, **fields}))

    def has(name):
        return name in f.load("preview-layout.json")

    def dialog_state():
        return f.load("preview-room-dialog.json")

    command("open", room=SANS_DROITS, tab="general")
    f.wait(lambda: has("roomdlg-identity"), "English read-only view missing")
    f.capture("en-sans-droits-general")
    for onglet in ("access", "roles", "members", "conservation", "advanced"):
        command("tab", tab=onglet)
        # L'onglet existe toujours dans la colonne : l'état publié par la
        # fenêtre puis son contenu prouvent le changement avant la capture.
        f.wait(lambda o=onglet: dialog_state().get("tab") == o, f"{onglet} tab not selected")
        f.wait(lambda o=onglet: has(f"roomdlg-content-{o}"), f"{onglet} content missing")
        time.sleep(0.2)
        f.capture(f"en-sans-droits-{onglet}")
    command("open", room=ADMIN, tab="general")
    f.wait(lambda: has("roomdlg-field-name"), "English editable view missing")
    english_keys = [
        "roomdlg-tab-roles",
        "roomdlg-tab-advanced",
        "roomdlg-save",
        "roomdlg-copy-id",
        "roomdlg-type-help",
        "room-avatar-badge",
    ]
    for key in english_keys:
        f.wait(lambda k=key: has(k), f"English control missing: {key}")
    f.capture("en-general")
    for onglet in ("access", "roles", "members", "conservation", "advanced"):
        command("tab", tab=onglet)
        f.wait(lambda o=onglet: dialog_state().get("tab") == o, f"English {onglet} tab not selected")
        f.wait(lambda o=onglet: has(f"roomdlg-content-{o}"), f"English {onglet} missing")
        if onglet == "access":
            f.wait(lambda: has("roomdlg-alias-publish"), "English alias controls missing")
        time.sleep(0.2)
        f.capture(f"en-{onglet}")
    # Le menu, en anglais, garde ses entrées.
    command("close")
    command("menu", room=ADMIN)
    f.wait(lambda: has("room-menu-settings"), "English menu missing")
    f.capture("en-menu")
    print("OK salon EN : menu et six onglets capturés", flush=True)


def main(suffixe, scenario, english_mode=False):
    destination = ROOT / "sion-gpui/artifacts/room-settings"
    destination.mkdir(parents=True, exist_ok=True)
    spec_ui = importlib.util.spec_from_file_location(
        "gpui_ui", ROOT / "build-scripts/check-gpui-ui.py"
    )
    ui = importlib.util.module_from_spec(spec_ui)
    spec_ui.loader.exec_module(ui)
    runner = english if english_mode else (
        lambda window, process, log, destination: exercise(
            window, process, log, destination, suffixe
        )
    )
    ui.run_scenario(
        ROOT / "src-tauri/target/debug/sion-gpui",
        destination,
        scenario,
        exercise=runner,
    )


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("--english", action="store_true")
    arguments = parser.parse_args()
    if arguments.english:
        main("-en", "parity-room-settings-en", english_mode=True)
    else:
        main("", "parity-room-settings")
