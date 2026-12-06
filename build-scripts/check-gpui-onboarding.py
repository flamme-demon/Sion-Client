#!/usr/bin/env python3
"""Vérifie l'assistant d'accueil (après inscription) du client GPUI.

Scénario `parity-onboarding` : l'assistant s'ouvre comme après une
inscription, avec le mot de passe en mémoire. Aucun serveur : la clé, le QR
du téléphone, le nom, l'annuaire et les demandes d'accès passent par les
hooks d'aperçu (`preview-onboarding-actions.jsonl`,
`preview-directory-actions.jsonl`). Le fichier de clé est écrit à l'endroit
imposé par `SION_GPUI_TEST_EXPORT_PATH`.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
spec_ui = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec_ui)
spec_ui.loader.exec_module(ui)

DESTINATION = ROOT / "sion-gpui/artifacts/onboarding"
KEY_FILE = DESTINATION / "cle-exportee.txt"


def outils(window, process, log, destination, suffixe):
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def has(name):
        return name in layout()

    def etat():
        return f.status().get("onboarding") or {}

    def annuaire():
        return f.status().get("directory") or {}

    def capture(name):
        f.capture(name + suffixe)

    def lignes(nom):
        chemin = f.profile / nom
        if not chemin.exists():
            return []
        return [json.loads(l) for l in chemin.read_text().splitlines() if l.strip()]

    vues = {}

    def attendre(nom, action, message):
        """Attend une NOUVELLE ligne `action` dans le journal `nom`."""
        deja = vues.get(nom, 0)

        def arrivee():
            nouvelles = lignes(nom)[deja:]
            return any(l.get("action") == action for l in nouvelles)

        f.wait(arrivee, message)
        tout = lignes(nom)
        vues[nom] = len(tout)
        return next(l for l in reversed(tout) if l.get("action") == action)

    def saisir(name, texte, parent=None):
        f.click(name, parent)
        f.key("ctrl+a")
        if texte:
            f.xdo("type", "--window", window, "--clearmodifiers", texte)
        else:
            f.key("BackSpace")
        time.sleep(0.15)

    def commande(action, **champs):
        (f.profile / "preview-account-command.json").write_text(json.dumps({"action": action, **champs}))

    return f, has, etat, annuaire, capture, attendre, saisir, commande


def francais(window, process, log, destination):
    f, has, etat, annuaire, capture, attendre, saisir, commande = outils(
        window, process, log, destination, ""
    )
    ONB, DIR = "preview-onboarding-actions.jsonl", "preview-directory-actions.jsonl"

    # 1. Sécurité : la clé est créée d'office avec le mot de passe gardé.
    f.wait(lambda: etat().get("step") == "security" and etat().get("key"), "clé de récupération absente")
    assert etat()["password_held"] is True, etat()
    attendre(ONB, "create-key", "création de la clé non demandée")
    f.wait(lambda: has("onboarding-key") and has("onboarding-card"), "clé non affichée")
    capture("01-security")
    # Une seule carte pour la clé (deux lignes et ses deux gestes), la case
    # dessous, puis le téléphone en une ligne avec son lien à droite.
    boites = f.load("preview-layout.json")
    cle, case, ligne, lien, carte = (
        boites[n]
        for n in ("onboarding-key-box", "onboarding-key-confirm", "onboarding-phone-row", "onboarding-phone", "onboarding-card")
    )
    assert cle[3] <= 150, f"bloc de clé trop haut : {cle}"
    assert cle[1] + cle[3] <= case[1] < ligne[1], (cle, case, ligne)
    assert lien[0] > ligne[0] + ligne[2] / 2 and lien[0] + lien[2] <= ligne[0] + ligne[2] + 1, (ligne, lien)
    assert carte[3] <= 560, f"étape Sécurité trop haute : {carte}"
    # Continuer est verrouillé tant que la clé n'est pas mise de côté.
    f.click("onboarding-next")
    time.sleep(0.3)
    assert etat()["step"] == "security", "l'assistant avance sans clé mise de côté"

    # Échec puis nouvel essai.
    commande("onboarding-key-fail")
    f.wait(lambda: etat().get("key_error") and has("onboarding-key-retry"), "échec de clé non affiché")
    capture("02-key-failed")
    f.click("onboarding-key-retry", parent="onboarding-scroll")
    f.wait(lambda: etat().get("key") and not etat().get("key_error"), "nouvel essai sans clé")

    # Copier, enregistrer dans un fichier.
    f.click("onboarding-key-copy", parent="onboarding-scroll")
    attendre(ONB, "copy-key", "copie de la clé non enregistrée")
    f.wait(lambda: etat().get("key_copied") is True, "copie de la clé non retenue")
    f.click("onboarding-key-save", parent="onboarding-scroll")
    f.wait(lambda: (etat().get("key_saved") or {}).get("ok") == str(KEY_FILE), "fichier de clé non écrit")
    contenu = KEY_FILE.read_text()
    assert "EsTc 6Lyj Vz5G w4dM" in contenu and "@apercu:sion.test" in contenu, contenu

    # Téléphone : le QR s'ouvre sans redemander le mot de passe, l'assistant
    # se cache pendant ce temps puis revient.
    f.click("onboarding-phone", parent="onboarding-scroll")
    attendre(ONB, "phone", "connexion du téléphone non demandée")
    f.wait(lambda: etat().get("hidden") is True and not has("onboarding-card"), "assistant visible sous le QR")
    f.wait(lambda: has("login-qr-code"), "QR absent")
    commande("phone-scan")
    f.wait(lambda: etat().get("phone") == "Sion sur Pixel 8", "téléphone connecté non retenu")
    capture("03-phone")
    f.click("cancel-form")
    f.wait(lambda: etat().get("hidden") is False and has("onboarding-card"), "l'assistant ne revient pas après le QR")
    f.wait(lambda: has("onboarding-phone-done"), "téléphone connecté non affiché")
    assert not has("onboarding-phone"), "bouton téléphone encore proposé"

    f.click("onboarding-key-confirm", parent="onboarding-scroll")
    f.wait(lambda: etat().get("key_confirmed") is True, "case « clé mise de côté » inactive")
    capture("04-security-ready")
    f.click("onboarding-next")
    f.wait(lambda: etat().get("step") == "profile", "étape Profil absente")
    assert etat()["password_held"] is False, "mot de passe gardé après la sécurité"

    # 2. Profil : nom proposé depuis l'identifiant, photo, bannière,
    # enregistrement.
    assert etat()["name"] == "apercu", etat()
    f.wait(lambda: has("onboarding-name") and has("onboarding-avatar"), "profil incomplet")
    capture("05-profile")
    # Réglages à gauche, aperçu à droite ; l'emplacement de bannière vide est
    # en 3:1 exact, comme le bandeau de la carte membre.
    boites = f.load("preview-layout.json")
    nom, apercu, vide, carte = (
        boites[n] for n in ("onboarding-name", "onboarding-preview", "onboarding-banner-slot", "onboarding-card")
    )
    assert nom[0] + nom[2] < apercu[0], (nom, apercu)
    assert apercu[0] <= vide[0] and vide[0] + vide[2] <= apercu[0] + apercu[2] + 1, (apercu, vide)
    # La sonde est sous la bordure pointillée (1 px de chaque côté).
    assert abs((vide[2] + 2) / (vide[3] + 2) - 3) < 0.05, f"emplacement de bannière non 3:1 : {vide}"
    assert carte[3] <= 560, f"étape Profil trop haute : {carte}"
    assert etat()["banner"] is None, etat()

    # L'emplacement vide ouvre l'éditeur 3:1 ; la bannière validée remplace
    # l'emplacement dans l'aperçu et le bouton propose de la retirer.
    f.click("onboarding-banner-slot", parent="onboarding-scroll")
    f.wait(lambda: has("image-cropper-frame") and has("crop-confirm"), "la bannière n'ouvre pas l'éditeur")
    capture("05-banner-editor")
    f.click("crop-confirm")
    f.wait(lambda: not has("image-cropper"), "Valider ne ferme pas l'éditeur de bannière")
    crop = f.load("preview-crop.json")
    assert crop["target"] == "banner" and crop["out"] == [1500, 500], crop
    f.wait(lambda: etat().get("banner_busy") is True, "bannière non envoyée")
    commande("banner-done")
    f.wait(
        lambda: etat().get("banner") and has("onboarding-banner-image") and not etat().get("banner_busy"),
        "bannière absente de l'aperçu",
    )
    image = f.load("preview-layout.json")["onboarding-banner-image"]
    assert abs(image[2] / image[3] - 3) < 0.05, f"bannière non 3:1 : {image}"
    capture("05-profile-banner")
    f.click("onboarding-banner", parent="onboarding-scroll")
    attendre(ONB, "banner-remove", "retrait de la bannière non demandé")
    f.wait(lambda: etat().get("banner_busy") is True, "retrait non envoyé")
    commande("banner-removed")
    f.wait(
        lambda: etat().get("banner") is None and has("onboarding-banner-slot") and not has("onboarding-banner-image"),
        "l'emplacement ne revient pas après le retrait",
    )

    saisir("onboarding-name", "Lea Martin", parent="onboarding-scroll")
    f.click("onboarding-next")
    action = attendre(ONB, "name", "nom non enregistré")
    assert action["name"] == "Lea Martin", action
    f.wait(lambda: etat().get("step") == "join", "étape Rejoindre absente")

    # 3. Rejoindre : trois choix d'abord, rien d'autre.
    f.wait(
        lambda: etat().get("join_view") == "menu"
        and all(has(f"onboarding-choice-{c}") for c in ("invite", "discover", "create")),
        "trois choix de Rejoindre absents",
    )
    assert not has("directory-address") and not has("directory-entry-0"), "annuaire affiché avant tout choix"
    capture("06-join")

    # J'ai reçu une invitation : le seul champ d'adresse.
    f.click("onboarding-choice-invite", parent="onboarding-scroll")
    f.wait(lambda: etat().get("join_view") == "invite" and has("directory-address"), "chemin invitation absent")
    assert not has("directory-entry-0") and not has("directory-search"), "annuaire visible dans le chemin invitation"
    capture("06-invite")

    # Champ unique : un alias qui répond par une demande d'accès.
    saisir("directory-address", "#demande-jeux:sion.test", parent="onboarding-scroll")
    f.click("directory-address-join", parent="onboarding-scroll")
    action = attendre(DIR, "address", "adresse non envoyée")
    assert action["target"] == "#demande-jeux:sion.test", action
    f.wait(lambda: (annuaire().get("address_result") or {}).get("knocked") is True, "demande par adresse absente")
    f.wait(lambda: has("directory-address-result"), "retour de l'adresse non affiché")
    assert "!demande-jeux:sion.test" in f.status()["knocked"], f.status()["knocked"]
    # Une adresse mal formée est refusée sur place.
    saisir("directory-address", "pas une adresse", parent="onboarding-scroll")
    f.click("directory-address-join", parent="onboarding-scroll")
    f.wait(lambda: has("directory-address-error"), "adresse invalide acceptée")
    # « Toutes les options » ramène aux trois choix.
    f.click("onboarding-join-menu", parent="onboarding-scroll")
    f.wait(lambda: etat().get("join_view") == "menu" and has("onboarding-choice-discover"), "retour aux choix absent")

    # Explorer : annuaire du serveur, Espaces d'abord, sans champ d'adresse.
    f.click("onboarding-choice-discover", parent="onboarding-scroll")
    f.wait(lambda: etat().get("join_view") == "discover" and has("directory-entry-0"), "chemin annuaire absent")
    f.wait(lambda: annuaire().get("entries") == 5, "annuaire du serveur absent")
    assert not has("directory-address"), "champ d'adresse visible dans l'annuaire"
    assert not has("directory-server"), "saisie du serveur dépliée d'office"
    capture("06-discover")
    entrees = {i: f.bounds(f"directory-entry-{i}")[1] for i in range(5)}
    assert entrees[1] < entrees[0] and entrees[2] < entrees[0], ("Espaces pas en tête", entrees)
    # Recherche en direct : la liste se relance après la frappe, sans bouton.
    saisir("directory-search", "noob", parent="onboarding-scroll")
    f.wait(lambda: annuaire().get("entries") == 1, "recherche en direct sans effet")
    action = attendre(DIR, "browse", "recherche non relancée")
    assert action["search"] == "noob", action
    saisir("directory-search", "", parent="onboarding-scroll")
    f.wait(lambda: annuaire().get("entries") == 5, "liste complète non revenue")

    # Espace sur demande : message facultatif, puis « Demande envoyée ».
    f.click("directory-action-2", parent="onboarding-scroll")
    f.wait(lambda: annuaire().get("knocking") == "!espace-demande:sion.test", "message de demande absent")
    saisir("directory-reason", "Salut, Lea de Discord", parent="onboarding-scroll")
    capture("07-knock")
    f.click("directory-knock-send", parent="onboarding-scroll")
    action = attendre(DIR, "knock", "demande d'accès non envoyée")
    assert action["room"] == "!espace-demande:sion.test" and action["reason"] == "Salut, Lea de Discord", action
    f.wait(
        lambda: {"room": "!espace-demande:sion.test", "state": "knocked"} in annuaire().get("states", []),
        "demande non marquée envoyée",
    )
    assert "!espace-demande:sion.test" in f.status()["knocked"]

    # Salon public : rejoint. Salon réservé aux membres : refus expliqué.
    # Salon mixte : la demande prend le relais.
    f.click("directory-action-0", parent="onboarding-scroll")
    action = attendre(DIR, "join", "adhésion non envoyée")
    assert action["room"] == "!salon-public:sion.test", action
    f.click("directory-action-3", parent="onboarding-scroll")
    f.wait(lambda: has("directory-error-3"), "refus du salon réservé non affiché")
    f.click("directory-action-4", parent="onboarding-scroll")
    f.wait(
        lambda: {"room": "!salon-mixte:sion.test", "state": "knocked"} in annuaire().get("states", []),
        "salon mixte non passé en demande",
    )
    etats = {e["room"]: e["state"] for e in annuaire()["states"]}
    assert etats["!salon-public:sion.test"] == "joined", etats
    assert etats["!salon-reserve:sion.test"] == "failed", etats
    capture("08-join-states")

    # Autre serveur Matrix (déplié depuis le bout du champ), puis inconnu.
    f.click("directory-server-toggle", parent="onboarding-scroll")
    f.wait(lambda: has("directory-server") and annuaire().get("server_open") is True, "saisie du serveur non dépliée")
    saisir("directory-server", "matrix.org", parent="onboarding-scroll")
    f.click("directory-browse", parent="onboarding-scroll")
    f.wait(lambda: annuaire().get("browsed") == "matrix.org" and annuaire().get("entries") == 1, "annuaire matrix.org absent")
    action = attendre(DIR, "browse", "parcours non enregistré")
    assert action["server"] == "matrix.org", action
    capture("09-matrix-org")
    saisir("directory-server", "https://inconnu.example/", parent="onboarding-scroll")
    f.click("directory-browse", parent="onboarding-scroll")
    f.wait(lambda: has("directory-error") and annuaire().get("browsed") == "inconnu.example", "échec distant non affiché")
    saisir("directory-server", "", parent="onboarding-scroll")
    f.click("directory-browse", parent="onboarding-scroll")
    f.wait(lambda: annuaire().get("entries") == 5 and annuaire().get("browsed") == "", "retour à son serveur absent")
    f.wait(lambda: annuaire().get("server_open") is False and not has("directory-server"), "saisie du serveur restée dépliée")

    # Retour : d'abord aux trois choix, puis au profil ; et retour à
    # Rejoindre (nom inchangé : rien à envoyer).
    noms = sum(1 for l in json_lines(f.profile / ONB) if l["action"] == "name")
    f.click("onboarding-back")
    f.wait(lambda: etat().get("step") == "join" and etat().get("join_view") == "menu", "Retour ne ramène pas aux choix")
    f.click("onboarding-back")
    f.wait(lambda: etat().get("step") == "profile", "retour au profil absent")
    f.click("onboarding-next")
    f.wait(lambda: etat().get("step") == "join" and etat().get("join_view") == "menu", "retour à Rejoindre absent")
    assert sum(1 for l in json_lines(f.profile / ONB) if l["action"] == "name") == noms, "nom renvoyé sans changement"

    # Créer mon espace : la fenêtre d'ajout s'ouvre au-dessus, onglet Créer.
    f.click("onboarding-choice-create", parent="onboarding-scroll")
    attendre(ONB, "create-space", "création d'espace non demandée")
    f.wait(lambda: (f.status().get("add_space") or {}).get("tab") == "create", "fenêtre de création absente")
    capture("10-create-space")
    f.click("add-space-close")
    f.wait(lambda: f.status().get("add_space") is None, "fenêtre de création restée ouverte")
    assert has("onboarding-card"), "assistant fermé avec la fenêtre de création"

    # Terminer.
    f.click("onboarding-finish")
    attendre(ONB, "finish", "fin non enregistrée")
    f.wait(lambda: f.status().get("onboarding") is None and not has("onboarding-card"), "assistant toujours ouvert")
    capture("11-done")

    # Découvrir reprend le même annuaire.
    commande("open-discover")
    f.wait(
        lambda: has("directory-address") and has("directory-search") and has("directory-entry-0"),
        "Découvrir sans annuaire",
    )
    capture("12-discover")
    print("OK accueil FR : clé, échec, fichier, téléphone, profil, adresse, demande, annuaire distant, création, Découvrir", flush=True)


def json_lines(chemin):
    if not chemin.exists():
        return []
    return [json.loads(l) for l in chemin.read_text().splitlines() if l.strip()]


def anglais(window, process, log, destination):
    f, has, etat, annuaire, capture, attendre, saisir, commande = outils(
        window, process, log, destination, "-en"
    )
    f.wait(lambda: etat().get("key") and has("onboarding-key"), "English key missing")
    capture("01-security")
    f.click("onboarding-key-confirm", parent="onboarding-scroll")
    f.click("onboarding-next")
    f.wait(lambda: etat().get("step") == "profile", "English profile missing")
    capture("05-profile")
    f.click("onboarding-next")
    f.wait(lambda: etat().get("step") == "join" and has("onboarding-choice-discover"), "English join missing")
    capture("06-join")
    f.click("onboarding-choice-discover", parent="onboarding-scroll")
    f.wait(lambda: has("directory-entry-0"), "English directory missing")
    capture("06-discover")
    print("OK accueil EN : sécurité, profil, rejoindre", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    DESTINATION.mkdir(parents=True, exist_ok=True)
    KEY_FILE.unlink(missing_ok=True)
    os.environ["SION_GPUI_TEST_EXPORT_PATH"] = str(KEY_FILE)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    ui.run_scenario(binary, DESTINATION, "parity-onboarding", exercise=francais)
    ui.run_scenario(binary, DESTINATION, "parity-onboarding-en", exercise=anglais)
