#!/usr/bin/env python3
"""Dépendances corrigées par Sion : version d'origine + patchs.

Chaque dossier `vendor/` listé dans `vendor-patches/vendor.toml` est le résultat
reproductible de la version publiée sur crates.io (empreinte SHA-256 vérifiée)
et des patchs `vendor-patches/<consommateur>/<crate>/*.patch`, appliqués dans l'ordre. Les
dossiers `vendor/` ne sont pas suivis par git : les scripts de build (Linux,
Windows, Android, CI) les génèrent avec `ensure` avant d'appeler cargo. Pour
corriger une dépendance, on modifie le dossier, on teste, puis `diff` en fait un
patch.

    python3 build-scripts/vendor-patches.py ensure         # pour les builds : génère ce qui manque
    python3 build-scripts/vendor-patches.py check          # dossiers == origine + patchs
    python3 build-scripts/vendor-patches.py apply [CHEMIN] # régénère (fichiers modifiés seuls)
    python3 build-scripts/vendor-patches.py diff CHEMIN    # écart actuel → nouveau patch
    python3 build-scripts/vendor-patches.py outdated       # versions plus récentes publiées
    python3 build-scripts/vendor-patches.py update [CHEMIN] [--version X]

`update` passe à la dernière version publiée et réapplique les patchs. Si l'un
d'eux ne s'applique plus, rien n'est modifié : les sources de la nouvelle
version, avec les morceaux applicables et les `.rej`, sont posées dans
target/vendor-port/ pour porter le patch, ou le retirer si l'amont a corrigé.

`apply` n'écrit que les fichiers dont le contenu change : les dates des autres
sont conservées, cargo ne recompile donc pas ce qui n'a pas bougé.

`ensure` lit seulement le tampon `.sion-vendor.json` de chaque dossier : si
l'entrée du manifeste et les patchs n'ont pas changé depuis la génération, il ne
touche à rien, même aux fichiers modifiés à la main pendant la mise au point
d'un patch. Sinon il régénère comme `apply`, après avoir copié dans
target/vendor-backup/ les fichiers modifiés à la main depuis la génération.
"""

import argparse
import filecmp
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "vendor-patches" / "vendor.toml"
CACHE = Path(os.environ.get("SION_VENDOR_CACHE", Path.home() / ".cache" / "sion-vendor"))
# Tampon de génération, dans chaque dossier : empreinte des entrées et SHA-256
# des fichiers générés. Ignoré par check, apply et diff.
STAMP = ".sion-vendor.json"


def load():
    data = tomllib.loads(MANIFEST.read_text())
    return data["crate"]


def crate_bytes(entry):
    """Archive .crate d'origine : cache cargo, cache local, sinon crates.io."""
    name = f"{entry['name']}-{entry['version']}.crate"
    candidates = list((Path.home() / ".cargo" / "registry" / "cache").glob(f"*/{name}"))
    candidates.append(CACHE / name)
    for candidate in candidates:
        if candidate.is_file():
            data = candidate.read_bytes()
            if hashlib.sha256(data).hexdigest() == entry["sha256"]:
                return data
    url = f"https://static.crates.io/crates/{entry['name']}/{name}"
    request = urllib.request.Request(url, headers={"User-Agent": "sion-vendor-patches"})
    with urllib.request.urlopen(request, timeout=120) as response:
        data = response.read()
    digest = hashlib.sha256(data).hexdigest()
    if digest != entry["sha256"]:
        raise SystemExit(f"{name} : empreinte {digest} au lieu de {entry['sha256']}")
    CACHE.mkdir(parents=True, exist_ok=True)
    (CACHE / name).write_bytes(data)
    return data


def extract(entry, destination):
    prefix = f"{entry['name']}-{entry['version']}/"
    with tarfile.open(fileobj=io.BytesIO(crate_bytes(entry)), mode="r:gz") as archive:
        for member in archive.getmembers():
            if not member.name.startswith(prefix) or member.issym() or member.islnk():
                continue
            relative = member.name[len(prefix):]
            if not relative or ".." in Path(relative).parts:
                continue
            target = destination / relative
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
            elif member.isfile():
                target.parent.mkdir(parents=True, exist_ok=True)
                source = archive.extractfile(member)
                if source is None:
                    continue
                target.write_bytes(source.read())
                target.chmod(0o755 if member.mode & 0o111 else 0o644)
    for relative in entry.get("remove", []):
        target = destination / relative
        if target.is_dir():
            shutil.rmtree(target)
        elif target.exists():
            target.unlink()


