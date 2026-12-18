#!/usr/bin/env python3
"""Bouton Accueil : les salons rangés dans aucun Espace rejoint.

- Sans salon hors Espace (`parity-rail`), la barre des Espaces reste celle
  d'avant : pas de maison.
- Avec deux salons hors Espace (`parity-home`), la maison apparaît avant le
  bouton MP, porte la somme de leurs non-lus, et son clic liste ces deux
  salons-là seulement. Son « + » ouvre Découvrir (annuaire public).
Aucun compte ni serveur réel : scénarios du binaire de développement.
"""
import argparse
import importlib.util
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def _module(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ui = _module("gpui_ui", "build-scripts/check-gpui-ui.py")
feedback = _module("feedback", "build-scripts/check-gpui-feedback.py")

ESPACE = "!preview-space:sion.test"
JARDIN = "!preview-home-jardin:sion.test"
MATRIX = "!preview-home-matrix:sion.test"
GENERAL = "!preview-0:sion.test"


def _ligne(layout, room):
    return f"channel-row-{room}" in layout or f"compact-room-{room}" in layout


def sans_salon_libre(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: f"space-{ESPACE}" in f.load("preview-layout.json"), "icône d'espace absente")
    f.wait(lambda: "direct-messages" in f.load("preview-layout.json"), "bouton MP absent")
    assert "home" not in f.load("preview-layout.json"), (
        "maison affichée alors qu'aucun salon n'est hors Espace"
    )


def accueil(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    layout = lambda: f.load("preview-layout.json")
    links = lambda: f.load("preview-interactions.json")["links"]
    f.wait(lambda: "home" in layout(), "maison absente malgré deux salons hors Espace")
    f.wait(lambda: "home-badge" in layout(), "pastille de l'Accueil absente")
    home, dm = f.bounds("home"), f.bounds("direct-messages")
    assert home[0] + home[2] <= dm[0], f"la maison doit précéder le bouton MP : {home} / {dm}"
    assert "home-selected" not in layout(), "maison sélectionnée alors qu'un Espace est actif"
    assert not _ligne(layout(), JARDIN), "un salon hors Espace s'affiche dans l'Espace"
    f.capture("home-badge")

    f.click("home")
    f.wait(lambda: links()["active_space"] is None, "le clic sur la maison n'ouvre pas l'Accueil")
    f.wait(lambda: "home-selected" in layout(), "repère de sélection de la maison absent")
    f.wait(lambda: _ligne(layout(), JARDIN) and _ligne(layout(), MATRIX),
           "les salons hors Espace manquent à l'Accueil")
    assert not _ligne(layout(), GENERAL), "l'Accueil liste un salon de l'Espace"
    f.capture("home-open")

    discover = "home-discover" if "home-discover" in layout() else "compact-discover"
    assert discover in layout(), "le « + » de l'Accueil est absent"
    f.click(discover)
    f.wait(lambda: links()["discover"], "le « + » de l'Accueil n'ouvre pas Découvrir")
    f.capture("home-discover")
    f.key("Escape")
    f.wait(lambda: not links()["discover"], "Découvrir ne se ferme pas")

    f.click(f"space-{ESPACE}")
    f.wait(lambda: links()["active_space"] == ESPACE, "retour à l'Espace impossible")
    f.wait(lambda: "home-selected" not in layout(), "la maison reste sélectionnée")
    assert "home" in layout(), "la maison disparaît en quittant l'Accueil"
    f.wait(lambda: _ligne(layout(), GENERAL), "les salons de l'Espace ne reviennent pas")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--destination", type=Path, default=ROOT / "sion-gpui/artifacts/home")
    args = parser.parse_args()
    if not args.binary.is_file():
        parser.error("Construire le binaire avant ce contrôle")
    args.destination.mkdir(parents=True, exist_ok=True)
    ui.run_scenario(args.binary.resolve(), args.destination, "parity-rail",
                    exercise=sans_salon_libre)
    ui.run_scenario(args.binary.resolve(), args.destination, "parity-home",
                    exercise=accueil)
    print("OK Accueil : salons hors Espace, pastille et Découvrir", flush=True)


if __name__ == "__main__":
    main()
