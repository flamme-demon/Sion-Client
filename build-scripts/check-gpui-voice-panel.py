#!/usr/bin/env python3
"""Vérifie les règles pures du volet Voix sans compiler l'application.

`ui/voice_panel.rs` n'est pas encore déclaré dans `ui/mod.rs` : le module ne
participe donc pas au build GPUI. Ses règles pures (limite Unicode, libellé,
choix du modèle, raisons de blocage, correspondance de surface, payloads) sont
délimitées par deux marqueurs et extraites ici dans un fichier autonome, puis
compilées par `rustc --test` — sans Cargo, sans réseau, sans GPUI.

Ce n'est pas une couverture d'intégration : le rendu, les entités GPUI et le
pont `serde_json` ne sont pas exercés. Ils le seront quand la tranche de
branchement aura déclaré le module.
"""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
SOURCE = RACINE / "sion-gpui" / "src" / "ui" / "voice_panel.rs"
DEBUT = "// ===== début règles pures (extractible pour rustc --test) ====="
FIN = "// ===== fin règles pures ====="


def extraire(source: str) -> str:
    debut = source.find(DEBUT)
    fin = source.find(FIN)
    if debut < 0 or fin < 0 or fin <= debut:
        raise SystemExit(f"marqueurs de règles pures absents de {SOURCE}")
    corps = source[debut + len(DEBUT) : fin]
    # Le fichier extrait est une racine de crate : `pub(super)` n'y a pas de
    # parent. La visibilité n'a aucune importance pour le test.
    return re.sub(r"\bpub\(super\)\s+", "pub(crate) ", corps)


def main() -> int:
    if not SOURCE.is_file():
        raise SystemExit(f"fichier absent : {SOURCE}")
    code = extraire(SOURCE.read_text(encoding="utf-8"))
    dossier = Path(tempfile.mkdtemp(prefix="sion-voice-panel-"))
    try:
        fichier = dossier / "regles.rs"
        fichier.write_text(code, encoding="utf-8")
        binaire = dossier / "regles"
        compilation = subprocess.run(
            [
                "rustc",
                "--edition",
                "2021",
                "--test",
                str(fichier),
                "-o",
                str(binaire),
            ],
            capture_output=True,
            text=True,
        )
        if compilation.returncode != 0:
            print(compilation.stdout, end="")
            print(compilation.stderr, end="")
            print("échec : les règles pures ne compilent pas")
            return compilation.returncode
        execution = subprocess.run([str(binaire)], capture_output=True, text=True)
        print(execution.stdout, end="")
        print(execution.stderr, end="")
        return execution.returncode
    finally:
        shutil.rmtree(dossier, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
