#!/usr/bin/env python3
"""Vérifie la modale « Ajouter un Espace » du client GPUI sur Xvfb/Lavapipe.

Le scénario `parity-add-space` part d'un Espace existant (pas de migrations) et
`parity-add-space-first` d'un compte sans aucun Espace (migrations proposées).
Le vrai bouton « + » du rail est cliqué dans ses deux dispositions (rail
vertical et barre horizontale) ; `compact-browse`, l'autre « + » du rail
compact, ne doit jamais ouvrir cette modale.

Aucun compte, serveur ni périphérique réel : les mutations sont interceptées
par l'aperçu et journalisées dans `preview-add-space-actions.jsonl`, y compris
le payload exact de `matrix.to` avec ses `via`.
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

ADRESSE = (
    "https://matrix.to/#/%21preview-join%3Asion.test"
    "?via=sion.test&via=autre.test"
)
LIBRARY = "!preview-soundboard:sion.test"


def exercise(window, process, log, destination, premier=False, suffixe=""):
    f = feedback.Fixture(window, process, log, destination)
    journal = f.profile / "preview-add-space-actions.jsonl"
    commande = f.profile / "preview-add-space-command.json"

    def command(action, **fields):
        commande.write_text(json.dumps({"action": action, **fields}))

    def layout():
        return f.load("preview-layout.json")

    def has(name):
        return name in layout()

    def capture(name):
        f.capture(name + suffixe)

    def actions():
        if not journal.exists():
            return []
        return [
            json.loads(ligne)
            for ligne in journal.read_text().splitlines()
            if ligne.strip()
        ]

    consommees = {"lignes": 0}

    def attendre_action(action, message):
        def arrivee():
            lignes = actions()
            return len(lignes) > consommees["lignes"] and lignes[-1]["action"] == action

        f.wait(arrivee, message)
        consommees["lignes"] = len(actions())
        return actions()[-1]

    def etat():
        return f.status().get("add_space") or {}

    def attendre_etat(cle, valeur, message, delai=8):
        # Une adresse matrix.to fait ~76 caractères ; sous Lavapipe chaque
        # frappe déclenche une frame et l'état peut mettre >8 s à rattraper.
        # Oracle inchangé : la valeur exacte, jamais un préfixe.
        fin = time.monotonic() + delai
        while time.monotonic() < fin:
            try:
                if etat().get(cle) == valeur:
                    return
            except (FileNotFoundError, json.JSONDecodeError):
                pass
            time.sleep(0.1)
        raise AssertionError(message)

    def type_into(name, texte, parent=None):
        f.click(name, parent)
        f.key("ctrl+a")
        f.xdo("type", "--window", window, "--clearmodifiers", texte)
        # Sous Lavapipe chaque frappe déclenche une frame (~10 c/s) : attendre
        # la valeur exacte avant de cliquer ailleurs, sinon le clic suivant
        # se glisse dans la file des touches et la bascule d'onglet est perdue.
        cle = name.removeprefix("add-space-field-")
        fin = time.monotonic() + 20
        while time.monotonic() < fin:
            try:
                if etat().get(cle) == texte:
                    return
            except (FileNotFoundError, json.JSONDecodeError):
                pass
            time.sleep(0.1)
        raise AssertionError(f"valeur absente du champ {cle}")

    def stable_bounds(name, essais=40):
        # `preview-layout.json` est réécrit à chaque frame : une lecture entre
        # la purge et la peinture ne contient pas encore la sonde. Exiger deux
        # lectures identiques bornées, jamais un instantané unique.
        precedent = None
        for _ in range(essais):
            courant = layout().get(name)
            if courant is not None and courant == precedent:
                return courant
            precedent = courant
            time.sleep(0.05)
        raise AssertionError(f"bornes absentes ou instables : {name}")

    def aucune_action(message, delai=1.0):
        # La garde de soumission doit précéder le journal d'aperçu : une
        # saisie invalide ne produit ni réseau ni ligne d'action.
        avant = len(actions())
        fin = time.monotonic() + delai
        while time.monotonic() < fin:
            assert len(actions()) == avant, message
            time.sleep(0.05)

    def dedans(name, parent="add-space-dialog"):
        borne = stable_bounds(name)
        cadre = stable_bounds(parent)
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

    def molette(name, crans=5):
        # Roue réelle au-dessus de la surface : l'événement voyage par le
        # scroller du corps, il ne touche jamais un handle depuis le test.
        borne = stable_bounds(name)
        f.point(borne[0] + borne[2] / 2, borne[1] + borne[3] / 2)
        for _ in range(crans):
            f.xdo("click", 5)
        time.sleep(0.45)

    def absent_stable(cle):
        # Une frame de purge peut ne pas contenir la sonde : exiger deux
        # lectures absentes avant de conclure à la fermeture.
        if has(cle):
            return False
        time.sleep(0.12)
        return not has(cle)

    def echap_jusqua(cle, message, essais=3):
        # Le premier Échap d'un champ focalisé le défocalise (liaison de
        # l'Input) ; le suivant atteint CloseOverlay. Gestes réels et bornés.
        for _ in range(essais):
            if absent_stable(cle):
                return
            f.key("Escape")
            fin = time.monotonic() + 1.0
            while time.monotonic() < fin:
                if absent_stable(cle):
                    return
                time.sleep(0.05)
        raise AssertionError(message)

    def fermer_modale():
        echap_jusqua("add-space-dialog", "modale non refermée par Échap")
        f.wait(lambda: etat() == {}, "état de la modale conservé après fermeture")

    def fermer_gestion():
        # La fenêtre « Gérer l'Espace » n'est pas une sonde `add-space-*` :
        # son état est l'oracle (les clés `space-*` ne sont pas purgées par le
        # render). Le clic dans le voile est le geste réel déjà prouvé par
        # l'essai pixel ; Échap dépend du focus rendu par `close_add_space`.
        if not (f.status().get("space") or {}):
            return
        f.point(6, 6)
        f.xdo("click", 1)
        f.wait(lambda: not (f.status().get("space") or {}), "gestion non refermée")

    def ouvrir_plus():
        f.wait(lambda: has("add-space"), "bouton + absent du rail")
        f.click("add-space")
        f.wait(lambda: has("add-space-dialog"), "modale « Ajouter un Espace » absente")
        # Surtout pas l'autre « + » du rail compact.
        assert not has("choose-dialog"), "le + a ouvert « Choisir des salons »"

    # 0. Le scénario ne doit pas ouvrir de modale au démarrage : le harnais
    #    part du vrai bouton, pas d'un état fabriqué.
    assert not has("add-space-dialog"), "modale déjà ouverte au démarrage"
    if not premier:
        f.wait(lambda: has("compact-browse"), "bouton « Parcourir » absent du rail")
        # L'autre « + » du rail compact reste le parcours de salons : il ne
        # doit jamais devenir la modale de création.
        f.click("compact-browse")
        f.wait(lambda: has("choose-dialog"), "le + compact n'ouvre pas le parcours")
        assert not has("add-space-dialog"), "le + compact ouvre la modale de création"
        echap_jusqua("choose-dialog", "parcours compact non refermé")
        f.wait(lambda: has("add-space"), "sonde du rail absente après fermeture")
    else:
        assert not has("compact-browse"), "le rail compact n'a pas d'Espace actif"
    rail_initial = stable_bounds("add-space")

    # 1. Clic réel sur le + en rail vertical : 520 px, onglet Rejoindre par
    #    défaut, focus clavier déjà dans le champ d'adresse.
    ouvrir_plus()
    cadre = stable_bounds("add-space-dialog")
    assert 500 <= cadre[2] <= 540, ("largeur de la modale", cadre)
    for controle in (
        "add-space-tab-join",
        "add-space-tab-create",
        "add-space-field-address",
        "add-space-cancel",
        "add-space-submit",
    ):
        dedans(controle)
    assert etat().get("tab") == "join", etat()
    assert etat().get("address") == "" and etat().get("name") == "", etat()
    # Agencement Tauri : l'aide existante, puis le label Adresse et son champ
    # (le placeholder vit dans le champ). Aucun paragraphe d'exemples.
    assert not has("add-space-formats"), "paragraphe d'exemples encore peint"
    assert not has("add-space-format-error"), "erreur affichée sur un champ vide"
    assert etat().get("join_ready") is False, etat()
    f.wait(lambda: has("add-space-help"), "aide de Rejoindre absente")
    for controle in ("add-space-help", "add-space-field-address"):
        dedans(controle, "add-space-body")
    aide = stable_bounds("add-space-help")
    champ = stable_bounds("add-space-field-address")
    onglets = stable_bounds("add-space-tab-join")
    assert onglets[1] + onglets[3] <= aide[1] + 1, ("onglets sous l'aide", onglets, aide)
    assert aide[1] + aide[3] <= champ[1] + 1, ("aide sous le champ", aide, champ)
    # Aucun défilement à vide : la molette sur le corps ne déplace ni les
    # onglets, ni l'aide, ni le champ, et ne fait apparaître aucun exemple.
    avant = {
        nom: stable_bounds(nom)
        for nom in (
            "add-space-tab-join",
            "add-space-help",
            "add-space-field-address",
            "add-space-submit",
        )
    }
    molette("add-space-body")
    apres = {nom: stable_bounds(nom) for nom in avant}
    assert apres == avant, ("molette sur Rejoindre a déplacé le formulaire", avant, apres)
    assert not has("add-space-formats"), "paragraphe d'exemples apparu après molette"
    capture("join-empty")

    # Un nom nu est invalide : message sous le champ AVANT toute action,
    # bouton visuellement inerte, et ni clic ni Entrée n'écrivent au journal.
    # Taper sans cliquer prouve aussi que le focus d'ouverture est l'adresse.
    f.xdo("type", "--window", window, "--clearmodifiers", "gdfgdfg")
    attendre_etat("address", "gdfgdfg", "focus initial absent du champ d'adresse", delai=30)
    attendre_etat("address_state", "invalid", "nom nu non signalé invalide")
    f.wait(lambda: has("add-space-format-error"), "erreur de format absente sous le champ")
    assert etat().get("join_ready") is False, etat()
    assert etat().get("format_error"), etat()
    dedans("add-space-format-error")
    capture("join-invalid")
    f.click("add-space-submit")
    aucune_action("un clic sur Rejoindre invalide a été journalisé")
    f.click("add-space-field-address")
    f.key("Return")
    aucune_action("Entrée sur une adresse invalide a été journalisée")
    assert has("add-space-dialog"), "la modale a réagi à une adresse invalide"

    # La correction fait disparaître l'erreur et rend le bouton prêt ; le
    # décodeur est celui du backend (matrix.to avec pour cent et via).
    type_into("add-space-field-address", ADRESSE)
    attendre_etat("address_state", "valid", "adresse corrigée non reconnue")
    assert etat().get("join_ready") is True, etat()
    f.wait(
        lambda: not has("add-space-format-error"),
        "erreur de format conservée après correction",
    )
    capture("join")

    # 2. Bascule d'onglet sans perte : l'adresse saisie survit au passage par
    #    Créer, le nom saisi survit au retour sur Rejoindre.
    f.click("add-space-tab-create")
    attendre_etat("tab", "create", "onglet Créer non sélectionné")
    assert etat().get("address") == ADRESSE, "adresse perdue en changeant d'onglet"
    type_into("add-space-field-name", "Atelier", parent="add-space-body")
    type_into("add-space-field-description", "Un espace de test", parent="add-space-body")
    f.click("add-space-tab-join")
    attendre_etat("tab", "join", "onglet Rejoindre non restauré")
    assert etat().get("address") == ADRESSE, "adresse effacée au retour"
    assert etat().get("name") == "Atelier", etat()
    assert etat().get("description") == "Un espace de test", etat()
    f.click("add-space-cancel")
    f.wait(lambda: not has("add-space-dialog"), "Annuler ne ferme pas la modale")

    # 3. Réouverture : nouvel état neuf, onglet Rejoindre, champs vides.
    ouvrir_plus()
    assert etat().get("tab") == "join", "réouverture sur le dernier onglet"
    assert etat().get("address") == "" and etat().get("name") == "", etat()
    # Clic dans le voile : ferme, sans toucher à la saisie des autres surfaces.
    f.point(6, 6)
    f.xdo("click", 1)
    f.wait(lambda: not has("add-space-dialog"), "le clic dans le voile ne ferme pas")
    ouvrir_plus()

    # 4. Rejoindre par Entrée : payload exact matrix.to, puis ouverture du
    #    parcours de l'Espace rejoint.
    f.click("add-space-field-address")
    f.key("ctrl+a")
    f.xdo("type", "--window", window, "--clearmodifiers", ADRESSE)
    attendre_etat("address", ADRESSE, "adresse incomplète avant Entrée", delai=30)
    f.key("Return")
    action = attendre_action("join", "adhésion non journalisée")
    assert action["target"] == ADRESSE, action
    assert action["fields"]["address"] == ADRESSE, action
    f.wait(lambda: not has("add-space-dialog"), "modale encore ouverte après l'adhésion")
    # Les salons communs sont rejoints d'office ; le parcours ne s'ouvre que
    # pour ce qui reste : ici un salon sur demande (et un privé, inerte).
    f.wait(lambda: has("choose-dialog"), "parcours non ouvert après l'adhésion")
    entree = json.loads((f.profile / "preview-space-entry.json").read_text())
    assert entree["space"] == "!preview-space-joined:sion.test", entree
    assert "!preview-nouveau:sion.test" in entree["joined"], entree
    for interdit in ("!preview-demande:sion.test", "!preview-prive:sion.test", "!preview-sub:sion.test"):
        assert interdit not in entree["joined"], (interdit, entree)
    assert entree["on_request"] == ["!preview-demande:sion.test"], entree
    f.wait(lambda: has("choose-knock-!preview-demande:sion.test"), "bouton « Demander à rejoindre » absent")
    f.wait(lambda: has("choose-invite-only-!preview-prive:sion.test"), "mention « Sur invitation » absente")
    f.wait(lambda: has("choose-joined-!preview-nouveau:sion.test"), "salon commun non marqué rejoint")
    capture("join-success")
    echap_jusqua("choose-dialog", "parcours non refermé")

    # 5. Erreur d'adhésion : la carte reste ouverte, la saisie et le logo sont
    #    conservés, puis un nouvel essai réussit.
    ouvrir_plus()
    type_into("add-space-field-address", ADRESSE)
    command("fail", message="Adresse introuvable")
    time.sleep(0.35)
    f.click("add-space-submit")
    f.wait(lambda: has("add-space-error"), "erreur d'adhésion non affichée")
    assert etat().get("address") == ADRESSE, "adresse perdue après l'erreur"
    capture("join-error")
    # Une réponse m.space ne doit pas être effacée par un simple rendu ni par
    # le clic suivant : seule une vraie modification de l'adresse la retire.
    time.sleep(0.35)
    assert has("add-space-error"), "erreur réseau effacée sans modification"
    # Modification réelle : `type_into` prouve que le champ a reçu la frappe
    # (valeur exacte) ; un simple clic pouvait être perdu sous Lavapipe et
    # l'erreur restait alors affichée sans qu'aucune modification n'ait eu lieu.
    type_into("add-space-field-address", ADRESSE + " ")
    f.key("BackSpace")
    attendre_etat("address", ADRESSE, "adresse non restaurée après modification", delai=20)
    # Oracle produit : l'état de la carte ne porte plus l'erreur réseau ; la
    # sonde de peinture doit avoir disparu avec elle (pas de borne fantôme).
    f.wait(lambda: etat().get("error") is None, "erreur réseau conservée dans l'état")
    f.wait(lambda: not has("add-space-error"), "erreur réseau conservée après modification")
    f.click("add-space-submit")
    attendre_action("join", "second essai non journalisé")
    f.wait(lambda: has("choose-dialog"), "parcours absent après le second essai")
    echap_jusqua("choose-dialog", "parcours non refermé")

    # 6. Création : logo recadré (brouillon), annulation du recadreur sans
    #    perte, puis création et ouverture de « Gérer l'Espace ».
    ouvrir_plus()
    f.click("add-space-tab-create")
    attendre_etat("tab", "create", "onglet Créer non sélectionné")
    if premier:
        f.wait(lambda: has("add-space-migrate-rooms"), "migrations absentes à la première création")
        f.wait(lambda: has("add-space-migrate-library"), "bibliothèque migrable absente")
    else:
        assert not has("add-space-migrate-rooms"), "migrations proposées avec un Espace existant"
        assert not has("add-space-migrate-library"), "bibliothèque proposée avec un Espace existant"
    type_into("add-space-field-name", "Atelier", parent="add-space-body")
    type_into("add-space-field-description", "Un espace de test", parent="add-space-body")
    f.click("add-space-public")
    attendre_etat("public", True, "interrupteur public non coché")
    f.click("add-space-logo", )
    f.wait(lambda: has("image-cropper"), "éditeur de recadrage absent pour le logo")
    f.click("crop-confirm")
    f.wait(lambda: (etat().get("logo") or {}).get("bytes", 0) > 0, "logo recadré absent du brouillon")
    logo = etat()["logo"]
    assert logo["name"] == "logo-preview.png", logo
    # Annuler un second recadrage ne doit pas effacer le logo déjà choisi.
    f.click("add-space-logo")
    f.wait(lambda: has("image-cropper"), "second recadrage absent")
    f.click("crop-cancel")
    f.wait(lambda: not has("image-cropper"), "recadreur non refermé")
    assert etat().get("logo") == logo, "logo perdu après annulation du recadrage"
    capture("create")

    if premier:
        # Deux salons cochés et la bibliothèque : payload de migration complet.
        f.wait(lambda: has("add-space-room-0"), "liste des salons migrables absente")
        f.click("add-space-room-0", parent="add-space-body")
        f.click("add-space-room-1", parent="add-space-body")
        attendre_etat("selection", ["!preview-0:sion.test", "!preview-1:sion.test"], "sélection de migration")
        f.wait(lambda: etat().get("migrate_library") is True, "bibliothèque non cochée par défaut")
        capture("create-migrations")

    # Le pied de la carte (Annuler / Créer) est hors du corps défilant :
    # le viser via `add-space-body` le déclarerait toujours inaccessible.
    f.click("add-space-submit")
    action = attendre_action("create", "création non journalisée")
    champs = action["fields"]
    assert champs["name"] == "Atelier", champs
    assert champs["topic"] == "Un espace de test", champs
    assert champs["public"] is True, champs
    assert isinstance(champs["logo_jpeg"], list) and champs["logo_jpeg"], champs
    assert len(champs["logo_jpeg"]) == logo["bytes"], (len(champs["logo_jpeg"]), logo)
    if premier:
        assert champs["migration_rooms"] == ["!preview-0:sion.test", "!preview-1:sion.test"], champs
        assert champs["migration_library"] == LIBRARY, champs
    else:
        assert "migration_rooms" not in champs, champs
        assert "migration_library" not in champs, champs
    f.wait(lambda: not has("add-space-dialog"), "modale encore ouverte après création")
    f.wait(
        lambda: (f.status().get("space") or {}).get("space")
        == "!preview-space-created:sion.test",
        "« Gérer l'Espace » non ouvert après création",
    )
    f.wait(lambda: has("space-tab-general"), "onglet Général absent")
    capture("create-success")
    fermer_gestion()

    # 7. Échec partiel : l'Espace existe, la carte reste ouverte avec son
    #    erreur et le second essai renvoie `created_space` (aucun doublon).
    ouvrir_plus()
    f.click("add-space-tab-create")
    type_into("add-space-field-name", "Atelier bis", parent="add-space-body")
    command("partial")
    time.sleep(0.35)
    f.click("add-space-submit")
    premiere = attendre_action("create", "échec partiel non journalisé")
    assert premiere["fields"]["name"] == "Atelier bis", premiere
    assert "created_space" not in premiere["fields"], premiere
    f.wait(lambda: has("add-space-error"), "erreur partielle non affichée")
    attendre_etat("created", "!preview-space-created:sion.test", "Espace créé non mémorisé")
    assert has("add-space-dialog"), "la carte a été détruite par l'échec partiel"
    capture("create-partial")
    f.click("add-space-submit")
    action = attendre_action("create", "reprise non journalisée")
    assert action["fields"]["created_space"] == "!preview-space-created:sion.test", action
    f.wait(
        lambda: (f.status().get("space") or {}).get("space")
        == "!preview-space-created:sion.test",
        "gestion non ouverte après la reprise",
    )
    fermer_gestion()

    # 8. Les deux dispositions du rail : barre horizontale puis rail vertical.
    command("position", position="top")
    f.wait(
        lambda: layout().get("add-space") not in (None, rail_initial),
        "le + n'a pas suivi le rail horizontal",
    )
    ouvrir_plus()
    capture("rail-horizontal")
    fermer_modale()
    command("position", position="left")
    f.wait(lambda: has("add-space"), "le + absent du rail vertical restauré")
    ouvrir_plus()
    fermer_modale()

    # 9. Fenêtre étroite et basse : Rejoindre tient sans défilement, la même
    #    erreur locale reste sous le champ et le pied ne se coupe pas. Créer
    #    garde son défilement (migrations) et son pied visible.
    f.xdo("windowsize", "--sync", window, 420, 480)
    time.sleep(0.4)
    ouvrir_plus()
    cadre = stable_bounds("add-space-dialog")
    assert 300 <= cadre[2] <= 420, ("largeur étroite", cadre)
    assert cadre[0] >= 0 and cadre[0] + cadre[2] <= 420, ("modale hors écran", cadre)
    assert cadre[1] >= 0 and cadre[1] + cadre[3] <= 480, ("modale hors écran en bas", cadre)
    assert etat().get("tab") == "join", etat()
    assert not has("add-space-formats"), "paragraphe d'exemples en fenêtre basse"
    for controle in (
        "add-space-tab-join",
        "add-space-cancel",
        "add-space-submit",
    ):
        dedans(controle)
    f.wait(lambda: has("add-space-help"), "aide de Rejoindre absente en fenêtre basse")
    for controle in (
        "add-space-tab-join",
        "add-space-help",
        "add-space-field-address",
    ):
        dedans(controle, "add-space-body")
    aide = stable_bounds("add-space-help")
    champ = stable_bounds("add-space-field-address")
    assert aide[1] + aide[3] <= champ[1] + 1, ("aide sous le champ en bas", aide, champ)
    avant = {
        nom: stable_bounds(nom)
        for nom in (
            "add-space-tab-join",
            "add-space-help",
            "add-space-field-address",
            "add-space-submit",
        )
    }
    molette("add-space-body")
    apres = {nom: stable_bounds(nom) for nom in avant}
    assert apres == avant, ("molette sur Rejoindre bas a défilé", avant, apres)
    # Même erreur raisonnable qu'en grand : champ vide invalide, message local
    # sous le champ, clic sans dispatch.
    f.xdo("type", "--window", window, "--clearmodifiers", "gdfgdfg")
    attendre_etat("address_state", "invalid", "nom nu non signalé invalide en bas")
    f.wait(lambda: has("add-space-format-error"), "erreur de format absente en bas")
    dedans("add-space-format-error", "add-space-body")
    f.click("add-space-submit")
    aucune_action("un clic sur Rejoindre invalide a été journalisé en bas")
    capture("narrow-invalid")
    # Le pied reste réellement cliquable à cette hauteur : une adresse valide
    # part par le bouton, pas seulement par Entrée.
    type_into("add-space-field-address", ADRESSE)
    attendre_etat("address_state", "valid", "adresse corrigée non reconnue en bas")
    f.wait(lambda: etat().get("join_ready") is True, etat())
    f.wait(
        lambda: not has("add-space-format-error"),
        "erreur de format conservée après correction en bas",
    )
    f.click("add-space-submit")
    action = attendre_action("join", "adhésion non journalisée depuis le pied bas")
    assert action["target"] == ADRESSE, action
    f.wait(lambda: has("choose-dialog"), "parcours absent après l'adhésion en bas")
    capture("narrow-join-success")
    echap_jusqua("choose-dialog", "parcours non refermé en bas")
    f.wait(lambda: not has("add-space-dialog"), "modale encore ouverte après l'adhésion en bas")
    ouvrir_plus()
    f.click("add-space-tab-create")
    attendre_etat("tab", "create", "onglet Créer non sélectionné en bas")
    dedans("add-space-cancel")
    dedans("add-space-submit")
    if premier:
        f.wait(lambda: has("add-space-migrate-rooms"), "migrations absentes en fenêtre basse")
        # Le corps de Créer défile encore : la molette déplace le contenu, le
        # pied reste peint à sa place.
        avant = stable_bounds("add-space-field-name")
        pied = stable_bounds("add-space-submit")
        molette("add-space-body")
        apres = stable_bounds("add-space-field-name")
        assert apres[1] < avant[1] - 2, ("Créer ne défile plus en fenêtre basse", avant, apres)
        assert stable_bounds("add-space-submit") == pied, "le pied a défilé avec le corps"
    capture("narrow-create")
    fermer_modale()
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(0.4)

    print(
        f"OK add-space{suffixe} : + réel (2 rails), 520 px, onglets sans perte, "
        "aide + champ sans défilement à vide (normal et 420x480), "
        "adresse invalide bloquée avant action, "
        "matrix.to avec via, erreur/retour, logo recadré conservé, "
        f"migrations={'oui' if premier else 'non'}, création et échec partiel",
        flush=True,
    )


def main(suffixe, langue, premier):
    destination = ROOT / "sion-gpui/artifacts/add-space"
    destination.mkdir(parents=True, exist_ok=True)
    spec_ui = importlib.util.spec_from_file_location(
        "gpui_ui", ROOT / "build-scripts/check-gpui-ui.py"
    )
    ui = importlib.util.module_from_spec(spec_ui)
    spec_ui.loader.exec_module(ui)
    scenario = "parity-add-space" + ("-first" if premier else "") + (
        "-en" if langue == "en" else ""
    )
    ui.run_scenario(
        ROOT / "src-tauri/target/debug/sion-gpui",
        destination,
        scenario,
        exercise=lambda window, process, log, destination: exercise(
            window,
            process,
            log,
            destination,
            premier=premier,
            suffixe=suffixe,
        ),
    )


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("--english", action="store_true")
    arguments = parser.parse_args()
    langue = "en" if arguments.english else "fr"
    suffixe = "-en" if arguments.english else ""
    main(suffixe, langue, False)
    main(suffixe + "-first", langue, True)
