#!/usr/bin/env python3
"""La pastille d'un ESPACE ne compte que les salons que son rail affiche.

Reproduit la capture du 17/11 : un espace dont le Soundboard (`#soundboard:`,
un `m.space.child` caché du rail) a quatre messages non lus ne doit pas porter
de pastille, et la pastille d'espace doit valoir la somme des pastilles
visibles quand un salon du rail en porte. Aucun compte ni serveur réel :
scénarios `parity-unread-space*` du binaire de développement.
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
BADGE = f"space-badge-{ESPACE}"


def _pas_de_soundboard_visible(f):
    layout = f.load("preview-layout.json")
    assert "compact-room-!preview-soundboard:sion.test" not in layout
    assert "channel-row-!preview-soundboard:sion.test" not in layout, (
        "le Soundboard est listé dans le rail alors qu'il doit rester au panneau"
    )


def seulement_soundboard(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: f"space-{ESPACE}" in f.load("preview-layout.json"), "icône d'espace absente")
    f.wait(lambda: f"channel-row-!preview-0:sion.test" in f.load("preview-layout.json")
           or f"compact-room-!preview-0:sion.test" in f.load("preview-layout.json"),
           "salon actif absent du rail")
    layout = f.load("preview-layout.json")
    assert BADGE not in layout, (
        "pastille d'espace fantôme : le Soundboard caché alimente encore la somme"
    )
    _pas_de_soundboard_visible(f)
    f.capture("unread-space-soundboard-cache")


def soundboard_et_salon_visible(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: BADGE in f.load("preview-layout.json"),
           "pastille d'espace absente alors qu'un salon visible a deux non-lus")
    _pas_de_soundboard_visible(f)
    badge, tile = f.bounds(BADGE), f.bounds(f"space-{ESPACE}")
    # La pastille est ancrée au coin haut-droit de la tuile, pas ailleurs.
    assert tile[0] - 6 <= badge[0] <= tile[0] + tile[2], "pastille hors de la tuile d'espace"
    assert tile[1] - 6 <= badge[1] <= tile[1] + tile[3], "pastille hors de la tuile d'espace"
    f.capture("unread-space-salon-visible")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--destination", type=Path, default=ROOT / "sion-gpui/artifacts/unread")
    args = parser.parse_args()
    if not args.binary.is_file():
        parser.error("Construire le binaire avant ce contrôle")
    args.destination.mkdir(parents=True, exist_ok=True)
    ui.run_scenario(args.binary.resolve(), args.destination,
                    "parity-unread-space", exercise=seulement_soundboard)
    ui.run_scenario(args.binary.resolve(), args.destination,
                    "parity-unread-space-visible", exercise=soundboard_et_salon_visible)
    print("OK pastille d'espace = somme des pastilles visibles", flush=True)


if __name__ == "__main__":
    main()
