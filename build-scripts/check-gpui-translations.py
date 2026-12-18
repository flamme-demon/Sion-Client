#!/usr/bin/env python3
"""Verify GPUI's shared/native locale keys and interpolation arguments."""
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parent.parent


def flatten(data, prefix=""):
    result = {}
    for key, value in data.items():
        key = f"{prefix}.{key}" if prefix else key
        if isinstance(value, dict):
            result.update(flatten(value, key))
        else:
            result[key] = value
    return result


catalogs = {}
for locale in ("fr", "en"):
    shared = flatten(json.loads((ROOT/f"public/locales/{locale}/translation.json").read_text()))
    native = flatten(json.loads((ROOT/f"sion-gpui/assets/locales/{locale}.json").read_text()))
    assert not shared.keys() & native.keys(), "Une clé native masque une clé partagée"
    catalogs[locale] = shared | native

keys = set()
roots = "|".join(sorted({key.split(".")[0] for key in catalogs["fr"]}))
imported_settings = set()
for path in (ROOT/"sion-gpui/src").rglob("*.rs"):
    source = path.read_text()
    keys.update(re.findall(r'"((?:'+roots+r')\.[A-Za-z0-9_.]+)"', source))
    # Les racines viennent des catalogues : une section retirée en entier
    # disparaîtrait aussi de `roots`. Toute clé littérale passée à `t`,
    # `t_args` ou `args` est donc vérifiée quelle que soit sa racine.
    keys.update(re.findall(r'\b(?:t|t_args|args)\(\s*"([A-Za-z][A-Za-z0-9_]*\.[A-Za-z0-9_.]+)"', source))
    # Tauri import report: `imported(report, "<Tauri key>", "<GPUI setting>")`
    # names a setting path, not a translation.
    imported_settings.update(re.findall(r'imported\(\s*report,\s*"[^"]*",\s*"([^"]+)"', source))
keys.difference_update(imported_settings)
# Filenames that share a root with translation keys.
keys.difference_update({"profile.lock", "diagnostic.json"})
for key in sorted(keys):
    variants = [key] if key in catalogs["fr"] else [key+"_one", key+"_other"]
    for variant in variants:
        for locale in ("fr", "en"):
            assert isinstance(catalogs[locale].get(variant), str), f"Clé absente : {locale}:{variant}"
        tokens = lambda locale: set(re.findall(r"\{\{\s*([^{}]+?)\s*\}\}", catalogs[locale][variant]))
        assert tokens("fr") == tokens("en"), f"Arguments différents : {variant}"
print(f"OK {len(keys)} clés GPUI référencées dans les catalogues FR/EN")
