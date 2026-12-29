#!/usr/bin/env python3
"""Harness of the inline Voice path (`UiAction::VoicePanel`).

The card of a voice opens the inline form; the DEMO channel
`preview-voice-panel-command.json` only exists on `parity-board-voices*`, with
`SION_PREVIEW_VOICE_PANEL=1`. `preview-voice-command.json` stays reserved for the voice
badges.

Demo protocol, a single bounded channel, no synthesis or publication:

`<profile>/preview-voice-panel-command.json`, written here with an atomic replacement,
deleted by the hook once handled:
  { "demo": "models", "data": { ... } }        // exact answer to Query::Models
  { "demo": "generated", "request": N, "local_audio": "<profile>/flow.wav" }
  { "demo": "late", "request": N, "local_audio": "<profile>/flow.wav" }
  { "demo": "failed", "request": N, "message": "..." }
  { "demo": "progress", "request": N, "percent": M }
  { "demo": "install-progress", "request": N, "percent": M }
  { "demo": "installed", "request": N, "data": { ... } }
  { "demo": "install-failed", "request": N, "message": "..." }
At most 9 commands per scenario; any other key is refused by the hook. `local_audio`
must be a regular WAV file inside the profile, otherwise it is refused.

`<profile>/preview-voice-panel-trace.json`, written by the hook, read by `Fixture.load`:
  { "native": [ { "command": "tts-generate", "fields": { ... } } ],
    "opened": N, "closed": N, "cancel": [N, ...], "last_request": N,
    "late": N, "failed": N, "progress": N, "player": N }

The WAV is a local 0.4 s tone made **in the profile** of the scenario. No command starts
audio.cpp, a download, a Matrix write or a playback to others; no publication is ever
asked for.

Proved: real click on a voice → inline form (no `dialog`), selected model painted, text
typed on the keyboard, frozen `tts-generate` payload, result that can be listened to,
`Back` that cancels, late answer ignored. The second flow (`exercise_install`) also
proves the click that installs the engine/model, the payloads, progress, success and the
crossed error without a network. Not proved: a real download, a real generation,
publication, playback to others, and the cancellation of a publication already sent
(impossible).
"""
from __future__ import annotations

import importlib.util
import json
import math
import os
import shutil
import struct
import sys
import time
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINAIRE = Path(
    os.environ.get("SION_GPUI_BIN", ROOT / "src-tauri/target/debug/sion-gpui")
)
DESTINATION = ROOT / "sion-gpui/artifacts/voice-panel-flow"
# Public WAV of the harness, given in place of the Matrix download of the
# reference; it goes through the real decoder and the real PCM player.
REFERENCE_FIXTURE = DESTINATION / "voice-reference-fixture.wav"
VOICE_CARD = "voice-card-$voice-1"
# `preview-voice-command.json` already belongs to the voice badges: the Voice
# panel has its own channel, limited to the scenario `parity-board-voices`.
COMMAND = "preview-voice-panel-command.json"
TRACE = "preview-voice-panel-trace.json"
# Crossed FR/EN proof of the mention under the closed field, filled in by each
# scenario and compared after the loop (same process).
PREUVES: dict[str, tuple[list[float], int]] = {}


