#!/usr/bin/env python3
"""Transcription module of the voice rooms, on fixtures.

`parity-transcript*` scenarios, without a microphone, network or Matrix session:

- `parity-transcript` (FR, 280 px column): two v2 session rooms linked to the voice room (live
  and yesterday), a third linked to ANOTHER voice room (never listed), a v1 session and
  segments without a session (legacy, read only). Live/History tabs, ⋯ menu painted at the
  root, microphone toggle simulated at the border of the dispatch, sorted history (active
  first), detail isolated by session room, Copy/Summarise targeting the displayed corpus, then
  leaving the voice room (the menu can no longer act).
- `parity-transcript-en`: same paths in English.
- `parity-transcript-band`: 100 px band; the ⋯ menu must leave the band, the history becomes a
  horizontal row.
- `parity-transcript-armed`: waiting for a second participant (Cancel), manual choice of the
  model visible, no action before the click.
- `parity-transcript-retry`: the history fails to load through an answer made on
  `Event::TranscriptHistory`, local error and real Try again button, old answer rejected then
  success of the new id.
- `live` (same fixture as `parity-transcript`): synthetic Matrix segment delivered through the
  same `Event::Sion` as the real flow, shown only once (replayed id deduplicated) and without
  letting another session in.
- `summary` (same fixture as `parity-transcript`): real "Summarise" click, single request
  matched to the displayed corpus, progress, long Markdown result, wide scrolling reader
  (allocated height, whole copy), opening again without a request, failure/new attempt on
  another session, late answer ignored, publication of `com.sion.transcript.summary` in the
  session room (never `m.room.message`), partial published summary opened without a new
  generation with badge + author, then Markdown export that attaches the summary.
- `export` (same fixture): real "Export .md" click with `SION_GPUI_TEST_EXPORT_PATH`, file
  written by the backend runtime, title, Transcription section reduced to the lines of the
  displayed session (then of the group without a session), no segment of another session, no
  summary without a prior computation.
- `delete-mine`, `delete-all`, `delete-member`, `delete-rate`, `delete-tombstone`: "Remove my
  participation" and "Delete the session" with a real confirmation, redaction traces
  (`preview-transcript-delete.jsonl`), tombstone first in complete mode, kicks then leave, 429
  simulated on an id tried again without a duplicate, received tombstone that stops the ASR
  and removes the session from the history. No server, no microphone.

The active ⋯ menu carries two distinct entries: "Stop my microphone" (local) and "End for
everyone" (traced in `preview-transcript-end.jsonl` with the exact room and id; no real Matrix
session is ended).

The microphone actions are traced in `preview-transcript-action.jsonl`; no real voice command
is sent. The history answers are injected through `preview-transcript-command.json` (no
server, no microphone).
"""
import importlib.util
import json
import os
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py"
)
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)
ui = feedback.ui

ROOM = "!preview-3:sion.test"
OTHER_CHAT = "!preview-0:sion.test"
LIVE = "session-live"
YESTERDAY = "session-yesterday"
OLD = "session-old"
# View key of a history line: session room for a v2 meeting, `legacy:<id>` for a
# v1 session, empty for the lines without a session.
VIEW_KEYS = {
    LIVE: "!preview-session:sion.test",
    YESTERDAY: "!preview-session-yesterday:sion.test",
    OLD: "legacy:session-old",
}
# Live only holds the current session: the three lines without a session no
# longer enter it, they stay in their group of the History.
LIVE_CORPUS = ["$live-1", "$live-2", "$live-3"]
LEGACY_CORPUS = ["$legacy-1", "$legacy-2", "$legacy-3"]
OLD_CORPUS = ["$old-1", "$old-2"]
OLD_TEXT = "Alex : Présentation du prototype.\nLou : Questions sur le calendrier."
LEGACY_TEXT = (
    "Lou : Ancien segment sans session 1.\n"
    "Camille : Ancien segment sans session 2.\n"
    "Alex : Ancien segment sans session 3."
)
LIVE_TEXT = (
    "Camille : Ouverture de la réunion et tour de table.\n"
    "Alex : Le point sur les invitations est prêt.\n"
    "Camille : Prochaine étape : relire le compte-rendu."
)


def state(f):
    return f.load("preview-transcript.json")


def actions(f):
    path = f.profile / "preview-transcript-action.jsonl"
    if not path.is_file():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def wait_state(f, predicate, message):
    f.wait(lambda: predicate(state(f)), message)


def assert_inside(inner, outer, label):
    x, y, w, h = inner
    ox, oy, ow, oh = outer
    assert ox - 1 <= x and oy - 1 <= y and x + w <= ox + ow + 1 and y + h <= oy + oh + 1, (
        f"{label} hors de son conteneur : {inner} dans {outer}"
    )


def assert_fills_content(f, control, label):
    """The main control takes its column.

    `transcript-content` is the flex column that carries all the controls of the
    state: comparing the rectangle of the button with its own covers both the
    narrow column and the band, without depending on the paddings of
    `transcript-state`.
    """
    content = f.bounds("transcript-content")
    bounds = f.bounds(control)
    assert abs(bounds[2] - content[2]) <= 2, (
        f"{label} ne remplit pas sa colonne : largeur {bounds[2]:.1f} px "
        f"pour {content[2]:.1f} px ({control}={bounds}, content={content})"
    )
    assert abs(bounds[0] - content[0]) <= 1, (
        f"{label} n'est pas aligné au bord gauche de sa colonne : {bounds} / {content}"
    )
    assert abs((bounds[0] + bounds[2]) - (content[0] + content[2])) <= 2, (
        f"{label} n'atteint pas le bord droit de sa colonne : {bounds} / {content}"
    )


def export_path(f):
    """File imposed on this case by `SION_GPUI_TEST_EXPORT_PATH`."""
    path = os.environ.get("SION_GPUI_TEST_EXPORT_PATH")
    assert path, "SION_GPUI_TEST_EXPORT_PATH absent du cas d'export"
    return Path(path)


def export_click(f, label):
    """Real "Export .md" click, then reading of the file written by the app."""
    path = export_path(f)
    path.unlink(missing_ok=True)
    f.click("transcript-export")
    # The dialog and the writing run on the Tokio runtime of the backend: the
    # file arrives after the round trip of the channel, not within the frame.
    f.wait(lambda: path.is_file(), f"Export {label} non écrit à l'emplacement imposé")
    text = path.read_text()
    assert text, f"Export {label} vide"
    return text


def shot(f, name):
    # Under Lavapipe, a frame may exceed the 0.2 s of `capture`; let the paint
    # settle so that the capture describes the state read.
    time.sleep(.55)
    return f.capture(name)


def no_panic(f, scenario):
    text = (f.destination / f"{scenario}.log").read_text(errors="replace")
    assert "[panic]" not in text, f"[panic] dans le journal de {scenario}"


def open_history(f):
    f.click("transcript-tab-history")
    wait_state(f, lambda s: s["tab"] == "history" and not s["viewed"], "Historique non ouvert")


def back_to_list(f):
    f.click("transcript-back")
    wait_state(f, lambda s: s["tab"] == "history" and not s["viewed"], "Retour à la liste absent")


def open_detail(f, session, corpus):
    f.click(f"transcript-session-{session}")
    wait_state(
        f,
        lambda s: s["tab"] == "history" and s["viewed"] == VIEW_KEYS[session] and s["corpus"] == corpus,
        f"Détail {session} absent ou corpus mélangé",
    )


DELETE_CORPUS = LIVE_CORPUS + ["$live-mine"]


def delete_state(f):
    return state(f)["delete"]


def delete_trace(f):
    path = f.profile / "preview-transcript-delete.jsonl"
    if not path.is_file():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def open_delete_detail(f):
    open_history(f)
    open_detail(f, LIVE, DELETE_CORPUS)
    f.wait(lambda: delete_state(f)["pouvoir"] is not None, "Pouvoir de suppression non lu")
    f.wait(
        lambda: "transcript-delete-mine" in f.load("preview-layout.json"),
        "Action « Retirer ma participation » absente",
    )


def confirm_delete(f, action):
    f.click(f"transcript-delete-{action}")
    wait_state(
        f,
        lambda s: delete_state(f)["confirmation"] == ("own" if action == "mine" else "all"),
        f"Confirmation {action} absente",
    )
    f.wait(
        lambda: "transcript-delete-confirm-text" in f.load("preview-layout.json"),
        "Avertissement de suppression absent",
    )
    f.click("transcript-delete-confirm")


def wait_delete_done(f):
    f.wait(
        lambda: any(line["step"] == "leave" for line in delete_trace(f)),
        "Suppression non terminée (leave absent de la trace)",
    )
    wait_state(f, lambda s: s["viewed"] is None and s["armed"] is False, "Session non refermée")
    rows = state(f)["history"]
    assert all(row["id"] != LIVE for row in rows), f"Session supprimée encore listée : {rows}"