def patches(entry):
    directory = ROOT / entry["patches"]
    return sorted(directory.glob("*.patch")) if directory.is_dir() else []


def build(entry, destination):
    """Origine + patchs dans `destination` (vide)."""
    extract(entry, destination)
    for patch in patches(entry):
        result = subprocess.run(
            ["git", "apply", "--whitespace=nowarn", "-p1", str(patch)],
            cwd=destination, capture_output=True, text=True,
        )
        if result.returncode != 0:
            raise SystemExit(f"{patch.relative_to(ROOT)} ne s'applique pas sur "
                             f"{entry['name']} {entry['version']} :\n{result.stderr}")


def files(directory):
    out = {}
    for path in directory.rglob("*"):
        relative = path.relative_to(directory)
        if path.is_file() and "target" not in relative.parts[:1] and relative.as_posix() != STAMP:
            out[relative.as_posix()] = path
    return out


def fingerprint(entry):
    """Empreinte de ce qui détermine le contenu généré : l'entrée du manifeste
    et les patchs (fins de ligne normalisées, identique sous Windows)."""
    digest = hashlib.sha256(json.dumps(entry, sort_keys=True).encode())
    for patch in patches(entry):
        digest.update(b"\0" + patch.name.encode() + b"\0")
        digest.update(patch.read_bytes().replace(b"\r\n", b"\n"))
    return digest.hexdigest()


def file_digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def read_stamp(target):
    try:
        stamp = json.loads((target / STAMP).read_text())
    except (OSError, ValueError):
        return None
    return stamp if isinstance(stamp, dict) else None


def write_stamp(entry, target, expected):
    stamp = {
        "fingerprint": fingerprint(entry),
        "files": {relative: file_digest(path) for relative, path in sorted(files(expected).items())},
    }
    (target / STAMP).write_text(json.dumps(stamp, indent=1, sort_keys=True) + "\n")


def differences(expected_dir, actual_dir):
    expected, actual = files(expected_dir), files(actual_dir)
    changed = [p for p in sorted(expected.keys() & actual.keys())
               if not filecmp.cmp(expected[p], actual[p], shallow=False)]
    return changed, sorted(expected.keys() - actual.keys()), sorted(actual.keys() - expected.keys())


def selected(entries, path):
    if path is None:
        return entries
    wanted = (ROOT / path).resolve()
    chosen = [e for e in entries if (ROOT / e["path"]).resolve() == wanted]
    if not chosen:
        raise SystemExit(f"{path} n'est pas dans {MANIFEST.relative_to(ROOT)}")
    return chosen


def check(entries):
    drift = False
    for entry in entries:
        with tempfile.TemporaryDirectory(prefix="sion-vendor-") as temporary:
            expected = Path(temporary)
            build(entry, expected)
            changed, missing, extra = differences(expected, ROOT / entry["path"])
        if changed or missing or extra:
            drift = True
            print(f"✗ {entry['path']} ({entry['name']} {entry['version']}, "
                  f"{len(patches(entry))} patchs) diffère de l'origine + patchs :")
            for label, items in (("modifié", changed), ("absent", missing), ("en trop", extra)):
                for item in items[:20]:
                    print(f"    {label} : {item}")
        else:
            print(f"✓ {entry['path']} = {entry['name']} {entry['version']} + {len(patches(entry))} patchs")
    if drift:
        print("\nModifier un patch puis `apply`, ou créer le patch manquant avec `diff`.")
    return 1 if drift else 0


