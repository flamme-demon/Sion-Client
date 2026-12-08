#!/usr/bin/env python3
"""Refuse les avertissements de compilation de NOS crates GPUI.

`run-gpui.sh --check` (debug) et `--test` passent par ici, et tout profil
release (`--check`, `--test`, `--build-only`, paquet) active la même garde :
la sortie cargo est relue et tout `warning` attribuable à `sion-gpui`,
`sion-matrix` ou `sion-video` fait échouer la commande. Le build de
développement (`run-gpui.sh` sans option) reste permissif : un `unused`
transitoire ne doit pas interrompre une édition.

Ce qui est ignoré, volontairement :
- le code vendoré (`vendor/`, `sion-gpui/vendor/`, `src-tauri/vendor/`) ;
- les avertissements de build scripts (`warning: webrtc-sys@0.3.49: ...`) et
  les rapports de compatibilité future de cargo, qui n'ont pas de `-->` ;
- CUDA_HOME (inoffensif, documenté) et `proc-macro-error2` (dépendance tierce).

La sortie est lue en couleur ou non : en CI cargo colore (`warning` entouré de
codes ANSI), ce qui rendait la garde aveugle jusqu'à la 2.1.0-beta.4. Les
en-têtes avec code (`warning[E0133]: ...`) comptent comme les autres.

Usage :
    python3 build-scripts/check-gpui-warnings.py --log /tmp/cargo.log
Sortie : 0 si propre, 1 si un avertissement nous appartient, 2 si la log est
illisible.
"""
import argparse
import re
import sys
from pathlib import Path

OURS = ("sion-gpui", "sion-matrix", "sion-video")
SUMMARY = re.compile(r"^warning: `(?P<crate>[A-Za-z0-9_-]+)` .*generated (?P<count>\d+) warnings?")
HEADER = re.compile(r"^warning(\[[A-Za-z0-9_]+\])?: ")
# Séquences de couleur (CSI) et liens OSC 8 que cargo émet avec
# `CARGO_TERM_COLOR=always`, comme sur les runners GitHub.
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\]8;[^\x1b\x07]*(?:\x1b\\|\x07)")


def blocks(lines):
    """Découpe la sortie cargo en blocs d'avertissement (en-tête + corps)."""
    current = None
    for line in lines:
        if HEADER.match(line) or line.startswith("error"):
            if current:
                yield current
            current = [line] if HEADER.match(line) else None
            if current is None:
                yield None
            continue
        if current is not None:
            current.append(line)
    if current:
        yield current


def attribute(path):
    """Crate propriétaire d'un chemin de diagnostic, None si vendoré/tiers."""
    path = path.replace("\\", "/")
    if "/vendor/" in path or path.startswith("vendor/"):
        return None
    if "sion-matrix/src/" in path:
        return "sion-matrix"
    if "crates/sion-video/" in path:
        return "sion-video"
    # `src/../../src-tauri/src/*.rs` : module partagé compilé DANS sion-gpui.
    if path.startswith("src/") or "/sion-gpui/src/" in path:
        return "sion-gpui"
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--log", required=True, help="sortie cargo capturée")
    args = parser.parse_args()
    try:
        text = Path(args.log).read_text(errors="replace")
    except OSError as error:
        print(f"check-gpui-warnings : log illisible : {error}", file=sys.stderr)
        return 2

    lines = [ANSI.sub("", line) for line in text.splitlines()]
    found = {crate: [] for crate in OURS}
    summaries = {}
    unattributed = {crate: 0 for crate in OURS}
    for block in blocks(lines):
        if block is None:
            continue
        header = block[0]
        summary = SUMMARY.match(header)
        if summary:
            crate = summary.group("crate")
            if crate in OURS:
                summaries[crate] = summaries.get(crate, 0) + int(summary.group("count"))
            continue
        path = None
        for line in block:
            stripped = line.strip()
            if stripped.startswith("--> "):
                path = stripped[4:].split(":")[0]
                break
        if path is None:
            continue
        crate = attribute(path)
        if crate is None:
            continue
        location = next((line.strip() for line in block if line.strip().startswith("--> ")), "")
        found[crate].append((header.strip(), location))

    total = 0
    for crate in OURS:
        entries = found[crate]
        expected = summaries.get(crate)
        # Filet : une ligne de résumé sans aucun bloc attribuable (avertissement
        # sans `-->`, ou chemin inconnu) est un échec, pas un succès. On ne
        # compare pas les comptes : cargo compte les doublons de cibles
        # (`generated 28 warnings (16 duplicates)`) alors que la sortie
        # n'imprime chaque bloc qu'une fois.
        if expected is not None and not entries:
            unattributed[crate] = expected
        total += len(entries) + unattributed[crate]

    if not total:
        print(
            "OK aucun avertissement dans sion-gpui, sion-matrix ou sion-video"
            + (f" ({', '.join(f'{c} {n}' for c, n in summaries.items())} répertoriés)" if summaries else "")
        )
        return 0

    print("ÉCHEC : avertissements dans nos crates (corrigés ou classés, jamais ignorés) :", file=sys.stderr)
    for crate in OURS:
        if not found[crate] and not unattributed[crate]:
            continue
        for header, location in found[crate]:
            print(f"  [{crate}] {header} {location}", file=sys.stderr)
        if unattributed[crate]:
            print(
                f"  [{crate}] {unattributed[crate]} avertissement(s) non attribué(s) "
                "(voir la sortie cargo complète)",
                file=sys.stderr,
            )
    print(
        "\nAstuce : SION_ALLOW_WARNINGS=1 bash build-scripts/run-gpui.sh --check "
        "pour une itération en cours (jamais en CI).",
        file=sys.stderr,
    )
    return 1


if __name__ == "__main__":
    sys.exit(main())