def exercise_delete_mine(window, process, log, destination):
    """"Remove my participation": real click, confirmation, only the user's OWN ids
    are redacted, then leave/forget; the local ASR stops.
    """
    scenario = "parity-transcript-delete"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    assert state(f)["armed"] is True, "La fixture doit avoir l'ASR armé"
    open_delete_detail(f)
    assert delete_state(f)["pouvoir"] == 100, delete_state(f)
    assert delete_state(f)["all_offert"] is True, delete_state(f)
    assert "transcript-delete-all" in f.load("preview-layout.json"), "Action starter absente"
    assert "transcript-delete-mine" in f.load("preview-layout.json"), "Action membre absente"
    confirm_delete(f, "mine")
    wait_delete_done(f)
    traces = delete_trace(f)
    redacted = [line["event"] for line in traces if line["step"] == "redact"]
    assert redacted == ["$live-mine", "$live-mine-summary"], redacted
    assert not any(line["step"] == "tombstone" for line in traces), traces
    assert not any(line["step"] == "kick" for line in traces), traces
    assert traces[-1]["step"] == "leave", traces
    shot(f, "transcript-delete-mine")
    no_panic(f, scenario)
    print(
        "OK retrait : confirmation, redactions de mes seuls ids "
        "($live-mine, $live-mine-summary), leave/forget, ASR arrêté, session retirée",
        flush=True,
    )


def exercise_delete_all(window, process, log, destination):
    """"Delete the session" (starter): tombstone first, all the content, kick of
    those who remain, then leave.
    """
    scenario = "parity-transcript-delete-all"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    open_delete_detail(f)
    assert delete_state(f)["all_offert"] is True, delete_state(f)
    confirm_delete(f, "all")
    wait_delete_done(f)
    traces = delete_trace(f)
    steps = [line["step"] for line in traces]
    assert steps[0] == "tombstone", steps
    redacted = [line["event"] for line in traces if line["step"] == "redact"]
    assert redacted == ["$live-1", "$live-2", "$live-3", "$live-mine", "$live-mine-summary"], redacted
    kicks = [line["user"] for line in traces if line["step"] == "kick"]
    assert kicks == ["@alex:sion.test", "@camille:sion.test", "@lou:sion.test"], kicks
    assert steps[-1] == "leave", steps
    shot(f, "transcript-delete-all")
    no_panic(f, scenario)
    print(
        "OK suppression complète : tombstone avant tout contenu, 5 ids redactés, "
        "3 kicks, leave final, session retirée",
        flush=True,
    )


def exercise_delete_member(window, process, log, destination):
    """A member who did not start the session never sees "Delete the session"."""
    scenario = "parity-transcript-delete-member"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    open_delete_detail(f)
    f.wait(lambda: delete_state(f)["pouvoir"] == 0, "Pouvoir 0 non appliqué")
    layout = f.load("preview-layout.json")
    assert "transcript-delete-mine" in layout, "Action membre absente"
    assert "transcript-delete-all" not in layout, "« Supprimer la session » offerte à un membre"
    assert delete_state(f)["all_offert"] is False, delete_state(f)
    no_panic(f, scenario)
    print("OK membre : « Supprimer la session » absent, seul le retrait est offert", flush=True)


def exercise_delete_rate(window, process, log, destination):
    """429 simulated on an id: wait, then the same id succeeds without a duplicate."""
    scenario = "parity-transcript-delete-rate"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    open_delete_detail(f)
    command = f.profile / "preview-transcript-command.json"
    command.write_text(json.dumps({"action": "delete-rate", "event": "$live-mine"}))
    confirm_delete(f, "mine")
    wait_delete_done(f)
    attempts = [
        line
        for line in delete_trace(f)
        if line["step"] == "redact" and line["event"] == "$live-mine"
    ]
    assert [line["outcome"] for line in attempts] == ["rate_limited", "ok"], attempts
    assert attempts[0]["retry_after_ms"] == 50, attempts
    redacted = [line["event"] for line in delete_trace(f) if line["step"] == "redact"]
    assert redacted.count("$live-mine") == 2, redacted
    no_panic(f, scenario)
    print("OK 429 simulé : attente, même id réessayé puis réussi, aucun doublon", flush=True)


def exercise_delete_tombstone(window, process, log, destination):
    """Received tombstone: ASR stopped and session removed from the history."""
    scenario = "parity-transcript-delete-tombstone"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    f.wait(lambda: state(f)["armed"] is True, "La fixture doit avoir l'ASR armé")
    open_history(f)
    rows = state(f)["history"]
    assert any(row["id"] == LIVE for row in rows), rows
    command = f.profile / "preview-transcript-command.json"
    command.write_text(json.dumps({"action": "delete-tombstone"}))
    f.wait(
        lambda: any(line["step"] == "tombstone-seen" for line in delete_trace(f)),
        "Tombstone non traité",
    )
    wait_state(f, lambda s: s["armed"] is False, "ASR non arrêté par le tombstone")
    rows = state(f)["history"]
    assert all(row["id"] != LIVE for row in rows), f"Session tombstonée encore listée : {rows}"
    no_panic(f, scenario)
    print("OK tombstone : ASR arrêté et session retirée de l'historique", flush=True)


