#!/usr/bin/env python3
"""Suites de messages : un seul avatar et un seul nom par suite.

Scénario `parity-chat-grouping` : trois messages consécutifs de moi (dont un
avec aperçu de lien), puis deux messages de Camille. Règle Tauri
(`MessageList.tsx` showHeader + `Message.tsx`) : l'avatar et le nom ne sont
peints qu'au premier message d'une suite, pour tous les auteurs — mes propres
messages y compris. Les messages groupés réservent la place de l'avatar
(36 px), donc le bord droit des bulles de la suite ne bouge pas.

Scénario `parity-chat-albums-grouped` : un album de deux images qui prolonge
un message de moi partage la même règle (`chat_albums.rs`).
"""
import importlib.util
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ui = load("gpui_ui", "build-scripts/check-gpui-ui.py")
feedback = load("gpui_feedback", "build-scripts/check-gpui-feedback.py")
link = load("gpui_link", "build-scripts/check-gpui-link-preview.py")

AVATARS = {"avatar-grouping-0", "avatar-grouping-3"}
AUTHORS = {"author-grouping-0", "author-grouping-3"}
MINE = [0, 1, 2]
OTHER = [3, 4]


def stable_layout(f, required):
    f.wait(
        lambda: all(key in f.load("preview-layout.json") for key in required),
        f"Géométrie incomplète : {required}",
    )
    for _ in range(60):
        first = f.load("preview-layout.json")
        time.sleep(.2)
        second = f.load("preview-layout.json")
        if first == second:
            return second
    raise AssertionError("Géométrie instable")


def grouping(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    bounds = stable_layout(
        f, [f"message-grouping-{index}" for index in MINE + OTHER] + ["link-preview-card"]
    )

    print(f"lignes de la suite : {[bounds[f'message-grouping-{i}'] for i in MINE + OTHER]}", flush=True)

    avatars = {key for key in bounds if key.startswith("avatar-")}
    assert avatars == AVATARS, f"Avatars peints : {sorted(avatars)}"
    authors = {key for key in bounds if key.startswith("author-")}
    assert authors == AUTHORS, f"Noms d'auteur peints : {sorted(authors)}"

    # Les messages groupés gardent la largeur de l'avatar, pour les deux
    # auteurs ; seul le premier de chaque suite peint l'avatar carré.
    for index in MINE + OTHER:
        slot = bounds[f"slot-avatar-grouping-{index}"]
        assert abs(slot[2] - 36) <= 1, f"Place d'avatar {index} : {slot}"
    for index in (0, 3):
        avatar = bounds[f"avatar-grouping-{index}"]
        assert abs(avatar[2] - 36) <= 1 and abs(avatar[3] - 36) <= 1, (
            f"Avatar {index} non carré : {avatar}"
        )

    # Bord droit identique pour mes trois bulles, à la même distance du bord
    # de la ligne (29 px de marge + 36 px d'avatar + 8 px d'espacement).
    right_edges = [bounds[f"bubble-grouping-{index}"][0] + bounds[f"bubble-grouping-{index}"][2] for index in MINE]
    assert max(right_edges) - min(right_edges) <= 1, (
        f"Bords droits des bulles groupées différents : {right_edges}"
    )
    gaps = [bounds[f"message-grouping-{index}"][0] + bounds[f"message-grouping-{index}"][2] - right_edges[i]
            for i, index in enumerate(MINE)]
    assert max(gaps) - min(gaps) <= 1, f"Place d'avatar inégale dans la suite : {gaps}"
    assert all(abs(gap - 73) <= 2 for gap in gaps), (
        f"Bord droit des bulles non aligné sur la place de l'avatar : {gaps}"
    )

    # L'aperçu de lien est peint dans la deuxième bulle de ma suite, pas dans
    # une ligne séparée.
    card = bounds["link-preview-card"]
    bubble = bounds["bubble-grouping-1"]
    assert bubble[0] <= card[0] and card[0] + card[2] <= bubble[0] + bubble[2] + 1, (
        "Carte d'aperçu hors de la bulle du lien"
    )
    assert bubble[1] <= card[1] and card[1] + card[3] <= bubble[1] + bubble[3] + 1, (
        "Carte d'aperçu hors de la bulle du lien (vertical)"
    )

    assert "/page" in link.REQUESTS, f"Page d'aperçu non demandée : {link.REQUESTS}"
    print(f"capture : {f.capture('suites')}", flush=True)
    print(
        "OK suites : un seul avatar et un seul nom par suite "
        f"({sorted(avatars)} / {sorted(authors)}), bulles alignées ({right_edges})",
        flush=True,
    )


def grouped_album(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    bounds = stable_layout(
        f, ["album-album-grouped-1", "message-album-grouped-0", "message-album-grouped-1"]
    )

    avatars = {key for key in bounds if key.startswith("avatar-")}
    assert avatars == {"avatar-album-grouped-0"}, f"Avatars de l'album : {sorted(avatars)}"
    authors = {key for key in bounds if key.startswith("author-")}
    assert authors == {"author-album-grouped-0"}, f"Noms de l'album : {sorted(authors)}"
    slot = bounds["slot-avatar-album-grouped-1"]
    assert abs(slot[2] - 36) <= 1, f"Place d'avatar de l'album : {slot}"

    album = bounds["album-album-grouped-1"]
    row = bounds["message-album-grouped-1"]
    gap = row[0] + row[2] - (album[0] + album[2])
    assert abs(gap - 73) <= 2, f"Album non aligné sur la place de l'avatar : {gap}"

    print(f"capture : {f.capture('album-groupe')}", flush=True)
    print(
        f"OK album groupé : un seul avatar et un seul nom ({sorted(avatars)} / {sorted(authors)}), "
        f"mosaïque alignée ({gap:.0f} px du bord)",
        flush=True,
    )


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder le contrôle hors du bureau utilisateur")
    port = link.start_server()
    os.environ["SION_PREVIEW_LINK_URL"] = f"http://127.0.0.1:{port}/page"
    os.environ["SION_GPUI_PREVIEW_LINK_FIXTURE"] = "1"
    destination = ROOT / "sion-gpui/artifacts/chat-grouping"
    destination.mkdir(parents=True, exist_ok=True)
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    ui.run_scenario(binary, destination, "parity-chat-grouping", exercise=grouping)
    ui.run_scenario(binary, destination, "parity-chat-albums-grouped", exercise=grouped_album)
    for log in destination.glob("*.log"):
        assert "[panic]" not in log.read_text(errors="replace"), f"panique pendant {log.name}"
    print("OK suites de messages : avatar et nom au premier message seulement", flush=True)
