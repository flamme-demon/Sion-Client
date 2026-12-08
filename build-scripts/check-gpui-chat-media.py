#!/usr/bin/env python3
"""Check document/code bubbles, colored reactions, image fit/zoom and history."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def geometry():
        for _ in range(30):
            try:
                return json.loads((profile / "preview-layout.json").read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(0.02)
        raise AssertionError("Géométrie absente")

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], check=True, capture_output=True, timeout=5)
        if args[0] == "mousemove":
            # Let GPUI update its hover hitboxes before synthesizing a click.
            time.sleep(0.12)

    def capture(name):
        path = destination / f"media-{name}.png"
        subprocess.run(["import", "-window", window, str(path)], check=True, timeout=10)
        return path

    xdo("windowactivate", "--sync", window)
    time.sleep(0.5)
    if log.stem.startswith("parity-viewer-"):
        natural = json.loads((profile / "preview-viewer.json").read_text())

        def viewer_offset():
            return json.loads((profile / "preview-interactions.json").read_text())["scroll"]["viewer"]

        def fitted(label):
            # `preview-layout.json` est réécrit pendant la peinture : attendre
            # une frame complète plutôt qu'un instantané entre la purge des
            # clés volatiles et leur `record_bounds`.
            deadline = time.monotonic() + 8
            while True:
                time.sleep(0.15)
                bounds = geometry()
                frame = bounds.get("viewer-frame")
                picture = bounds.get("viewer-picture")
                footer = bounds.get("viewer-footer")
                backdrop = bounds.get("viewer-backdrop")
                if (
                    frame is not None
                    and picture is not None
                    and footer is not None
                    and backdrop is not None
                    and picture[2] <= frame[2] + 1
                    and picture[3] <= frame[3] + 1
                ):
                    break
                if time.monotonic() >= deadline:
                    raise AssertionError(f"{label}: lecteur incomplet ou non ajusté")
            width, height = backdrop[2], backdrop[3]
            assert abs(picture[0] + picture[2] / 2 - frame[0] - frame[2] / 2) < 2, (
                f"{label}: image décentrée horizontalement"
            )
            assert abs(picture[1] + picture[3] / 2 - frame[1] - frame[3] / 2) < 2, (
                f"{label}: image décentrée verticalement"
            )
            assert abs(picture[2] / picture[3] - natural["width"] / natural["height"]) < 0.02
            # Ajusté : jamais plus grande que la source, 90 % de largeur et
            # hauteur fenêtre − 144 px (200 px sous 480 px).
            assert picture[2] <= natural["width"] + 0.5 and picture[3] <= natural["height"] + 0.5, (
                f"{label}: petite source agrandie {picture} / {natural}"
            )
            assert picture[2] <= width * 0.90 + 1, f"{label}: largeur > 90 %"
            reserve = 200 if width <= 480 else 144
            assert picture[3] <= height - reserve + 1, f"{label}: hauteur hors marges"
            assert picture[1] + picture[3] <= footer[1] + 1, "Image sous le pied de fenêtre"
            # La lightbox a remplacé la carte modale : plus de panneau 920x650.
            assert "dialog" not in bounds, "La visionneuse passe encore par la carte modale"
            assert "viewer-previous" not in bounds and "viewer-next" not in bounds, (
                "Flèches affichées pour une image seule"
            )
            assert "viewer-counter" not in bounds, "Compteur affiché pour une image seule"
            assert "viewer-reply" not in bounds, "Répondre affiché pour une image sans message"
            # Taille au moins égale à l'ancien cadre 920/650, à source égale.
            old_width = max(1.0, min(920.0, width * 0.94) - 58.0)
            old_height = max(1.0, min(650.0, height * 0.90) - 144.0)
            scale = min(old_width / natural["width"], old_height / natural["height"], 1.0)
            assert picture[2] >= natural["width"] * scale - 1, f"{label}: image rétrécie"
            assert picture[3] >= natural["height"] * scale - 1, f"{label}: image rétrécie"
            capture(label)
            return frame, picture

        frame, picture = fitted(log.stem)
        before = viewer_offset()
        xdo("mousemove", "--window", window, round(picture[0] + picture[2] / 2), round(picture[1] + picture[3] / 2))
        xdo("click", 1)
        time.sleep(0.5)
        deadline = time.monotonic() + 8
        while True:
            bounds = geometry()
            if "viewer-picture" in bounds and abs(bounds["viewer-picture"][2] - natural["width"]) < 1:
                expanded = bounds["viewer-picture"]
                break
            assert time.monotonic() < deadline, (
                f"Zoom non appliqué : {bounds.get('viewer-picture')}, attendu {natural}"
            )
            time.sleep(0.1)
        assert abs(expanded[2] - natural["width"]) < 1 and abs(expanded[3] - natural["height"]) < 1, (
            f"Zoom non appliqué : {expanded}, attendu {natural}"
        )
        # Déjà à sa taille réelle en « Ajusté » et assez petite pour le
        # viewport du zoom : « 100 % » ne la déplace pas.
        if (abs(picture[2] - natural["width"]) < 1 and abs(picture[3] - natural["height"]) < 1
                and natural["height"] <= frame[3] - 224 and natural["width"] <= frame[2] - 32):
            assert abs(expanded[0] - picture[0]) < 2 and abs(expanded[1] - picture[1]) < 2, (
                f"l'image bouge entre Ajusté et 100 % : {picture} -> {expanded}"
            )
            print(f"{log.stem}: même place en Ajusté et à 100 %", flush=True)
        if natural["height"] > frame[3]:
            # Molette dans le viewport dédié.
            xdo("mousemove", "--window", window, round(frame[0] + frame[2] / 2), round(frame[1] + frame[3] / 2))
            xdo("click", "--repeat", 3, "--delay", 40, 5)
            time.sleep(0.3)
            scrolled = viewer_offset()
            assert scrolled[1] != before[1], "Le zoom vertical ne défile pas"
            capture(log.stem + "-zoom-scroll")
            # Glisser l'image déplace la vue réelle (pan), pas seulement la barre.
            xdo("mousemove", "--window", window, round(expanded[0] + expanded[2] / 2), round(expanded[1] + expanded[3] / 3))
            xdo("mousedown", 1)
            xdo("mousemove", "--window", window, round(expanded[0] + expanded[2] / 2), round(expanded[1] + expanded[3] / 3 - 80))
            xdo("mouseup", 1)
            time.sleep(0.3)
            assert viewer_offset() != scrolled, "Le glissement de l'image ne déplace pas la vue"
        # Cliquer la partie visible de l'image revient en mode ajusté.
        xdo("mousemove", "--window", window, round(frame[0] + frame[2] / 2), round(frame[1] + frame[3] / 2))
        xdo("click", 1)
        fitted(log.stem + "-after-zoom")
        xdo("windowsize", window, 950, 650)
        fitted(log.stem + "-narrow")
        print(f"OK {log.stem}: centrage, lightbox plein espace, zoom/pan et fenêtre étroite", flush=True)
        return

    if log.stem == "parity-history-scroll":
        bounds = geometry(); chat = bounds["chat"]
        xdo("mousemove", "--window", window, round(chat[0]+chat[2]/2), round(chat[1]+250))
        xdo("click", "--repeat", 8, "--delay", 40, 4)
        time.sleep(0.5)
        # `preview-layout.json` est réécrit à chaque peinture : une lecture
        # entre la purge des clés volatiles et leur `record_bounds` n'a aucune
        # ligne de message. Attendre une frame qui en porte une (le défaut est
        # un instantané pris trop tôt, jamais l'absence réelle d'ancre).
        deadline = time.monotonic()+8
        while True:
            before = geometry()
            rows = {k:r for k,r in before.items() if k.startswith("message-documents-") and 100 < r[1] < 500}
            if rows:
                break
            assert time.monotonic() < deadline, "Ancre visible absente"
            time.sleep(0.1)
        anchor = min(rows, key=lambda k: abs(rows[k][1]-300))
        started = time.monotonic()
        xdo("key", "--window", window, "F6")
        time.sleep(0.4)
        assert (profile / "preview-history-count").read_text() == "100", "La pagination de test n’a pas été exécutée"
        assert anchor in geometry() and abs(geometry()[anchor][1]-rows[anchor][1]) < 3, "L’historique déplace l’ancre visible"
        prepend_ms = round(1000*(time.monotonic()-started))
        # Les 20 messages antérieurs (100 lignes) se mesurent et se peignent en
        # plusieurs frames, lentes sous Lavapipe : compter les rendus avant que
        # cette repeinte soit finie attribuait ses frames aux 100 mises à jour
        # asynchrones (delta 6 → 15 selon la charge, alors qu'une seconde passe
        # du même trafic ne rend **aucune** frame). La repeinte de F6 reprend
        # ~0,6 s après un premier silence (mesuré : 7 frames entre 0,6 et
        # 1,5 s sans aucune touche), donc on exige 2,1 s sans rendu — sept
        # lectures égales — avant de prendre la mesure ; la borne `< 8` reste
        # celle du trafic.
        stable, quiet = None, 0
        for _ in range(60):
            current = int((profile / "preview-frame-count").read_text())
            quiet = quiet + 1 if current == stable else 0
            stable = current
            if quiet >= 7:
                break
            time.sleep(0.3)
        else:
            raise AssertionError("La repeinte de l’historique ne se stabilise pas")
        frames = int((profile / "preview-frame-count").read_text())
        xdo("key", "--window", window, "F7")
        deadline = time.monotonic()+8
        while not (profile / "preview-background-done").exists() and time.monotonic() < deadline:
            time.sleep(0.1)
        assert (profile / "preview-background-done").exists()
        delta = int((profile / "preview-frame-count").read_text())-frames
        assert delta < 8, f"Les 100 mises à jour d’un salon masqué redessinent l’écran : {delta}"
        result = {"anchor_preserved":True,"prepend_observation_delay_ms":prepend_ms,"background_updates":100,"main_renders_during_background_updates":delta}
        (destination / "history-performance.json").write_text(json.dumps(result, indent=2)+"\n")
        print(f"OK historique : ancre conservée, {delta} rendus pour 100 mises à jour d’un autre salon", flush=True)
        return

    colored = False
    def verify(label):
        nonlocal colored
        time.sleep(0.4)
        # Même précaution que pour l'ancre : attendre une frame complète plutôt
        # que lire l'instant entre la purge des clés volatiles et leur
        # `record_bounds` (échec isolé « assert rows » après une molette).
        deadline = time.monotonic()+8
        while True:
            bounds = geometry()
            rows = {k:r for k,r in bounds.items() if k.startswith("message-documents-")}
            if rows:
                break
            assert time.monotonic() < deadline, f"{label}: aucune ligne de message peinte"
            time.sleep(0.1)
        for key, rect in bounds.items():
            if key.startswith("bubble-documents-"):
                owner = rows.get(key.replace("bubble-", "message-"))
                if owner:
                    assert rect[1]+rect[3] <= owner[1]+owner[3]+1, f"{label}: bulle hors du message {key}"
            if key.startswith("file-documents-") and key.replace("file-", "message-") in rows:
                assert rect[2] >= 180 and rect[3] <= 70, f"{label}: métadonnées verticales {key} {rect}"
            if key.startswith("markdown-message-content-documents-") and key.endswith("-0"):
                number = int(key.split("documents-")[1].split("-")[0])
                if number % 4 in (1,2) and f"message-documents-{number}" in rows:
                    assert rect[2] >= 120 and rect[3] < 400, f"{label}: bloc de code rétréci {key} {rect}"
        screenshot = Image.open(capture(label)).convert("RGB")
        for key, rect in bounds.items():
            if key.startswith("reaction-documents-") and 0 <= rect[1] < screenshot.height-25:
                pixels = screenshot.crop((round(rect[0]),round(rect[1]),round(rect[0]+rect[2]),round(rect[1]+rect[3]))).tobytes()
                colored |= sum(pixels[i] > 150 and pixels[i+1] > 90 and pixels[i+2] < 100 for i in range(0, len(pixels), 3)) >= 8
    verify("documents-wide")
    for width,height in [(950,650),(1440,900)]:
        xdo("windowsize",window,width,height); time.sleep(0.3)
        verify(f"documents-{width}")
        chat = geometry()["chat"]
        xdo("mousemove", "--window", window, round(chat[0]+chat[2]/2), round(chat[1]+250))
        for step in range(3):
            xdo("click", "--repeat", 4, "--delay", 50, 4)
            verify(f"documents-{width}-scroll-{step}")
    assert colored, "La réaction emoji reste monochrome"
    print("OK fichiers/code : dimensions, défilement, tailles ; réaction emoji en couleur", flush=True)


if __name__ == "__main__":
    import sys
    scenarios = sys.argv[1:] or ["parity-chat-documents", "parity-history-scroll", "parity-viewer-portrait", "parity-viewer-landscape", "parity-viewer-small"]
    destination = ROOT / "sion-gpui/artifacts/regressions"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in scenarios:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