def exercise_narrow(window, process, log, destination, language="fr"):
    scenario = "parity-transcript" if language == "fr" else "parity-transcript-en"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    initial = state(f)
    assert initial["room"] == ROOM and initial["connected"], initial
    assert initial["tab"] == "live" and initial["session"]["id"] == LIVE, initial
    assert initial["session"]["ended"] is None, initial
    assert initial["corpus"] == LIVE_CORPUS, initial["corpus"]
    sessions_only = [row for row in initial["history"] if row["key"]]
    assert [row["id"] for row in sessions_only] == [LIVE, YESTERDAY, OLD], initial["history"]
    assert [row["count"] for row in sessions_only] == [3, 2, 2], initial["history"]
    assert any(row["key"] == "" and row["legacy"] for row in initial["history"]), initial["history"]
    assert sessions_only[-1]["legacy"] is True, initial["history"]
    assert all("preview-session-other" not in row["key"] for row in initial["history"]), (
        "Un salon lié à un autre vocal apparaît dans l'historique"
    )
    assert initial["legacy_count"] == 3, initial
    assert initial["model_ready"] is True, initial["model_ready"]
    # The active chat is "Général": the ribbon of the voice room must not leak
    # into it.
    assert initial["banner"] is None, initial["banner"]
    assert "transcript-invite-banner" not in f.load("preview-layout.json"), (
        "Ruban de transcription hors du chat du vocal"
    )
    if language == "en":
        preferences = f.load("preferences.json")
        assert preferences["language"] == "en", preferences

    panel = f.bounds("transcription")
    # The GPUI layout limits the column to 300 px: the module is tested at its
    # real minimum, painted card ≈ 298 px.
    assert 295 <= panel[2] <= 302, f"Colonne non étroite : {panel}"
    live_tab, history_tab, tabs = (
        f.bounds("transcript-tab-live"),
        f.bounds("transcript-tab-history"),
        f.bounds("transcript-tabs"),
    )
    assert live_tab[1] == history_tab[1], "Onglets sur deux lignes"
    assert live_tab[0] + live_tab[2] <= history_tab[0] + 1, "Ordre Direct/Historique inversé"
    assert_inside(live_tab, tabs, "Onglet Direct")
    assert_inside(history_tab, tabs, "Onglet Historique")
    assert live_tab[2] > 70 and history_tab[2] > 70, "Onglets écrasés"
    active = f.bounds("transcript-session-active")
    voice = f.bounds("transcript-voice")
    end_button = f.bounds("transcript-end")
    assert_inside(active, panel, "État de session")
    assert_inside(voice, panel, "Interrupteur Ma voix")
    assert_inside(end_button, panel, "Bouton Terminer")
    # A single row: the switch takes the width, End stays on the right.
    assert abs(voice[1] - end_button[1]) <= 2, f"Ma voix et Terminer sur deux lignes : {voice} / {end_button}"
    assert voice[0] + voice[2] <= end_button[0], f"Terminer chevauche Ma voix : {voice} / {end_button}"
    assert voice[2] > end_button[2], f"Interrupteur écrasé : {voice} / {end_button}"
    assert "transcript-session-menu" not in f.load("preview-layout.json"), "Menu ⋯ encore peint"
    for event in LIVE_CORPUS:
        assert_inside(
            f.bounds(f"transcript-segment-{event}"), panel, f"Segment {event}"
        )
    assert state(f)["mic_action"] == "start", state(f)
    shot(f, f"transcript-live-{language}")
    assert actions(f) == [], "Une action a été tracée avant tout clic"

    # My voice switch: one explicit intent per click.
    f.click("transcript-voice")
    f.wait(lambda: len(actions(f)) == 1, "Clic « Ma voix » non tracé")
    trace = actions(f)[0]
    assert trace["outcome"] == "dispatch" and trace["want"] is True, trace
    wait_state(f, lambda s: s["armed"] is True, "État armé non appliqué")
    assert state(f)["mic_action"] == "stop"
    shot(f, f"transcript-mic-armed-{language}")

    # End opens a confirmation in place, without sending anything.
    end_trace = f.profile / "preview-transcript-end.jsonl"
    end_trace.unlink(missing_ok=True)
    f.click("transcript-end")
    f.wait(
        lambda: state(f)["end_confirm"]
        and "transcript-end-confirm" in f.load("preview-layout.json"),
        "Confirmation de fin absente",
    )
    assert state(f)["end_session"] == LIVE, state(f)
    confirm, cancel = f.bounds("transcript-end-confirm"), f.bounds("transcript-end-cancel")
    assert_inside(confirm, panel, "Confirmer la fin")
    assert_inside(cancel, panel, "Annuler la fin")
    assert abs(confirm[1] - cancel[1]) <= 2 and cancel[0] < confirm[0], f"Boutons de confirmation : {cancel} / {confirm}"
    assert "transcript-voice" not in f.load("preview-layout.json"), "Ma voix peint sous la confirmation"
    assert not end_trace.exists(), "Terminer a envoyé la fin sans confirmation"
    shot(f, f"transcript-end-confirm-{language}")

    # Escape then Cancel close the confirmation without acting.
    before = len(actions(f))
    f.key("Escape")
    f.wait(lambda: not state(f)["end_confirm"], "Échap ne referme pas la confirmation")
    f.wait(lambda: "transcript-voice" in f.load("preview-layout.json"), "Ma voix absent après Échap")
    assert "transcript-session-active" in f.load("preview-layout.json"), "Échap a fermé le module"
    f.click("transcript-end")
    f.wait(lambda: state(f)["end_confirm"], "Confirmation non rouverte")
    f.click("transcript-end-cancel")
    f.wait(lambda: not state(f)["end_confirm"], "Annuler ne referme pas la confirmation")
    assert len(actions(f)) == before and not end_trace.exists(), "Annuler a agi"

    # My voice goes back to "not transcribed" without ending the session.
    f.click("transcript-voice")
    f.wait(lambda: len(actions(f)) == 2, "Second clic « Ma voix » non tracé")
    trace = actions(f)[1]
    assert trace["outcome"] == "dispatch" and trace["want"] is False, trace
    wait_state(f, lambda s: s["armed"] is False, "État arrêté non appliqué")
    assert state(f)["session"]["ended"] is None, "Couper ma voix a terminé la session"

    # End for everyone confirmed: exactly the active room and id, without
    # touching the local voice.
    before_mic = len(actions(f))
    f.click("transcript-end")
    f.wait(lambda: state(f)["end_confirm"], "Confirmation non rouverte pour terminer")
    f.click("transcript-end-confirm")
    f.wait(lambda: end_trace.exists(), "Terminer pour tous non tracé")
    lines = [json.loads(line) for line in end_trace.read_text().splitlines() if line.strip()]
    assert lines[-1]["outcome"] == "dispatch", lines[-1]
    assert lines[-1]["room"] == ROOM and lines[-1]["session"] == LIVE, lines[-1]
    assert lines[-1]["room_now"] == ROOM and lines[-1]["session_now"] == LIVE, lines[-1]
    assert len(actions(f)) == before_mic, "Terminer pour tous a touché à la voix"
    f.wait(lambda: not state(f)["end_confirm"], "La confirmation survit à la fin")

    open_history(f)
    f.wait(
        lambda: all(
            f"transcript-session-{session}" in f.load("preview-layout.json")
            for session in (LIVE, YESTERDAY, OLD)
        ),
        "Lignes d'historique absentes",
    )
    rows = [f.bounds(f"transcript-session-{session}") for session in (LIVE, YESTERDAY, OLD)]
    assert rows[0][1] < rows[1][1] < rows[2][1], f"Historique non trié : {rows}"
    f.wait(lambda: "transcript-session-legacy" in f.load("preview-layout.json"), "Anciennes lignes absentes")
    assert "transcript-session-legacy" in f.load("preview-layout.json"), "Anciennes lignes absentes"
    assert state(f)["corpus"] == [], "L'historique en liste expose un corpus"
    shot(f, f"transcript-history-{language}")

    open_detail(f, LIVE, ["$live-1", "$live-2", "$live-3"])
    f.wait(lambda: "transcript-back" in f.load("preview-layout.json"), "Bouton Retour non peint")
    assert "transcript-back" in f.load("preview-layout.json"), "Bouton Retour absent"
    f.wait(lambda: "copy-transcription" in f.load("preview-layout.json"), "Copier non peint")
    assert f.bounds("copy-transcription"), "Copier absent du détail"
    back_to_list(f)
    # The "Older transcriptions" group opens again: three lines without a
    # session, no segment of the running meeting.
    f.click("transcript-session-legacy")
    wait_state(
        f,
        lambda s: s["tab"] == "history" and s["viewed"] == "" and s["corpus"] == LEGACY_CORPUS,
        "Détail legacy mélangé ou absent",
    )
    for event in LEGACY_CORPUS:
        f.wait(lambda event=event: f"transcript-segment-{event}" in f.load("preview-layout.json"), f"Segment legacy {event} absent")
    back_to_list(f)
    open_detail(f, OLD, OLD_CORPUS)
    assert state(f)["corpus"] == OLD_CORPUS, "Le détail ancien fuit"
    shot(f, f"transcript-detail-{language}")

    # Copy and Summarise target exactly the displayed lines.
    f.click("copy-transcription")
    f.wait(lambda: "text" in f.load("preview-transcript-copy.json"), "Copie non tracée")
    assert f.load("preview-transcript-copy.json")["text"] == OLD_TEXT, f.load("preview-transcript-copy.json")
    f.click("summarize-transcript")
    f.wait(lambda: "transcript" in f.load("preview-transcript-summary.json"), "Résumé non tracé")
    summary = f.load("preview-transcript-summary.json")
    assert summary["session"] == OLD and summary["transcript"] == OLD_TEXT, summary
    # Anchored card, not a modal page: no generic veil opens.
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "Carte Résumé absente")
    assert f.status()["blocking_overlay"] is False, "Le résumé bloque la fenêtre comme une modale"
    assert "dialog" not in f.load("preview-layout.json"), "Une modale générique a remplacé la carte Résumé"
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "La carte Résumé ne se ferme pas")
    assert "transcript-tab-history" in f.load("preview-layout.json"), "Échap a fermé le module au lieu de la carte"

    back_to_list(f)
    f.click("transcript-tab-live")
    wait_state(f, lambda s: s["tab"] == "live" and s["corpus"] == LIVE_CORPUS, "Retour au Direct absent")

    # The voice room ends under an open confirmation: it closes and no extra
    # action is traced (it no longer targets this room).
    f.click("transcript-end")
    f.wait(lambda: state(f)["end_confirm"], "Confirmation non ouverte avant la sortie du vocal")
    before = len(actions(f))
    (f.profile / "preview-voice-command.json").write_text(json.dumps({"action": "transcript-leave"}))
    f.wait(lambda: state(f)["room"] is None and not state(f)["end_confirm"], "La confirmation survit à la sortie du vocal")
    assert len(actions(f)) == before, "Une action a été envoyée après le changement de contexte"
    assert state(f)["panel_visible"] is False, "Le module reste monté hors vocal"
    no_panic(f, scenario)
    print(f"OK transcription {language} : colonne étroite, onglets, Ma voix/Terminer, confirmation, micro tracé, historique/détail isolés, copie/résumé ciblés, sortie sûre", flush=True)


