#!/usr/bin/env python3
"""Prepare original Sion MP3 cues as embedded mono 48 kHz signed LE PCM."""
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parent.parent
destination = root / "sion-gpui/assets/sounds"
destination.mkdir(exist_ok=True)
for source in sorted((root / "src/assets/sounds").glob("*.mp3")):
    target = destination / f"{source.stem}.pcm"
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-threads", "1", "-i", str(source),
                    "-t", "5", "-ar", "48000", "-ac", "1", "-f", "s16le", "-y", str(target)],
                   check=True, timeout=20)
    print(f"{target.name}: {target.stat().st_size} octets")
