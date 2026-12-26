#!/usr/bin/env python3
"""Check poll creation and poll cards on a private X11 display."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

MAX_CARD = 420.0
MIN_CARD = 240.0


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def action():
        path = f.profile / "preview-poll-action.json"
        return json.loads(path.read_text()) if path.exists() else None

    def clear_action():
        (f.profile / "preview-poll-action.json").unlink(missing_ok=True)

    def box(key):
        f.wait(lambda: key in layout(), "Élément absent : " + key)
        return layout()[key]

    def click(key):
        # `Fixture.click` waits for bounds stable over two readings: a prepaint
        # canvas may empty a dynamic row during the redraw.
        f.click(key)

    def inside(inner, outer, tolerance=1.0):
        return (inner[0] >= outer[0] - tolerance
                and inner[1] >= outer[1] - tolerance
                and inner[0] + inner[2] <= outer[0] + outer[2] + tolerance
                and inner[1] + inner[3] <= outer[1] + outer[3] + tolerance)

    def settled():
        """Two identical readings: the list ends its initial scrolling."""
        layout()
        time.sleep(.25)
        return layout()

    def reveal(key):
        """Brings the element into the viewport of the LIST.

        GPUI cuts each hitbox by the `content_mask` of its clipping ancestors: a
        card above the viewport stays visible but can no longer be clicked.
        `chat-message-list` decides, not the `chat` module. A virtualised row
        outside the viewport has no bounds: go up to the top of the thread, then
        down until it is seen whole.
        """
        view = box("chat-message-list")

        def visible(current):
            rect = current.get(key)
            return bool(rect) and rect[1] >= view[1] + 2 \
                and rect[1] + rect[3] <= view[1] + view[3] - 2

        current = settled()
        if visible(current):
            return
        f.point(view[0] + view[2] / 2, view[1] + view[3] / 2)
        f.xdo("click", "--repeat", 60, "--delay", 20, 4)
        time.sleep(.25)
        current = layout()
        if visible(current):
            return
        for _ in range(80):
            f.xdo("click", "--repeat", 2, "--delay", 30, 5)
            time.sleep(.07)
            current = layout()
            if visible(current):
                return
        assert False, ("Élément introuvable dans le fil", key, view)

    def verify_cards(name, strict):
        """Measures the drawn cards.

        In strict mode each card is first brought into the viewport (hitboxes
        and bounds only exist for what is drawn). In a narrow window what stays
        displayed is measured: the limited width and the containment of the
        answers are checked wherever a card exists.
        """
        measured = {}
        for message, count in (("poll-open", 4), ("poll-closed", 2), ("poll-echo", 2)):
            key = f"poll-card-{message}"
            if strict:
                reveal(key)
            geometry = settled()
            if key not in geometry:
                assert not strict, ("carte absente", name, message)
                continue
            card = geometry[key]
            assert MIN_CARD <= card[2] <= MAX_CARD, ("largeur de carte", name, message, card)
            assert card[3] > 40, ("carte vide", name, message, card)
            previous_bottom = card[1]
            rows = 0
            for index in range(count):
                row = geometry.get(f"poll-answer-{message}-{index}")
                if not row:
                    assert not strict, ("réponse absente", name, message, index)
                    continue
                assert inside(row, card), ("réponse hors carte", name, message, index, row, card)
                assert row[1] >= previous_bottom - 1, ("réponses superposées", name, message)
                assert row[3] > 20, ("réponse écrasée", name, message, index)
                previous_bottom = row[1] + row[3]
                rows += 1
            assert rows > 0, ("aucune réponse mesurée", name, message)
            if strict:
                assert previous_bottom <= card[1] + card[3] + 1, ("débordement bas", name, message)
            measured[message] = {"width": card[2], "answers": rows}
            f.capture(f"{name}-{message}")
        return measured

    f.xdo("windowactivate", "--sync", window)
    f.wait(lambda: "poll-card-poll-open" in layout(), "Carte de sondage absente")
    measured = verify_cards("poll-cards-1440", strict=True)

    # Taller window for the interactions: the three cards and their answers then
    # fit whole in the visible area.
    f.xdo("windowsize", "--sync", window, 1440, 1000)
    time.sleep(.4)

    # A click adds an answer in multiple choice, then removes it.
    reveal("poll-answer-poll-open-1")
    clear_action()
    click("poll-answer-poll-open-1")
    f.wait(lambda: action() is not None, "Vote non journalisé")
    vote = action()
    assert vote["kind"] == "vote" and vote["event"] == "$poll-open", vote
    assert vote["payload"]["answers"] == ["0", "1"], vote
    reveal("poll-answer-poll-open-0")
    clear_action()
    click("poll-answer-poll-open-0")
    f.wait(lambda: action() is not None, "Retrait non journalisé")
    assert action()["payload"]["answers"] == [], action()

    # A local echo can receive neither a vote nor a closing.
    reveal("poll-answer-poll-echo-0")
    clear_action()
    click("poll-answer-poll-echo-0")
    time.sleep(.3)
    assert action() is None, ("vote sur un écho local", action())

    # No closing possible: the author is another account, the echo is local.
    geometry = layout()
    assert "poll-end-poll-open" not in geometry, "Clôture proposée à un non-modérateur"
    assert "poll-end-poll-echo" not in geometry, "Clôture proposée sur un écho local"

    for width, height in [(950, 650), (800, 650)]:
        f.xdo("windowsize", "--sync", window, width, height)
        time.sleep(.45)
        verify_cards(f"poll-cards-{width}", strict=False)

    result = {"cards": sorted(measured), "open_card_width": measured["poll-open"]["width"],
              "answers_checked": measured["poll-open"]["answers"],
              "vote_multi": True, "vote_retract": True, "no_close_for_others": True,
              "narrow_windows": [950, 800]}
    (destination / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    print("OK sondages : " + json.dumps(result, ensure_ascii=False), flush=True)


def exercise_form(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load("preview-layout.json")

    def action():
        path = f.profile / "preview-poll-action.json"
        return json.loads(path.read_text()) if path.exists() else None

    def box(key):
        f.wait(lambda: key in layout(), "Élément absent : " + key)
        return layout()[key]

    def click(key):
        rect = box(key)
        f.point(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
        f.xdo("click", 1)
        time.sleep(.18)

    def answers():
        geometry = layout()
        return sum(1 for key in geometry if key.startswith("poll-emoji-") and key != "poll-emoji-0")

    f.xdo("windowactivate", "--sync", window)
    dialog = box("poll-dialog")
    assert 380 <= dialog[2] <= MAX_CARD + 1, ("largeur du formulaire", dialog)
    assert answers() == 3, answers()
    # Three answers: the removal is offered on each line.
    assert "poll-remove-0" in layout(), "Retrait absent à trois réponses"
    flags = box("poll-flag-multiple")
    assert flags[3] > 10, flags

    # Fourth answer, then back to three.
    click("poll-add-answer")
    f.wait(lambda: answers() == 4, "Réponse ajoutée absente")
    f.capture("poll-form-four-answers")
    # Geometry at the exact time of the capture, to measure the centring.
    geometry = layout()
    (destination / "poll-form-four-answers.layout.json").write_text(
        json.dumps(geometry, indent=2) + "\n")
    # Vertical centring measured by pixel: the text must be centred within ±3
    # px.
    from PIL import Image
    image = Image.open(destination / "poll-form-four-answers.png").convert("L")
    largeur_image = image.size[0]
    pixels = list(image.tobytes())
    for key in ("poll-question", "poll-answer-field-0", "poll-answer-field-1"):
        x, y, width, height = [int(round(v)) for v in geometry[key]]
        rows = [yy for yy in range(y + 2, y + height - 2)
                if sum(1 for xx in range(x + 12, x + 112)
                       if pixels[yy * largeur_image + xx] > 120) >= 2]
        assert rows, ("champ sans texte mesurable", key)
        haut = rows[0] - y
        bas = (y + height - 1) - rows[-1]
        assert abs(haut - bas) <= 3, ("texte non centré", key, haut, bas)
    click("poll-remove-3")
    f.wait(lambda: answers() == 3, "Retrait sans effet")
    assert "poll-remove-0" in layout(), "Retrait perdu à trois réponses"

    # Minimum of two answers: no removal offered any more.
    click("poll-remove-2")
    f.wait(lambda: answers() == 2, "Second retrait sans effet")
    assert not any(key.startswith("poll-remove-") for key in layout()), \
        "Retrait proposé à deux réponses"
    assert "poll-add-answer" in layout(), "Ajout perdu au minimum"

    # Deadline: a closed selector that only unfolds its choices when opened.
    select = box("poll-deadline")
    assert 30 <= select[3] <= 40, ("hauteur du sélecteur", select)
    assert not any(key.startswith("poll-deadline-option-") for key in layout()), \
        "Choix d'échéance affichés avant ouverture"
    assert "poll-ends" not in layout(), "Champ de date affiché sans le choisir"

    click("poll-deadline")
    f.wait(lambda: "poll-deadline-option-custom" in layout(), "Sélecteur qui ne s'ouvre pas")
    f.capture("poll-form-deadline-open")
    click("poll-deadline-option-custom")
    f.wait(lambda: "poll-ends" in layout(), "Champ de date absent")
    f.wait(lambda: not any(key.startswith("poll-deadline-option-") for key in layout()),
           "Sélecteur resté ouvert après le choix")

    click("poll-deadline")
    f.wait(lambda: "poll-deadline-option-1h" in layout(), "Sélecteur qui ne se rouvre pas")
    click("poll-deadline-option-1h")
    f.wait(lambda: "poll-ends" not in layout(), "Champ de date conservé")

    (f.profile / "preview-poll-action.json").unlink(missing_ok=True)
    # Hovering a solid button must not erase its label.
    bouton = box("poll-submit")
    f.point(bouton[0] + bouton[2] / 2, bouton[1] + bouton[3] / 2)
    time.sleep(.4)
    f.capture("poll-submit-hover")
    # Emptied question: the placeholder comes back and Create stays inert.
    click("poll-question")
    f.key("ctrl+a")
    f.key("BackSpace")
    time.sleep(.35)
    f.capture("poll-form-empty-question")
    click("poll-submit")
    time.sleep(.4)
    assert action() is None, "Création possible sans question"
    f.xdo("type", "--delay", "25", "Quel jour pour la session ?")
    time.sleep(.4)

    click("poll-submit")
    f.wait(lambda: action() is not None, "Soumission non journalisée")
    submitted = action()
    assert submitted["kind"] == "poll", submitted
    payload = submitted["payload"]
    # The two remaining answers, in the order of the form.
    assert payload["answers"] == ["Vendredi soir", "Samedi après-midi"], payload
    assert payload["multiple"] is True and payload["secret"] is False, payload
    remaining = payload["ends_ts"] - time.time() * 1000
    assert 3_000_000 < remaining < 3_900_000, ("échéance à une heure", remaining)

    result = {"dialog_width": dialog[2], "answers_at_open": 3, "answers_after_add": 4,
              "remove_from_three": True, "minimum_two_answers": True,
              "custom_deadline_field": True, "payload_answers": 2,
              "payload_multiple": True, "deadline_one_hour": True}
    (destination / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    print("OK formulaire de sondage : " + json.dumps(result, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser l'affichage privé"
    cases = ["parity-poll", "parity-poll-form"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios", nargs="*", choices=cases, default=cases)
    args = parser.parse_args()
    destination = ROOT / "sion-gpui/artifacts/polls-nov10"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in args.scenarios:
        selected = destination / scenario
        selected.mkdir(parents=True, exist_ok=True)
        (selected / "report.json").unlink(missing_ok=True)
        run = exercise_form if scenario == "parity-poll-form" else exercise
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui", selected, scenario, exercise=run
        )