def exercise_band(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-voice" in f.load("preview-layout.json"), "Bande Transcription absente")
    panel = f.bounds("transcription")
    assert 95 <= panel[3] <= 102, f"Bande non courte : {panel}"
    voice, end_button = f.bounds("transcript-voice"), f.bounds("transcript-end")
    assert_inside(voice, panel, "Ma voix en bande")
    assert_inside(end_button, panel, "Terminer en bande")
    assert abs(voice[1] - end_button[1]) <= 2, f"Ma voix et Terminer sur deux lignes : {voice} / {end_button}"
    shot(f, "transcript-band-live")

    f.click("transcript-end")
    f.wait(lambda: "transcript-end-confirm" in f.load("preview-layout.json"), "Confirmation absente en bande")
    assert_inside(f.bounds("transcript-end-confirm"), panel, "Confirmer hors de la bande")
    assert_inside(f.bounds("transcript-end-cancel"), panel, "Annuler hors de la bande")
    shot(f, "transcript-band-confirm")
    f.click("transcript-end-cancel")
    f.wait(lambda: "transcript-voice" in f.load("preview-layout.json"), "Ma voix absent après Annuler en bande")
    f.click("transcript-voice")
    f.wait(lambda: actions(f) and actions(f)[-1]["outcome"] == "dispatch", "Micro de bande non tracé")
    wait_state(f, lambda s: s["armed"] is True, "Micro de bande non armé")

    open_history(f)
    f.wait(
        lambda: all(
            f"transcript-session-{session}" in f.load("preview-layout.json")
            for session in (LIVE, YESTERDAY, OLD)
        ),
        "Lignes d'historique absentes",
    )
    rows = [f.bounds(f"transcript-session-{session}") for session in (LIVE, YESTERDAY, OLD)]
    assert max(row[1] for row in rows) - min(row[1] for row in rows) <= 2, f"Rangée non horizontale : {rows}"
    assert rows[0][0] < rows[1][0] < rows[2][0], f"Ordre horizontal incorrect : {rows}"
    f.wait(lambda: "transcript-session-legacy" in f.load("preview-layout.json"), "Ancienne ligne absente")
    shot(f, "transcript-band-history")
    open_detail(f, LIVE, ["$live-1", "$live-2", "$live-3"])
    f.wait(
        lambda: "transcript-back" in f.load("preview-layout.json"),
        "Bouton Retour non peint en bande",
    )
    assert_inside(f.bounds("transcript-back"), panel, "Retour hors bande")
    shot(f, "transcript-band-detail")
    no_panic(f, "parity-transcript-band")
    print("OK transcription bande : outils/liste côte à côte, Ma voix/Terminer et confirmation dans la bande, historique en rangée", flush=True)


def exercise_band_start(window, process, log, destination):
    """100 px band, session ended: Start takes the tool column."""
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-voice" in f.load("preview-layout.json"), "Bande Transcription absente")
    (f.profile / "preview-voice-command.json").write_text(
        json.dumps({"action": "transcript-end"})
    )
    f.wait(
        lambda: "transcript-start" in f.load("preview-layout.json"),
        "Démarrer absent dans la bande après la fin de session",
    )
    panel = f.bounds("transcription")
    assert 95 <= panel[3] <= 102, f"Bande non courte : {panel}"
    assert_fills_content(f, "transcript-start", "Démarrer la transcription (bande)")
    shot(f, "transcript-band-start")
    no_panic(f, "parity-transcript-band")
    print("OK transcription bande : Démarrer remplit la colonne d'outils", flush=True)


def exercise_armed(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-cancel" in f.load("preview-layout.json"), "État d'attente absent")
    initial = state(f)
    assert initial["armed"] is True and initial["transcribing"] is False, initial
    assert initial["model_ready"] is False, initial["model_ready"]
    assert "transcript-session-menu" not in f.load("preview-layout.json"), "Menu ⋯ sans session active"
    assert "transcript-start" not in f.load("preview-layout.json"), "Démarrer proposé pendant l'attente"
    assert "transcription-model" in f.load("preview-layout.json"), "Choix manuel du modèle absent"
    assert actions(f) == [], "Action avant le premier clic"
    assert not (f.profile / "preview-transcript-summary.json").exists(), "Résumé lancé à la lecture"
    shot(f, "transcript-armed")

    f.click("transcript-cancel")
    f.wait(lambda: len(actions(f)) == 1, "Annulation non tracée")
    trace = actions(f)[0]
    assert trace["want"] is False and trace["outcome"] == "dispatch", trace
    wait_state(f, lambda s: s["armed"] is False, "Annulation sans effet")
    f.wait(lambda: "transcript-start" in f.load("preview-layout.json"), "Démarrer absent après annulation")
    assert "transcript-cancel" not in f.load("preview-layout.json"), "Annuler reste après annulation"
    assert_fills_content(f, "transcript-start", "Démarrer la transcription")
    shot(f, "transcript-cancelled")

    f.click("transcript-start")
    f.wait(lambda: len(actions(f)) == 2, "Démarrage non tracé")
    trace = actions(f)[1]
    assert trace["want"] is True and trace["outcome"] == "dispatch", trace
    wait_state(f, lambda s: s["armed"] is True, "Démarrage sans effet")
    no_panic(f, "parity-transcript-armed")
    print("OK transcription attente : une action, Annuler puis Démarrer tracés, modèle manuel, aucun faux progrès", flush=True)


def exercise_invite(window, process, log, destination):
    scenario = "parity-transcript-invite"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(
        lambda: "transcript-invite-banner" in f.load("preview-layout.json"),
        "Ruban d'invitation absent",
    )
    initial = state(f)
    assert initial["room"] == ROOM and initial["connected"], initial
    assert initial["session"] is None, initial["session"]
    assert initial["panel_visible"] is False, "Le module ne doit pas s'ouvrir seul"
    assert "transcript-tabs" not in f.load("preview-layout.json"), "Module ouvert sans clic"
    banner = initial["banner"]
    assert banner and banner["kind"] == "pending", banner
    assert banner["names"] == ["Alex"], banner
    assert banner["dismissed"] is False, banner
    assert actions(f) == [], "Action avant tout clic"

    rect = f.bounds("transcript-invite-banner")
    chat = f.bounds("chat")
    header = f.bounds("header")
    assert_inside(rect, chat, "Ruban d'invitation")
    assert rect[1] >= header[1] + header[3] - 1, f"Ruban au-dessus de l'en-tête : {rect} / {header}"
    assert 38 <= rect[3] <= 48, f"Hauteur du ruban inattendue : {rect}"
    assert "transcript-invite-join" in f.load("preview-layout.json"), "Bouton Rejoindre absent"
    shot(f, "transcript-invite-pending")

    # The same ribbon must not appear in another chat.
    command = f.profile / "preview-voice-command.json"
    command.write_text(json.dumps({"action": "chat", "room": OTHER_CHAT}))
    f.wait(lambda: state(f)["banner"] is None, "Ruban encore actif hors du salon vocal")
    assert "transcript-invite-banner" not in f.load("preview-layout.json"), (
        "Ruban peint dans un autre chat"
    )
    command.write_text(json.dumps({"action": "chat", "room": ROOM}))
    f.wait(
        lambda: state(f)["banner"] and "transcript-invite-banner" in f.load("preview-layout.json"),
        "Ruban non revenu dans le salon vocal",
    )

    # Closed locally: hidden as long as the invitation does not change.
    f.click("transcript-invite-dismiss")
    f.wait(
        lambda: state(f)["banner"]["dismissed"]
        and "transcript-invite-banner" not in f.load("preview-layout.json"),
        "Fermeture locale sans effet",
    )
    assert actions(f) == [], "La fermeture du ruban a touché au micro"

    # A new invitation (two resolved names) opens the ribbon again.
    command.write_text(
        json.dumps(
            {
                "action": "transcript-invite",
                "peers": ["@alex:sion.test", "@lou:sion.test"],
            }
        )
    )
    f.wait(
        lambda: state(f)["banner"]["names"] == ["Alex", "Lou"]
        and not state(f)["banner"]["dismissed"]
        and "transcript-invite-banner" in f.load("preview-layout.json"),
        "Nouvelle invitation non affichée",
    )
    shot(f, "transcript-invite-renewed")

    # Real Join click: opens the hidden module then arms the microphone.
    f.click("transcript-invite-join")
    f.wait(lambda: len(actions(f)) == 1, "Clic Rejoindre non tracé")
    trace = actions(f)[0]
    assert trace["opened_room"] == ROOM and trace["room"] == ROOM, trace
    assert trace["outcome"] == "dispatch" and trace["want"] is True, trace
    wait_state(f, lambda s: s["armed"] is True and s["panel_visible"] is True, "Module ou micro non rejoint")
    f.wait(lambda: "transcript-cancel" in f.load("preview-layout.json"), "État d'attente absent")
    assert "transcript-start" not in f.load("preview-layout.json"), "Démarrer proposé pendant l'attente"
    assert "transcript-invite-banner" not in f.load("preview-layout.json"), (
        "Ruban encore peint après avoir rejoint"
    )
    assert state(f)["session"] is None, "Une session a été créée par le clic"
    shot(f, "transcript-invite-joined")
    no_panic(f, scenario)
    print(
        "OK invitation transcription : noms résolus, absence hors vocal, fermeture locale, "
        "nouvelle invite, clic Rejoindre ouvre puis arme sans session",
        flush=True,
    )


def exercise_active_banner(window, process, log, destination):
    scenario = "parity-transcript-active-banner"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(
        lambda: "transcript-invite-banner" in f.load("preview-layout.json"),
        "Ruban de session active absent",
    )
    initial = state(f)
    assert initial["room"] == ROOM and initial["connected"], initial
    assert initial["panel_visible"] is False, "Le module était déjà ouvert"
    assert initial["banner"] and initial["banner"]["kind"] == "active", initial["banner"]
    assert initial["banner"]["session"] == LIVE, initial["banner"]
    assert "transcript-tabs" not in f.load("preview-layout.json"), "Module ouvert sans clic"
    assert actions(f) == [], "Action avant tout clic"
    banner = f.bounds("transcript-invite-banner")
    header = f.bounds("header")
    assert banner[1] >= header[1] + header[3] - 1, f"Ruban au-dessus de l'en-tête : {banner} / {header}"
    shot(f, "transcript-active-banner")

    f.click("transcript-invite-join")
    f.wait(lambda: len(actions(f)) == 1, "Clic Rejoindre (session active) non tracé")
    trace = actions(f)[0]
    assert trace["opened_room"] == ROOM and trace["room"] == ROOM, trace
    assert trace["outcome"] == "dispatch" and trace["want"] is True, trace
    wait_state(f, lambda s: s["armed"] is True and s["panel_visible"] is True, "Session active non rejointe")
    f.wait(lambda: "transcript-session-active" in f.load("preview-layout.json"), "État actif absent")
    f.wait(lambda: "transcript-voice" in f.load("preview-layout.json"), "Ma voix absent")
    wait_state(f, lambda s: s["mic_action"] == "stop", "Ma voix non transcrite après armement")
    assert "transcript-invite-banner" not in f.load("preview-layout.json"), "Ruban encore peint après armement"
    shot(f, "transcript-active-joined")

    # End confirmation open on the active session.
    f.click("transcript-end")
    f.wait(
        lambda: state(f)["end_confirm"] and state(f)["end_session"] == LIVE,
        "Confirmation de fin non ouverte",
    )
    f.wait(lambda: "transcript-end-confirm" in f.load("preview-layout.json"), "Confirmation non peinte")
    assert "transcript-start" not in f.load("preview-layout.json"), "Démarrer sous la confirmation"
    shot(f, "transcript-active-confirm")

    # End of the session under the open confirmation, same room: it must
    # disappear and the state become waiting (microphone still armed).
    before = len(actions(f))
    (f.profile / "preview-voice-command.json").write_text(json.dumps({"action": "transcript-end"}))
    f.wait(
        lambda: state(f)["session"] is not None and state(f)["session"]["ended"] is not None,
        "Fin de session non appliquée",
    )
    f.wait(lambda: not state(f)["end_confirm"] and state(f)["panel_visible"], "Confirmation survit à la fin de session")
    f.wait(lambda: "transcript-end-confirm" not in f.load("preview-layout.json"), "Confirmation encore peinte après la fin")
    f.wait(lambda: "transcript-cancel" in f.load("preview-layout.json"), "Attente absente après la fin")
    assert "transcript-start" not in f.load("preview-layout.json"), "Démarrer proposé pendant l'attente terminée"
    assert state(f)["corpus"] == LIVE_CORPUS, f"Corpus Direct modifié par la fin : {state(f)['corpus']}"
    assert "transcript-segment-$legacy-1" not in f.load("preview-layout.json"), (
        "Une ligne sans session a rejoint le Direct après la fin"
    )
    assert len(actions(f)) == before, "La fin de session a envoyé une action micro"
    shot(f, "transcript-active-ended")

    # The copy of Live follows exactly the displayed corpus: the ended session,
    # never the three lines without a session.
    f.wait(lambda: "copy-transcription" in f.load("preview-layout.json"), "Copier absent après la fin")
    f.click("copy-transcription")
    f.wait(lambda: "text" in f.load("preview-transcript-copy.json"), "Copie Direct non tracée")
    copied = f.load("preview-transcript-copy.json")["text"]
    assert copied == LIVE_TEXT, f"Copie Direct mélangée : {copied!r}"
    f.click("summarize-transcript")
    f.wait(lambda: "transcript" in f.load("preview-transcript-summary.json"), "Résumé Direct non tracé")
    summary = f.load("preview-transcript-summary.json")
    assert summary["session"] == LIVE and summary["transcript"] == LIVE_TEXT, summary
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "Carte Résumé Direct absente")
    assert f.status()["blocking_overlay"] is False, "Le résumé Direct bloque la fenêtre"
    assert "dialog" not in f.load("preview-layout.json"), "Modale générique pour le résumé Direct"
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "La carte Résumé Direct ne se ferme pas")

    # Cancel the waiting, then check that Start comes back, without a
    # confirmation.
    f.click("transcript-cancel")
    f.wait(lambda: len(actions(f)) == before + 1, "Annulation après la fin non tracée")
    trace = actions(f)[-1]
    assert trace["want"] is False and trace["outcome"] == "dispatch", trace
    wait_state(f, lambda s: s["armed"] is False, "Annulation sans effet")
    f.wait(lambda: "transcript-start" in f.load("preview-layout.json"), "Démarrer absent après annulation")
    assert "transcript-cancel" not in f.load("preview-layout.json"), "Annuler reste après annulation"
    assert "transcript-end-confirm" not in f.load("preview-layout.json"), "Confirmation sur Démarrer"

    # The session that has just ended stays in the History.
    open_history(f)
    f.wait(
        lambda: f"transcript-session-{LIVE}" in f.load("preview-layout.json"),
        "Session terminée absente de l'Historique",
    )
    shot(f, "transcript-active-ended-history")
    # The legacy group stays separate and intact after the meeting.
    f.wait(lambda: "transcript-session-legacy" in f.load("preview-layout.json"), "Groupe legacy absent")
    f.click("transcript-session-legacy")
    wait_state(
        f,
        lambda s: s["tab"] == "history" and s["viewed"] == "" and s["corpus"] == LEGACY_CORPUS,
        "Détail legacy mélangé",
    )
    no_panic(f, scenario)
    print(
        "OK session active : ruban actif, clic Rejoindre ouvre et arme, menu ancré, "
        "fermeture sur fin même salon, attente puis legacy intact",
        flush=True,
    )


