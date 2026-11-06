#!/usr/bin/env python3
"""Instantiate existing Sion variable fonts for native font face matching.

Requires fontTools and brotli only for preparing the assets. No runtime
dependency or new font download. Original variable TTFs remain the inputs.
"""
from pathlib import Path
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

root = Path(__file__).resolve().parent.parent / "sion-gpui/assets/fonts"
for family, source, weights in [
    ("Roboto", "roboto-latin.ttf", [(400, "Regular"), (500, "Medium"), (600, "SemiBold"), (700, "Bold")]),
    ("Roboto", "roboto-italic-latin.ttf", [(400, "Italic")]),
    ("Outfit", "outfit-latin.ttf", [(400, "Regular"), (600, "SemiBold"), (700, "Bold")]),
]:
    for weight, style in weights:
        font = instantiateVariableFont(TTFont(root / source), {"wght": weight}, inplace=True)
        # GPUI 0.2.2 has no letter-spacing property. The desktop CSS uses
        # 0.01em tracking throughout: add that advance to the embedded faces,
        # under distinct family names so system fonts are not affected.
        native_family = "Sion Sans" if family == "Roboto" else "Sion Heading"
        advance = round(font["head"].unitsPerEm * 0.01)
        for glyph, (width, bearing) in font["hmtx"].metrics.items():
            font["hmtx"].metrics[glyph] = (width + advance, bearing)
        names = {1: native_family, 2: style, 3: f"{native_family}-{style}", 4: f"{native_family} {style}", 6: f"{native_family.replace(' ', '')}-{style}", 16: native_family, 17: style}
        for record in list(font["name"].names):
            if record.nameID in names:
                font["name"].setName(names[record.nameID], record.nameID, record.platformID, record.platEncID, record.langID)
        font["OS/2"].usWeightClass = weight
        font["OS/2"].fsSelection &= ~(1 | 32 | 64)
        font["OS/2"].fsSelection |= 1 if style == "Italic" else 32 if weight >= 700 else 64
        font["head"].macStyle = (1 if weight >= 700 else 0) | (2 if style == "Italic" else 0)
        font.save(root / f"{family.lower()}-{style.lower()}.ttf")

# Match the browser's Linux monospace fallback, with the same CSS tracking.
font = TTFont(root / "noto-mono.ttf")
advance = round(font["head"].unitsPerEm * 0.01)
for glyph, (width, bearing) in font["hmtx"].metrics.items():
    font["hmtx"].metrics[glyph] = (width + advance, bearing)
for record in list(font["name"].names):
    if record.nameID in {1, 4, 6, 16}:
        font["name"].setName("SionMono" if record.nameID == 6 else "Sion Mono", record.nameID, record.platformID, record.platEncID, record.langID)
font.save(root / "sion-mono.ttf")