def synchronize(entry, keep_hand_edits=False):
    """Amène le dossier à origine + patchs (fichiers modifiés seuls) et pose le
    tampon. Avec `keep_hand_edits`, les fichiers qui diffèrent de la dernière
    génération (ou tous ceux qui diffèrent, sans tampon) sont d'abord copiés
    dans target/vendor-backup/."""
    target = ROOT / entry["path"]
    stamp = read_stamp(target)
    saved = None
    with tempfile.TemporaryDirectory(prefix="sion-vendor-") as temporary:
        expected = Path(temporary)
        build(entry, expected)
        changed, missing, extra = differences(expected, target) if target.exists() else ([], sorted(files(expected)), [])
        if keep_hand_edits:
            generated = (stamp or {}).get("files", {})
            edited = [relative for relative in changed + extra
                      if stamp is None or generated.get(relative) != file_digest(target / relative)]
            if edited:
                saved = ROOT / "target" / "vendor-backup" / time.strftime("%Y%m%d-%H%M%S") / entry["path"]
                for relative in edited:
                    (saved / relative).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(target / relative, saved / relative)
        for relative in changed + missing:
            destination = target / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(expected / relative, destination)
        for relative in extra:
            (target / relative).unlink()
        write_stamp(entry, target, expected)
    return changed, missing, extra, saved


def apply(entries):
    for entry in entries:
        changed, missing, extra, _ = synchronize(entry)
        print(f"{entry['path']} : {len(changed)} modifiés, {len(missing)} ajoutés, {len(extra)} retirés")
    return 0


def ensure(entries):
    """Pour les scripts de build : ne lit que les tampons quand rien n'a changé."""
    for entry in entries:
        target = ROOT / entry["path"]
        stamp = read_stamp(target) if target.is_dir() else None
        if stamp is not None and stamp.get("fingerprint") == fingerprint(entry):
            continue
        changed, missing, extra, saved = synchronize(entry, keep_hand_edits=True)
        print(f"vendor-patches : {entry['path']} = {entry['name']} {entry['version']} + "
              f"{len(patches(entry))} patchs ({len(changed)} modifiés, {len(missing)} ajoutés, "
              f"{len(extra)} retirés)")
        if saved is not None:
            print(f"vendor-patches : modifications à la main sauvegardées dans {saved.relative_to(ROOT)}")
    return 0


def diff(entries):
    for entry in entries:
        with tempfile.TemporaryDirectory(prefix="sion-vendor-") as temporary:
            base = Path(temporary) / "a"
            base.mkdir()
            build(entry, base)
            shutil.copytree(ROOT / entry["path"], Path(temporary) / "b",
                            ignore=shutil.ignore_patterns("target", STAMP))
            # Préfixes vides : les dossiers `a` et `b` servent de préfixes,
            # les chemins sont donc ceux attendus par `git apply -p1`.
            result = subprocess.run(
                ["git", "diff", "--no-index", "--binary", "--src-prefix=", "--dst-prefix=", "a", "b"],
                cwd=temporary, capture_output=True, text=True,
            )
            sys.stdout.write(result.stdout)
    return 0


def index_versions(name):
    """Versions publiées (non retirées) et leur SHA-256, depuis l'index sparse."""
    lower = name.lower()
    prefix = {1: "1", 2: "2", 3: f"3/{lower[0]}"}.get(len(lower), f"{lower[:2]}/{lower[2:4]}")
    request = urllib.request.Request(f"https://index.crates.io/{prefix}/{lower}",
                                     headers={"User-Agent": "sion-vendor-patches"})
    with urllib.request.urlopen(request, timeout=60) as response:
        lines = response.read().decode().splitlines()
    return {d["vers"]: d["cksum"] for d in map(json.loads, filter(None, lines)) if not d.get("yanked")}


def semver_key(version):
    core, _, pre = version.partition("-")
    numbers = tuple(int(part) for part in core.split(".")[:3])
    return numbers + ((1,) if not pre else (0, pre))


def latest_stable(name):
    versions = index_versions(name)
    stable = [v for v in versions if "-" not in v and "+" not in v]
    best = max(stable, key=semver_key)
    return best, versions[best]


def outdated(entries):
    behind = 0
    for entry in entries:
        latest, _ = latest_stable(entry["name"])
        if semver_key(latest) > semver_key(entry["version"]):
            behind += 1
            print(f"↑ {entry['path']} : {entry['name']} {entry['version']} → {latest}")
        else:
            print(f"✓ {entry['path']} : {entry['name']} {entry['version']} (dernière)")
    return 1 if behind else 0