def retry_event(event_id, type_, sender, ts, content):
    return {
        "salon": ROOM,
        "event_id": event_id,
        "type": type_,
        "sender": sender,
        "ts": ts,
        "content": content,
    }


def exercise_retry(window, process, log, destination):
    scenario = "parity-transcript-retry"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    initial = state(f)
    assert initial["room"] == ROOM and initial["connected"], initial
    assert initial["corpus"] == ["$retry-live"], initial["corpus"]
    assert initial["loading"] is False and initial["history_error"] is None, initial

    # Same request path as opening the module and entering the voice room; only
    # the backend is replaced by the answers made below.
    command = f.profile / "preview-transcript-command.json"
    command.write_text(json.dumps({"action": "request"}))
    f.wait(
        lambda: state(f)["loading"] and state(f)["history_request"],
        "Demande d'historique non partie",
    )
    first = state(f)["history_request"]
    assert first > 0, first

    open_history(f)
    f.wait(
        lambda: "transcript-history-loading" in f.load("preview-layout.json"),
        "Chargement non peint",
    )
    assert state(f)["loading"] is True

    command.write_text(
        json.dumps(
            {"action": "fail", "request": first, "room": ROOM, "message": "offline"}
        )
    )
    f.wait(
        lambda: state(f)["history_error"] == "offline" and state(f)["loading"] is False,
        "Échec non appliqué",
    )
    f.wait(
        lambda: "transcript-history-error" in f.load("preview-layout.json")
        and "transcript-retry" in f.load("preview-layout.json"),
        "Erreur locale ou bouton Réessayer absent",
    )
    assert "transcript-history-loading" not in f.load("preview-layout.json"), (
        "Le chargement survit à l'échec"
    )
    # The cache received live stays readable during the failure.
    f.click("transcript-tab-live")
    wait_state(
        f,
        lambda s: s["tab"] == "live" and s["corpus"] == ["$retry-live"],
        "Le cache a disparu à l'échec",
    )
    f.click("transcript-tab-history")
    wait_state(
        f,
        lambda s: s["tab"] == "history" and s["history_error"] == "offline",
        "Retour à l'historique sans erreur",
    )
    shot(f, "transcript-history-error")

    # Real Try again click: strictly larger id, new loading state.
    f.click("transcript-retry")
    f.wait(
        lambda: state(f)["history_request"] and state(f)["history_request"] > first,
        "Réessayer sans nouvel id",
    )
    second = state(f)["history_request"]
    assert state(f)["loading"] is True and state(f)["history_error"] is None, state(f)
    f.wait(
        lambda: "transcript-history-loading" in f.load("preview-layout.json"),
        "Nouveau chargement non peint",
    )

    now = int(time.time() * 1000)
    # Answer of the previous attempt, same room: rejected without ending the new
    # loading or adding the session.
    stale = {
        "action": "success",
        "request": first,
        "room": ROOM,
        "events": [
            retry_event(
                "$stale-start",
                "com.sion.transcript.session",
                "@alex:sion.test",
                now - 7_200_000,
                {"action": "start", "id": "session-stale", "ts": now - 7_200_000, "v": 1},
            ),
            retry_event(
                "$stale-1",
                "com.sion.transcript",
                "@alex:sion.test",
                now - 7_100_000,
                {
                    "text": "Ancien essai.",
                    "t0": now - 7_100_000,
                    "session": "session-stale",
                    "v": 1,
                },
            ),
        ],
    }
    command.write_text(json.dumps(stale))
    time.sleep(1.2)
    assert state(f)["history_request"] == second and state(f)["loading"] is True, state(f)
    assert "transcript-session-session-stale" not in f.load("preview-layout.json"), (
        "Une réponse de l'ancien id a été acceptée"
    )

    fresh = {
        "action": "success",
        "request": second,
        "room": ROOM,
        "events": [
            retry_event(
                "$fresh-start",
                "com.sion.transcript.session",
                "@camille:sion.test",
                now - 3_600_000,
                {
                    "action": "start",
                    "id": "session-retry-done",
                    "ts": now - 3_600_000,
                    "v": 1,
                },
            ),
            retry_event(
                "$fresh-1",
                "com.sion.transcript",
                "@camille:sion.test",
                now - 3_500_000,
                {
                    "text": "Session relue après le nouvel essai.",
                    "t0": now - 3_500_000,
                    "session": "session-retry-done",
                    "v": 1,
                },
            ),
        ],
    }
    command.write_text(json.dumps(fresh))
    f.wait(
        lambda: state(f)["loading"] is False and state(f)["history_error"] is None,
        "Succès non appliqué",
    )
    f.wait(
        lambda: "transcript-session-session-retry-done"
        in f.load("preview-layout.json"),
        "Session relue absente",
    )
    assert "transcript-retry" not in f.load("preview-layout.json"), (
        "Réessayer reste peint après succès"
    )
    shot(f, "transcript-retry-success")
    no_panic(f, scenario)
    print(
        "OK transcription réessai : échec local, cache conservé, clic réel avec nouvel id, "
        "réponse ancienne rejetée puis succès",
        flush=True,
    )


