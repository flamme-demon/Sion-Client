#!/usr/bin/env python3
"""Vérifie la fenêtre « Gérer l'Espace » du client GPUI, sur Xvfb/Lavapipe.

Aucun compte, serveur ni périphérique réel : le scénario `parity-spaces` fournit
un espace administré, un espace sans droits et une invitation. Les mutations
sont écrites par le hook d'aperçu (`preview-space-actions.jsonl`) et assertées.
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

LIBELLES = ("general", "rooms", "library", "members", "conservation", "access")
ADMIN = "!preview-space:sion.test"
SANS_DROITS = "!preview-space-member:sion.test"
INVITATION = "!preview-space-invite:sion.test"


def exercise(window, process, log, destination, suffixe=""):
    f = feedback.Fixture(window, process, log, destination)
    actions = f.profile / "preview-space-actions.jsonl"
    commande = f.profile / "preview-spaces-command.json"

    def command(action, **fields):
        commande.write_text(json.dumps({"action": action, **fields}))

    def layout():
        return f.load("preview-layout.json")

    def has(name):
        return name in layout()

    def capture(name):
        f.capture(name + suffixe)

    def dernier():
        lignes = [ligne for ligne in actions.read_text().splitlines() if ligne.strip()]
        assert lignes, "aucune mutation d'espace enregistrée"
        return json.loads(lignes[-1])

    consommees = {"lignes": 0}

    def attendre_action(action, message):
        """Attend une NOUVELLE action : une mutation identique plus ancienne ne
        doit pas faire passer le contrôle."""

        def arrivee():
            if not actions.exists():
                return False
            lignes = [ligne for ligne in actions.read_text().splitlines() if ligne.strip()]
            return (
                len(lignes) > consommees["lignes"]
                and json.loads(lignes[-1])["action"] == action
            )

        f.wait(arrivee, message)
        consommees["lignes"] = len(
            [ligne for ligne in actions.read_text().splitlines() if ligne.strip()]
        )
        return dernier()

    def type_into(name, texte, parent=None):
        f.click(name, parent)
        f.key("ctrl+a")
        f.xdo("type", "--window", window, "--clearmodifiers", texte)
        time.sleep(0.15)

    def attendre_repos():
        """Une mutation est ignorée tant qu'une requête d'onglet est en vol."""
        f.wait(
            lambda: (f.status().get("space") or {}).get("pending") == 0,
            "fenêtre d'espace encore occupée",
        )

    def cliquer_action(name, parent=None):
        attendre_repos()
        f.click(name, parent)

    def dedans(name, parent="space-dialog"):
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
        if has("space-menu-space-manage"):
            command("close-menu")
            f.wait(lambda: not has("space-menu-space-manage"), "menu non refermé")

    def ouvrir_menu(espace):
        """Clic droit réel ; le hook prend le relais si X ne le délivre pas."""
        # La trace de rectangles est réécrite pendant la frame : attendre que
        # l'icône de l'espace soit publiée avant de lire ses bornes.
        f.wait(lambda: f"space-{espace}" in layout(), f"icône de l'espace {espace} absente")
        borne = f.bounds(f"space-{espace}")
        f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
        f.xdo("click", 3)
        time.sleep(0.6)
        # Première entrée commune aux Espaces rejoints et aux invitations.
        if has("space-menu-space-share-invite"):
            return "clic droit"
        command("menu", space=espace)
        f.wait(lambda: has("space-menu-space-share-invite"), "menu contextuel absent")
        return "hook"

    # 0 bis. « Choisir des salons » : recommandations MSC2946 lues dans le
    #    children_state du parent, espaces puis recommandés puis nom. Fait avant
    #    le départ de l'espace (étape 9), qui retire l'espace actif du rail.
    if has("space-dialog"):
        command("close")
        f.wait(lambda: not has("space-dialog"), "fenêtre d'espace non refermée")
    # 0. Demande d'accès en attente : pastille sur l'espace dans le rail, qui
    #    ouvre directement l'onglet Accès sur la demande.
    pastille = f"space-knock-badge-{ADMIN}"
    f.wait(lambda: has(pastille), "pastille des demandes d'accès absente du rail")
    assert not has(f"space-knock-badge-{SANS_DROITS}"), "pastille sans demande"
    capture("knock-badge")
    f.click(pastille)
    f.wait(lambda: has("space-knock-0") and has("space-join-knock"), "la pastille n'ouvre pas l'onglet Accès")
    capture("knock-badge-access")
    command("close")
    f.wait(lambda: not has("space-dialog"), "fenêtre d'espace non refermée après la pastille")
    f.wait(lambda: has("compact-browse"), "bouton de parcours absent du rail")
    f.click("compact-browse")
    f.wait(lambda: has("choose-dialog"), "fenêtre « Choisir des salons » absente")
    ORDRE = [
        "!preview-sub:sion.test",
        "!preview-1:sion.test",
        "!preview-nouveau:sion.test",
        "!preview-archive:sion.test",
        "!preview-2:sion.test",
    ]
    for salon in ORDRE:
        f.wait(lambda salon=salon: f"choose-room-{salon}" in layout(), f"salon {salon} absent")
    ys = [f.bounds(f"choose-room-{salon}")[1] for salon in ORDRE]
    assert ys == sorted(ys) and len(set(ys)) == len(ys), (
        "ordre des salons recommandés",
        ORDRE,
        ys,
    )
    dedans("choose-room-!preview-nouveau:sion.test", "choose-dialog")
    # Enfants sans lien (orphelin) ou sans serveur via : jamais proposés.
    for absent in ("!preview-novia:sion.test", "!preview-orphan:sion.test"):
        for _ in range(5):
            assert f"choose-room-{absent}" not in layout(), absent
            time.sleep(0.05)
    # Badges : « Recommandé » seulement sur un salon non rejoint recommandé,
    # « Déjà rejoint » sinon — jamais l'inverse.
    f.wait(
        lambda: has("choose-suggested-!preview-nouveau:sion.test"),
        "badge « Recommandé » absent sur le salon recommandé",
    )
    f.wait(
        lambda: has("choose-joined-!preview-1:sion.test")
        and has("choose-joined-!preview-2:sion.test"),
        "badge « Déjà rejoint » absent sur un salon rejoint",
    )
    for interdit in (
        "choose-suggested-!preview-1:sion.test",
        "choose-suggested-!preview-archive:sion.test",
        "choose-joined-!preview-nouveau:sion.test",
    ):
        for _ in range(5):
            assert interdit not in layout(), interdit
            time.sleep(0.05)
    capture("browse")

    # Salon sur demande : pas de case, un bouton qui envoie la demande avec le
    # `via` du lien ; un salon privé n'est qu'une mention.
    assert not has("choose-joined-!preview-demande:sion.test"), "salon sur demande marqué rejoint"
    f.wait(lambda: has("choose-invite-only-!preview-prive:sion.test"), "mention « Sur invitation » absente")
    demande = f.profile / "preview-choose-knock.json"
    demande.unlink(missing_ok=True)
    f.click("choose-knock-!preview-demande:sion.test")
    f.wait(lambda: demande.exists(), "demande d'accès non envoyée")
    payload = json.loads(demande.read_text())
    assert payload == {"room": "!preview-demande:sion.test", "via": ["sion.test"]}, payload
    f.wait(
        lambda: "!preview-demande:sion.test" in f.load("preferences.json").get("knocked", []),
        "demande non mémorisée",
    )

    # « Rejoindre la sélection » porte le `via` du lien `m.space.child` :
    # même adhésion que `rejoindreAvecVia(r.room_id, r.via)` de Tauri.
    f.click("choose-room-!preview-nouveau:sion.test")
    time.sleep(0.15)
    f.click("choose-join")
    adhesion = f.profile / "preview-choose-join.json"
    f.wait(lambda: adhesion.exists(), "adhésion de la sélection non enregistrée")
    payload = json.loads(adhesion.read_text())
    assert payload["space"] == ADMIN, payload
    assert payload["rooms"] == [
        {
            "room": "!preview-nouveau:sion.test",
            "name": "Nouveau salon",
            "via": ["sion.test"],
        }
    ], payload
    f.wait(lambda: not has("choose-dialog"), "parcours non refermé après l'adhésion")

    # Le bouton de l'onglet Salons de « Gérer l'Espace » ouvre le parcours à la
    # place de la gestion (Tauri remplace la vue), sans rester dessous.
    command("close-browse")
    f.wait(lambda: not has("choose-dialog"), "parcours non refermé")
    command("open", space=ADMIN, tab="rooms")
    f.wait(lambda: has("space-browse"), "bouton « Parcourir » absent de l'onglet Salons")
    f.click("space-browse", parent="space-content-rooms")
    f.wait(lambda: has("choose-dialog"), "parcours absent depuis Gérer l'Espace")
    assert not has("space-dialog"), "la fenêtre de gestion reste ouverte sous le parcours"
    capture("browse-manage")
    command("close-browse")
    f.wait(lambda: not has("choose-dialog"), "parcours non refermé au second passage")

    # 1. Menu du clic droit : trois entrées, dans l'ordre du client Tauri.
    # Le scénario ouvre « Gérer l'Espace » au démarrage pour ses captures ; le
    # voile de cette fenêtre couvre la fenêtre entière et occulte le rail, donc
    # on la referme avant le geste : un menu contextuel se vérifie sans modale
    # au-dessus de lui.
    if has("space-dialog"):
        command("close")
        f.wait(lambda: not has("space-dialog"), "fenêtre d'espace non refermée")
    geste = ouvrir_menu(ADMIN)
    print(f"menu de l'espace ouvert par {geste}", flush=True)
    f.wait(lambda: has("space-menu-space-share-invite"), "entrée « Copier le lien de l'espace » absente")
    f.wait(lambda: has("space-menu-space-newcomer"), "entrée « Inviter quelqu'un sans compte » absente")
    f.wait(lambda: has("space-menu-space-members"), "entrée « Membres » absente")
    f.wait(lambda: has("space-menu") and has("workspace"), "bornes du menu absentes")
    menu = f.bounds("space-menu")
    workspace = f.bounds("workspace")
    assert menu[0] >= 0 and menu[0] + menu[2] <= workspace[2], (menu, workspace)
    capture("menu")

    # 2. « Partager l'invitation » copie le lien matrix.to du client Tauri.
    f.click("space-menu-space-share-invite")
    f.wait(
        lambda: (f.profile / "preview-space-action.json").exists(),
        "copie du lien non enregistrée",
    )
    copie = f.load("preview-space-action.json")
    assert copie["action"] == "copy", copie
    assert copie["link"] == (
        "https://join.sionchat.fr/#/!preview-space%3Asion.test?via=sion.test"
    ), copie["link"]
    # La copie de l'onglet Accès doit produire un nouvel enregistrement.
    (f.profile / "preview-space-action.json").unlink()
    fermer_menu()

    # 3. L'invitation n'affiche pas « Membres ».
    ouvrir_menu(INVITATION)
    assert not has("space-menu-space-members"), "« Membres » proposé pour une invitation"
    assert not has("space-menu-space-manage"), "« Gérer l'Espace » proposé pour une invitation"
    assert not has("space-menu-space-newcomer"), "« Inviter quelqu'un sans compte » proposé pour une invitation"
    assert has("space-menu-space-view-invitation"), "« Voir l'invitation » absent"
    capture("menu-invitation")
    fermer_menu()

    # 3 bis. « Inviter quelqu'un sans compte » ouvre Membres, « Pas encore de
    # compte ? » en tête, avant la liste des membres.
    ouvrir_menu(ADMIN)
    f.click("space-menu-space-newcomer")
    f.wait(lambda: has("space-tab-members") and has("space-newcomer") and has("space-members-list"),
           "Membres sans « Pas encore de compte ? »")
    nouveau = f.bounds("space-newcomer")
    liste = f.bounds("space-members-list")
    assert nouveau[1] + nouveau[3] <= liste[1], (nouveau, liste)
    capture("newcomer-first")
    command("close")
    f.wait(lambda: not has("space-dialog"), "fenêtre d'espace non refermée après l'invitation sans compte")

    # 4. « Gérer l'Espace » ouvre la fenêtre sur Général.
    ouvrir_menu(ADMIN)
    f.click("space-menu-space-manage")
    f.wait(lambda: has("space-tab-general") and has("space-field-name"), "fenêtre Général absente")
    for onglet in LIBELLES:
        assert has(f"space-tab-{onglet}"), f"onglet {onglet} absent"
        dedans(f"space-tab-{onglet}")
    dedans("space-field-name")
    dedans("space-general-save")
    capture("general")
    f.wait(lambda: has("space-status-line"), "ligne de statut absente")

    # 5. Salons : rejoindre avec via, créer, rattacher, retirer.
    f.click("space-tab-rooms")
    f.wait(lambda: has("space-room-create"), "onglet Salons vide")
    assert has("space-rooms-list"), "liste des salons absente"
    capture("rooms")
    joins = sorted(cle for cle in layout() if cle.startswith("space-room-join-"))
    assert joins, "aucun salon rejoignable"
    cliquer_action(joins[0])
    action = attendre_action("join", "rejoindre un salon non enregistré")
    assert action["target"] == "!preview-absent:sion.test", action
    assert action["fields"]["via"] == ["autre.test"], action
    assert action["space"] == ADMIN, action

    type_into("space-field-room-name", "Atelier bis", parent="space-content-rooms")
    f.click("space-room-voice")
    time.sleep(0.2)
    avant = int((f.profile / "preview-frame-count").read_text())
    cliquer_action("space-room-create", parent="space-content-rooms")
    action = attendre_action("create-room", "création de salon non enregistrée")
    assert action["fields"]["name"] == "Atelier bis", action
    assert action["fields"]["voice"] is True, action
    assert action["fields"]["public"] is True, action
    # Le journal est écrit juste avant `space_preview_apply` : viser le bouton
    # suivant sans attendre le rendu qui suit partirait de la géométrie
    # d'avant la mutation (`fixture.rs` ne publie le salon créé ni dans les
    # enfants de l'espace ni dans `self.rooms` : l'effet visible est la frame).
    f.wait(
        lambda: int((f.profile / "preview-frame-count").read_text()) > avant,
        "aucun rendu après la création du salon",
    )

    f.click("space-link-menu", parent="space-content-rooms")
    f.wait(lambda: has("space-link-options"), "le menu de rattachement ne s'ouvre pas")
    f.wait(lambda: has("space-link-option-0"), "liste des salons rattachables absente")
    dedans("space-link-option-0", "space-dialog")
    f.click("space-link-option-0", parent="space-content-rooms")
    cliquer_action("space-link", parent="space-content-rooms")
    action = attendre_action("link", "rattachement non enregistré")
    assert action["target"].startswith("!"), action

    cliquer_action("space-room-unlink-0", parent="space-content-rooms")
    action = attendre_action("unlink", "retrait non enregistré")
    assert action["target"].startswith("!"), action

    # 6. Bibliothèque : listes, exclusion, rétablissement.
    f.click("space-tab-library")
    f.wait(lambda: has("space-library-list-0"), "onglet Bibliothèque vide")
    assert not has("space-library-create"), "création proposée alors que la bibliothèque existe"
    capture("library")
    f.click("space-library-list-3", parent="space-content-library")
    f.wait(lambda: has("space-library-restore-0"), "liste des exclusions vide")
    cliquer_action("space-library-restore-0", parent="space-content-library")
    action = attendre_action("library-moderate", "rétablissement non enregistré")
    assert action["fields"]["action"] == "retablir", action
    f.click("space-library-list-0", parent="space-content-library")
    f.wait(
        lambda: any(cle.startswith("space-library-remove-") for cle in layout()),
        "liste des membres vide",
    )
    retraits = sorted(cle for cle in layout() if cle.startswith("space-library-remove-"))
    assert retraits, "aucun membre expulsable dans la bibliothèque"
    f.click(retraits[0], parent="space-content-library")
    f.wait(lambda: has("space-library-confirm"), "confirmation d'exclusion absente")
    f.wait(
        lambda: has("scroll-thumb-space-content-library"),
        "barre de défilement absente sur la bibliothèque débordante",
    )
    capture("library-remove")
    cliquer_action("space-library-confirm", parent="space-content-library")
    action = attendre_action("library-moderate", "exclusion non enregistrée")
    assert action["fields"]["action"] in ("expulser", "bannir"), action

    # 7. Membres : rôles, invitations en attente, invitation.
    f.click("space-tab-members")
    f.wait(lambda: has("space-role-0-100"), "sélecteur de rôle absent")
    f.wait(lambda: has("space-invitations"), "section des invitations absente")
    capture("members")
    cliquer_action("space-role-0-100", parent="space-content-members")
    action = attendre_action("role", "changement de rôle non enregistré")
    assert action["fields"]["level"] == 100, action
    # Sans rien taper : les personnes déjà côtoyées (MP, autres Espaces).
    # Camille, déjà membre, n'est pas proposée : la première est Yanis.
    f.wait(lambda: has("space-invite-known-0"), "suggestions de contacts absentes")
    assert not has("space-invite-known-1"), "un membre de l'Espace est proposé"
    f.click("space-invite-known-0", parent="space-content-members")
    cliquer_action("space-invite-send", parent="space-content-members")
    action = attendre_action("invite", "invitation d'un contact non enregistrée")
    assert action["target"] == "@yanis:sion.test", action
    command("invite-search", term="Nouveau")
    f.wait(lambda: has("space-invite-result-0"), "résultat de recherche absent")
    f.click("space-invite-result-0", parent="space-content-members")
    cliquer_action("space-invite-send", parent="space-content-members")
    action = attendre_action("invite", "invitation non enregistrée")
    assert action["target"] == "@nouveau:sion.test", action

    # 8. Conservation : le panneau existant, dans l'onglet.
    f.click("space-tab-conservation")
    f.wait(lambda: has("space-conservation-preview"), "panneau de conservation absent")
    capture("conservation")
    type_into("space-field-conservation-days", "14", parent="space-content-conservation")
    cliquer_action("space-conservation-preview", parent="space-content-conservation")
    action = attendre_action("conservation-preview", "aperçu de conservation non enregistré")
    changes = action["fields"]["changes"][0]
    assert changes["roomId"] == ADMIN and changes["policy"] == {"mode": "days", "days": 14}, changes

    # 9. Accès : qui peut rejoindre, annuaire et demandes (fixture : Paul),
    # puis copie et confirmation de départ.
    f.click("space-tab-access")
    f.wait(lambda: has("space-copy"), "section de partage absente")
    f.wait(
        lambda: has("space-join-knock") and has("space-knock-0") and has("space-directory"),
        "réglages d'accès de l'espace absents",
    )
    capture("access")
    cliquer_action("space-join-knock", parent="space-content-access")
    action = attendre_action("join-rule", "accès sur demande non enregistré")
    assert action["fields"] == {"rule": "knock"}, action
    cliquer_action("space-directory", parent="space-content-access")
    action = attendre_action("directory", "publication de l'espace non enregistrée")
    assert action["fields"] == {"visible": True}, action
    cliquer_action("space-knock-decline-0", parent="space-content-access")
    action = attendre_action("kick", "refus de la demande non enregistré")
    assert action["target"] == "@paul:sion.test" and action["fields"]["knock"] is True, action
    f.wait(lambda: has("space-knock-empty"), "la demande refusée reste listée")
    capture("access-knock")
    f.click("space-copy", parent="space-content-access")
    f.wait(
        lambda: f.load("preview-space-action.json")["action"] == "copy",
        "copie depuis l'onglet Accès non enregistrée",
    )
    f.click("space-leave", parent="space-content-access")
    f.wait(lambda: has("space-leave-confirm"), "confirmation de départ absente")
    assert has("space-section-leave"), "section de départ absente"
    capture("access-leave")
    cliquer_action("space-leave-confirm", parent="space-content-access")
    action = attendre_action("leave", "départ non enregistré")
    assert isinstance(action["fields"]["rooms"], list) and action["fields"]["rooms"], action
    f.wait(lambda: not has("space-tab-general"), "la fenêtre reste ouverte après le départ")

    # 10. Espace sans droits : aucun contrôle d'administration.
    command("open", space=SANS_DROITS, tab="general")
    f.wait(lambda: has("space-identity"), "identité en lecture seule absente")
    assert not has("space-field-name"), "formulaire d'édition visible sans droits"
    capture("sans-droits")
    f.click("space-tab-rooms")
    f.wait(lambda: has("space-rooms-list"), "liste des salons absente sans droits")
    assert not has("space-room-create"), "création de salon visible sans droits"
    assert not any(cle.startswith("space-room-unlink-") for cle in layout()), (
        "retrait de salon visible sans droits"
    )
    f.click("space-tab-library")
    f.wait(lambda: has("space-library-refresh"), "bibliothèque absente")
    capture("sans-droits-library")
    assert not has("space-library-create"), "création de bibliothèque visible sans droits"
    assert not has("space-library-sync"), "synchronisation visible sans droits"
    f.click("space-tab-members")
    f.wait(lambda: has("space-members-list"), "liste des membres absente")
    assert not any(cle.startswith("space-role-") for cle in layout()), (
        "sélecteur de rôle visible sans droits"
    )
    assert not has("space-field-invite-search"), "invitation visible sans droits"
    capture("sans-droits-members")

    # 11. Invitation : carte compacte (logo, nom, auteur, description),
    # Accepter / Refuser en pleine largeur, sans onglets.
    # Un clic sur l'Espace en invitation ouvre sa carte, comme Tauri.
    command("close")
    f.wait(lambda: not has("space-tab-general"), "fenêtre sans droits toujours ouverte")
    f.click(f"space-{INVITATION}")
    f.wait(lambda: has("space-accept"), "le clic sur l'invitation n'ouvre pas sa carte")
    assert not has("space-tab-general"), "onglets affichés pour une invitation"
    assert has("space-invitation-topic"), "description de l'Espace absente"
    # Le « ! » de l'invitation dans la barre des Espaces : une vraie pastille.
    pastille = layout()[f"space-invite-badge-{INVITATION}"]
    assert pastille[2] >= 14 and pastille[3] >= 14, f"pastille d'invitation écrasée : {pastille}"
    # Et un anneau d'accent autour de l'icône, plus large qu'elle.
    anneau, icone = layout()[f"space-invite-ring-{INVITATION}"], layout()[f"space-{INVITATION}"]
    assert anneau[2] > icone[2] and anneau[3] > icone[3], f"anneau d'invitation absent : {anneau} / {icone}"
    # Boîtes [x, y, largeur, hauteur].
    boites = layout()
    carte = boites["space-dialog"]
    assert carte[2] <= 420, f"carte d'invitation trop large : {carte}"
    assert carte[3] <= 420, f"carte d'invitation trop haute : {carte}"
    accepter, refuser = boites["space-accept"], boites["space-decline"]
    assert accepter[2] >= carte[2] - 80, f"Accepter pas en pleine largeur : {accepter}"
    assert refuser[1] > accepter[1], "Refuser n'est pas sous Accepter"
    assert refuser[1] + refuser[3] <= carte[1] + carte[3], "Refuser déborde de la carte"
    capture("invitation")
    entree = f.profile / "preview-space-entry.json"
    entree.unlink(missing_ok=True)
    cliquer_action("space-accept")
    action = attendre_action("join", "acceptation non enregistrée")
    assert action["target"] == INVITATION, action
    assert action["fields"]["via"] == ["sion.test"], action
    # Accepter fait entrer dans l'Espace : ses salons communs suivent.
    f.wait(lambda: entree.exists(), "salons communs non rejoints après l'acceptation")
    assert json.loads(entree.read_text())["space"] == INVITATION
    command("open", space=INVITATION, tab="general")
    f.wait(lambda: has("space-decline"), "vue d'invitation absente au second passage")
    cliquer_action("space-decline")
    attendre_action("leave", "refus non enregistré")

    print(
        f"OK espaces{suffixe} : menu, 6 onglets, rejoindre avec via, créer, rattacher, "
        "retirer, bibliothèque, rôles, suggestions et invitation, conservation, départ et vue invitation",
        flush=True,
    )


def main(suffixe, scenario):
    destination = ROOT / "sion-gpui/artifacts/spaces"
    destination.mkdir(parents=True, exist_ok=True)
    spec_ui = importlib.util.spec_from_file_location(
        "gpui_ui", ROOT / "build-scripts/check-gpui-ui.py"
    )
    ui = importlib.util.module_from_spec(spec_ui)
    spec_ui.loader.exec_module(ui)
    ui.run_scenario(
        ROOT / "src-tauri/target/debug/sion-gpui",
        destination,
        scenario,
        exercise=lambda window, process, log, destination: exercise(
            window, process, log, destination, suffixe
        ),
    )


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("--english", action="store_true")
    arguments = parser.parse_args()
    if arguments.english:
        main("-en", "parity-spaces-en")
    else:
        main("", "parity-spaces")
