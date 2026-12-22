#!/usr/bin/env python3
"""Exercise the Updates, Tools, Diagnostics and Backup sections of the settings
window (Tauri's Advanced page) on the private display and a disposable profile.

Installer/network/export dialogs are simulated. Cache purge uses the production
backend, only inside this fixture's temporary profile. No account or audio.
"""
import importlib.util
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def advanced():
        return f.status()["advanced"]

    def show(name):
        f.wait(lambda: name in f.load("preview-layout.json"), f"Contrôle absent : {name}")
        for _ in range(140):
            b, p = f.bounds(name), f.bounds("settings-scroll-area")
            if p[1]+4 <= b[1] and b[1]+b[3] <= p[1]+p[3]-4:
                return b
            f.point(p[0]+p[2]/2, p[1]+p[3]/2)
            f.xdo("click", 5 if b[1] > p[1]+4 else 4)
            time.sleep(.07)
        raise AssertionError(f"Contrôle inaccessible : {name}")

    def go(section):
        """Ouvre une rubrique de la fenêtre Paramètres par sa navigation (que
        la molette fait défiler dans une petite fenêtre)."""
        name = "settings-nav-"+section
        for _ in range(40):
            b, area = f.bounds(name), f.bounds("settings-nav-area")
            if area[1] <= b[1] and b[1]+b[3] <= area[1]+area[3]:
                break
            f.point(area[0]+area[2]/2, area[1]+area[3]/2)
            f.xdo("click", 5 if b[1] > area[1] else 4)
            time.sleep(.1)
        time.sleep(.2)
        for _ in range(3):
            f.click(name)
            try:
                f.wait(lambda: (f.status()["settings"] or {}).get("section") == section, "")
                time.sleep(.3)
                return
            except AssertionError:
                pass
        raise AssertionError(f"Rubrique non ouverte : {section}")

    def click(name):
        response = f.profile/"preview-advanced-action.json"
        if name in {"advanced-diagnostic-mode", "advanced-diagnostic", "settings-apply-yt-dlp", "advanced-ytdlp-versions", "advanced-ytdlp-install", "advanced-llama-versions"}:
            # Un clic peut tomber pendant une trame de redessin (Lavapipe) :
            # on le rejoue tant que la réponse n'est pas publiée. L'assertion
            # reste la même, seul le clic est réessayé.
            for attempt in range(3):
                before = response.stat().st_mtime_ns if response.exists() else 0
                show(name)
                f.click(name)
                try:
                    f.wait(lambda: response.exists() and response.stat().st_mtime_ns > before, "Réponse de l’action non reçue")
                    return
                except AssertionError:
                    if attempt == 2:
                        raise
                    time.sleep(.2)
        else:
            show(name)
            f.click(name)

    def completed():
        f.wait(lambda: not advanced()["busy"], "Opération restée occupée")

    def type_field(name, text):
        # xdotool type perd parfois une touche sous Lavapipe : on recommence la
        # saisie (jamais l'assertion) jusqu'à ce que le champ publié corresponde.
        for attempt in range(4):
            # `import -window` (captures) peut retirer le focus X : sans lui,
            # le clic active la fenêtre mais le champ ne reçoit pas la frappe.
            f.xdo("windowfocus", window)
            show(name)
            f.click(name)
            f.click(name)
            time.sleep(.12)
            f.key("ctrl+a")
            f.xdo("type", "--window", window, "--clearmodifiers", "--delay", "1", text)
            try:
                f.wait(lambda: f.status()["fields"].get("yt-dlp") == text,
                       "Saisie yt-dlp incomplète")
                return
            except AssertionError:
                try:
                    observed = f.status()["fields"].get("yt-dlp")
                except Exception:
                    observed = "<illisible>"
                print(f"saisie yt-dlp, essai {attempt + 1} : {observed!r}", flush=True)
                time.sleep(.15)
        raise AssertionError("Saisie yt-dlp impossible après quatre essais")

    # La page Avancé de Tauri est découpée en quatre rubriques. Le module vidéo
    # n'a de carte qu'en panne, la reprise 2.0 que si un profil 2.0 reste à
    # reprendre, et les comptes-rendus vivent sur la page Modèles.
    content = None
    for section, cards in (("updates", ["update"]), ("tools", ["tts", "yt-dlp", "models"]),
                           ("diagnostic", ["diagnostic"]), ("storage", ["purge"])):
        go(section)
        f.wait(lambda: advanced() is not None and not advanced()["busy"], f"{section} ne charge pas ses données")
        f.wait(lambda: all(f"advanced-{card}-card" in f.load("preview-layout.json") for card in cards),
               f"Cartes absentes de la rubrique {section}")
        time.sleep(.3)
        geometry = f.load("preview-layout.json")
        content = geometry["settings-content"]
        tops = [geometry[f"advanced-{card}-card"][1] for card in cards]
        assert tops == sorted(tops), f"Ordre des cartes différent de Tauri : {section}"
        for name in cards:
            b = geometry[f"advanced-{name}-card"]
            assert b[2] <= content[2]+1 and b[3] > 40, f"Carte écrasée ou débordante : {name} {b}"
        f.capture(f"advanced-{section}")

    go("diagnostic")

    click("advanced-diagnostic-mode")
    completed()
    assert advanced()["data"]["diagnostic"]["actif"], "Diagnostic non activé"
    assert advanced()["data"]["video_module"]["ok"], "Action diagnostic efface l’état du module"
    assert set(advanced()["data"]["tools"]) == {"yt-dlp"}, "Outil non supprimé"
    click("advanced-diagnostic-reports")
    click("advanced-diagnostic")
    completed()
    assert f.load("preview-advanced-action.json")["fields"]["reports"], "Choix des rapports non transmis"
    f.capture("advanced-diagnostic")
    click("advanced-diagnostic-mode")
    completed()
    assert not advanced()["data"]["diagnostic"]["actif"], "Diagnostic non désactivé"
    # Module vidéo en état de marche : aucune carte, ni champ ffmpeg.
    go("tools")
    layout = f.load("preview-layout.json")
    assert "advanced-video-module-card" not in layout, "Carte du module vidéo affichée alors qu’il fonctionne"
    assert "advanced-tauri-import-card" not in layout, "Reprise 2.0 proposée sans profil 2.0 à reprendre"
    assert "advanced-summary-card" not in layout, "Doublon des comptes-rendus encore dans Avancé"
    assert "advanced-path-ffmpeg" not in layout, "Champ ffmpeg encore tracé"
    assert "settings-pick-ffmpeg" not in layout, "Bouton Parcourir ffmpeg encore tracé"
    assert "ffmpeg" not in f.status()["fields"], "Champ ffmpeg encore exposé"

    # yt-dlp lisible d'un coup d'œil : un état, l'origine, une seule action.
    # Le chemin personnalisé est replié tant qu'il est vide.
    assert advanced()["ytdlp_state"] == "installed", advanced()["data"]["tools"]
    assert "advanced-path-yt-dlp" not in layout, "Chemin personnalisé déplié par défaut"
    assert "advanced-ytdlp-install" not in layout, "Installer proposé sans savoir s’il manque une mise à jour"
    show("advanced-ytdlp-state")
    f.capture("advanced-ytdlp-installed")
    # Connexion aux sites : profil neuf, aucun profil retenu, donc ni
    # interrupteur ni « Oublier », juste la ligne vide.
    show("settings-video-sites")
    layout = f.load("preview-layout.json")
    assert not [k for k in layout if k.startswith("settings-video-site-")], "Site retenu dans un profil neuf"
    assert layout["advanced-yt-dlp-card"][1] < layout["settings-video-sites"][1], "Connexion aux sites avant yt-dlp"
    f.capture("advanced-video-sites")
    click("advanced-ytdlp-versions")
    completed()
    assert advanced()["data"]["tools"]["yt-dlp"]["latest"] == "2026.02.01"
    f.wait(lambda: advanced()["ytdlp_state"] == "outdated", "Retard de version non annoncé")
    show("advanced-ytdlp-install")
    f.capture("advanced-ytdlp-outdated")
    click("advanced-ytdlp-install")
    completed()
    assert "simulée" in advanced()["error"], "Échec d’installation non affiché"
    assert advanced()["ytdlp_state"] == "outdated", "Un échec annonce une version à jour"
    show("advanced-feedback-yt-dlp")
    f.capture("advanced-install-error")
    click("advanced-ytdlp-install")
    completed()
    assert advanced()["error"] is None, "Erreur non effacée après nouvel essai"
    assert advanced()["data"]["settings_message"], "Succès absent"
    f.wait(lambda: advanced()["ytdlp_state"] == "current", "Mise à jour sans état « À jour »")
    assert advanced()["data"]["tools"]["yt-dlp"]["source"] == "managed"
    assert f.load("preferences.json")["ytdlp_path"] == "", "Installation modifie le chemin"
    assert advanced()["data"]["diagnostic"]["rapports"] == 1, "Installation efface le diagnostic"
    show("advanced-ytdlp-state")
    f.capture("advanced-installed")

    def apply_ytdlp():
        # Saisie + bouton forment une seule action observable : sous Lavapipe,
        # un redessin peut réinitialiser le champ entre les deux clics. On
        # rejoue la paire, jamais l'assertion de persistance.
        for attempt in range(3):
            type_field("advanced-path-yt-dlp", "/fixture/yt-dlp")
            click("settings-apply-yt-dlp")
            try:
                f.wait(lambda: f.load("preferences.json")["ytdlp_path"] == "/fixture/yt-dlp",
                       "Chemin non enregistré par le bouton")
                return
            except AssertionError:
                if attempt == 2:
                    raise
                time.sleep(.2)

    # Chemin personnalisé : se déplie à la demande et reste ouvert tant qu'il
    # est réglé.
    click("advanced-ytdlp-custom")
    f.wait(lambda: advanced()["flags"].get("ytdlp-custom") is True, "Chemin personnalisé non déplié")
    apply_ytdlp()
    completed()
    assert f.load("preferences.json")["ytdlp_path"] == "/fixture/yt-dlp", "Chemin non enregistré par le bouton"
    f.wait(lambda: f.status()["fields"].get("yt-dlp") == "/fixture/yt-dlp", "Le champ perd le chemin enregistré")
    show("settings-reset-yt-dlp")
    time.sleep(.3)
    f.capture("advanced-ytdlp-custom")
    # Only the cache operation is real; all files belong to the fixture.
    preserve = ["matrix/keep", "models/keep", "voice-cues/keep", "backgrounds/keep", "cache/imports/keep"]
    for name in preserve+["cache/media/remove"]:
        path = f.profile/name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"fixture")
    original_preferences = (f.profile/"preferences.json").read_bytes()
    go("storage")

    def open_purge():
        # `preview-layout.json` conserve les clés des contrôles déjà rendus :
        # sa seule présence ne prouve pas que la confirmation est ouverte. On
        # lit l'état réel (`flags["purge-confirm"]`) avant de cliquer.
        for _ in range(3):
            if advanced()["flags"].get("purge-confirm") is not True:
                click("advanced-purge")
            try:
                f.wait(lambda: advanced()["flags"].get("purge-confirm") is True,
                       "Confirmation de purge absente")
                return
            except AssertionError:
                time.sleep(.15)
        raise AssertionError("Confirmation de purge inaccessible")

    def confirm_purge():
        # La purge est asynchrone : le clic peut être perdu, et l'état « busy »
        # peut retomber avant la fin de la suppression. On réessaie le clic
        # tant que rien n'a bougé, puis on attend la disparition réelle.
        target = f.profile/"cache/media/remove"
        for _ in range(3):
            click("advanced-purge-confirm")
            try:
                f.wait(lambda: advanced()["flags"].get("purge-confirm") is not True,
                       "Confirmation restée ouverte")
            except AssertionError:
                continue
            deadline = time.monotonic() + 3
            while time.monotonic() < deadline:
                if advanced()["busy"] or not target.exists():
                    return
                time.sleep(.05)
            if target.exists():
                open_purge()

    open_purge()
    assert (f.profile/"cache/media/remove").exists(), "Purge sans confirmation"
    click("advanced-purge-cancel")
    f.wait(lambda: advanced()["flags"].get("purge-confirm") is not True,
           "Annuler ne referme pas la confirmation")
    assert (f.profile/"cache/media/remove").exists(), "Annuler déclenche la purge"
    open_purge()
    confirm_purge()
    completed()
    f.wait(lambda: not (f.profile/"cache/media/remove").exists(), "Cache non vidé")
    assert all((f.profile/name).read_bytes() == b"fixture" for name in preserve), "Purge retire des données conservées"
    assert (f.profile/"preferences.json").read_bytes() == original_preferences, "Préférences modifiées par la purge"
    assert not advanced()["flags"]["purge-confirm"], "Confirmation restée ouverte"
    show("advanced-feedback-purge")
    f.capture("advanced-purged")
    # Fenêtre étroite : chaque contrôle reste dans la colonne de contenu.
    f.xdo("windowsize", window, 950, 650)
    f.wait(lambda: f.bounds("settings-panel")[3] < 650, "La fenêtre étroite n’a pas été rendue")
    # La navigation doit avoir repris sa place dans la fenêtre redimensionnée
    # avant de viser une rubrique : un clic sur l'ancienne position tomberait
    # sur le fond et fermerait la fenêtre.
    def settled():
        layout = f.load("preview-layout.json")
        panel, nav = layout["settings-panel"], layout["settings-nav-area"]
        return panel[0] <= nav[0] and nav[1]+nav[3] <= panel[1]+panel[3]
    f.wait(settled, "Navigation non recalée après redimensionnement")
    time.sleep(.5)
    for section, names in (("diagnostic", ["advanced-diagnostic-mode", "advanced-diagnostic"]),
                           ("tools", ["advanced-ytdlp-state", "advanced-models"]),
                           ("storage", ["advanced-purge"]),
                           ("layout", ["settings-disposition-sidebar-mode", "module-members-toggle", "size-right-plus"])):
        go(section)
        for name in names:
            show(name)
            b, p = f.bounds(name), f.bounds("settings-content")
            assert p[0]-1 <= b[0] and b[0]+b[2] <= p[0]+p[2]+1, f"Contrôle débordant en fenêtre étroite : {name}"
    f.capture("advanced-narrow")
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print("OK Avancé : quatre rubriques, diagnostic/rapports, chemins saisis/bouton/Entrée et remise à zéro, versions, erreur et nouvel essai simulés ; purge réelle isolée, données préservées et fenêtre étroite", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/advanced-nov8"
    destination.mkdir(parents=True, exist_ok=True)
    feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-settings", exercise=exercise)