def exercise_live_segment(window, process, log, destination):
    """Synthetic Matrix segment delivered through the same `Event::Sion` as the
    real flow: visible, deduplicated by id, and no leak from another session.
    """
    scenario = "parity-transcript"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    assert set(state(f)["corpus"]) == set(LIVE_CORPUS), state(f)["corpus"]
    baseline = state(f)["segment_count"]
    command = f.profile / "preview-transcript-command.json"
    # Just before the first segment of the fixture: the line arrives at the top
    # and is therefore painted whatever the anchor of the list.
    stamp = int(time.time() * 1000) - 10 * 60_000

    def deliver(event_id, session, text):
        command.write_text(
            json.dumps(
                {
                    "action": "sion",
                    "salon": "!preview-session:sion.test",
                    "event_id": event_id,
                    "type": "com.sion.transcript",
                    "sender": "@alex:sion.test",
                    "ts": stamp,
                    "content": {
                        "text": text,
                        "t0": stamp,
                        "t1": stamp + 2_000,
                        "session": session,
                        "v": 1,
                    },
                }
            )
        )

    deliver("$live-4", LIVE, "Segment livré en direct.")
    f.wait(lambda: "transcript-segment-$live-4" in f.load("preview-layout.json"), "Segment Sion non affiché")
    assert len(state(f)["corpus"]) == len(LIVE_CORPUS) + 1, state(f)["corpus"]
    assert "$live-4" in state(f)["corpus"]
    assert state(f)["segment_count"] == baseline + 1, state(f)["segment_count"]

    # The same id, replayed (echo/reconnection), creates neither a line nor a
    # count.
    deliver("$live-4", LIVE, "Segment livré en direct.")
    time.sleep(0.8)
    assert len(state(f)["corpus"]) == len(LIVE_CORPUS) + 1, "Segment dupliqué par un id rejoué"
    assert state(f)["segment_count"] == baseline + 1, state(f)["segment_count"]

    # Another session of the same room enters the model but never the displayed
    # Live.
    deliver("$autre-1", "session-other", "Ne doit pas fuir.")
    f.wait(lambda: state(f)["segment_count"] == baseline + 2, "Second segment non reçu")
    assert "$autre-1" not in state(f)["corpus"], "Fuite d'une autre session dans le Direct"
    assert "transcript-segment-$autre-1" not in f.load("preview-layout.json"), (
        "Ligne d'une autre session peinte dans le Direct"
    )
    # The published start carries the v2 type and the segment only targets the
    # session room, never the voice room.
    start_file = f.profile / "preview-transcript-start.json"
    start_file.unlink(missing_ok=True)
    command.write_text(
        json.dumps({"action": "dispatch-start", "id": "session-dispatch", "ts": stamp})
    )
    f.wait(lambda: start_file.is_file(), "Dispatch de start v2 absent")
    start = json.loads(start_file.read_text())
    assert start["type"] == "com.sion.transcript.session.v2", start
    assert start["content"] == {
        "action": "start",
        "id": "session-dispatch",
        "ts": stamp,
        "v": 1,
    }, start

    segment_file = f.profile / "preview-transcript-segment.json"
    segment_file.unlink(missing_ok=True)
    session_room = "!preview-session:sion.test"
    command.write_text(
        json.dumps(
            {
                "action": "dispatch-segment",
                "session_room": session_room,
                "session": LIVE,
                "text": "Contrôle de destination.",
            }
        )
    )
    f.wait(lambda: segment_file.is_file(), "Dispatch de segment absent")
    segment = json.loads(segment_file.read_text())
    assert segment["type"] == "com.sion.transcript", segment
    assert segment["room"] == session_room and segment["room"] != ROOM, segment
    assert segment["payload"]["session"] == LIVE and segment["payload"]["v"] == 1, segment
    shot(f, "transcript-live-segment")
    no_panic(f, scenario)
    print(
        "OK segment direct : Event::Sion affiché, id rejoué dédoublonné, autre session non fuyée",
        flush=True,
    )


