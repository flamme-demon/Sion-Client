#!/usr/bin/env python3
"""Liens d'invitation ouverts par le système (deep_links.rs, incoming_links.rs).

Chaque essai lance un vrai second Sion sur le profil d'une fenêtre d'aperçu
(`SION_GPUI_DATA_DIR`), comme le navigateur le fait avec un lien `matrix:` ou
`sion:`. Ce second processus doit confier le lien à la fenêtre ouverte et
s'arrêter aussitôt.

`workspace` : salon rejoint (on y va), espace rejoint (on y va), salon
inconnu (Découvrir s'ouvre, « Rejoindre » prérempli, rien n'est rejoint sans
clic), lien d'utilisateur refusé (bandeau d'erreur), relancement sans lien
(simple réveil).

`login` : le lien attend la connexion, sur disque et dans un rappel de
l'écran ; « Oublier » l'efface. Reçu à nouveau, il traverse l'inscription
et la validation du compte puis s'ouvre dans Découvrir.

À lancer sous Xvfb privé, son coupé :
    python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-links.py
"""
import importlib.util
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "src-tauri/target/debug/sion-gpui"


def module(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


ui = module("gpui_ui", "build-scripts/check-gpui-ui.py")
feedback = module("feedback", "build-scripts/check-gpui-feedback.py")
login = module("login", "build-scripts/check-gpui-login.py")


def launch(profile, *args):
    """Second lancement sur le profil de la fenêtre ouverte."""
    # Dossiers Tauri vides : un lancement hors aperçu ne doit jamais voir la
    # vraie session du client 2.0, même si le verrou le renvoie tout de suite.
    tauri = Path(profile) / "tauri-vide"
    (tauri / "data").mkdir(parents=True, exist_ok=True)
    (tauri / "webview").mkdir(parents=True, exist_ok=True)
    env = dict(
        os.environ,
        SION_GPUI_DATA_DIR=str(profile),
        SION_TAURI_DATA_DIR=str(tauri / "data"),
        SION_TAURI_WEBVIEW_DIR=str(tauri / "webview"),
    )
    started = time.monotonic()
    result = subprocess.run([str(BINARY), *args], env=env, capture_output=True, text=True, timeout=30)
    elapsed = time.monotonic() - started
    assert result.returncode == 0, (args, result.returncode, result.stderr[-2000:])
    assert "ne répond pas" not in result.stderr and "utilise déjà" not in result.stderr, result.stderr[-2000:]
    assert elapsed < 10, ("le second lancement a traîné", args, elapsed)
    return elapsed


def outcomes(f):
    path = f.profile / "preview-links.jsonl"
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def links(f):
    return f.status()["links"]


def workspace(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "workspace" in f.load("preview-layout.json") and links(f)["joined_rooms"], "espace d'aperçu absent")
    state = links(f)
    assert state["pending"] is None, state
    room = next(r for r in state["joined_rooms"] if r != state["active_room"])
    space = state["joined_spaces"][0] if state["joined_spaces"] else None
    durations = []

    # 1. Salon rejoint : la fenêtre y va, rien ne reste en attente.
    local = room.removeprefix("!")
    durations.append(launch(f.profile, f"matrix:roomid/{local}?via=sion.test&action=join"))
    f.wait(lambda: outcomes(f)[-1:] == [{"link": f"matrix:roomid/{local}?via=sion.test&action=join", "outcome": "room"}],
           "le salon rejoint n'est pas ouvert")
    f.wait(lambda: links(f)["active_room"] == room and links(f)["pending"] is None, "le salon n'est pas devenu actif")
    assert not (f.profile / "pending-link.json").exists(), "un lien ouvert reste sur disque"
    f.capture("links-room")

    # 2. Espace rejoint, par la page Sion (lien https passé en argument).
    if space:
        lien = f"https://join.sionchat.fr/#/{space.replace('!', '%21').replace(':', '%3A')}?via=sion.test"
        durations.append(launch(f.profile, lien))
        f.wait(lambda: outcomes(f)[-1]["outcome"] == "space", "l'espace rejoint n'est pas ouvert")
        f.wait(lambda: links(f)["active_space"] == space, "l'espace n'est pas devenu actif")

    # 3. Salon inconnu : Découvrir, « Rejoindre » prérempli, aucune adhésion.
    inconnu = "sion:roomid/inconnu:sionchat.fr?via=sionchat.fr"
    durations.append(launch(f.profile, inconnu))
    f.wait(lambda: outcomes(f)[-1] == {"link": inconnu, "outcome": "discover"}, "Découvrir ne s'ouvre pas")
    f.wait(lambda: links(f)["discover"] and links(f)["address"] == inconnu, "le lien n'est pas dans « Rejoindre »")
    actions = f.profile / "preview-directory-actions.jsonl"
    assert not actions.exists() or "address" not in actions.read_text(), "un lien a rejoint sans clic"
    f.wait(lambda: "directory-address-join" in f.load("preview-layout.json"), "bouton Rejoindre absent")
    f.capture("links-discover")
    f.click("directory-address-join")
    f.wait(lambda: actions.exists() and any(json.loads(l).get("target") == inconnu
                                             for l in actions.read_text().splitlines()),
           "« Rejoindre » n'envoie pas le lien reçu")

    # 3 bis. Salon rejoint pendant que Découvrir est ouvert : le salon passe
    # devant et Découvrir se ferme, sinon il le cacherait.
    autre = next(r for r in links(f)["joined_rooms"] if r != links(f)["active_room"])
    lien_autre = f"matrix:roomid/{autre.removeprefix('!')}?via=sion.test"
    durations.append(launch(f.profile, lien_autre))
    f.wait(lambda: outcomes(f)[-1] == {"link": lien_autre, "outcome": "room"},
           "le salon rejoint ne s'ouvre pas depuis Découvrir")
    f.wait(lambda: links(f)["active_room"] == autre and not links(f)["discover"],
           "Découvrir reste ouvert devant le salon")

    # 4. Lien d'utilisateur : refusé, bandeau d'erreur, rien en attente.
    durations.append(launch(f.profile, "matrix:u/@quelquun:sionchat.fr"))
    f.wait(lambda: outcomes(f)[-1]["outcome"] == "rejected", "un lien d'utilisateur n'est pas refusé")
    f.wait(lambda: "global-error" in f.load("preview-layout.json"), "pas de bandeau pour un lien refusé")
    assert links(f)["pending"] is None

    # 5. Relancement sans lien : la fenêtre répond, rien de neuf n'est ouvert.
    count = len(outcomes(f))
    durations.append(launch(f.profile))
    time.sleep(0.5)
    assert len(outcomes(f)) == count, outcomes(f)[count:]
    assert process.poll() is None, "la fenêtre s'est fermée"
    print(f"OK liens (espace de travail) : salon, espace, Découvrir prérempli puis refermé, refus, réveil ; "
          f"second lancement {max(durations):.2f} s au plus", flush=True)


def pending(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, _fields, layout, type_into, press, _inside = login.helpers(f, window)
    f.wait(lambda: "login-form" in layout(), "écran de connexion absent")
    lien = "https://join.sionchat.fr/#/%21equipe%3Asionchat.fr?via=sionchat.fr"

    # 1. Avant connexion : en attente, rappel à l'écran, sur disque.
    launch(f.profile, lien)
    f.wait(lambda: outcomes(f)[-1] == {"link": lien, "outcome": "pending"}, "le lien n'est pas mis en attente")
    f.wait(lambda: "pending-link" in layout() and links(f)["pending"] == lien, "pas de rappel du lien en attente")
    assert json.loads((f.profile / "pending-link.json").read_text())["link"] == lien
    notice, form = f.bounds("pending-link"), f.bounds("login-form")
    overlap = not (notice[1] >= form[1] + form[3] or form[1] >= notice[1] + notice[3]
                   or notice[0] >= form[0] + form[2] or form[0] >= notice[0] + notice[2])
    assert not overlap, ("le rappel couvre le formulaire", notice, form)
    time.sleep(0.3)
    f.capture("links-pending")

    # 2. « Oublier » : plus de rappel, plus de fichier.
    press("pending-link-forget", lambda: "pending-link" not in layout(), "« Oublier » ne retire pas le rappel")
    assert not (f.profile / "pending-link.json").exists(), "le lien oublié reste sur disque"

    # 3. Reçu à nouveau, il attend toute l'inscription et la validation.
    launch(f.profile, lien)
    f.wait(lambda: "pending-link" in layout(), "le second lien n'est pas rappelé")
    press("login-server-change", lambda: state()["server_edit"], "le champ du serveur ne s'ouvre pas")
    type_into("login-server-input", "sion.test")
    f.wait(lambda: state()["probe"] == "token", "sion.test n'est pas sondé")
    press("login-server-ok", lambda: not state()["server_edit"], "le champ du serveur ne se ferme pas")
    press("login-tab-register", lambda: status()["register"], "l'onglet d'inscription ne s'ouvre pas")
    login.sign_up_to_step_two(f, state, layout, type_into, press)
    type_into("register-username", "Hugo")
    type_into("register-password", "motdepasse-1")
    type_into("register-confirm", "motdepasse-1")
    press("register-next", lambda: state()["pending"], "le compte n'atteint pas la validation")
    time.sleep(0.4)
    assert links(f)["pending"] == lien and "pending-link" in layout(), "le lien est perdu pendant la validation"
    f.capture("links-pending-approval")
    (f.profile / "preview-login-approved").write_text("1")
    press("pending-check", lambda: not state()["pending"], "la validation n'est pas vue")
    f.wait(lambda: outcomes(f)[-1] == {"link": lien, "outcome": "discover"}, "le lien ne s'ouvre pas après la validation")
    f.wait(lambda: links(f)["discover"] and links(f)["address"] == lien and links(f)["pending"] is None,
           "Découvrir n'est pas prérempli après la validation")
    assert not (f.profile / "pending-link.json").exists(), "le lien ouvert reste sur disque"
    time.sleep(0.3)
    f.capture("links-after-approval")
    print("OK liens (connexion) : attente sur disque et à l'écran, oubli, inscription puis ouverture", flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS"), "lancer via run-gpui-headless.py (Xvfb privé)"
    destination = ROOT / "sion-gpui/artifacts/links"
    destination.mkdir(parents=True, exist_ok=True)
    wanted = sys.argv[1:] or ["workspace", "login"]
    for scenario, exercise in (("workspace", workspace), ("login", pending)):
        if scenario in wanted:
            target = destination / scenario
            target.mkdir(exist_ok=True)
            ui.run_scenario(BINARY, target, scenario, exercise=exercise)
