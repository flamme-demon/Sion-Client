#!/usr/bin/env python3
"""Refuses the compilation warnings of OUR GPUI crates.

`run-gpui.sh --check` (debug) and `--test` go through here, and every release
profile (`--check`, `--test`, `--build-only`, package) turns on the same guard:
the cargo output is read again and any `warning` that belongs to `sion-gpui`,
`sion-matrix` or `sion-video` makes the command fail. The development build
(`run-gpui.sh` without an option) stays permissive: a passing `unused` must not
interrupt an edit.

Ignored on purpose:
- the vendored code (`vendor/`, `sion-gpui/vendor/`, `src-tauri/vendor/`);
- the warnings of build scripts (`warning: webrtc-sys@0.3.49: ...`) and the
  future compatibility reports of cargo, which have no `-->`;
- CUDA_HOME (harmless, documented) and `proc-macro-error2` (third-party
  dependency).

The output is read with or without colours: in CI cargo colours it (`warning`
surrounded by ANSI codes). The headers with a code (`warning[E0133]: ...`) count
like the others.

Usage: python3 build-scripts/check-gpui-warnings.py --log /tmp/cargo.log Exit
code: 0 when clean, 1 when a warning is ours, 2 when the log cannot be read.
"""
import argparse
import re
import sys
from pathlib import Path

OURS = ("sion-gpui", "sion-matrix", "sion-video")
SUMMARY = re.compile(r"^warning: `(?P<crate>[A-Za-z0-9_-]+)` .*generated (?P<count>\d+) warnings?")
HEADER = re.compile(r"^warning(\[[A-Za-z0-9_]+\])?: ")
# Colour sequences (CSI) and OSC 8 links that cargo emits with
# `CARGO_TERM_COLOR=always`, as on the GitHub runners.
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\]8;[^\x1b\x07]*(?:\x1b\\|\x07)")


def blocks(lines):
    """Cuts the cargo output into warning blocks (header + body)."""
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
    """Crate that owns a diagnostic path, None when vendored or third-party."""
    path = path.replace("\\", "/")
    if "/vendor/" in path or path.startswith("vendor/"):
        return None
    if "sion-matrix/src/" in path:
        return "sion-matrix"
    if "crates/sion-video/" in path:
        return "sion-video"
    # `src/../../src-tauri/src/*.rs`: shared module compiled INTO sion-gpui.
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
        # Safety net: a summary line without any block to attribute (warning
        # without `-->`, or unknown path) is a failure, not a success. The
        # counts are not compared: cargo counts the duplicates of the targets
        # (`generated 28 warnings (16 duplicates)`) while the output prints each
        # block only once.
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