def exercise_summary(window, process, log, destination):
    """Local summary: real click, one matched request, Markdown, copy, failure/new
    attempt and late answer, without a generic dialog or a mix.
    """
    scenario = "parity-transcript"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    initial = state(f)
    assert initial["room"] == ROOM and initial["connected"], initial

    open_history(f)
    open_detail(f, OLD, OLD_CORPUS)
    assert state(f)["corpus"] == OLD_CORPUS, state(f)["corpus"]

    summary_file = f.profile / "preview-transcript-summary.json"
    state_file = f.profile / "preview-transcript-summary-state.json"
    copy_file = f.profile / "preview-transcript-summary-copy.json"
    for path in (summary_file, state_file, copy_file):
        path.unlink(missing_ok=True)

    # A single real click: the request carries exactly the displayed corpus.
    f.click("summarize-transcript")
    f.wait(lambda: summary_file.exists(), "Résumé non tracé")
    dispatch = f.load("preview-transcript-summary.json")
    assert dispatch["action"] == "dispatch", dispatch
    assert dispatch["room"] == ROOM and dispatch["session"] == OLD, dispatch
    assert dispatch["account"], dispatch
    assert dispatch["lang"] == "fr", dispatch
    assert dispatch["lines"] == 2 and dispatch["transcript"] == OLD_TEXT, dispatch
    request = dispatch["request"]
    assert request > 0, dispatch
    f.wait(
        lambda: f.load("preview-transcript-summary-state.json").get("action") == "dispatch",
        "État du résumé non tracé",
    )
    opened = f.load("preview-transcript-summary-state.json")
    assert opened["request"] == request and opened["target"]["session"] == OLD, opened
    assert opened["phase"] == "running" and opened["viewing"] is True, opened
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "Carte Résumé absente")
    f.wait(lambda: "transcript-summary-progress" in f.load("preview-layout.json"), "Progression absente")
    assert f.status()["blocking_overlay"] is False, "Le résumé bloque la fenêtre comme une modale"
    assert "dialog" not in f.load("preview-layout.json"), "Une modale générique a remplacé la carte"

    command = f.profile / "preview-transcript-command.json"
    command.write_text(
        json.dumps(
            {
                "action": "summary-progress",
                "request": request,
                "operation": "summary-model-progress",
                "percent": 42,
            }
        )
    )
    f.wait(
        lambda: f.load("preview-transcript-summary-state.json")["percent"] == 42
        and f.load("preview-transcript-summary-state.json")["phase"] == "downloading",
        "Progression 42 % non appliquée",
    )
    assert "transcript-summary-progress" in f.load("preview-layout.json")

    # Long result: several sections and titles, to prove a real reading surface
    # (width, allocated height, scrolling, whole copy).
    markdown = "\n\n".join(
        [
            "## Compte-rendu",
            "**Décisions** : garder le prototype et relire le calendrier.",
        ]
        + [
            f"### Section {section}\n\n"
            f"- point un de la section {section}\n"
            f"- point deux de la section {section}\n\n"
            f"Paragraphe de suivi {section} : une phrase assez longue pour occuper "
            "la largeur du lecteur et vérifier le retour à la ligne."
            for section in range(1, 9)
        ]
    )
    command.write_text(
        json.dumps(
            {
                "action": "summary-completed",
                "request": request,
                "summary_text": markdown,
            }
        )
    )
    f.wait(
        lambda: f.load("preview-transcript-summary-state.json")["phase"] == "idle"
        and f.load("preview-transcript-summary-state.json")["result_chars"] == len(markdown),
        "Résultat Markdown non appliqué",
    )
    done = f.load("preview-transcript-summary-state.json")
    assert done["result_session"] == OLD and done["error"] is None, done
    f.wait(lambda: "transcript-summary-markdown" in f.load("preview-layout.json"), "Markdown absent")
    f.wait(lambda: "transcript-summary-copy" in f.load("preview-layout.json"), "Copie du résumé absente")
    assert "transcript-summary-progress" not in f.load("preview-layout.json"), "Progression encore peinte"
    assert "transcript-summary-error" not in f.load("preview-layout.json"), "Erreur sur un succès"

    # Reading surface, not a bubble: reference width, height really allocated
    # from the viewport, entirely inside the window.
    geometry = dict(
        line.split("=", 1)
        for line in f.xdo("getwindowgeometry", "--shell", window).splitlines()
        if "=" in line
    )
    window_width, window_height = float(geometry["WIDTH"]), float(geometry["HEIGHT"])
    card = f.bounds("transcript-summary-card")
    # Real dialog: 760 px (limited by the window), 80 % of the height, centred.
    assert 700 <= card[2] <= 780, f"Largeur du lecteur inattendue : {card}"
    assert abs(card[3] / window_height - 0.80) <= 0.06, (
        f"Hauteur du lecteur non allouée : {card} / {window_height}"
    )
    assert abs((card[0] + card[2] / 2) - window_width / 2) <= 3, f"Modale non centrée : {card}"
    assert abs((card[1] + card[3] / 2) - window_height / 2) <= 3, f"Modale non centrée : {card}"
    for control in ("transcript-summary-copy", "transcript-summary-export", "transcript-summary-dismiss"):
        assert_inside(f.bounds(control), card, f"{control} hors de la modale")
    assert card[0] >= 8 and card[1] >= 8, f"Lecteur hors du bord haut/gauche : {card}"
    assert card[0] + card[2] <= window_width - 7, f"Lecteur hors du bord droit : {card}"
    assert card[1] + card[3] <= window_height - 7, f"Lecteur hors du bord bas : {card}"
    assert card[2] > f.bounds("transcription")[2] * 2, "Le lecteur ne dépasse pas la colonne étroite"
    backdrop = f.bounds("transcript-summary-backdrop")
    assert backdrop[0] <= 1 and backdrop[1] <= 1, f"Voile incomplet : {backdrop}"
    assert backdrop[2] >= window_width - 2 and backdrop[3] >= window_height - 2, (
        f"Voile incomplet : {backdrop}"
    )
    shot(f, "transcript-summary-reader")

    # The real content exceeds the area: a first wheel notch forces the frame
    # where the travel is measured, then go to the end, and the bottom of the
    # Markdown matches the bottom of the reading window.
    f.point(card[0] + card[2] / 2, card[1] + card[3] - 80)
    # Button 5 = wheel down under X11.
    f.xdo("click", 5)
    f.wait(
        lambda: "scroll-max-transcript-summary-scroll" in f.load("preview-layout.json")
        and f.bounds("scroll-max-transcript-summary-scroll")[3] > 120,
        "Le lecteur n'alloue pas de défilement",
    )
    f.xdo("click", "--repeat", 18, "--delay", 30, 5)
    f.wait(
        lambda: f.bounds("scroll-offset-transcript-summary-scroll")[3]
        >= f.bounds("scroll-max-transcript-summary-scroll")[3] - 1,
        "Le lecteur ne défile pas jusqu'en bas",
    )
    # The travel probes are built with the previous frame: wait for two complete
    # identical readings before measuring the bottom of the content.
    keys = (
        "scroll-offset-transcript-summary-scroll",
        "scroll-max-transcript-summary-scroll",
        "scroll-view-transcript-summary-scroll",
        "transcript-summary-markdown",
    )
    previous = None
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        try:
            snapshot = f.load("preview-layout.json")
        except (FileNotFoundError, json.JSONDecodeError):
            snapshot = {}
        if not all(key in snapshot for key in keys):
            previous = None
            time.sleep(0.1)
            continue
        current = tuple(snapshot[key] for key in keys)
        if current == previous:
            break
        previous = current
        time.sleep(0.25)
    assert previous is not None, "Sondes de défilement illisibles"
    offset, maximum, view, content = previous
    assert offset[3] >= maximum[3] - 1, f"Défilement non terminé : {offset} / {maximum}"
    assert abs((content[1] + content[3]) - (view[1] + view[3])) <= 3, (
        f"Bas du Markdown non aligné au bas de la lecture : {content} / {view}"
    )
    shot(f, "transcript-summary-reader-bottom")

    # The copy takes the whole result, not the visible part.
    f.click("transcript-summary-copy")
    f.wait(lambda: copy_file.exists(), "Copie du résumé non tracée")
    copied = f.load("preview-transcript-summary-copy.json")
    assert copied["text"] == markdown and copied["session"] == OLD, copied

    # Escape closes the reading, not the module or the tab.
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non fermée")
    assert "transcript-tab-history" in f.load("preview-layout.json"), "Échap a fermé le module"
    assert "transcript-summary-view" not in f.load("preview-layout.json"), (
        "Le petit lien Voir le résumé subsiste à côté de l'action principale"
    )

    # After a success, the main action is "See the summary": it reads the result
    # again without a new id or a new request.
    dispatched = summary_file.read_text()
    f.click("summarize-transcript")
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "La lecture ne se rouvre pas")
    time.sleep(0.8)
    assert summary_file.read_text() == dispatched, "Un second calcul a été lancé après un succès"
    assert f.load("preview-transcript-summary-state.json")["request"] is None, (
        "Une requête est encore en vol après un succès"
    )
    assert f.load("preview-transcript-summary-state.json")["result_session"] == OLD
    shot(f, "transcript-summary-reopen")
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non refermée")

    # Failure then Try again on ANOTHER session: a failure does not reuse a
    # result already obtained, and the new attempt carries a new id.
    back_to_list(f)
    open_detail(f, LIVE, LIVE_CORPUS)
    f.wait(lambda: "summarize-transcript" in f.load("preview-layout.json"), "Résumer absent du détail")
    f.click("summarize-transcript")
    f.wait(
        lambda: f.load("preview-transcript-summary.json")["request"] > request
        and f.load("preview-transcript-summary.json")["session"] == LIVE,
        "Second id absent pour la session suivante",
    )
    failed_request = f.load("preview-transcript-summary.json")["request"]
    command.write_text(
        json.dumps(
            {"action": "summary-failed", "request": failed_request, "message": "offline"}
        )
    )
    f.wait(
        lambda: f.load("preview-transcript-summary-state.json")["error"] == "offline",
        "Échec du résumé non appliqué",
    )
    f.wait(lambda: "transcript-summary-error" in f.load("preview-layout.json"), "Erreur locale absente")
    f.wait(lambda: "transcript-summary-retry" in f.load("preview-layout.json"), "Réessayer absent")
    assert "transcript-summary-markdown" not in f.load("preview-layout.json"), "Ancien Markdown sous l'erreur"
    # The card has just been repainted: under Lavapipe, the first click after
    # the failure event may be lost before its hitboxes are set. It is repeated
    # with the same state oracle, never blindly.
    for _ in range(3):
        f.click("transcript-summary-retry")
        time.sleep(0.5)
        if f.load("preview-transcript-summary.json")["request"] > failed_request:
            break
    else:
        raise AssertionError("Réessayer sans nouvel id après trois clics")
    retried_request = f.load("preview-transcript-summary.json")["request"]
    retry_markdown = "## Compte-rendu relancé\n\nLe second essai a réussi."
    command.write_text(
        json.dumps(
            {
                "action": "summary-completed",
                "request": retried_request,
                "summary_text": retry_markdown,
            }
        )
    )
    f.wait(
        lambda: f.load("preview-transcript-summary-state.json")["result_chars"]
        == len(retry_markdown),
        "Résultat du nouvel essai absent",
    )
    assert f.load("preview-transcript-summary-state.json")["result_session"] == LIVE

    # Publication: the summary of a v2 session goes to ITS session room, with
    # the exact id, and never as `m.room.message`.
    publish = f.load("preview-transcript-summary-publish.json")
    assert publish["type"] == "com.sion.transcript.summary", publish
    assert publish["room"] == "!preview-session:sion.test", publish
    assert publish["session"] == LIVE, publish
    assert publish["payload"]["session"] == LIVE and publish["payload"]["v"] == 1, publish
    assert "m.room.message" not in json.dumps(publish), publish

    # Late answer of the first id (session OLD): consumed without replacing the
    # result of the session being viewed.
    before = f.load("preview-transcript-summary-state.json")["result_chars"]
    command.write_text(
        json.dumps(
            {
                "action": "summary-completed",
                "request": request,
                "summary_text": "## Ancien\n\nNe doit jamais remplacer.",
            }
        )
    )
    time.sleep(1.0)
    after = f.load("preview-transcript-summary-state.json")
    assert after["result_chars"] == before, f"Résultat tardif accepté : {after}"
    assert after["error"] is None, after

    # Live never shows the result of a past session.
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non refermée avant le Direct")
    f.click("transcript-tab-live")
    wait_state(f, lambda s: s["tab"] == "live", "Direct non rouvert")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Résumé historique fuité dans le Direct")
    assert state(f)["corpus"] == LIVE_CORPUS, state(f)["corpus"]

    # One result per session: opening the next session then the previous one
    # again reads each report without a request.
    open_history(f)
    open_detail(f, LIVE, LIVE_CORPUS)
    f.wait(lambda: "summarize-transcript" in f.load("preview-layout.json"), "Résumer absent après retour")
    f.click("summarize-transcript")
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "Le résultat lié ne revient pas")
    assert f.load("preview-transcript-summary-state.json")["result_session"] == LIVE
    assert f.load("preview-transcript-summary-state.json")["request"] is None
    shot(f, "transcript-summary-reopen-yesterday")
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non refermée")

    back_to_list(f)
    open_detail(f, OLD, OLD_CORPUS)
    f.wait(lambda: "summarize-transcript" in f.load("preview-layout.json"), "Résumer absent pour la session d'origine")
    dispatched = summary_file.read_text()
    f.click("summarize-transcript")
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "Le résultat de la première session ne revient pas")
    time.sleep(0.7)
    assert summary_file.read_text() == dispatched, "La réouverture a relancé un calcul"
    assert f.load("preview-transcript-summary-state.json")["result_session"] == OLD
    assert f.load("preview-transcript-summary-state.json")["cached"] >= 2, "Le cache ne garde pas une session par cible"
    shot(f, "transcript-summary-cache")

    # Partial summary published yesterday: "See the summary" opens it without a
    # computation, with author + badge, and the export includes it.
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non refermée")
    back_to_list(f)
    open_detail(f, YESTERDAY, ["$yesterday-1", "$yesterday-2"])
    published_state = state(f)["published_summary"]
    assert published_state and published_state["session"] == YESTERDAY, published_state
    assert published_state["complete"] is False, published_state
    before_publish = summary_file.read_text()
    f.click("summarize-transcript")
    f.wait(lambda: "transcript-summary-card" in f.load("preview-layout.json"), "Résumé publié non ouvert")
    f.wait(
        lambda: "transcript-summary-partial" in f.load("preview-layout.json"),
        "Badge « partiel » absent du résumé publié",
    )
    assert "transcript-summary-author" in f.load("preview-layout.json"), "Auteur du résumé absent"
    time.sleep(0.7)
    assert summary_file.read_text() == before_publish, "Un calcul a été relancé malgré le résumé publié"
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non refermée")
    exported_published = export_click(f, "résumé publié")
    assert "## Résumé publié" in exported_published, exported_published
    assert "Décisions de la réunion d'hier." in exported_published, exported_published
    back_to_list(f)
    open_detail(f, OLD, OLD_CORPUS)
    f.wait(lambda: "summarize-transcript" in f.load("preview-layout.json"), "Résumer absent pour la session d'origine")

    # Card closed, the result stays tied to the session: the Markdown export
    # attaches it, and only because a real computation took place.
    f.key("Escape")
    f.wait(lambda: "transcript-summary-card" not in f.load("preview-layout.json"), "Lecture non refermée avant l'export")
    exported = export_click(f, f"{OLD} avec résumé")
    assert "## Résumé" in exported, "Compte-rendu absent de l'export"
    assert exported.index("## Résumé") < exported.index("## Transcription"), "Ordre Résumé/Transcription inversé"
    assert "**Décisions** : garder le prototype et relire le calendrier." in exported, (
        "Texte du compte-rendu absent de l'export"
    )
    assert exported.split("## Transcription", 1)[1].strip("\n") == OLD_TEXT, "Export mêlé à un autre corpus"
    no_panic(f, scenario)
    print(
        "OK résumé local : clic réel, corpus exact, progression, lecteur large et défilant, "
        "copie complète, réouverture sans requête, échec/réessai, retour tardif ignoré, "
        "un résultat par session, aucun mélange ni modale",
        flush=True,
    )