def _ui():
    spec = importlib.util.spec_from_file_location(
        "ui", ROOT / "build-scripts/check-gpui-ui.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def tone(path: Path, seconds: float = 0.4, rate: int = 24_000) -> Path:
    """Local mono 24 kHz tone: no real sound, no network."""
    frames = int(seconds * rate)
    with wave.open(str(path), "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(rate)
        out.writeframes(
            b"".join(
                struct.pack("<h", int(0.2 * 32767 * math.sin(2 * math.pi * 440 * i / rate)))
                for i in range(frames)
            )
        )
    return path


def models() -> dict:
    return {
        "tts_engine": "/tmp/audiocpp_cli",
        "tts": [
            {"id": "chatterbox", "family": "chatterbox", "size_mb": 2000,
             "needs_reference_text": False, "installed": True, "path": "/tmp/cb"},
            {"id": "higgs_v3", "family": "higgs", "size_mb": 3500,
             "needs_reference_text": True, "installed": False, "path": None},
        ],
    }


def models_utilisateur() -> dict:
    """Exact catalog of the capture: only Qwen is installed, in third place."""
    return {
        "tts_engine": "/tmp/audiocpp_cli",
        "tts": [
            {"id": "chatterbox", "family": "chatterbox", "size_mb": 7000,
             "needs_reference_text": False, "installed": False, "path": None},
            {"id": "higgs_v3", "family": "higgs", "size_mb": 4800,
             "needs_reference_text": True, "installed": False, "path": None},
            {"id": "qwen3_tts", "family": "qwen", "size_mb": 4100,
             "needs_reference_text": True, "installed": True, "path": "/tmp/qwen3"},
        ],
    }


def models_aucun_installe() -> dict:
    """None installed: the contract falls back to the first entry, with its state."""
    return {
        "tts_engine": "/tmp/audiocpp_cli",
        "tts": [
            {"id": "higgs_v3", "family": "higgs", "size_mb": 4800,
             "needs_reference_text": True, "installed": False, "path": None},
            {"id": "chatterbox", "family": "chatterbox", "size_mb": 7000,
             "needs_reference_text": False, "installed": False, "path": None},
            {"id": "qwen3_tts", "family": "qwen", "size_mb": 4100,
             "needs_reference_text": True, "installed": False, "path": None},
        ],
    }


def models_sans_moteur() -> dict:
    """Catalog with chatterbox installed, higgs not, engine missing."""
    data = models()
    data["tts_engine"] = None
    return data


def models_higgs_installe() -> dict:
    """After installing higgs: chatterbox stays the first installed one."""
    return {
        "tts_engine": "/tmp/audiocpp_cli",
        "tts": [
            {"id": "chatterbox", "family": "chatterbox", "size_mb": 2000,
             "needs_reference_text": False, "installed": True, "path": "/tmp/cb"},
            {"id": "higgs_v3", "family": "higgs", "size_mb": 3500,
             "needs_reference_text": True, "installed": True, "path": "/tmp/higgs"},
            {"id": "qwen3_tts", "family": "qwen", "size_mb": 4100,
             "needs_reference_text": True, "installed": False, "path": None},
        ],
    }


def models_qwen_installe() -> dict:
    data = models_higgs_installe()
    data["tts"][2]["installed"] = True
    data["tts"][2]["path"] = "/tmp/qwen3"
    return data


def choisir_modele_par_ordre(fixture, cible: str, index: int, message: str) -> None:
    """Real choice by position in the menu (index 0 = first entry)."""
    cle = f"voice-panel-modele-{cible}"
    for attempt in range(3):
        cliquer_stable(fixture, "voice-model")
        time.sleep(.6)
        for _ in range(index + 1):
            fixture.key("Down")
            time.sleep(.08)
        fixture.key("Return")
        try:
            attendre_cle(fixture, cle, message)
            return
        except AssertionError:
            if attempt == 2:
                raise


def attendre_cle(
    fixture, cle: str, message: str, seconds: float = 4.0
) -> dict:
    """Waits for a frame that holds the key and returns ITS snapshot.

    The volatile keys are purged at each frame and only the repainted areas
    write them again: reading the file again after the wait may fall on a frame
    without the key. The assertions must bear on the snapshot that holds it,
    never on a later reading.
    """
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            layout = fixture.load("preview-layout.json")
        except (FileNotFoundError, json.JSONDecodeError):
            layout = {}
        if cle in layout:
            return layout
        time.sleep(.05)
    raise AssertionError(f"{message} : {cle} absent de la géométrie")


def attendre_cles(
    fixture, cles: tuple[str, ...], message: str, seconds: float = 4.0
) -> dict:
    """Like `attendre_cle`, but requires all the keys in the same frame."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            layout = fixture.load("preview-layout.json")
        except (FileNotFoundError, json.JSONDecodeError):
            layout = {}
        if all(cle in layout for cle in cles):
            return layout
        time.sleep(.05)
    raise AssertionError(f"{message} : {cles} absentes de la même frame")


def attendre_absence(
    fixture, cle: str, message: str, soeurs: tuple[str, ...] = (), seconds: float = 4.0
) -> None:
    """Stable absence: readable layout, sibling probes present, stable frames."""
    stable = 0
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            layout = fixture.load("preview-layout.json")
        except (FileNotFoundError, json.JSONDecodeError):
            stable = 0
            time.sleep(.05)
            continue
        if not layout:
            stable = 0
            time.sleep(.05)
            continue
        if cle not in layout and all(soeur in layout for soeur in soeurs):
            stable += 1
            if stable >= 2:
                return
        else:
            stable = 0
        time.sleep(.05)
    try:
        restants = sorted(k for k in fixture.load("preview-layout.json") if k.startswith("voice"))
    except Exception:
        restants = []
    raise AssertionError(f"{message} : {cle} encore peint ou frame incomplète ; voice={restants}")


def choisir_modele(fixture, cible: str, message: str) -> None:
    """Real choice in the menu: click on the field, 0.6 s to settle, keyboard,
    oracle = id.

    `DropdownMenu` starts without a selected entry: a `Down` sets index 0, then
    `Return` confirms (without `Down`, `Return` does nothing). The click and the
    confirmation are repeated if Lavapipe loses a keystroke; the oracle stays
    the exact key `voice-panel-modele-<id>`, never a painted text.
    """
    cle = f"voice-panel-modele-{cible}"
    for attempt in range(3):
        cliquer_stable(fixture, "voice-model")
        time.sleep(.6)
        fixture.key("Down")
        time.sleep(.08)
        fixture.key("Return")
        try:
            attendre_cle(fixture, cle, message)
            return
        except AssertionError:
            if attempt == 2:
                raise
            fixture.key("Escape")
            time.sleep(.25)


def frame_complete(
    fixture, cles: tuple[str, ...], message: str, seconds: float = 6.0
) -> dict:
    """Two identical frames holding all the requested probes.

    A partial frame may paint the card without the gallery (or the reverse):
    clicking on it at the wrong moment loses the action under Lavapipe.
    """
    precedent = None
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            layout = fixture.load("preview-layout.json")
        except (FileNotFoundError, json.JSONDecodeError):
            layout = {}
        if all(cle in layout for cle in cles):
            instantane = tuple((cle, tuple(layout[cle])) for cle in cles)
            if instantane == precedent:
                return layout
            precedent = instantane
        else:
            precedent = None
        time.sleep(.1)
    raise AssertionError(f"{message} : frame incomplète {cles}")


def ouvrir_voix(fixture, carte: str, message: str = "formulaire inline") -> None:
    """Opens a card and checks the effect; repeats a real click that was lost.

    The X11 click sometimes arrives while the gallery settles after a Back (card
    hovered, no `voice-form`). Each attempt stays a real click; the oracle is
    the form really opening, never an assumed state.
    """
    for attempt in range(3):
        frame_complete(
            fixture, ("voice-library-viewport", carte), "galerie incomplète avant le clic"
        )
        fixture.click(carte, parent="voice-library-viewport")
        try:
            attendre_cle(fixture, "voice-form", message, seconds=3.0)
            return
        except AssertionError:
            if attempt == 2:
                raise
            time.sleep(.4)


def attendre_au_dessus(
    fixture, haut: str, bas: str, message: str, seconds: float = 8.0
) -> dict:
    """Waits for two consistent frames where `haut` is entirely above `bas`.

    `attendre_cles` may return a mixed frame: the new probe is painted while that
    of the moved field still keeps its old rectangle. A capture or an assertion on
    the order must wait for the settled geometry.
    """
    precedent = None
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            layout = fixture.load("preview-layout.json")
        except (FileNotFoundError, json.JSONDecodeError):
            layout = {}
        if haut in layout and bas in layout:
            h, b = layout[haut], layout[bas]
            if h[1] + h[3] <= b[1] + 1:
                instantane = tuple((cle, tuple(layout[cle])) for cle in (haut, bas))
                if instantane == precedent:
                    return layout
                precedent = instantane
            else:
                precedent = None
        else:
            precedent = None
        time.sleep(.1)
    raise AssertionError(f"{message} : {haut} pas au-dessus de {bas}")


def attendre_rect_stable(fixture, cle: str, seconds: float = 4.0) -> list[float]:
    """Waits for two identical non-empty rectangles.

    A frame may omit the key (area not repainted): these absences are ignored,
    only a real drift of the rectangle breaks the stability.
    """
    precedent = None
    vus: list[list[float]] = []
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            courant = fixture.bounds(cle)
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            courant = None
        if courant is not None:
            if not vus or vus[-1] != courant:
                vus.append(courant)
                del vus[:-3]
            if precedent is not None and courant == precedent:
                return courant
            precedent = courant
        time.sleep(.15)
    raise AssertionError(f"Rectangle instable : {cle} ; rects vus={vus}")


def cliquer_stable(fixture, cle: str) -> None:
    """Clicks on the stable rectangle without reading it again after the hover:
    under Lavapipe, `Fixture.click` sometimes sees two rectangles for this field
    while the body settles, and gives up.
    """
    rect = attendre_rect_stable(fixture, cle)
    fixture.point(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
    fixture.xdo("click", 1)
    time.sleep(.25)


def attendre_valeur(
    fixture, cle: str, valeur: str, message: str, seconds: float = 10.0
) -> None:
    """DEMO trace of the value really received by a field.

    Ten seconds at most: under Lavapipe, a keystroke may wait for several
    frames; the failure names the prefix really received.
    """
    derniere = None
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            derniere = trace(fixture).get(cle)
        except (FileNotFoundError, json.JSONDecodeError):
            derniere = None
        if derniere == valeur:
            return
        time.sleep(.05)
    raise AssertionError(f"{message} : {cle}={derniere!r}, attendu {valeur!r}")


def attendre_presente(fixture, nombre: int = 2, seconds: float = 10.0) -> None:
    """After the paint probe, leaves two frames and a pause.

    The layout trace is written at prepaint; `import -window` may still read the
    previous buffer under Lavapipe. Two more frames and a short rest guarantee
    that the capture shows the value.
    """
    try:
        avant = int((fixture.profile / "preview-frame-count").read_text())
    except (FileNotFoundError, ValueError):
        time.sleep(.8)
        return
    # gpui-pre (GPUI Kit 0.12) no longer redraws a window at rest: if no frame
    # follows for 1.5 s, nothing changes any more and the last painted image is
    # the one presented.
    deadline = time.monotonic() + seconds
    repos = time.monotonic() + 1.5
    derniere = avant
    while time.monotonic() < deadline:
        try:
            compte = int((fixture.profile / "preview-frame-count").read_text())
            if compte >= avant + nombre:
                time.sleep(.4)
                return
            if compte != derniere:
                derniere = compte
                repos = time.monotonic() + 1.5
            elif time.monotonic() >= repos:
                time.sleep(.4)
                return
        except (FileNotFoundError, ValueError):
            pass
        time.sleep(.05)
    raise AssertionError(f"frames de présentation insuffisantes : {nombre}")


def saisir_champ(
    fixture, cle_probe: str, texte: str, message: str, remplacer: bool = True
) -> None:
    """Real typing with an oracle on the value and the repaint.

    The X11 click on a field may fall while a frame settles under Lavapipe: the
    value received by the `InputState` (DEMO trace) is the oracle, never the
    mere sending of the keys. The paint probe carries the real length, so the
    capture cannot come before the value is shown.
    """
    cle_valeur = "text_value" if cle_probe == "voice-text" else "transcription_value"
    cle_peinte = (
        f"voice-text-count-{len(texte)}"
        if cle_probe == "voice-text"
        else f"voice-transcription-value-{len(texte)}"
    )
    for attempt in range(3):
        cliquer_stable(fixture, cle_probe)
        time.sleep(.15)
        if remplacer:
            fixture.key("ctrl+a")
            time.sleep(.1)
        fixture.xdo("type", "--window", fixture.window, "--delay", "10", texte)
        try:
            attendre_valeur(fixture, cle_valeur, texte, message)
            attendre_cle(fixture, cle_peinte, f"{message} : valeur non repeinte", 8.0)
            attendre_presente(fixture)
            return
        except AssertionError:
            if attempt == 2:
                raise
            time.sleep(.3)


def generer_au_bouton(fixture, message: str, hint: list[float]) -> dict:
    """Clicks "Generate" at its known size and proves that the payload is sent.

    The probe persists as long as the form is open; the hover forces a repaint
    when needed. A lost click is repeated, the oracle being the `tts-generate`
    command really logged.
    """
    for attempt in range(3):
        avant = len(trace(fixture).get("native", []))
        fixture.point(hint[0] + hint[2] / 2, hint[1] + hint[3] / 2)
        time.sleep(.15)
        try:
            rect = attendre_rect_stable(fixture, "voice-generate", seconds=2.0)
        except AssertionError:
            rect = hint
        fixture.point(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
        time.sleep(.1)
        fixture.xdo("click", 1)
        deadline = time.monotonic() + 3.0
        while time.monotonic() < deadline:
            native = trace(fixture).get("native", [])
            if len(native) > avant and native[-1]["command"] == "tts-generate":
                return native[-1]["fields"]
            time.sleep(.05)
        if attempt == 2:
            raise AssertionError(message)
        time.sleep(.4)
    raise AssertionError(message)


def pixels_lumineux(chemin, rect, seuil: float = 100.) -> int:
    """Light text pixels in a rectangle: proof that the line is painted."""
    from PIL import Image

    with Image.open(chemin) as image:
        crop = image.convert("RGB").crop((
            max(0, round(rect[0])), max(0, round(rect[1])),
            round(rect[0] + rect[2]), round(rect[1] + rect[3]),
        ))
        pixels = crop.load()
        return sum(
            1
            for y in range(crop.height)
            for x in range(crop.width)
            if 0.299 * pixels[x, y][0] + 0.587 * pixels[x, y][1]
            + 0.114 * pixels[x, y][2] > seuil
        )


def colonnes_texte(chemin, rect, seuil: float = 100.) -> list[int]:
    """Painted columns of the label: the last one must not touch the edge."""
    from PIL import Image

    with Image.open(chemin) as image:
        crop = image.convert("RGB").crop((
            max(0, round(rect[0])), max(0, round(rect[1])),
            round(rect[0] + rect[2]), round(rect[1] + rect[3]),
        ))
        pixels = crop.load()
        return [
            x
            for x in range(crop.width)
            if any(
                0.299 * pixels[x, y][0] + 0.587 * pixels[x, y][1]
                + 0.114 * pixels[x, y][2] > seuil
                for y in range(crop.height)
            )
        ]


def send(fixture, payload: dict) -> None:
    """A single channel, atomic replacement, consumption awaited."""
    assert payload["demo"] in {
        "models",
        "generated",
        "late",
        "failed",
        "progress",
        "install-progress",
        "installed",
        "install-failed",
        "reference-late",
        "reference-failed",
    }
    cible = fixture.profile / COMMAND
    temporaire = fixture.profile / f"{COMMAND}.tmp"
    temporaire.write_text(json.dumps(payload), encoding="utf-8")
    temporaire.replace(cible)
    fixture.wait(lambda: not cible.exists(), f"commande non consommée : {payload['demo']}")


def trace(fixture) -> dict:
    return fixture.load(TRACE)


def capturer(fixture, name: str):
    """Capture after a real focus: under Xvfb, `import` may read the buffer of the
    first presentation again as long as the window has received no damage.
    """
    try:
        fixture.xdo("windowfocus", fixture.window)
    except Exception:
        pass
    time.sleep(.3)
    return fixture.capture(name)


def attendre_trace(fixture, predicat, message: str, seconds: float = 8.0) -> dict:
    """Waits for a condition on the DEMO trace, without assuming a painted state."""
    dernier = None
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            dernier = trace(fixture)
        except (FileNotFoundError, json.JSONDecodeError):
            dernier = None
        if dernier is not None and predicat(dernier):
            return dernier
        time.sleep(.05)
    raise AssertionError(f"{message} : trace={dernier}")


def reference_tone(path: Path, seconds: float = 4.0, rate: int = 24_000) -> Path:
    """Audible synthetic 4 s excerpt: two alternating pitches.

    The file is public (no private recording) and only serves to send the
    harness through the real decoder and the real PCM player.
    """
    frames = int(seconds * rate)
    with wave.open(str(path), "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(rate)
        out.writeframes(
            b"".join(
                struct.pack(
                    "<h",
                    int(
                        0.22
                        * 32767
                        * math.sin(
                            2
                            * math.pi
                            * (440 if int(i / rate) % 2 == 0 else 660)
                            * i
                            / rate
                        )
                    ),
                )
                for i in range(frames)
            )
        )
    return path


def exercise(window, process, log, destination) -> None:
    from importlib.machinery import SourceFileLoader

    feedback = SourceFileLoader(
        "feedback", str(ROOT / "build-scripts/check-gpui-feedback.py")
    ).load_module()
    f = feedback.Fixture(window, process, log, destination)
    wav = tone(f.profile / "flow.wav")
    locale = "en" if log.stem.endswith("-en") else "fr"

    # 1. The fixture starts on Sounds: wait for its state, click Voice, then
    #    wait for the gallery before clicking a card.
    f.wait(lambda: "board-sounds-tab" in f.load("preview-layout.json"), "panneau Sons")
    f.click("board-voices-tab")
    f.wait(lambda: "voice-library-viewport" in f.load("preview-layout.json"), "galerie Voix")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire inline")

    # 2. Exact catalog of the capture, delivered AFTER the opening: the closed
    #    field must choose the first installed one (Qwen, third entry), not
    #    "chatterbox", which is not installed. No mention here.
    send(f, {"demo": "models", "data": models_utilisateur()})
    layout = attendre_cles(
        f,
        ("voice-panel-modele-qwen3_tts", "voice-back", "voice-text",
         "voice-generate", "voice-model", "voice-model-label",
         "voice-transcription-toggle"),
        "formulaire complet après le catalogue",
    )
    assert "dialog" not in layout, "la carte ne doit plus ouvrir de modale"
    assert "voice-model-notice" not in layout, (
        "un modèle installé ne doit pas porter la mention non installé"
    )
    assert layout["voice-model"][2] > 0, "modèle sélectionné non peint"
    # Voice already filled in + demanding model: no transcription field open,
    # only the discreet secondary access.
    assert "voice-transcription" not in layout, (
        "la transcription enregistrée est ouverte par défaut"
    )
    assert "voice-transcription-toggle" in layout, (
        "l'accès « Modifier la transcription » manque sur une voix renseignée"
    )
    # The closed label carries the name AND the size: the last painted column
    # does not touch the edge, so no ellipsis replaces "4.1 GB".
    libelle = layout["voice-model-label"]
    assert libelle[2] >= 180, ("Libellé modèle trop étroit", libelle)
    capture = f.capture(f"voix-modele-initial-qwen-{locale}")
    colonnes = colonnes_texte(capture, libelle)
    assert colonnes, "Libellé du modèle vide"
    assert max(colonnes) <= libelle[2] - 12, (
        "Libellé tronqué au bord (ellipse)", libelle, max(colonnes)
    )
    f.capture("voix-formulaire-inline")

    # 3. Manual choice of one that is NOT installed, menu closed: the mention is
    #    a dedicated status line under the field, painted whole, and the footer
    #    does not repeat it. The choice stays possible; "Generate" stays
    #    blocked.
    choisir_modele(f, "chatterbox", "choix manuel du modèle non installé")
    # The popover closes on a deferred frame under Lavapipe: wait for the field
    # to be repainted before reading the geometry and capturing, or the visual
    # proof still shows the menu and the old model.
    time.sleep(1.0)
    layout = attendre_cles(
        f,
        ("voice-panel-modele-chatterbox", "voice-model-notice", "voice-model",
         "voice-reference-play"),
        "mention non installé absente du champ fermé",
    )
    assert "voice-reference-play" in layout, (
        "l'extrait n'est pas proposé avec un modèle non installé"
    )
    notice = layout["voice-model-notice"]
    selecteur = layout["voice-model"]
    assert notice[3] >= 12, ("Mention non peinte", notice)
    assert notice[1] >= selecteur[1] + selecteur[3] - 1, (
        "Mention hors du dessous du champ", notice, selecteur
    )
    assert notice[0] >= selecteur[0] - 1 and notice[0] + notice[2] <= selecteur[0] + selecteur[2] + 1, (
        "Mention hors du panneau", notice, selecteur
    )
    assert "voice-reason" not in layout, (
        "la mention d'installation est répétée en pied de formulaire"
    )
    # Model that needs no transcription: neither a field nor a control.
    attendre_absence(
        f,
        "voice-transcription",
        "un modèle sans transcription garde le champ",
        ("voice-form", "voice-model", "voice-panel-modele-chatterbox"),
    )
    attendre_absence(
        f,
        "voice-transcription-toggle",
        "un modèle sans transcription garde le contrôle",
        ("voice-form", "voice-model", "voice-panel-modele-chatterbox"),
    )
    # Disabled "Generate" keeps the full width size of the installation button
    # (36 px high, identical 16 px margins).
    generateur = layout["voice-generate"]
    formulaire = layout["voice-form"]
    assert abs(generateur[0] - (formulaire[0] + 16)) <= 1, (
        "bouton Générer hors marge gauche", generateur, formulaire
    )
    assert abs(
        (generateur[0] + generateur[2]) - (formulaire[0] + formulaire[2] - 16)
    ) <= 1, ("bouton Générer non pleine largeur", generateur, formulaire)
    assert generateur[3] >= 36, ("bouton Générer trop bas", generateur)
    f.capture(f"voix-generate-inactif-{locale}")
    capture = f.capture(f"voix-modele-non-installe-{locale}")
    lumineux = pixels_lumineux(capture, notice)
    assert lumineux > 25, ("Mention non installé illisible", lumineux, notice)
    PREUVES[locale] = (notice, lumineux)

    avant_native = len(trace(f).get("native", []))
    avant_ouvertes = trace(f).get("opened", 0)
    cliquer_stable(f, "voice-generate")
    time.sleep(.6)
    assert len(trace(f).get("native", [])) == avant_native, (
        "« Générer » a envoyé une requête avec un modèle non installé"
    )
    assert trace(f).get("opened", 0) == avant_ouvertes, (
        "« Générer » a compté une génération avec un modèle non installé"
    )

    # 4. The answer of the catalog does not replace a manual choice that is
    #    still valid (chatterbox stays in the list), even when not installed.
    send(f, {"demo": "models", "data": models_aucun_installe()})
    attendre_cles(
        f,
        ("voice-panel-modele-chatterbox", "voice-model-notice", "voice-model"),
        "la réponse catalogue a écrasé un choix manuel encore valide",
    )

    # 5. Opened again with none installed: first entry of the catalog (higgs_v3
    #    here), with its explicit state; nothing invented.
    avant_retour = trace(f).get("closed", 0)
    cliquer_stable(f, "voice-back")
    f.wait(lambda: trace(f).get("closed", 0) == avant_retour + 1, "Retour non reçu")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire rouvert")
    layout = attendre_cles(
        f,
        ("voice-panel-modele-higgs_v3", "voice-model-notice", "voice-model"),
        "premier catalogue non choisi sans installé",
    )
    assert "voice-reason" not in layout, "mention répétée en pied sans installé"
    f.capture(f"voix-modele-aucun-installe-{locale}")

    # 6. Back to the original catalog (chatterbox installed): when opened again,
    #    the installed one takes over and the mention disappears.
    send(f, {"demo": "models", "data": models()})
    attendre_cle(
        f, "voice-panel-modele-higgs_v3",
        "la réponse catalogue a écrasé le modèle courant encore valide",
    )
    cliquer_stable(f, "voice-back")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire rouvert")
    layout = attendre_cle(f, "voice-panel-modele-chatterbox", "modèle installé non repris")
    assert "voice-model-notice" not in layout, "mention sur un modèle installé"
    # The transcription block of the previous model disappears: let the body
    # publish its rectangles again before aiming at the text field.
    time.sleep(.6)

    # 3. Real text on the keyboard, then frozen request.
    saisir_champ(
        f, "voice-text", "Bonjour depuis le flux", "texte du flux non saisi"
    )
    cliquer_stable(f, "voice-generate")
    f.wait(lambda: trace(f).get("native"), "payload tts-generate")
    native = trace(f)["native"][-1]
    assert native["command"] == "tts-generate"
    champs = native["fields"]
    assert champs["reference_mxc"] == "mxc://sion.test/voice-1"
    assert champs["text"] == "Bonjour depuis le flux"
    assert champs["name"] == "Bonjour depuis le flux"
    assert champs["reference"] == "", "chatterbox n'exige pas de transcription"
    assert champs["language"] == "fr"
    request = trace(f)["last_request"]

    # 4. Local result that can be listened to, injected as an answer of the
    #    engine.
    send(f, {"demo": "generated", "request": request, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat")
    layout = f.load("preview-layout.json")
    assert "voice-listen" in layout and "voice-publish" in layout
    f.capture("voix-resultat-local")

    # 5. Second request, exact counter, then Back: cancellation counted.
    avant = trace(f)["opened"]
    cliquer_stable(f, "voice-generate")
    f.wait(lambda: trace(f)["opened"] == avant + 1, "seconde génération")
    second = trace(f)["last_request"]
    avant_fermeture = trace(f)["closed"]
    cliquer_stable(f, "voice-back")
    f.wait(lambda: trace(f)["closed"] == avant_fermeture + 1, "retour non compté")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire encore peint")
    assert second in trace(f)["cancel"], "la génération remplacée doit être annulée"

    # 6a. Late progress of the cancelled generation: it enters through
    # `receive`, shows nothing and does not consume the removed id.
    avant_progress = trace(f)["progress"]
    send(f, {"demo": "progress", "request": second, "percent": 42})
    f.wait(
        lambda: trace(f)["progress"] == avant_progress + 1,
        "progression tardive non traitée",
    )
    assert "global-error" not in f.load("preview-layout.json"), (
        "la progression tardive affiche une erreur globale"
    )

    # 6. Final failure of a cancelled generation: it enters through `receive`
    #    and must be consumed by the removed id, without a global error banner.
    avant_failed = trace(f)["failed"]
    send(f, {"demo": "failed", "request": second, "message": "annulée par retour"})
    f.wait(lambda: trace(f)["failed"] == avant_failed + 1, "échec tardif non traité")
    assert "global-error" not in f.load("preview-layout.json"), (
        "l'échec d'une génération annulée affiche une erreur globale"
    )

    # 7. Late answer: a third generation is closed, then its result is
    #    delivered. The hook counts it, the panel must show nothing again.
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire rouvert")
    avant = trace(f)["opened"]
    cliquer_stable(f, "voice-generate")
    f.wait(lambda: trace(f)["opened"] == avant + 1, "génération à retarder")
    troisieme = trace(f)["last_request"]
    cliquer_stable(f, "voice-back")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    avant_late = trace(f)["late"]
    send(f, {"demo": "late", "request": troisieme, "local_audio": str(wav)})
    f.wait(lambda: trace(f)["late"] == avant_late + 1, "tardif non traité")
    assert "voice-result" not in f.load("preview-layout.json"), "tardif accepté"

    # 8. Listening: last action, because the player opens as an overlay and
    #    would hide the next clicks. The voice is opened again (the typed text
    #    is kept), generated again, then "Listen" is clicked: the `player`
    #    counter proves that the real player opened on the WAV.
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire rouvert")
    avant = trace(f)["opened"]
    cliquer_stable(f, "voice-generate")
    f.wait(lambda: trace(f)["opened"] == avant + 1, "génération de préécoute")
    dernier = trace(f)["last_request"]
    send(f, {"demo": "generated", "request": dernier, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat de préécoute")
    avant_player = trace(f).get("player", 0)
    cliquer_stable(f, "voice-listen")
    f.wait(lambda: trace(f).get("player", 0) == avant_player + 1, "lecteur non ouvert")
    f.capture("voix-prelecture")

    assert all(item["command"] != "tts-publish" for item in trace(f)["native"]), (
        "aucune publication ne doit partir du harnais"
    )
    f.capture("voix-retour-annule")


def exercise_install(window, process, log, destination) -> None:
    """Real installation click, without a network: payload, progress, success, error."""
    from importlib.machinery import SourceFileLoader

    feedback = SourceFileLoader(
        "feedback", str(ROOT / "build-scripts/check-gpui-feedback.py")
    ).load_module()
    f = feedback.Fixture(window, process, log, destination)
    locale = "en" if log.stem.endswith("-en") else "fr"

    f.wait(lambda: "board-sounds-tab" in f.load("preview-layout.json"), "panneau Sons")
    f.click("board-voices-tab")
    f.wait(lambda: "voice-library-viewport" in f.load("preview-layout.json"), "galerie Voix")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire inline")

    send(f, {"demo": "models", "data": models_sans_moteur()})
    layout = attendre_cles(
        f,
        ("voice-model", "voice-install-engine"),
        "bandeau moteur absent",
    )
    form = layout["voice-form"]
    moteur_bouton = layout["voice-install-engine"]
    assert moteur_bouton[2] < form[2] - 32 - 20, (
        "le bouton moteur doit être aligné au début, pas pleine largeur",
        moteur_bouton,
        form,
    )
    assert "voice-install" not in layout, "modèle installé avec bouton d'installation"
    f.capture(f"voix-moteur-absent-{locale}")

    # 1. Installation of the engine: real click, empty payload, progress,
    #    success.
    avant = trace(f).get("install_request")
    cliquer_stable(f, "voice-install-engine")
    f.wait(
        lambda: trace(f).get("install_request") != avant
        and trace(f)["native"][-1]["command"] == "tts-engine"
        and trace(f)["native"][-1]["fields"] == {},
        "tts-engine absent ou payload inattendu",
    )
    request = trace(f)["install_request"]
    assert trace(f)["native"][-1]["command"] == "tts-engine"
    assert trace(f)["native"][-1]["fields"] == {}
    send(f, {"demo": "install-progress", "request": request, "percent": 42})
    f.wait(lambda: trace(f).get("install_progress") == 1, "progrès moteur non traité")
    assert "voice-install-engine" in f.load("preview-layout.json")
    f.capture(f"voix-moteur-installation-{locale}")
    data = models()
    data["tts_engine"] = "/tmp/audiocpp_cli"
    send(f, {"demo": "installed", "request": request, "data": data})
    f.wait(lambda: trace(f).get("installed") == 1, "succès moteur non reçu")
    attendre_absence(
        f,
        "voice-install-engine",
        "bandeau moteur toujours peint après succès",
        ("voice-form", "voice-model"),
    )

    # 2. Manual choice of higgs (second entry), then full width button.
    choisir_modele_par_ordre(f, "higgs_v3", 1, "choix manuel de higgs")
    time.sleep(1.0)  # deferred closing of the popover before the capture
    layout = attendre_cles(
        f,
        ("voice-panel-modele-higgs_v3", "voice-model-notice", "voice-install",
         "voice-generate"),
        "bouton d'installation du modèle absent",
    )
    form = layout["voice-form"]
    bouton = layout["voice-install"]
    assert bouton[2] >= form[2] - 32 - 1, ("bouton non pleine largeur", bouton, form)
    assert bouton[0] >= form[0] + 16 - 1, ("bouton hors marge gauche", bouton, form)
    assert bouton[0] + bouton[2] <= form[0] + form[2] - 16 + 1, (
        "bouton hors marge droite", bouton, form
    )
    # "Generate" (disabled here) and "Install the model" share the same size:
    # identical width, position and height.
    generateur = layout["voice-generate"]
    assert abs(generateur[0] - bouton[0]) <= 1, (
        "Générer et Installer ne partagent pas la marge gauche", generateur, bouton
    )
    assert abs(generateur[2] - bouton[2]) <= 1, (
        "Générer et Installer n'ont pas la même largeur", generateur, bouton
    )
    assert abs(generateur[3] - bouton[3]) <= 1, (
        "Générer et Installer n'ont pas la même hauteur", generateur, bouton
    )
    assert generateur[3] >= 36, ("bouton Générer trop bas", generateur)
    f.capture(f"voix-modele-installable-{locale}")

    # 3. Installation of the model: exact payload, progress, success, manual
    #    selection kept although chatterbox is still the first installed.
    avant = len(trace(f)["native"])
    avant_id = trace(f).get("install_request")
    cliquer_stable(f, "voice-install")
    f.wait(
        lambda: trace(f).get("install_request") != avant_id
        and trace(f)["native"][-1]["fields"] == {"model": "higgs_v3"},
        "tts-model higgs absent ou payload inattendu",
    )
    request = trace(f)["install_request"]
    assert len(trace(f)["native"]) == avant + 1
    assert trace(f)["native"][-1]["command"] == "tts-model"
    assert trace(f)["native"][-1]["fields"] == {"model": "higgs_v3"}
    assert all(item["command"] != "tts-generate" for item in trace(f)["native"])
    send(f, {"demo": "install-progress", "request": request, "percent": 42})
    f.wait(lambda: trace(f).get("install_progress") == 2, "progrès modèle non traité")
    f.capture(f"voix-modele-installation-{locale}")
    send(f, {"demo": "installed", "request": request, "data": models_higgs_installe()})
    f.wait(lambda: trace(f).get("installed") == 2, "succès modèle non reçu")
    attendre_absence(
        f,
        "voice-install",
        "bouton d'installation encore peint",
        ("voice-form", "voice-model", "voice-panel-modele-higgs_v3"),
    )
    f.wait(
        lambda: "voice-panel-modele-higgs_v3" in f.load("preview-layout.json"),
        "sélection manuelle perdue après installation",
    )
    assert "voice-error" not in f.load("preview-layout.json")
    f.capture(f"voix-modele-installe-{locale}")

    # 4. Failure of an installation started on another voice: the error is
    #    consumed by its id, never painted on the current voice.
    choisir_modele_par_ordre(f, "qwen3_tts", 2, "choix manuel de qwen")
    attendre_cle(f, "voice-install", "bouton qwen absent")
    avant_id = trace(f).get("install_request")
    cliquer_stable(f, "voice-install")
    f.wait(
        lambda: trace(f).get("install_request") != avant_id
        and trace(f)["native"][-1]["fields"] == {"model": "qwen3_tts"},
        "tts-model qwen absent ou payload inattendu",
    )
    request = trace(f)["install_request"]
    cliquer_stable(f, "voice-back")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    cards = [
        cle for cle in f.load("preview-layout.json")
        if cle.startswith("voice-card-") and cle != VOICE_CARD
    ]
    assert cards, "aucune seconde voix pour le test d'erreur croisée"
    ouvrir_voix(f, cards[0], "seconde voix non ouverte")
    seconde = cards[0]
    evenement = seconde[len("voice-card-"):]
    attendre_cle(f, f"voice-panel-voix-{evenement}", "seconde voix non identifiée")
    # The Qwen target and its button are painted before the failure: if the
    # error of the other voice were badly filtered, it could therefore appear
    # here.
    choisir_modele_par_ordre(f, "qwen3_tts", 2, "choix qwen sur la seconde voix")
    time.sleep(1.0)  # deferred closing of the popover
    attendre_cles(
        f,
        ("voice-panel-modele-qwen3_tts", "voice-install", "voice-model-notice"),
        "cible qwen incomplète sur la seconde voix",
    )
    send(f, {"demo": "install-failed", "request": request, "message": "échec réseau simulé"})
    f.wait(lambda: trace(f).get("install_failed") == 1, "échec d'installation non traité")
    soeurs = ("voice-form", "voice-model", "voice-panel-modele-qwen3_tts", "voice-install")
    attendre_absence(f, "voice-install-error", "l'erreur d'installation d'une autre voix est peinte", soeurs)
    attendre_absence(f, "voice-error", "l'erreur d'une autre voix est peinte sur la voix courante", soeurs)
    assert "global-error" not in f.load("preview-layout.json"), (
        "l'échec d'installation d'une autre voix fuit dans le handler générique"
    )
    f.capture(f"voix-installation-erreur-ignoree-{locale}")

    # 5. Same target on the current voice: the error is visible, the new attempt
    #    leaves with a new id and an exact payload, then the success cleans up.
    attendre_cle(f, "voice-install", "bouton qwen retry absent")
    ancien = trace(f)["install_request"]
    cliquer_stable(f, "voice-install")
    f.wait(
        lambda: trace(f).get("install_request") != ancien
        and trace(f)["native"][-1]["fields"] == {"model": "qwen3_tts"},
        "retry qwen sans nouvel id/payload",
    )
    retry = trace(f)["install_request"]
    send(f, {"demo": "install-failed", "request": retry, "message": "échec simulé"})
    f.wait(lambda: trace(f).get("install_failed") == 2, "échec même cible non traité")
    attendre_cle(f, "voice-install-error", "erreur d'installation non peinte")
    f.capture(f"voix-installation-erreur-{locale}")
    cliquer_stable(f, "voice-install")
    f.wait(lambda: trace(f).get("install_request") != retry, "retry sans nouvel id")
    attendre_absence(
        f,
        "voice-install-error",
        "le retry ne purge pas l'erreur de la cible",
        ("voice-form", "voice-model", "voice-panel-modele-qwen3_tts", "voice-install"),
    )
    nouveau = trace(f)["install_request"]
    assert trace(f)["native"][-1]["fields"] == {"model": "qwen3_tts"}
    send(f, {"demo": "install-progress", "request": nouveau, "percent": 42})
    send(f, {"demo": "installed", "request": nouveau, "data": models_qwen_installe()})
    f.wait(lambda: trace(f).get("installed") == 3, "succès qwen non reçu")
    soeurs_qwen = ("voice-form", "voice-model", "voice-panel-modele-qwen3_tts")
    attendre_absence(f, "voice-install", "bouton qwen encore peint", soeurs_qwen)
    attendre_absence(f, "voice-install-error", "erreur qwen encore peinte", soeurs_qwen)
    f.wait(
        lambda: "voice-panel-modele-qwen3_tts" in f.load("preview-layout.json"),
        "sélection qwen perdue après succès",
    )
    f.capture(f"voix-installation-retry-succes-{locale}")
    assert all(item["command"] != "tts-publish" for item in trace(f)["native"])


def exercise_reference(window, process, log, destination) -> None:
    """Folded transcription, explicit correction, missing excerpt.

    Isolated profile: voice 1 carries "Bonjour", voice 3 "Bonsoir", voice 6 no
    transcription. No real synthesis: only the answers of the engine are
    simulated through the DEMO channel (5 commands in all, limit 9).
    """
    from importlib.machinery import SourceFileLoader

    feedback = SourceFileLoader(
        "feedback", str(ROOT / "build-scripts/check-gpui-feedback.py")
    ).load_module()
    f = feedback.Fixture(window, process, log, destination)
    wav = tone(f.profile / "reference.wav")
    locale = "en" if log.stem.endswith("-en") else "fr"

    def generer_et_lire(message: str, hint: list[float]) -> dict:
        return generer_au_bouton(f, message, hint)

    f.wait(lambda: "board-sounds-tab" in f.load("preview-layout.json"), "panneau Sons")
    f.click("board-voices-tab")
    f.wait(lambda: "voice-library-viewport" in f.load("preview-layout.json"), "galerie Voix")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire inline")

    # 1. Qwen selected automatically (the only installed one) on voice 1, which
    #    already carries "Bonjour": field and warning folded, discreet access
    #    present, Generate button active at full size.
    send(f, {"demo": "models", "data": models_utilisateur()})
    layout = attendre_cles(
        f,
        ("voice-panel-modele-qwen3_tts", "voice-text", "voice-generate",
         "voice-transcription-toggle"),
        "Qwen auto et transcription repliée",
    )
    assert "voice-transcription" not in layout, (
        "la transcription enregistrée est ouverte par défaut"
    )
    actif = layout["voice-generate"]
    form = layout["voice-form"]
    assert actif[3] >= 36, ("bouton Générer actif trop bas", actif)
    assert abs(actif[0] - (form[0] + 16)) <= 1, ("Générer hors marge gauche", actif, form)
    assert abs((actif[0] + actif[2]) - (form[0] + form[2] - 16)) <= 1, (
        "Générer non pleine largeur", actif, form
    )
    assert layout["voice-transcription-toggle"][2] > 80, (
        "accès « Modifier la transcription » illisible", layout["voice-transcription-toggle"]
    )
    attendre_valeur(
        f, "transcription_value", "Bonjour", "transcription de la voix 1 non chargée"
    )
    f.capture(f"voix-reference-repliee-{locale}")

    # 2. Real click with a text: the Qwen payload carries the saved
    #    transcription, without the user having seen it.
    saisir_champ(
        f, "voice-text", "Bonjour depuis la reference", "texte non saisi"
    )
    # Active button (accent) once the text is there, before the sending; the
    # payload below proves that the action is really available.
    f.capture(f"voix-generate-actif-{locale}")
    champs = generer_et_lire("payload tts-generate Qwen absent", actif)
    assert champs["model"] == "qwen3_tts", champs
    assert champs["reference"] == "Bonjour", champs
    assert champs["reference_mxc"] == "mxc://sion.test/voice-1", champs
    assert champs["text"] == "Bonjour depuis la reference", champs
    premier = trace(f)["last_request"]
    # Generation running: same geometry, centred "Generating…" label. The
    # progress line is already painted: the footer does not repeat it.
    en_cours = attendre_cles(
        f, ("voice-generate", "voice-progress"), "état de génération en cours"
    )
    assert "voice-reason" not in en_cours, (
        "le pied répète « Génération… » alors que la progression est visible"
    )
    assert abs(en_cours["voice-generate"][2] - actif[2]) <= 1, (
        "Générer rétrécit pendant la génération", en_cours["voice-generate"], actif
    )
    assert abs(en_cours["voice-generate"][3] - actif[3]) <= 1, (
        "Générer change de hauteur pendant la génération",
        en_cours["voice-generate"], actif,
    )
    f.capture(f"voix-generate-en-cours-{locale}")
    send(f, {"demo": "generated", "request": premier, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat Qwen")

    # 3. Explicit correction: the field appears before the text, with the saved
    #    value, and stays painted while typing.
    cliquer_stable(f, "voice-transcription-toggle")
    layout = attendre_au_dessus(
        f, "voice-transcription", "voice-text",
        "éditeur de transcription absent après le choix explicite",
    )
    layout = attendre_au_dessus(
        f, "voice-text", "voice-generate", "Générer n'a pas suivi le champ déplacé"
    )
    assert "voice-transcription-toggle" not in layout, (
        "l'accès secondaire reste peint quand l'éditeur est ouvert"
    )
    f.capture(f"voix-transcription-ouverte-{locale}")
    attendre_valeur(
        f, "transcription_value", "Bonjour", "la correction n'a pas repris l'extrait"
    )
    saisir_champ(
        f, "voice-transcription", "Bonsoir corrige", "correction non saisie"
    )
    layout = attendre_cles(
        f, ("voice-transcription", "voice-text", "voice-generate"),
        "l'éditeur disparaît pendant la saisie",
    )
    f.capture(f"voix-transcription-saisie-{locale}")
    champs = generer_et_lire("génération corrigée absente", layout["voice-generate"])
    assert champs["reference"] == "Bonsoir corrige", champs
    assert champs["text"] == "Bonjour depuis la reference", champs
    second = trace(f)["last_request"]
    send(f, {"demo": "generated", "request": second, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat corrigé")

    # 4. Change of voice: the opening is reset. Voice 3 carries "Bonsoir"; the
    #    previous correction is not reused.
    cliquer_stable(f, "voice-back")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    ouvrir_voix(f, "voice-card-$voice-3", "voix 3 non ouverte")
    layout = attendre_cles(
        f,
        ("voice-panel-voix-$voice-3", "voice-text", "voice-generate",
         "voice-transcription-toggle"),
        "état de transcription non réinitialisé sur la voix 3",
    )
    assert "voice-transcription" not in layout, (
        "l'éditeur reste ouvert après un changement de voix"
    )
    attendre_valeur(
        f, "transcription_value", "Bonsoir", "la voix 3 n'a pas chargé son extrait"
    )
    attendre_valeur(
        f,
        "text_value",
        "Bonjour depuis la reference",
        "le texte à prononcer n'est pas conservé entre les voix",
    )
    champs = generer_et_lire("payload de la voix 3 absent", layout["voice-generate"])
    assert champs["reference"] == "Bonsoir", champs
    assert champs["reference_mxc"] == "mxc://sion.test/voice-3", champs
    troisieme = trace(f)["last_request"]
    send(f, {"demo": "generated", "request": troisieme, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat voix 3")

    # 5. Voice 6 without a transcription: the field is exposed before the text,
    #    "Generate" stays blocked until it is filled in, then the display stays
    #    stable while typing goes on.
    cliquer_stable(f, "voice-back")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    ouvrir_voix(f, "voice-card-$voice-6", "voix 6 non ouverte")
    layout = attendre_au_dessus(
        f, "voice-transcription", "voice-text",
        "champ de transcription absent sur un extrait sans référence",
    )
    layout = attendre_au_dessus(
        f, "voice-text", "voice-generate", "Générer n'a pas suivi le champ requis"
    )
    assert "voice-transcription-toggle" not in layout, (
        "un extrait sans transcription n'a rien à replier"
    )
    attendre_valeur(
        f, "transcription_value", "", "la voix 6 ne doit hériter d'aucun extrait"
    )
    avant = len(trace(f).get("native", []))
    cliquer_stable(f, "voice-generate")
    time.sleep(.6)
    assert len(trace(f).get("native", [])) == avant, (
        "« Générer » est parti sans la transcription exigée"
    )
    f.capture(f"voix-transcription-requise-vide-{locale}")
    saisir_champ(f, "voice-transcription", "Bonjour", "référence requise non saisie")
    attendre_cles(
        f, ("voice-transcription", "voice-text", "voice-generate"),
        "le champ requis disparaît au premier caractère",
    )
    f.capture(f"voix-transcription-manquante-{locale}")
    champs = generer_et_lire(
        "génération sans référence après saisie", layout["voice-generate"]
    )
    assert champs["reference"] == "Bonjour", champs
    assert champs["reference_mxc"] == "mxc://sion.test/voice-6", champs
    quatrieme = trace(f)["last_request"]
    send(f, {"demo": "generated", "request": quatrieme, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat voix 6")
    # More typing: the editor stays painted and stable.
    saisir_champ(
        f, "voice-transcription", "Bonjour encore", "saisie supplémentaire perdue"
    )
    attendre_cles(
        f, ("voice-transcription", "voice-text", "voice-generate", "voice-result"),
        "affichage instable après une saisie supplémentaire",
    )
    f.capture(f"voix-transcription-manquante-saisie-{locale}")

    assert all(item["command"] != "tts-publish" for item in trace(f)["native"]), (
        "aucune publication ne doit partir du harnais"
    )


def exercise_extrait(window, process, log, destination) -> None:
    """Real listening of the reference, without generation or publication.

    Replaced border: the Matrix download of `mxc://sion.test/voice-1` is served
    by a public synthetic WAV (`SION_GPUI_TEST_VOICE_REFERENCE`). The decoding,
    the `Player`, the PCM position and the test sink
    (`SION_GPUI_TEST_AUDIO_SINK`) are those of the binary. No device or user
    profile is touched.
    """
    from importlib.machinery import SourceFileLoader

    feedback = SourceFileLoader(
        "feedback", str(ROOT / "build-scripts/check-gpui-feedback.py")
    ).load_module()
    f = feedback.Fixture(window, process, log, destination)
    locale = "en" if log.stem.endswith("-en") else "fr"
    late_wav = f.profile / "reference-late.wav"
    shutil.copyfile(REFERENCE_FIXTURE, late_wav)

    f.wait(lambda: "board-sounds-tab" in f.load("preview-layout.json"), "panneau Sons")
    f.click("board-voices-tab")
    f.wait(lambda: "voice-library-viewport" in f.load("preview-layout.json"), "galerie Voix")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire inline")
    send(f, {"demo": "models", "data": models_utilisateur()})
    layout = attendre_cles(
        f,
        ("voice-reference", "voice-reference-play", "voice-text",
         "voice-generate", "voice-transcription-toggle",
         "voice-panel-modele-qwen3_tts"),
        "carte d'extrait absente",
    )
    assert "voice-reason" not in layout, (
        "le pied répète « Texte à prononcer » alors que le champ est vide"
    )
    assert layout["voice-reference"][3] >= 70, (
        "carte d'extrait trop basse", layout["voice-reference"]
    )
    formulaire = layout["voice-form"]
    bouton_reference = layout["voice-reference-play"]
    assert bouton_reference[2] >= formulaire[2] - 32 - 20 - 2, (
        "« Écouter l’extrait » n'est pas une action pleine largeur",
        bouton_reference,
        formulaire,
    )
    assert bouton_reference[3] >= 36, (
        "« Écouter l’extrait » trop bas", bouton_reference
    )
    attendre_presente(f)
    capturer(f, f"voix-apres-texte-vide-{locale}")

    # Generation still blocked without a text: no dispatch.
    avant_native = len(trace(f).get("native", []))
    avant_ouvertes = trace(f).get("opened", 0)
    cliquer_stable(f, "voice-generate")
    time.sleep(.6)
    assert len(trace(f).get("native", [])) == avant_native, (
        "« Générer » a envoyé une requête avec un texte vide"
    )
    assert trace(f).get("opened", 0) == avant_ouvertes, (
        "« Générer » a compté une génération avec un texte vide"
    )

    # 1. Real click on the excerpt BEFORE any generation. The position comes
    #    from the consumed PCM, not from a demonstration timer.
    cliquer_stable(f, "voice-reference-play")
    lecture = attendre_trace(
        f,
        lambda t: t.get("reference_state") == "lecture"
        and t.get("reference_position", 0) >= 1000,
        "lecture PCM de l'extrait non démarrée",
        12.0,
    )
    assert lecture.get("reference_mxc") == "mxc://sion.test/voice-1", lecture
    assert 3000 <= lecture.get("reference_duration", 0) <= 5000, lecture
    position1 = lecture["reference_position"]
    capturer(f, f"voix-reference-lecture-{locale}")
    time.sleep(.6)
    suite = attendre_trace(
        f,
        lambda t: t.get("reference_position", 0) >= position1 + 250,
        "la position PCM n'avance pas",
        4.0,
    )
    assert suite["reference_position"] >= position1 + 250, (position1, suite)

    # 2. Stable pause, then playback resumes without a jump matching the pause.
    cliquer_stable(f, "voice-reference-play")
    pause = attendre_trace(
        f, lambda t: t.get("reference_paused") is True, "pause non reflétée", 4.0
    )
    position_pause = pause["reference_position"]
    time.sleep(.8)
    apres_pause = trace(f)
    assert apres_pause.get("reference_paused") is True, apres_pause
    assert apres_pause.get("reference_state") == "pause", apres_pause
    assert apres_pause.get("reference_position") == position_pause, (
        "la position PCM bouge pendant la pause", position_pause, apres_pause
    )
    attendre_presente(f)
    capturer(f, f"voix-reference-pause-{locale}")
    cliquer_stable(f, "voice-reference-play")
    reprise = attendre_trace(
        f,
        lambda t: t.get("reference_paused") is False
        and t.get("reference_position", 0) >= position_pause + 150,
        "reprise PCM non observée",
        6.0,
    )
    assert reprise["reference_position"] - position_pause < 1200, (
        "la reprise saute la durée de la pause", position_pause, reprise
    )

    # 3. Real end, then played again from the start.
    fin = attendre_trace(
        f, lambda t: t.get("reference_ended") is True, "fin de l'extrait absente", 10.0
    )
    assert fin.get("reference_state") == "termine", fin
    avant_clics = trace(f).get("reference_clicks", 0)
    cliquer_stable(f, "voice-reference-play")
    attendre_trace(
        f,
        lambda t: t.get("reference_ended") is False
        and t.get("reference_state") == "lecture"
        and t.get("reference_position", 0) < 900,
        "relecture non repartie de zéro",
        8.0,
    )
    assert trace(f).get("reference_clicks", 0) > avant_clics, "clic relecture non tracé"
    attendre_trace(
        f,
        lambda t: t.get("reference_position", 0) >= 400,
        "la relecture n'avance pas",
        4.0,
    )

    # 4. Transcription editor open: the player stays visible and moves on while
    #    typing.
    cliquer_stable(f, "voice-transcription-toggle")
    attendre_cle(f, "voice-transcription", "éditeur de transcription absent")
    time.sleep(.4)
    attendre_presente(f)
    capturer(f, f"voix-reference-transcription-ecoute-{locale}")
    avant_saisie = trace(f).get("reference_position", 0)
    saisir_champ(f, "voice-transcription", "Bonjour extrait", "transcription non saisie")
    apres_saisie = trace(f)
    assert "voice-reference-play" in f.load("preview-layout.json"), (
        "le lecteur disparaît pendant l'édition de la transcription"
    )
    assert (
        apres_saisie.get("reference_position", 0) > avant_saisie
        or apres_saisie.get("reference_ended") is True
    ), ("le lecteur ne progresse pas pendant l'édition", avant_saisie, apres_saisie)
    f.capture(f"voix-reference-transcription-{locale}")

    # 5. Back during the playback: only the reference player stops.
    if apres_saisie.get("reference_state") != "lecture":
        cliquer_stable(f, "voice-reference-play")
        attendre_trace(
            f, lambda t: t.get("reference_state") == "lecture", "relecture avant Retour", 6.0
        )
    avant_arrets = trace(f).get("reference_stop", 0)
    cliquer_stable(f, "voice-back")
    attendre_cle(f, "voice-library-viewport", "galerie absente après Retour")
    attendre_absence(f, "voice-form", "formulaire refermé")
    attendre_trace(
        f,
        lambda t: t.get("reference_stop", 0) == avant_arrets + 1
        and t.get("reference_state") == "repos",
        "le Retour n'a pas arrêté le lecteur de référence",
        5.0,
    )

    # 6. Stale answers: a file and a player failure that arrive after the
    #    closing are consumed, without a sound or a global error.
    reference = trace(f)
    request = reference.get("reference_request")
    lecteur = reference.get("reference_player")
    assert request is not None and lecteur is not None, reference
    send(f, {"demo": "reference-late", "request": request, "local_audio": str(late_wav)})
    f.wait(
        lambda: trace(f).get("reference_late") == 1,
        "réponse média tardive non injectée",
    )
    time.sleep(.4)
    layout = f.load("preview-layout.json")
    assert "voice-reference" not in layout, "une réponse média tardive a rouvert un lecteur"
    assert "global-error" not in layout, "une réponse média tardive fuit en erreur globale"
    avant_failed = trace(f).get("reference_failed_late", 0)
    send(f, {"demo": "reference-failed", "request": lecteur})
    f.wait(
        lambda: trace(f).get("reference_failed_late") == avant_failed + 1,
        "échec tardif de lecteur non injecté",
    )
    assert "global-error" not in f.load("preview-layout.json"), (
        "un PlayerFailed périmé fuit en erreur globale"
    )

    # 7. Another voice without a network fixture: local error and new attempt,
    #    no global output nor fictitious playback state.
    ouvrir_voix(f, "voice-card-$voice-3", "voix 3 non ouverte")
    attendre_cle(f, "voice-panel-voix-$voice-3", "voix 3 non identifiée")
    cliquer_stable(f, "voice-reference-play")
    layout = attendre_cles(
        f,
        ("voice-reference-error", "voice-reference-retry", "voice-reference-play"),
        "extrait indisponible sans erreur locale",
        12.0,
    )
    assert "global-error" not in layout, "l'extrait indisponible fuit en erreur globale"
    assert "voice-reference-time" not in layout, (
        "un état de lecture fictif est peint pour un extrait indisponible"
    )
    attendre_presente(f)
    time.sleep(.5)
    capturer(f, f"voix-reference-indisponible-{locale}")

    native = trace(f).get("native", [])
    assert all(item["command"] != "tts-generate" for item in native), (
        "le harnais d'extrait a déclenché une génération"
    )
    assert all(item["command"] != "tts-publish" for item in native), (
        "le harnais d'extrait a déclenché une publication"
    )
    assert not (f.profile / "preview-voice-command.json").exists(), (
        "le harnais d'extrait a déclenché un son/RTC"
    )
    print(
        f"OK extrait {locale} : PCM {position1}→{suite['reference_position']} ms, "
        f"pause stable {position_pause} ms, reprise {reprise['reference_position']} ms, "
        f"durée {fin['reference_duration']} ms",
        flush=True,
    )


def run() -> None:
    ui = _ui()
    DESTINATION.mkdir(parents=True, exist_ok=True)
    flow = DESTINATION / "flow"
    install = DESTINATION / "install"
    reference = DESTINATION / "reference"
    extrait = DESTINATION / "extrait"
    flow.mkdir(exist_ok=True)
    install.mkdir(exist_ok=True)
    reference.mkdir(exist_ok=True)
    extrait.mkdir(exist_ok=True)
    # Public 4 s WAV: only the network border is replaced; the real decoder, the
    # real `Player` and its PCM positions stay in the binary.
    reference_tone(REFERENCE_FIXTURE)
    os.environ["SION_GPUI_TEST_AUDIO_SINK"] = "1"
    os.environ["SION_GPUI_TEST_VOICE_REFERENCE"] = (
        f"mxc://sion.test/voice-1={REFERENCE_FIXTURE.resolve()}"
    )
    # "Before" capture of the shortened label: the artifact of the previous
    # binary (empty text, Qwen installed, duplicate in the footer) is kept next
    # to the "after" capture of the same state.
    avant_source = reference / "voix-reference-repliee-fr.png"
    avant_cible = extrait / "voix-avant-reduction-fr.png"
    if avant_source.is_file() and not avant_cible.is_file():
        shutil.copyfile(avant_source, avant_cible)
    # The four flows have the same scenario: separate folders, so that the log,
    # the scenario capture and the proofs of the others are not overwritten.
    for scenario in ("parity-board-voices-280", "parity-board-voices-280-en"):
        ui.run_scenario(BINAIRE, flow, scenario, exercise=exercise)
        # Reference flow: folded/corrected transcription and excerpt without a
        # reference. No real synthesis.
        ui.run_scenario(BINAIRE, reference, scenario, exercise=exercise_reference)
        # Separate installation flow: same scenarios, new profile, no real
        # download command.
        ui.run_scenario(BINAIRE, install, scenario, exercise=exercise_install)
        # Isolated listening flow: real decoding and PCM position of the
        # excerpt.
        ui.run_scenario(BINAIRE, extrait, scenario, exercise=exercise_extrait)
    assert set(PREUVES) == {"fr", "en"}, ("Preuves FR/EN incomplètes", PREUVES)
    notice_fr, pixels_fr = PREUVES["fr"]
    notice_en, pixels_en = PREUVES["en"]
    assert abs(notice_fr[3] - notice_en[3]) <= 1, (
        "Hauteur de la mention différente entre FR et EN", notice_fr, notice_en
    )
    assert pixels_fr > 25 and pixels_en > 25, (
        "Mention non installé illisible dans une locale", pixels_fr, pixels_en
    )
    print(
        f"OK mention non installé FR/EN : hauteurs {notice_fr[3]:.0f}/"
        f"{notice_en[3]:.0f} px, texte {pixels_fr}/{pixels_en} px clairs",
        flush=True,
    )


def main(argv: list[str]) -> int:
    if argv:
        print("usage: check-gpui-voice-panel-flow.py  (aucun argument)")
        return 2
    if os.environ.get("SION_VOICE_FLOW") != "1":
        raise SystemExit(
            "requiert SION_VOICE_FLOW=1 (canal preview-voice-panel-command.json, "
            "trace preview-voice-panel-trace.json, SION_PREVIEW_VOICE_PANEL=1 "
            "côté aperçu)."
        )
    run()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