def set_manifest_version(entry, version, sha256):
    """Réécrit `version` et `sha256` du seul bloc de cette entrée."""
    text = MANIFEST.read_text()
    marker = f'path = "{entry["path"]}"'
    start = text.index(marker)
    end = text.find("[[crate]]", start)
    end = len(text) if end < 0 else end
    block = text[start:end]
    block = block.replace(f'version = "{entry["version"]}"', f'version = "{version}"', 1)
    block = block.replace(f'sha256 = "{entry["sha256"]}"', f'sha256 = "{sha256}"', 1)
    MANIFEST.write_text(text[:start] + block + text[end:])


def port_directory(entry, version):
    """Patchs appliqués avec `--reject` dans target/vendor-port/ pour aider au portage."""
    port = ROOT / "target" / "vendor-port" / f"{entry['name']}-{version}"
    if port.exists():
        shutil.rmtree(port)
    port.mkdir(parents=True)
    extract(entry, port)
    failed = []
    for patch in patches(entry):
        result = subprocess.run(["git", "apply", "--reject", "--whitespace=nowarn", "-p1", str(patch)],
                                cwd=port, capture_output=True, text=True)
        if result.returncode != 0:
            failed.append((patch, result.stderr.strip()))
    return port, failed


def update(entries, version=None, dry_run=False):
    """Passe chaque dépendance à sa dernière version (ou `version`) et réapplique
    les patchs. Rien n'est modifié tant qu'un patch ne s'applique pas."""
    status = 0
    for entry in entries:
        if version:
            target, sha = version, index_versions(entry["name"])[version]
        else:
            target, sha = latest_stable(entry["name"])
        if target == entry["version"]:
            print(f"✓ {entry['path']} : {entry['name']} {target} déjà à jour")
            continue
        candidate = dict(entry, version=target, sha256=sha)
        with tempfile.TemporaryDirectory(prefix="sion-vendor-") as temporary:
            try:
                build(candidate, Path(temporary))
            except SystemExit as failure:
                port, failed = port_directory(candidate, target)
                print(f"✗ {entry['path']} : {entry['name']} {entry['version']} → {target} bloqué :")
                if not failed:
                    for line in str(failure).splitlines()[:8]:
                        print(f"    {line}")
                for patch, error in failed:
                    print(f"    {patch.relative_to(ROOT)} ne s'applique plus")
                    for line in error.splitlines()[:6]:
                        print(f"        {line}")
                print(f"    Sources {target} avec les morceaux applicables et les .rej : {port.relative_to(ROOT)}")
                print("    Porter le patch (ou le retirer si l'amont a corrigé), puis relancer update.")
                status = 1
                continue
        if dry_run:
            print(f"↑ {entry['path']} : {entry['name']} {entry['version']} → {target}, "
                  f"les {len(patches(entry))} patchs s'appliquent (essai, rien écrit)")
            continue
        set_manifest_version(entry, target, sha)
        apply([candidate])
        print(f"↑ {entry['path']} : {entry['name']} {entry['version']} → {target}, "
              f"{len(patches(entry))} patchs appliqués. Lancer `cargo update -p {entry['name']}` "
              f"dans {entry['path'].split('/')[0]}, puis compiler et tester.")
    return status


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["ensure", "check", "apply", "diff", "outdated", "update"])
    parser.add_argument("path", nargs="?", help="dossier vendor (tous si absent ; requis pour diff)")
    parser.add_argument("--version", help="update : version précise au lieu de la dernière")
    parser.add_argument("--dry-run", action="store_true", help="update : essayer sans rien écrire")
    args = parser.parse_args()
    entries = selected(load(), args.path)
    if args.command == "diff" and args.path is None:
        raise SystemExit("diff : indiquer le dossier vendor")
    if args.command == "update":
        if args.version and args.path is None:
            raise SystemExit("update --version : indiquer le dossier vendor")
        return update(entries, args.version, args.dry_run)
    return {"ensure": ensure, "check": check, "apply": apply, "diff": diff,
            "outdated": outdated}[args.command](entries)


if __name__ == "__main__":
    sys.exit(main())
