#!/usr/bin/env python3
"""Exercise Advanced settings on the private display and a disposable profile.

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
        for _ in range(100):
            b, p = f.bounds(name), f.bounds("settings-panel")
            if p[1]+130 <= b[1] and b[1]+b[3] <= p[1]+p[3]-12:
                return b
            f.point(p[0]+p[2]/2, p[1]+p[3]-40)
            f.xdo("click", 5 if b[1] > p[1]+130 else 4)
            time.sleep(.07)
        raise AssertionError(f"Contrôle inaccessible : {name}")

    def click(name):
        response = f.profile/"preview-advanced-action.json"
        before = response.stat().st_mtime_ns if response.exists() else 0
        show(name)
        f.click(name)
        if name in {"advanced-diagnostic-mode", "advanced-diagnostic", "settings-reset-ffmpeg", "settings-apply-yt-dlp", "advanced-ytdlp-versions", "advanced-ytdlp-install", "advanced-llama-versions"}:
            f.wait(lambda: response.exists() and response.stat().st_mtime_ns > before, "Réponse de l’action non reçue")

    def completed():
        f.wait(lambda: not advanced()["busy"], "Opération restée occupée")

    f.click("settings-tab-advanced")
    f.wait(lambda: advanced() is not None and not advanced()["busy"], "Avancé ne s’ouvre pas")
    cards = ["update", "diagnostic", "ffmpeg", "tts", "yt-dlp", "summary", "purge"]
    f.wait(lambda: all(f"advanced-{card}-card" in f.load("preview-layout.json") for card in cards),
           "La géométrie des cartes Avancé n’est pas encore disponible")
    geometry = f.load("preview-layout.json")
    tops = [geometry[f"advanced-{card}-card"][1] for card in cards]
    assert tops == sorted(tops), "Ordre des cartes différent de Tauri"
    for name in cards:
        b = geometry[f"advanced-{name}-card"]
        assert b[2] <= 250 and b[3] > 40, f"Carte écrasée ou débordante : {name} {b}"
    f.capture("advanced-top")

    click("advanced-diagnostic-mode")
    completed()
    assert advanced()["data"]["diagnostic"]["actif"], "Diagnostic non activé"
    assert advanced()["data"]["tools"]["ffmpeg"]["available"], "Action diagnostic efface les outils"
    click("advanced-diagnostic-reports")
    click("advanced-diagnostic")
    completed()
    assert f.load("preview-advanced-action.json")["fields"]["reports"], "Choix des rapports non transmis"
    f.capture("advanced-diagnostic")
    click("advanced-diagnostic-mode")
    completed()
    assert not advanced()["data"]["diagnostic"]["actif"], "Diagnostic non désactivé"
    click("settings-pick-ffmpeg")
    assert f.load("preview-settings-action.json") == {"action":"settings-tool-pick", "key":"ffmpeg"}
    click("advanced-path-ffmpeg")
    f.key("ctrl+a")
    f.xdo("type", "--window", window, "--clearmodifiers", "/fixture/custom ffmpeg")
    f.wait(lambda: f.status()["fields"]["ffmpeg"] == "/fixture/custom ffmpeg", "Saisie du chemin incomplète")
    f.key("Return")
    f.wait(lambda: f.load("preferences.json")["ffmpeg_path"] == "/fixture/custom ffmpeg", "Chemin saisi non mémorisé")
    completed()
    assert f.load("preferences.json")["ffmpeg_path"] == "/fixture/custom ffmpeg", "Chemin saisi non mémorisé"
    click("settings-reset-ffmpeg")
    completed()
    f.wait(lambda: f.load("preferences.json")["ffmpeg_path"] == "" and f.status()["fields"]["ffmpeg"] == "", "Chemin non réinitialisé")
    assert f.load("preferences.json")["ffmpeg_path"] == "" and f.status()["fields"]["ffmpeg"] == "", "Chemin non réinitialisé"

    click("advanced-path-yt-dlp")
    f.key("ctrl+a")
    f.xdo("type", "--window", window, "--clearmodifiers", "/fixture/yt-dlp")
    f.wait(lambda: f.status()["fields"]["yt-dlp"] == "/fixture/yt-dlp", "Saisie yt-dlp incomplète")
    click("settings-apply-yt-dlp")
    f.wait(lambda: f.load("preferences.json")["ytdlp_path"] == "/fixture/yt-dlp", "Chemin non enregistré par le bouton")
    completed()
    assert f.load("preferences.json")["ytdlp_path"] == "/fixture/yt-dlp", "Chemin non enregistré par le bouton"

    click("advanced-ytdlp-versions")
    completed()
    assert advanced()["data"]["tools"]["yt-dlp"]["latest"] == "2026.02.01"
    click("advanced-ytdlp-install")
    completed()
    assert "simulée" in advanced()["error"], "Échec d’installation non affiché"
    show("advanced-feedback-yt-dlp")
    f.capture("advanced-install-error")
    click("advanced-ytdlp-install")
    completed()
    assert advanced()["error"] is None, "Erreur non effacée après nouvel essai"
    assert advanced()["data"]["settings_message"], "Succès absent"
    assert f.load("preferences.json")["ytdlp_path"] == "/fixture/yt-dlp", "Installation modifie le chemin choisi"
    assert advanced()["data"]["diagnostic"]["rapports"] == 1, "Installation efface le diagnostic"
    show("advanced-feedback-yt-dlp")
    f.capture("advanced-installed")

    click("advanced-llama-versions")
    completed()
    assert advanced()["data"]["llama_versions"]["latest"] == "b10001"
    # Only the cache operation is real; all files belong to the fixture.
    preserve = ["matrix/keep", "models/keep", "voice-cues/keep", "backgrounds/keep", "cache/imports/keep"]
    for name in preserve+["cache/media/remove"]:
        path = f.profile/name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"fixture")
    original_preferences = (f.profile/"preferences.json").read_bytes()
    click("advanced-purge")
    assert (f.profile/"cache/media/remove").exists(), "Purge sans confirmation"
    click("advanced-purge-cancel")
    assert (f.profile/"cache/media/remove").exists(), "Annuler déclenche la purge"
    click("advanced-purge")
    click("advanced-purge-confirm")
    completed()
    assert not (f.profile/"cache/media/remove").exists(), "Cache non vidé"
    assert all((f.profile/name).read_bytes() == b"fixture" for name in preserve), "Purge retire des données conservées"
    assert (f.profile/"preferences.json").read_bytes() == original_preferences, "Préférences modifiées par la purge"
    assert not advanced()["flags"]["purge-confirm"], "Confirmation restée ouverte"
    show("advanced-feedback-purge")
    f.capture("advanced-purged")
    f.xdo("windowsize", window, 950, 650)
    f.wait(lambda: f.bounds("settings-panel")[3] < 650, "La fenêtre étroite n’a pas été rendue")
    for name in ["advanced-diagnostic-mode", "advanced-diagnostic", "advanced-path-ffmpeg", "advanced-ytdlp-install", "advanced-purge"]:
        show(name)
        b, p = f.bounds(name), f.bounds("settings-panel")
        assert p[0] <= b[0] and b[0]+b[2] <= p[0]+p[2]+1, f"Contrôle débordant en fenêtre étroite : {name}"
    f.capture("advanced-narrow")
    assert "could not find asset" not in log.read_text(), "Asset manquant"
    print("OK Avancé : ordre Sion, diagnostic/rapports, chemins saisis/bouton/Entrée et remise à zéro, versions, erreur et nouvel essai simulés ; purge réelle isolée, données préservées et fenêtre étroite", flush=True)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    destination = ROOT / "sion-gpui/artifacts/advanced-nov8"
    destination.mkdir(parents=True, exist_ok=True)
    feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-settings", exercise=exercise)