def exercise_export(window, process, log, destination):
    """Markdown export: real click, imposed file, displayed corpus only."""
    scenario = "parity-transcript"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    open_history(f)

    # Ended session: the document only holds its two lines.
    open_detail(f, OLD, OLD_CORPUS)
    assert state(f)["corpus"] == OLD_CORPUS, state(f)["corpus"]
    text = export_click(f, OLD)
    assert text.startswith("# "), text[:80]
    assert "## Transcription" in text, text[:200]
    body = text.split("## Transcription", 1)[1].strip("\n")
    assert body == OLD_TEXT, body
    # No segment of another session nor of the group without a session.
    for foreign in LIVE_TEXT.splitlines() + ["Ancien segment sans session", "Discussion sur les priorités"]:
        assert foreign not in text, f"L'export de {OLD} contient « {foreign} »"
    # No report was computed for this session.
    assert "## Résumé" not in text, "Résumé exporté sans avoir été généré"
    shot(f, "transcript-export-session")

    # Group without a session: same button, legacy corpus only.
    back_to_list(f)
    f.click("transcript-session-legacy")
    wait_state(
        f,
        lambda s: s["tab"] == "history" and s["viewed"] == "" and s["corpus"] == LEGACY_CORPUS,
        "Détail legacy absent",
    )
    legacy = export_click(f, "legacy")
    legacy_body = legacy.split("## Transcription", 1)[1].strip("\n")
    assert legacy_body == LEGACY_TEXT, legacy_body
    for foreign in OLD_TEXT.splitlines():
        assert foreign not in legacy, f"L'export legacy contient « {foreign} »"
    assert "## Résumé" not in legacy
    no_panic(f, scenario)
    print(
        "OK export Markdown : clic réel, fichier écrit par le runtime backend, corpus affiché "
        "exact (session puis lignes sans session), aucun segment d'une autre session, "
        "pas de résumé sans génération",
        flush=True,
    )


def exercise_late_joiner(window, process, log, destination):
    """Latecomer: traced request, waiting without a microphone, forged invitation
    refused then valid invitation accepted (real rule 3.4, no server).
    """
    scenario = "parity-transcript-late"
    f = feedback.Fixture(window, process, log, destination)
    f.wait(lambda: "transcript-tab-live" in f.load("preview-layout.json"), "Module Transcription absent")
    initial = state(f)
    assert initial["member"] is False and initial["waiting"] is False, initial
    assert initial["armed"] is False, "Le micro est armé avant tout clic"
    wait_state(f, lambda s: s["mic_action"] == "start", "Ma voix déjà transcrite avant tout clic")

    # Real click on "My voice": request to join, the microphone is not armed.
    f.click("transcript-voice")
    f.wait(lambda: state(f)["waiting"] is True, "Demande de join non partie")
    assert state(f)["armed"] is False, "Le micro a été armé avant la jonction"
    requests = [line for line in actions(f) if line["action"] == "request"]
    assert len(requests) == 1, requests
    assert requests[0]["id"] == LIVE, requests
    assert requests[0]["room"] == "!preview-session:sion.test", requests
    f.wait(lambda: "transcript-waiting" in f.load("preview-layout.json"), "Libellé d'attente absent")
    shot(f, "transcript-late-waiting")

    decisions = f.profile / "preview-transcript-decisions.jsonl"
    decisions.unlink(missing_ok=True)
    command = f.profile / "preview-transcript-command.json"

    # Forged invitation (wrong parent): traced refusal, nothing joined.
    command.write_text(json.dumps({"action": "transcript-invite-facts", "kind": "forged"}))
    f.wait(
        lambda: decisions.is_file() and len(decisions.read_text().splitlines()) >= 1,
        "Décision forgée non tracée",
    )
    forged = json.loads(decisions.read_text().splitlines()[-1])
    assert forged["decision"] == "decline" and forged["reason"] == "wrongParent", forged
    assert state(f)["member"] is False, "Une invitation forgée a joint le salon"
    assert "transcript-joined-note" not in f.load("preview-layout.json")
    shot(f, "transcript-late-forged")

    # Valid invitation: accepted, member, time of joining displayed.
    command.write_text(json.dumps({"action": "transcript-invite-facts", "kind": "accept"}))
    f.wait(lambda: len(decisions.read_text().splitlines()) >= 2, "Décision valide non tracée")
    accepted = json.loads(decisions.read_text().splitlines()[-1])
    assert accepted["decision"] == "accept", accepted
    f.wait(lambda: state(f)["member"] is True and state(f)["joined_at"], "Jonction non appliquée")
    assert state(f)["waiting"] is False, state(f)
    f.wait(lambda: "transcript-joined-note" in f.load("preview-layout.json"), "Note de jonction absente")
    shot(f, "transcript-late-joined")
    no_panic(f, scenario)
    print(
        "OK retardataire : clic Rejoindre -> demande {id,room} tracée, attente sans micro, "
        "invitation forgée refusée (wrongParent) puis invitation valide acceptée",
        flush=True,
    )


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py pour garder ces gestes hors du bureau utilisateur")
    cases = {
        "narrow": ("parity-transcript", lambda w, p, l, d: exercise_narrow(w, p, l, d, "fr")),
        "narrow-en": ("parity-transcript-en", lambda w, p, l, d: exercise_narrow(w, p, l, d, "en")),
        "band": ("parity-transcript-band", exercise_band),
        "band-start": ("parity-transcript-band", exercise_band_start),
        "armed": ("parity-transcript-armed", exercise_armed),
        "invite": ("parity-transcript-invite", exercise_invite),
        "active-banner": ("parity-transcript-active-banner", exercise_active_banner),
        "late": ("parity-transcript-late", exercise_late_joiner),
        "retry": ("parity-transcript-retry", exercise_retry),
        "live": ("parity-transcript", exercise_live_segment),
        "summary": ("parity-transcript", exercise_summary),
        "export": ("parity-transcript", exercise_export),
        "delete-mine": ("parity-transcript-delete", exercise_delete_mine),
        "delete-all": ("parity-transcript-delete-all", exercise_delete_all),
        "delete-member": ("parity-transcript-delete-member", exercise_delete_member),
        "delete-rate": ("parity-transcript-delete-rate", exercise_delete_rate),
        "delete-tombstone": ("parity-transcript-delete-tombstone", exercise_delete_tombstone),
    }
    destination = Path(
        os.environ.get("SION_GPUI_TRANSCRIPTS_OUT")
        or ROOT / "sion-gpui/artifacts/transcripts-delete-2026-11-23"
    )
    destination.mkdir(parents=True, exist_ok=True)
    selected = sys.argv[1:]
    if selected:
        unknown = [name for name in selected if name not in cases]
        if unknown:
            raise SystemExit(f"Cas inconnu(s) : {', '.join(unknown)}")
    for name in selected or list(cases):
        scenario, exercise = cases[name]
        # The export cases impose their file: `run_scenario` passes the
        # environment of the check to the preview binary.
        if name in ("export", "summary"):
            os.environ["SION_GPUI_TEST_EXPORT_PATH"] = str(
                destination / f"transcript-export-{name}.md"
            )
        else:
            os.environ.pop("SION_GPUI_TEST_EXPORT_PATH", None)
        started = time.monotonic()
        ui.run_scenario(
            ROOT / "src-tauri/target/debug/sion-gpui",
            destination,
            scenario,
            exercise=exercise,
        )
        print(f"— {name} : {time.monotonic() - started:.1f} s", flush=True)
