#!/usr/bin/env python3
"""Harnais du parcours inline Voix (branchement `UiAction::VoicePanel`).

La carte d'une voix ouvre le formulaire inline ; le canal DÉMO
`preview-voice-panel-command.json` n'existe que sur `parity-board-voices*`,
avec `SION_PREVIEW_VOICE_PANEL=1`. `preview-voice-command.json` reste réservé
aux badges vocaux.

Protocole démo, un seul canal borné, aucune synthèse ni publication :

  `<profil>/preview-voice-panel-command.json` — écrit ici par remplacement atomique,
  supprimé par le hook après traitement :
    { "demo": "models", "data": { ... } }        // réponse exacte Query::Models
    { "demo": "generated", "request": N, "local_audio": "<profil>/flow.wav" }
    { "demo": "late", "request": N, "local_audio": "<profil>/flow.wav" }
    { "demo": "failed", "request": N, "message": "..." }
    { "demo": "progress", "request": N, "percent": M }
    { "demo": "install-progress", "request": N, "percent": M }
    { "demo": "installed", "request": N, "data": { ... } }
    { "demo": "install-failed", "request": N, "message": "..." }
  Maximum 9 commandes par scénario ; toute autre clé est refusée par le hook.
  `local_audio` doit être un WAV régulier enfant du profil, sinon refusé.

  `<profil>/preview-voice-panel-trace.json` — écrit par le hook, lu par `Fixture.load` :
    { "native": [ { "command": "tts-generate", "fields": { ... } } ],
      "opened": N, "closed": N, "cancel": [N, ...], "last_request": N,
      "late": N, "failed": N, "progress": N, "player": N }

Le WAV est une tonalité locale de 0,4 s fabriquée **dans le profil** du
scénario. Aucune commande ne déclenche audio.cpp, un téléchargement, une
écriture Matrix ou une diffusion ; aucune publication n'est jamais demandée.

Prouvé une fois branché : clic réel sur une voix → formulaire inline (aucun
`dialog`), modèle sélectionné peint, texte saisi au clavier, payload
`tts-generate` figé, résultat préécoutable, `Retour` qui annule, réponse
tardive ignorée. Le second flow (`exercise_install`) prouve en plus le clic
d'installation moteur/modèle, les payloads, progrès, succès et l'erreur croisée
sans réseau. Non prouvé : téléchargement réel, génération réelle, publication,
diffusion, et l'annulation d'une publication déjà partie (impossible).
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
# WAV public du harnais, fourni à la place du téléchargement Matrix de la
# référence ; il traverse le vrai décodeur et le vrai lecteur PCM.
REFERENCE_FIXTURE = DESTINATION / "voice-reference-fixture.wav"
VOICE_CARD = "voice-card-$voice-1"
# `preview-voice-command.json` appartient déjà aux badges vocaux : le volet
# Voix a son propre canal, borné au scénario `parity-board-voices`.
COMMAND = "preview-voice-panel-command.json"
TRACE = "preview-voice-panel-trace.json"
# Preuve croisée FR/EN de la mention sous le champ fermé, remplie par chaque
# scénario et comparée après la boucle (même processus).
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
    """Tonalité locale mono 24 kHz — aucun son réel, aucun réseau."""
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
    """Catalogue exact de la capture : seuls Qwen est installé, en 3e."""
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
    """Aucun installé : le contrat retombe sur la première entrée, avec état."""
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
    """Catalogue avec chatterbox installé, higgs non, moteur absent."""
    data = models()
    data["tts_engine"] = None
    return data


def models_higgs_installe() -> dict:
    """Après installation de higgs : chatterbox reste premier installé."""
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
    """Choix réel par position dans le menu (index 0 = première entrée)."""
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
    """Attend une frame qui contient la clé et rend SON snapshot.

    Les clés volatiles sont purgées à chaque frame et seules les zones
    repeintes les réécrivent : relire le fichier après l'attente peut tomber
    sur une frame sans la clé. Les assertions doivent porter sur le snapshot
    qui la contient, jamais sur une relecture ultérieure.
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
    """Comme `attendre_cle`, mais exige toutes les clés dans la même frame."""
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
    """Absence stable : layout lisible, sondes sœurs présentes, frames stables."""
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
    """Choix réel au menu : clic du champ, settle 0,6 s, clavier, oracle = id.

    `DropdownMenu` part sans entrée sélectionnée : un `Down` pose l'index 0,
    puis `Return` confirme (sans `Down`, `Return` ne fait rien). Le clic et la
    confirmation sont rejoués si Lavapipe perd une frappe ; l'oracle reste la
    clé exacte `voice-panel-modele-<id>`, jamais un texte peint.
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
    """Deux frames identiques contenant toutes les sondes demandées.

    Une frame partielle peut peindre la carte sans la galerie (ou l'inverse) :
    cliquer dessus au mauvais instant perd le geste sous Lavapipe.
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
    """Ouvre une carte et vérifie l'effet ; rejoue un clic réel perdu.

    Le clic X11 arrive parfois pendant la repose de la galerie après un Retour
    (carte survolée, aucun `voice-form`). Chaque tentative reste un vrai clic ;
    l'oracle est l'ouverture réelle du formulaire, jamais un état supposé.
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
    """Attend deux frames cohérentes où `haut` est entièrement au-dessus de `bas`.

    `attendre_cles` peut rendre une frame mixte : la nouvelle sonde est peinte
    alors que celle du champ déplacé garde encore son ancien rectangle. Une
    capture ou une assertion d'ordre doit attendre la géométrie reposée.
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
    """Attend deux rectangles non nuls identiques.

    Une frame peut omettre la clé (zone non repeinte) : ces absences sont
    ignorées, seule une vraie dérive du rectangle casse la stabilité.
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
    """Clique au rectangle stable sans le relire après le survol : sous
    Lavapipe, `Fixture.click` voit parfois deux rectangles pour ce champ
    pendant que le corps se repose, et renonce."""
    rect = attendre_rect_stable(fixture, cle)
    fixture.point(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
    fixture.xdo("click", 1)
    time.sleep(.25)


def attendre_valeur(
    fixture, cle: str, valeur: str, message: str, seconds: float = 10.0
) -> None:
    """Trace DÉMO de la valeur réellement reçue par un champ.

    Dix secondes bornées : sous Lavapipe, une frappe peut attendre plusieurs
    frames ; l'échec nomme le préfixe réellement reçu.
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
    """Après la sonde de peinture, laisse deux frames et un settle.

    Le trace de layout est écrit au prepaint ; `import -window` peut encore
    lire le tampon précédent sous Lavapipe. Deux frames supplémentaires et un
    court repos garantissent que la capture montre la valeur.
    """
    try:
        avant = int((fixture.profile / "preview-frame-count").read_text())
    except (FileNotFoundError, ValueError):
        time.sleep(.8)
        return
    # gpui-pre (GPUI Kit 0.12) ne redessine plus une fenêtre au repos : si
    # aucune frame ne suit pendant 1,5 s, plus rien ne change et la dernière
    # image peinte est celle présentée.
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
    """Saisie réelle avec oracle de valeur et de repeinte.

    Le clic X11 sur un champ peut tomber pendant une repose de frame sous
    Lavapipe : la valeur reçue par l'`InputState` (trace DÉMO) est l'oracle,
    jamais le simple envoi des touches. La sonde de peinture porte la longueur
    effective, donc la capture ne peut pas précéder l'affichage de la valeur.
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
    """Clique « Générer » au gabarit connu et prouve l'émission du payload.

    La sonde est persistante tant que le formulaire est ouvert ; le survol
    force au besoin une repeinte. Un clic perdu est rejoué, l'oracle restant
    la commande `tts-generate` réellement journalisée.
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
    """Pixels de texte clairs dans un rectangle : preuve que la ligne est peinte."""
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
    """Colonnes peintes du libellé : la dernière ne doit pas toucher le bord."""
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
    """Un seul canal, remplacement atomique, consommation attendue."""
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
    """Capture après un focus réel : sous Xvfb, `import` peut relire le tampon
    de la première présentation tant que la fenêtre n'a pas reçu de damage."""
    try:
        fixture.xdo("windowfocus", fixture.window)
    except Exception:
        pass
    time.sleep(.3)
    return fixture.capture(name)


def attendre_trace(fixture, predicat, message: str, seconds: float = 8.0) -> dict:
    """Attend une condition sur la trace DÉMO, sans supposer un état peint."""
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
    """Extrait synthétique audible de 4 s : deux hauteurs alternées.

    Le fichier est public (aucune capture privée) et sert uniquement à faire
    traverser le vrai décodeur et le vrai lecteur PCM par le harnais.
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

    # 1. La fixture démarre sur Sons : attendre son état, cliquer Voix, puis
    #    attendre la galerie avant de cliquer une carte.
    f.wait(lambda: "board-sounds-tab" in f.load("preview-layout.json"), "panneau Sons")
    f.click("board-voices-tab")
    f.wait(lambda: "voice-library-viewport" in f.load("preview-layout.json"), "galerie Voix")
    ouvrir_voix(f, VOICE_CARD)
    f.wait(lambda: "voice-form" in f.load("preview-layout.json"), "formulaire inline")

    # 2. Catalogue exact de la capture, livré APRÈS l'ouverture : le champ
    #    fermé doit choisir le premier installé (Qwen, 3e entrée), pas
    #    « chatterbox » qui n'est pas installé. Aucune mention ici.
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
    # Voix déjà renseignée + modèle exigeant : aucun champ de transcription
    # ouvert, seulement l'accès secondaire discret.
    assert "voice-transcription" not in layout, (
        "la transcription enregistrée est ouverte par défaut"
    )
    assert "voice-transcription-toggle" in layout, (
        "l'accès « Modifier la transcription » manque sur une voix renseignée"
    )
    # Le libellé fermé porte le nom ET la taille : la dernière colonne peinte
    # ne touche pas le bord, donc aucune ellipse ne remplace « 4.1 Go ».
    libelle = layout["voice-model-label"]
    assert libelle[2] >= 180, ("Libellé modèle trop étroit", libelle)
    capture = f.capture(f"voix-modele-initial-qwen-{locale}")
    colonnes = colonnes_texte(capture, libelle)
    assert colonnes, "Libellé du modèle vide"
    assert max(colonnes) <= libelle[2] - 12, (
        "Libellé tronqué au bord (ellipse)", libelle, max(colonnes)
    )
    f.capture("voix-formulaire-inline")

    # 3. Choix manuel d'un NON installé, menu fermé : la mention est une ligne
    #    d'état dédiée sous le champ, peinte en entier, et le pied ne la
    #    répète pas. Le choix reste possible ; « Générer » reste bloqué.
    choisir_modele(f, "chatterbox", "choix manuel du modèle non installé")
    # Le popover se referme sur une frame différée sous Lavapipe : attendre le
    # repaint du champ avant de lire la géométrie et de capturer, sinon la
    # preuve visuelle montre encore le menu et l'ancien modèle.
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
    # Modèle sans exigence de transcription : ni champ, ni contrôle.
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
    # « Générer » désactivé garde le gabarit plein largeur du bouton
    # d'installation (36 px de haut, marges de 16 px identiques).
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

    # 4. La réponse du catalogue ne remplace pas un choix manuel encore
    #    valide (chatterbox reste dans la liste), même non installé.
    send(f, {"demo": "models", "data": models_aucun_installe()})
    attendre_cles(
        f,
        ("voice-panel-modele-chatterbox", "voice-model-notice", "voice-model"),
        "la réponse catalogue a écrasé un choix manuel encore valide",
    )

    # 5. Réouverture sans aucun installé : première entrée du catalogue
    #    (higgs_v3 ici), avec son état explicite ; rien d'inventé.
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

    # 6. Retour au catalogue d'origine (chatterbox installé) : à la
    #    réouverture, l'installé reprend la main et la mention disparaît.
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
    # Le bloc transcription du modèle précédent disparaît : laisser le corps
    # republier ses rectangles avant de viser le champ texte.
    time.sleep(.6)

    # 3. Texte réel au clavier, puis requête figée.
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

    # 4. Résultat local préécoutable, injecté comme une réponse du moteur.
    send(f, {"demo": "generated", "request": request, "local_audio": str(wav)})
    f.wait(lambda: "voice-result" in f.load("preview-layout.json"), "résultat")
    layout = f.load("preview-layout.json")
    assert "voice-listen" in layout and "voice-publish" in layout
    f.capture("voix-resultat-local")

    # 5. Deuxième demande, compteur exact, puis Retour : annulation comptée.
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

    # 6a. Progression tardive de la génération annulée : elle entre par
    #     `receive`, n'affiche rien et ne consomme pas l'id retiré.
    avant_progress = trace(f)["progress"]
    send(f, {"demo": "progress", "request": second, "percent": 42})
    f.wait(
        lambda: trace(f)["progress"] == avant_progress + 1,
        "progression tardive non traitée",
    )
    assert "global-error" not in f.load("preview-layout.json"), (
        "la progression tardive affiche une erreur globale"
    )

    # 6. Échec terminal d'une génération annulée : il entre par `receive` et
    #    doit être consommé par l'id retiré, sans bandeau d'erreur global.
    avant_failed = trace(f)["failed"]
    send(f, {"demo": "failed", "request": second, "message": "annulée par retour"})
    f.wait(lambda: trace(f)["failed"] == avant_failed + 1, "échec tardif non traité")
    assert "global-error" not in f.load("preview-layout.json"), (
        "l'échec d'une génération annulée affiche une erreur globale"
    )

    # 7. Réponse tardive : on referme une troisième génération, puis on livre
    #    son résultat. Le hook le compte, le volet ne doit rien réafficher.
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

    # 8. Préécoute : dernier geste, car le lecteur s'ouvre en overlay et
    #    masquerait les clics suivants. On rouvre la voix (le texte saisi est
    #    conservé par `openVoice`), on régénère, puis on clique « Écouter » :
    #    le compteur `player` prouve l'ouverture du vrai lecteur sur le WAV.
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
    """Clic réel d'installation, sans réseau : payload, progrès, succès, erreur."""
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

    # 1. Installation du moteur : clic réel, payload vide, progrès, succès.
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

    # 2. Choix manuel de higgs (2e entrée), puis bouton plein largeur.
    choisir_modele_par_ordre(f, "higgs_v3", 1, "choix manuel de higgs")
    time.sleep(1.0)  # fermeture différée du popover avant capture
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
    # « Générer » (désactivé ici) et « Installer le modèle » partagent le
    # même gabarit : largeur, position et hauteur identiques.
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

    # 3. Installation du modèle : payload exact, progrès, succès, sélection
    #    manuelle conservée malgré chatterbox toujours premier installé.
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

    # 4. Échec d'une installation lancée sur une autre voix : l'erreur est
    #    consommée par l'id, jamais peinte sur la voix courante.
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
    # La cible Qwen et son bouton sont peints avant l'échec : si l'erreur de
    # l'autre voix était mal filtrée, elle pourrait donc apparaître ici.
    choisir_modele_par_ordre(f, "qwen3_tts", 2, "choix qwen sur la seconde voix")
    time.sleep(1.0)  # fermeture différée du popover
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

    # 5. Même cible sur la voix courante : l'erreur est visible, le retry
    #    repart avec un nouvel id et un payload exact, puis le succès nettoie.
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
    """Transcription repliée, correction explicite, extrait manquant.

    Profil isolé : voix 1 porte « Bonjour », voix 3 « Bonsoir », voix 6 aucune
    transcription. Aucune synthèse réelle : seules les réponses du moteur sont
    simulées par le canal DÉMO (5 commandes au total, plafond 9).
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

    # 1. Qwen sélectionné automatiquement (seul installé) sur la voix 1, qui
    #    porte déjà « Bonjour » : champ et avertissement repliés, accès discret
    #    présent, bouton Générer actif au gabarit plein.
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

    # 2. Vrai clic avec texte : le payload Qwen porte la transcription
    #    enregistrée, sans que l'utilisateur l'ait vue.
    saisir_champ(
        f, "voice-text", "Bonjour depuis la reference", "texte non saisi"
    )
    # Bouton actif (accent) une fois le texte présent, avant l'envoi ; le
    # payload ci-dessous prouve que l'action est réellement disponible.
    f.capture(f"voix-generate-actif-{locale}")
    champs = generer_et_lire("payload tts-generate Qwen absent", actif)
    assert champs["model"] == "qwen3_tts", champs
    assert champs["reference"] == "Bonjour", champs
    assert champs["reference_mxc"] == "mxc://sion.test/voice-1", champs
    assert champs["text"] == "Bonjour depuis la reference", champs
    premier = trace(f)["last_request"]
    # Génération en cours : même géométrie, libellé « Génération… » centré.
    # La ligne de progression est déjà peinte : le pied ne la répète pas.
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

    # 3. Correction explicite : le champ apparaît avant le texte, avec la
    #    valeur enregistrée, et reste peint pendant la saisie.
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

    # 4. Changement de voix : l'ouverture est réinitialisée. La voix 3 porte
    #    « Bonsoir » ; la correction précédente n'est pas réutilisée.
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

    # 5. Voix 6 sans transcription : le champ est exposé avant le texte,
    #    « Générer » reste bloqué jusqu'à la saisie, puis l'affichage reste
    #    stable pendant qu'on continue à taper.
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
    # Saisie supplémentaire : l'éditeur reste peint et stable.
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
    """Écoute réelle de la référence, sans génération ni publication.

    Frontière remplacée : le téléchargement Matrix de `mxc://sion.test/voice-1`
    est servi par un WAV synthétique public (`SION_GPUI_TEST_VOICE_REFERENCE`).
    Le décodage, le `Player`, la position PCM et le puits de test
    (`SION_GPUI_TEST_AUDIO_SINK`) sont ceux du binaire. Aucun périphérique ni
    profil utilisateur n'est touché.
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

    # Génération toujours bloquée sans texte : aucun dispatch.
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

    # 1. Clic réel sur l'extrait AVANT toute génération. La position vient du
    #    PCM consommé, pas d'un chrono de démonstration.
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

    # 2. Pause stable, puis reprise sans saut correspondant à la pause.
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

    # 3. Fin réelle, puis relecture depuis le début.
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

    # 4. Éditeur de transcription ouvert : le lecteur reste visible et avance
    #    pendant la saisie.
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

    # 5. Retour pendant la lecture : arrêt du seul lecteur de référence.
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

    # 6. Réponses périmées : un fichier et un échec de lecteur arrivés après
    #    la fermeture sont consommés, sans son ni erreur globale.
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

    # 7. Autre voix sans fixture réseau : erreur locale et relance, pas de
    #    sortie globale ni d'état de lecture fictif.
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
    # WAV public de 4 s : seule la frontière réseau est remplacée ; le vrai
    # décodeur, le vrai `Player` et ses positions PCM restent dans le binaire.
    reference_tone(REFERENCE_FIXTURE)
    os.environ["SION_GPUI_TEST_AUDIO_SINK"] = "1"
    os.environ["SION_GPUI_TEST_VOICE_REFERENCE"] = (
        f"mxc://sion.test/voice-1={REFERENCE_FIXTURE.resolve()}"
    )
    # Capture « avant » de la réduction du libellé : l'artefact du binaire
    # précédent (texte vide, Qwen installé, doublon en pied) est conservé à
    # côté de la capture « après » du même état.
    avant_source = reference / "voix-reference-repliee-fr.png"
    avant_cible = extrait / "voix-avant-reduction-fr.png"
    if avant_source.is_file() and not avant_cible.is_file():
        shutil.copyfile(avant_source, avant_cible)
    # Les quatre flows ont le même scénario : dossiers distincts pour ne pas
    # écraser le journal, la capture de scénario ni les preuves de l'autre.
    for scenario in ("parity-board-voices-280", "parity-board-voices-280-en"):
        ui.run_scenario(BINAIRE, flow, scenario, exercise=exercise)
        # Flow de référence : transcription repliée/corrigée et extrait sans
        # référence. Aucune synthèse réelle.
        ui.run_scenario(BINAIRE, reference, scenario, exercise=exercise_reference)
        # Flow d'installation séparé : mêmes scénarios, profil neuf, aucune
        # commande de téléchargement réelle.
        ui.run_scenario(BINAIRE, install, scenario, exercise=exercise_install)
        # Flow d'écoute isolé : vrai décodage et position PCM de l'extrait.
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
