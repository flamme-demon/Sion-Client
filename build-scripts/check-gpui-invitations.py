#!/usr/bin/env python3
"""Invitations to create an account (inscription.rs, login.rs, admin_menu/invite.rs).

`login`: an invitation link received by a second start opens the sign-up, server and token
filled in, with the banner of the invitation. An expired invitation or a closed server say
that the link is no longer valid.

`admin`: Administration › Registrations › "Invite someone" creates a single-use token
(`--once`) and turns it into a link of the Sion page and a QR code; the link can be copied,
and "Send by mail" opens a `mailto:` without a recipient. The requests of the members are
handled there (link for the requested space, refusal with a note); the approval of an account
offers the space of an invitation that has just been used; the window of a space creates a
link that leads to it.

`member`: a member who is not an administrator of the server asks for a link from the window
of a space; the returned link is shown with its QR code, a refusal allows a new request.

`login` ends with a sign-up from an invitation that carries a space: once the account is
approved, Sion opens this space.

Fictitious servers and tokens (sion.test, ferme.test), no network request. To run under a
private Xvfb, sound muted:
PULSE_SERVER=unix:/nonexistent-sion-test PIPEWIRE_REMOTE=/nonexistent-sion-test \\
  python3 build-scripts/run-gpui-headless.py python3 build-scripts/check-gpui-invitations.py
"""
import importlib.util
import json
import os
import re
import sys
import time
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "src-tauri/target/debug/sion-gpui"


