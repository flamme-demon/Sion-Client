#!/usr/bin/env python3
"""Message menu: deletion confirmed in the same menu.

The first click on "Delete the message" must send nothing; the same anchor
paints "Delete this message?" / "Cancel", and only the confirmation emits
exactly one `{room, event}`. The proofs come from the probes of
`message_menu.rs` (`preview-message-menu-phase.json`,
`preview-message-delete.jsonl`) and from real X11 actions.
"""
import importlib.util
import json
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py"
)
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

DELETE_LABEL = "Supprimer le message"
CONFIRM_LABEL = "Supprimer ce message ?"
CANCEL_LABEL = "Annuler"


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    scenario = Path(log.name).stem
    f.xdo("windowsize", "--sync", window, 1440, 900)
    time.sleep(0.3)

    def layout():
        return f.load("preview-layout.json")

    def phase():
        return f.load("preview-message-menu-phase.json")

    def trace():
        path = f.profile / "preview-message-delete.jsonl"
        if not path.exists():
            return []
        return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]

    def sends():
        return [entry for entry in trace() if entry["kind"] == "dispatch"]

    def armed():
        return [entry for entry in trace() if entry["kind"] == "arm"]

    def cancellations():
        return [entry for entry in trace() if entry["kind"] == "cancel"]

    def row(name):
        f.wait(lambda: name in layout(), "Ligne absente : " + name)
        return f.bounds(name)

    def right_click(name):
        rect = row(name)
        f.point(rect[0] + 40, rect[1] + 16)
        f.xdo("click", 3)

    def wait_phase(number, event):
        def reached():
            data = phase()
            return data["phase"] == number and data["event"] == event
        f.wait(reached, f"Phase {number} absente pour {event}")
        return phase()

    def wait_closed():
        f.wait(
            lambda: "message-menu" not in layout()
            and not (f.profile / "preview-message-menu-phase.json").exists(),
            "Le menu ne se ferme pas",
        )

    def entry(name):
        f.wait(lambda: name in layout(), "Entrée de menu absente : " + name)
        return f.bounds(name)

    def click_entry(name):
        rect = entry(name)
        f.point(rect[0] + min(rect[2] / 2, 60), rect[1] + rect[3] / 2)
        f.xdo("click", 1)
        time.sleep(0.15)

    def active_room():
        return f.load("preferences.json")["active_room"]

    def set_power(power):
        (f.profile / "preview-message-delete-power.json").unlink(missing_ok=True)
        temporary = f.profile / "preview-message-delete-command.tmp"
        temporary.write_text(json.dumps({"power": power}))
        temporary.replace(f.profile / "preview-message-delete-command.json")
        f.wait(
            lambda: f.load("preview-message-delete-power.json")["moi"] == power
            and f.load("preview-message-delete-power.json")["room"] == "!preview-0:sion.test",
            "Niveau de suppression non appliqué",
        )

    def one_window():
        windows = f.xdo("search", "--onlyvisible", "--pid", process.pid).split()
        assert len(windows) == 1, ("Fenêtre surnuméraire", windows)

    def no_dialog():
        data = layout()
        assert "dialog" not in data, "Une modale a été ouverte"
        assert "message-preview-dialog" not in data, "Une seconde surface a été ouverte"
        one_window()

    def assert_sends(count):
        found = sends()
        assert len(found) == count, ("Envois inattendus", found)

    if scenario == "parity-message-delete-norights":
        f.wait(lambda: "message-preview-2" in layout(), "Le fil n'est pas peint")
        time.sleep(0.8)
        set_power(0)
        # Someone else's message without the right: no delete entry. One's own
        # message keeps it (rule: author OR deletion level).
        right_click("message-preview-1")
        data = wait_phase(1, "$preview-1")
        assert data["power"]["moi"] == 0, data
        labels = data["labels"]
        assert DELETE_LABEL not in labels, ("Entrée de suppression sans droit", labels)
        assert CONFIRM_LABEL not in labels, labels
        f.capture("menu-third-party-norights")
        f.key("Escape")
        wait_closed()
        right_click("message-preview-2")
        labels = wait_phase(1, "$preview-2")["labels"]
        assert DELETE_LABEL in labels, ("L'auteur perd le droit de supprimer", labels)
        f.key("Escape")
        wait_closed()
        assert_sends(0)
        print("OK message-delete norights : tiers sans entrée, auteur conservé", flush=True)
        return

    assert scenario == "parity-message-delete"
    assert active_room() == "!preview-0:sion.test"
    f.wait(lambda: "message-preview-2" in layout(), "Le fil n'est pas peint")
    time.sleep(0.8)
    set_power(100)

    # 1. The first click arms the confirmation, without sending.
    right_click("message-preview-2")
    data = wait_phase(1, "$preview-2")
    assert data["power"]["moi"] == 100, data
    labels = data["labels"]
    assert DELETE_LABEL in labels, labels
    assert (f.profile / "preview-chat-menu-opened").exists()
    f.wait(lambda: "message-menu" in layout(), "Le menu n'est pas peint")
    menu = f.bounds("message-menu")
    assert menu[2] > 100 and menu[3] > 80, ("Menu non peint", menu)
    f.capture("menu-open")
    click_entry("message-menu-delete")
    confirm = wait_phase(2, "$preview-2")
    assert confirm["labels"] == [CONFIRM_LABEL, CANCEL_LABEL], confirm["labels"]
    anchor = confirm["position"]
    assert abs(anchor[0] - menu[0]) <= 1 and abs(anchor[1] - menu[1]) <= 1, (
        "La confirmation n'est pas ancrée au clic",
        anchor,
        menu,
    )
    no_dialog()
    f.capture("menu-confirm")
    assert len(armed()) == 1, ("Armement manquant", trace())
    assert_sends(0)

    # 2. Enter alone: no destruction preselected.
    f.key("Return")
    time.sleep(0.4)
    assert phase()["phase"] == 2, "Entrée a fermé la confirmation"
    assert_sends(0)
    f.key("Escape")
    wait_closed()
    assert len(cancellations()) == 1, ("Annulation non tracée", trace())
    assert_sends(0)

    # 3. "Cancel" with the mouse.
    right_click("message-preview-2")
    wait_phase(1, "$preview-2")
    click_entry("message-menu-delete")
    wait_phase(2, "$preview-2")
    click_entry("message-menu-cancel")
    wait_closed()
    assert len(cancellations()) == 2, trace()
    assert_sends(0)

    # 4. Click outside the menu: it closes without activating anything behind.
    right_click("message-preview-2")
    wait_phase(1, "$preview-2")
    click_entry("message-menu-delete")
    wait_phase(2, "$preview-2")
    other = f.bounds("espaces")
    f.point(other[0] + other[2] / 2, other[1] + 20)
    f.xdo("click", 1)
    wait_closed()
    assert active_room() == "!preview-0:sion.test", "Le clic hors menu a changé de salon"
    assert_sends(0)

    # 5. Opened again: the confirmation phase did not stay armed.
    right_click("message-preview-2")
    labels = wait_phase(1, "$preview-2")["labels"]
    assert DELETE_LABEL in labels and CONFIRM_LABEL not in labels, labels
    f.capture("menu-reopened")
    f.key("Escape")
    wait_closed()
    assert_sends(0)

    # 6. Confirmation with the keyboard: exactly one sending, the right target.
    right_click("message-preview-2")
    wait_phase(1, "$preview-2")
    click_entry("message-menu-delete")
    wait_phase(2, "$preview-2")
    f.key("Down")
    time.sleep(0.15)
    f.key("Return")
    f.wait(lambda: len(sends()) == 1, "La confirmation n'envoie pas la suppression")
    wait_closed()
    sent = sends()[0]
    assert sent["room"] == "!preview-0:sion.test", sent
    assert sent["event"] == "$preview-2", sent
    assert sent["account"] == ["@apercu:sion.test", "APERCU"], sent
    no_dialog()
    f.capture("after-confirm")
    assert "message-preview-2" in layout(), "Le message a disparu sans serveur"
    assert_sends(1)

    # 7. Positive check of the right: with `moi = 100 >= niveau_suppression`,
    #    someone else's message does offer the deletion (so the `-norights`
    #    scenario proves its absence by the permission, not by a missing
    #    detail). Then the permission is removed between arming and the final
    #    click: nothing may be sent.
    right_click("message-preview-1")
    labels = wait_phase(1, "$preview-1")["labels"]
    assert DELETE_LABEL in labels, ("Un modérateur ne peut plus supprimer un tiers", labels)
    f.capture("menu-moderator-third-party")
    click_entry("message-menu-delete")
    wait_phase(2, "$preview-1")
    set_power(0)
    click_entry("message-menu-confirm")
    wait_closed()
    refused = [entry for entry in trace() if entry["kind"] == "refused"]
    assert len(refused) == 1 and refused[0]["reason"] == "Forbidden", refused
    assert refused[0]["event"] == "$preview-1", refused
    assert_sends(1)
    f.capture("permission-lost")

    report = {
        "scenario": scenario,
        "arm": len(armed()),
        "cancels": len(cancellations()),
        "refused": [entry for entry in trace() if entry["kind"] == "refused"],
        "sends": sends(),
        "anchor": anchor,
    }
    (destination / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(
        "OK message-delete : premier clic sans envoi, annulation, clic dehors, "
        "réouverture désarmée, confirmation unique sur la bonne cible",
        flush=True,
    )


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/message-delete-2026-11-20"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ("parity-message-delete", "parity-message-delete-norights"):
        selected = destination / scenario
        selected.mkdir(parents=True, exist_ok=True)
        (selected / "report.json").unlink(missing_ok=True)
        feedback.ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui",
            selected,
            scenario,
            exercise=exercise,
        )