def module(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    assert spec and spec.loader
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


ui = module("gpui_ui", "build-scripts/check-gpui-ui.py")
login_checks = module("login_checks", "build-scripts/check-gpui-login.py")
feedback = module("feedback", "build-scripts/check-gpui-feedback.py")
links = module("links", "build-scripts/check-gpui-links.py")


def login(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    layout = lambda: f.load("preview-layout.json")
    state = lambda: f.status()["login"]
    fields = lambda: f.status()["login_fields"]
    f.wait(lambda: "login-form" in layout(), "écran de connexion absent")

    status, _, _, _, type_into, press, _ = login_checks.helpers(f, window)
    week = int(time.time()) + 7 * 24 * 3600
    links.launch(f.profile, f"https://join.sionchat.fr/inscription#serveur=sion.test&jeton=previewInvite42&expire={week}")
    f.wait(lambda: f.status()["register"] and state()["invitation"] is not None, "l'invitation n'ouvre pas l'inscription")
    assert state()["invitation"]["server"] == "sion.test", state()
    f.wait(lambda: fields()["server"] == "sion.test", "le serveur n'est pas rempli")
    f.wait(lambda: state()["step"] == "account" and "register-recap" in layout(), "l'invitation ne mène pas droit au compte")
    assert "previewInvite42" not in (destination / "login.log").read_text(), "le token apparaît dans le journal"
    assert not (f.profile / "pending-link.json").exists(), "une invitation a été gardée sur disque"
    f.capture("invitation")

    # `sion:` link already expired: same server, but the invitation is no longer
    # valid.
    links.launch(f.profile, "sion:inscription?serveur=sion.test&jeton=previewOld&expire=1000")
    f.wait(lambda: state()["spent"] and "register-spent" in layout(), "invitation échue encore présentée comme valable")
    assert state()["step"] == "server" and state()["invitation"] is None, state()
    f.capture("invitation-expired")

    # Closed server: the message of the invitation replaces "no registration".
    links.launch(f.profile, "sion:inscription?serveur=ferme.test&jeton=previewClosed")
    f.wait(lambda: fields()["server"] == "ferme.test" and state()["probe"] == "closed", "serveur fermé non sondé")
    f.wait(lambda: "register-spent" in layout() and "register-closed" not in layout(), "l'invitation usée n'est pas expliquée")
    f.capture("invitation-closed")
    print("OK invitation : droit au compte, lien échu et serveur fermé", flush=True)

    # Invitation that leads to a space: sign-up, approval, then the space.
    links.launch(f.profile, f"https://join.sionchat.fr/inscription#serveur=sion.test&jeton=previewInvite43&espace=%21jeux%3Asion.test&expire={week}")
    f.wait(lambda: fields()["server"] == "sion.test" and state()["invitation"]["space"] == "!jeux:sion.test", "l'invitation à un espace ne s'ouvre pas")
    f.wait(lambda: state()["step"] == "account", "l'invitation à un espace ne mène pas au compte")
    type_into("register-username", "lea")
    type_into("login-password", "motdepasse-1")
    f.wait(lambda: fields()["ready"], "le compte invité ne peut pas être créé")
    press("register-create", lambda: state()["pending"], "le compte invité n'attend pas la validation")
    assert (f.profile / "pending-link.json").exists(), "l'espace de l'invitation n'est pas gardé"
    assert "previewInvite43" not in (f.profile / "pending-link.json").read_text(), "le token est gardé avec l'espace"
    (f.profile / "preview-login-approved").write_text("1")
    press("pending-check", lambda: not state()["pending"], "la validation n'est pas vue")
    opened = f.profile / "preview-links.jsonl"
    f.wait(lambda: opened.exists() and any("%21jeux%3Asion.test" in json.loads(line)["link"]
                                            and json.loads(line)["outcome"] != "rejected"
                                            for line in opened.read_text().splitlines() if line.strip()),
           "l'espace de l'invitation ne s'ouvre pas après la validation")
    f.capture("invitation-space-opened")
    print("OK invitation à un espace : gardé pendant l'attente, ouvert après la validation", flush=True)


SECONDARY = "!preview-secondary:sion.test"


def space_command(f, **command):
    (f.profile / "preview-spaces-command.json").write_text(json.dumps(command))


def write_requests(f, requests, contacts=("@admin:sion.test",)):
    (f.profile / "preview-invite-requests.json").write_text(json.dumps({"requests": requests, "contacts": list(contacts)}))


def last_url(path):
    return path.read_text().strip().splitlines()[-1] if path.exists() and path.read_text().strip() else ""


def admin(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    state = lambda: f.status()["admin_state"]
    invite = lambda: state()["invite"]
    asks = lambda: state()["asks"]
    layout = lambda: f.load("preview-layout.json")
    now = int(time.time())
    write_requests(f, [
        {"salon": "!asks-paul:sion.test", "event_id": "$paul", "auteur": "@paul:sion.test", "ts": now * 1000 - 60000,
         "espace": SECONDARY, "espace_nom": "Autre espace", "note": "Pour ma sœur"},
        {"salon": "!asks-lea:sion.test", "event_id": "$lea", "auteur": "@lea:sion.test", "ts": now * 1000 - 120000},
    ])
    # An invitation for another space was used: the approval will offer it.
    (f.profile / "invitations.json").write_text(json.dumps([
        {"token": "usedPreviewTok", "expire": now + 3600, "space": SECONDARY, "used": now - 60},
    ]))
    f.wait(lambda: "header-admin" in f.load("preview-layout.json"), "bouton Administration absent")
    f.click("header-admin")
    f.wait(lambda: state()["open"], "Administration ne s'ouvre pas")
    for _ in range(3):
        f.click("admin-nav-registrations")
        try:
            f.wait(lambda: state()["section"] == "registrations", "retry")
            break
        except AssertionError:
            continue
    f.wait(lambda: "admin-invite-toggle" in f.load("preview-layout.json"), "carte « Inviter quelqu'un » absente")
    f.capture("invite-closed")
    f.click("admin-invite-toggle")
    f.wait(lambda: invite()["open"] and "admin-invite-create" in f.load("preview-layout.json"), "la carte ne s'ouvre pas")
    assert invite()["duration"] == "week", invite()
    f.click("admin-invite-day")
    f.wait(lambda: invite()["duration"] == "day", "la durée ne change pas")
    f.capture("invite-form")

    before = time.time()
    f.click("admin-invite-create")
    f.wait(lambda: invite()["created"] is not None, "aucune invitation créée")
    command = f.load("preview-admin-token-action.json")["command"]
    assert command == "!admin token issue --once", command
    created = invite()["created"]
    assert created["qr"], created
    link = created["link"]
    prefix = "https://join.sionchat.fr/inscription#serveur=sion.test&jeton=previewToken42&expire="
    assert link.startswith(prefix), link
    expire = int(link[len(prefix):])
    assert before + 23 * 3600 < expire < time.time() + 25 * 3600, (expire, before)
    records = json.loads((f.profile / "invitations.json").read_text())
    assert {"token": "previewToken42", "expire": expire} in records, records
    f.wait(lambda: "admin-invite-qr" in f.load("preview-layout.json"), "QR code absent")
    f.capture("invite-created")

    f.click("admin-invite-copy")
    f.wait(lambda: invite()["copied"], "le lien n'est pas copié")
    opened = Path(os.environ["SION_GPUI_TEST_OPEN_URL_LOG"])
    f.click("admin-invite-mail")
    f.wait(lambda: opened.exists() and opened.read_text().strip(), "« Envoyer par mail » n'ouvre rien")
    mail = opened.read_text().strip().splitlines()[-1]
    assert mail.startswith("mailto:?subject="), mail
    body = unquote(mail.split("&body=", 1)[1])
    assert link in body and "sion.test" in body, body
    f.capture("invite-copied")

    f.click("admin-invite-new")
    f.wait(lambda: invite()["created"] is None and "admin-invite-create" in f.load("preview-layout.json"), "« Nouvelle invitation » ne revient pas au formulaire")
    print("OK « Inviter quelqu'un » : --once, lien, QR, échéance notée, copie et mail", flush=True)

    # Requests of the members: newest first; the link leads to the requested space.
    f.wait(lambda: asks()["count"] == 2 and "admin-ask-link-0" in layout() and "admin-ask-link-1" in layout(), "demandes absentes")
    f.capture("asks")
    reply = f.profile / "preview-invite-reply.json"
    f.click("admin-ask-link-0")
    f.wait(lambda: reply.exists(), "aucune réponse à la demande")
    answer = json.loads(reply.read_text())
    assert answer["room"] == "!asks-paul:sion.test" and answer["request"] == "$paul", answer
    space_prefix = "https://join.sionchat.fr/inscription#serveur=sion.test&jeton=previewToken42&espace=%21preview-secondary%3Asion.test&expire="
    assert answer["fields"]["link"].startswith(space_prefix), answer
    assert answer["fields"]["link"] in answer["fields"]["body"], answer
    records = json.loads((f.profile / "invitations.json").read_text())
    assert any(r["token"] == "previewToken42" and r.get("space") == SECONDARY for r in records), records
    answered = lambda: {r["id"]: (r["answered"], r["link"]) for r in asks()["requests"]}
    f.wait(lambda: answered()["$paul"] == (True, True) and asks()["busy"] is None, "la demande traitée reste ouverte")
    reply.unlink()
    f.click("admin-ask-refuse-0")
    f.wait(lambda: asks()["refusing"] == "$lea" and "admin-ask-refuse-note-0" in layout(), "le refus ne demande pas de mot")
    f.click("admin-ask-refuse-note-0")
    f.xdo("type", "--window", window, "--clearmodifiers", "Plus de place")
    time.sleep(.3)
    f.capture("ask-refusing")
    f.click("admin-ask-refuse-confirm-0")
    f.wait(lambda: reply.exists(), "le refus n'est pas envoyé")
    answer = json.loads(reply.read_text())
    assert answer["request"] == "$lea" and "link" not in answer["fields"], answer
    assert answer["fields"]["note"] == "Plus de place" and "Plus de place" in answer["fields"]["body"], answer
    f.wait(lambda: answered()["$lea"] == (True, False) and asks()["refusing"] is None, "le refus reste affiché")
    f.capture("asks-done")
    print("OK demandes : lien pour l'espace demandé, refus avec un mot", flush=True)

    # Approval: the space of the used invitation is offered, then given.
    approve_keys = lambda: [k for k in layout() if re.fullmatch(r"admin-approve-\d+", k)]
    f.wait(lambda: approve_keys(), "aucun compte à valider")
    f.click(min(approve_keys(), key=lambda k: f.bounds(k)[1]))
    f.wait(lambda: "admin-approve-spaces" in layout() and "admin-approve-suggested" in layout(), "l'espace de l'invitation n'est pas proposé")
    f.capture("approve-suggested")
    target = f.status()["overlay"]["target"] if isinstance(f.status().get("overlay"), dict) else None
    f.click("admin-form-submit")
    action = f.profile / "preview-admin-action.json"
    f.wait(lambda: action.exists() and json.loads(action.read_text())["action"] == "approve", "validation non envoyée")
    sent = json.loads(action.read_text())
    assert sent["room"] == SECONDARY, sent
    # Once given, the record is no longer offered (and is forgotten when the tokens are
    # read again).
    records = json.loads((f.profile / "invitations.json").read_text())
    used = [r for r in records if r["token"] == "usedPreviewTok"]
    assert all(r.get("admitted") == sent["target"] for r in used), (used, sent, target)
    print("OK validation : espace de l'invitation proposé, puis attribué", flush=True)

    # Window of a space: a server administrator creates a link that leads to it.
    f.wait(lambda: "admin-form-submit" not in layout() or "admin-form-cancel" in layout(), "formulaire bloqué")
    for _ in range(4):
        if not state()["open"]:
            break
        f.key("Escape")
        time.sleep(.4)
    f.wait(lambda: not state()["open"], "Administration ne se referme pas")
    space_command(f, action="open", space=SECONDARY, tab="members")
    f.wait(lambda: "space-invite-create" in layout(), "« Pas encore de compte ? » absent de la fenêtre d'espace")
    f.capture("space-newcomer-admin")
    f.click("space-invite-create", parent="space-content-members")
    f.wait(lambda: asks()["space_link"] is not None and "space-invite-link-qr" in layout(), "le lien de l'espace n'est pas créé")
    assert asks()["space_link"]["link"].startswith(space_prefix) and asks()["space_link"]["qr"], asks()
    f.click("space-invite-link-copy", parent="space-content-members")
    f.wait(lambda: asks()["space_copied"], "le lien de l'espace n'est pas copié")
    opened = Path(os.environ["SION_GPUI_TEST_OPEN_URL_LOG"])
    before_mail = last_url(opened)
    f.click("space-invite-link-mail", parent="space-content-members")
    f.wait(lambda: last_url(opened) != before_mail, "« Envoyer par mail » n'ouvre rien")
    assert "%21preview-secondary%3Asion.test" in unquote(last_url(opened)), last_url(opened)
    f.capture("space-newcomer-link")
    print("OK fenêtre d'espace (admin) : lien vers l'espace, QR, copie et mail", flush=True)


def member(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    asks = lambda: f.status()["admin_state"]["asks"]
    layout = lambda: f.load("preview-layout.json")
    write_requests(f, [])
    f.wait(lambda: "workspace" in layout(), "espace de travail absent")
    space_command(f, action="open", space=SECONDARY, tab="members")
    f.wait(lambda: "space-ask-send" in layout() and asks()["loaded"], "« Demander un lien » absent")
    assert "space-invite-create" not in layout(), "un membre se voit proposer de créer un lien"
    f.capture("member-ask")
    f.click("space-ask-note", parent="space-content-members")
    f.xdo("type", "--window", window, "--clearmodifiers", "Pour Lea")
    time.sleep(.3)
    f.click("space-ask-send", parent="space-content-members")
    sent = f.profile / "preview-invite-ask.json"
    f.wait(lambda: sent.exists(), "la demande n'est pas envoyée")
    fields = json.loads(sent.read_text())
    assert fields["space"] == SECONDARY and fields["space_name"] == "Autre espace", fields
    assert fields["note"] == "Pour Lea" and "Autre espace" in fields["body"] and fields["room_name"], fields
    f.wait(lambda: "space-ask-pending" in layout(), "la demande envoyée n'est pas affichée")
    f.capture("member-pending")

    # An administrator answers with a link: it comes back in the window of the
    # space.
    data = json.loads((f.profile / "preview-invite-requests.json").read_text())
    expire = int(time.time()) + 7 * 24 * 3600
    link = f"https://join.sionchat.fr/inscription#serveur=sion.test&jeton=previewReply7&espace=%21preview-secondary%3Asion.test&expire={expire}"
    data["requests"][0]["reponse"] = {"par": "@admin:sion.test", "ts": int(time.time() * 1000), "lien": link, "expire": expire}
    (f.profile / "preview-invite-requests.json").write_text(json.dumps(data))
    space_command(f, action="tab", tab="general")
    time.sleep(.4)
    space_command(f, action="tab", tab="members")
    f.wait(lambda: (asks()["ready"] or {}).get("link") == link and "space-ask-ready-qr" in layout(), "le lien revenu n'est pas affiché")
    assert asks()["ready"]["qr"], asks()
    f.capture("member-ready")
    f.click("space-ask-ready-copy", parent="space-content-members")
    f.wait(lambda: asks()["ready_copied"], "le lien revenu n'est pas copié")
    opened = Path(os.environ["SION_GPUI_TEST_OPEN_URL_LOG"])
    before_mail = last_url(opened)
    f.click("space-ask-ready-mail", parent="space-content-members")
    f.wait(lambda: last_url(opened) != before_mail, "« Envoyer par mail » n'ouvre rien")
    assert link in unquote(last_url(opened)), last_url(opened)

    # Refusal: the note of the administrator, then a new request is possible.
    data["requests"][0]["reponse"] = {"par": "@admin:sion.test", "ts": int(time.time() * 1000), "note": "Complet"}
    (f.profile / "preview-invite-requests.json").write_text(json.dumps(data))
    space_command(f, action="tab", tab="general")
    time.sleep(.4)
    space_command(f, action="tab", tab="members")
    f.wait(lambda: "space-ask-answer" in layout() and asks()["ready"] is None, "le refus n'est pas affiché")
    f.capture("member-refused")
    f.click("space-ask-again", parent="space-content-members")
    f.wait(lambda: "space-ask-send" in layout(), "« Nouvelle demande » ne rouvre pas le formulaire")

    # Server without a published administrator contact: nothing to ask through
    # Sion.
    write_requests(f, [], contacts=())
    space_command(f, action="tab", tab="general")
    time.sleep(.4)
    space_command(f, action="tab", tab="members")
    f.wait(lambda: "space-ask-send" not in layout() and "space-newcomer" in layout(), "une demande reste possible sans contact admin")
    f.capture("member-no-contacts")
    print("OK demande d'un membre : envoi, lien revenu avec QR, copie, mail, refus, sans contact", flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS"), "lancer via run-gpui-headless.py (Xvfb privé)"
    destination = ROOT / "sion-gpui/artifacts/invitations"
    destination.mkdir(parents=True, exist_ok=True)
    os.environ["SION_GPUI_TEST_OPEN_URL_LOG"] = str(destination / "opened-urls.log")
    (destination / "opened-urls.log").unlink(missing_ok=True)
    wanted = sys.argv[1:] or ["login", "admin", "member"]
    for name, scenario, exercise in (
        ("login", "login", login),
        ("admin", "parity-admin-authorized", admin),
        ("member", "parity-admin-member", member),
    ):
        if name in wanted:
            target = destination / name
            target.mkdir(exist_ok=True)
            ui.run_scenario(BINARY, target, scenario, exercise=exercise)
