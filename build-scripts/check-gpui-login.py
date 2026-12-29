#!/usr/bin/env python3
"""Check the entry screens: the server first, then only what it asks for.

Run with run-gpui-headless.py, optionally naming scenarios (signin, doors,
account, waiting, english, qr): each owns its window and profile, so they can run
side by side. Servers and accounts are preview fixtures (`preview_entries` in
login.rs): no network, no real account.
"""
import importlib.util
import os
from pathlib import Path
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
assert spec and spec.loader
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def helpers(f, window):
    def status():
        return f.status()

    def state():
        return f.status()["login"]

    def fields():
        return f.status()["login_fields"]

    def layout():
        return f.load("preview-layout.json")

    def type_into(name, text):
        f.click(name)
        f.key("ctrl+a")
        f.key("BackSpace")
        f.xdo("type", "--window", window, "--clearmodifiers", text)
        time.sleep(.25)

    def press(name, predicate, message):
        """Synthetic click with a retry: a click can be lost during a frame."""
        for _ in range(3):
            f.click(name)
            try:
                f.wait(predicate, "retry")
                return
            except AssertionError:
                continue
        raise AssertionError(message)

    def inside(child, parent, margin=1.):
        return (parent[0] - margin <= child[0] and child[0] + child[2] <= parent[0] + parent[2] + margin
                and parent[1] - margin <= child[1] and child[1] + child[3] <= parent[1] + parent[3] + margin)

    return status, state, fields, layout, type_into, press, inside


def choose_server(f, state, layout, type_into, server, probe):
    type_into("login-server", server)
    f.wait(lambda: state()["probe_target"] == server and state()["probe"] == probe, f"{server} was not probed as {probe}")


def open_sign_up(status, press):
    press("registration", lambda: status()["register"], "Sign-up did not open")


def sign_up_to_step_two(f, state, layout, type_into, press):
    f.wait(lambda: state()["probe"] == ["invitation"] and "register-token" in layout(), "Token field missing for sion.test")
    type_into("register-token", "r10tL4u3PLUsmZQd")
    f.wait(lambda: state()["token_check"] == "idle", "Token check not reset by typing")
    press("register-next", lambda: state()["step"] == "account", "A valid token did not open the account step")
    f.wait(lambda: all(key in layout() for key in (
        "register-username", "login-password", "register-password-rules", "register-create", "register-back",
    )), "Account fields missing")


def signin(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    f.wait(lambda: "login-aside" in layout() and "login-form" in layout(), "Sign-in screen missing")
    aside, form = f.bounds("login-aside"), f.bounds("login-form")
    assert abs(aside[2] - 420.) <= 1 and aside[0] <= 1, aside
    assert form[0] >= aside[0] + aside[2] and form[2] <= 417., (form, aside)

    # Password: the button waits for the identifier and the password.
    choose_server(f, state, layout, type_into, "sion.test", ["invitation"])
    assert state()["software"] == "Continuwuity 26.9.0", state()
    f.wait(lambda: "login-username" in layout() and "login-password" in layout(), "Password fields missing")
    type_into("login-username", "hugo")
    type_into("login-password", "motdepasse-1")
    press("login-show-password", lambda: state()["show_password"], "The password cannot be shown")
    f.capture("password")
    press("login", lambda: state()["error"], "A refused sign-in says nothing")
    f.wait(lambda: "login-error" in layout(), "The refusal is not next to the button")
    assert "M_FORBIDDEN" not in state()["error"], state()["error"]
    assert not status()["error"], "The refusal is also shown as a global error"
    time.sleep(.3)
    f.capture("refused")

    # Providers next to the password, then the page of the server alone.
    choose_server(f, state, layout, type_into, "ecole.test", ["fournisseur"])
    f.wait(lambda: all(k in layout() for k in ("login-password", "login-provider-0", "login-provider-1")), "Providers missing")
    first, second = f.bounds("login-provider-0"), f.bounds("login-provider-1")
    assert abs(first[1] - second[1]) <= 1, ("Providers are not side by side", first, second)
    f.capture("providers")
    choose_server(f, state, layout, type_into, "page.test", ["navigateur"])
    f.wait(lambda: "login-password" not in layout() and "login-username" not in layout(), "A browser-only server still asks for a password")
    f.capture("browser-only")
    press("login", lambda: state()["step"] == "browser", "The browser sign-in did not start")
    assert (f.profile / "preview-login-page.txt").read_text().startswith("https://page.test/"), "The page was not opened"
    f.capture("browser-waiting")
    press("login-cancel", lambda: state()["step"] == "server", "Cancel did not bring the form back")
    assert state()["error"] is None, state()

    # Unreachable: no useless field, "Try again".
    choose_server(f, state, layout, type_into, "inconnu.test", "unreachable")
    f.wait(lambda: "login-unreachable" in layout() and "login-username" not in layout(), "Unreachable server not explained")
    f.capture("unreachable")
    # Local server: the requested address keeps its http://.
    choose_server(f, state, layout, type_into, "http://inconnu.test:8448", "unreachable")

    # Narrow window: the mascot goes away, nothing overflows.
    choose_server(f, state, layout, type_into, "sion.test", ["invitation"])
    f.xdo("windowsize", "--sync", window, 720, 760)
    f.wait(lambda: "login-aside" not in layout(), "Narrow sign-in keeps the mascot")
    for key in ("login-form", "login-server", "login-username", "login-password", "login", "login-language"):
        f.wait(lambda key=key: inside(f.bounds(key), [0, 0, 720, 760]), f"{key} overflows the narrow window")
    time.sleep(.4)
    f.capture("narrow")
    print("OK sign-in: password, refusal, providers, browser, unreachable, narrow window", flush=True)


def doors(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    f.wait(lambda: "login-form" in layout(), "Sign-in screen missing")
    open_sign_up(status, press)

    choose_server(f, state, layout, type_into, "sion.test", ["invitation"])
    f.wait(lambda: "register-door" in layout() and "register-token" in layout(), "Invitation not announced")
    f.click("register-next")
    time.sleep(.4)
    assert state()["step"] == "server" and state()["token_check"] == "idle", "Continue works without a token"
    f.capture("invitation")
    type_into("register-token", "invalide")
    press("register-next", lambda: state()["token_check"] == "invalid", "An invalid token was accepted")
    f.wait(lambda: "register-token-hint" in layout(), "The refused token is not explained")
    f.capture("token-refused")

    choose_server(f, state, layout, type_into, "ferme.test", "closed")
    f.wait(lambda: "register-closed" in layout() and "register-token" in layout() and "register-door" not in layout(), "Closed server not explained")
    f.capture("closed")
    type_into("register-token", "autretoken")
    press("register-next", lambda: state()["token_check"] == "invalid", "A token on a closed server is not checked")
    assert state()["step"] == "server"
    choose_server(f, state, layout, type_into, "sms.test", "unknown")
    f.wait(lambda: "register-unknown" in layout(), "Unknown step not explained")
    f.capture("unknown-step")
    choose_server(f, state, layout, type_into, "inconnu.test", "unreachable")
    f.wait(lambda: "login-unreachable" in layout() and "register-token" not in layout(), "Unreachable server not explained")

    choose_server(f, state, layout, type_into, "choix.test", ["invitation", "courriel"])
    f.wait(lambda: "register-door-0" in layout() and "register-door-1" in layout(), "Choice missing")
    f.capture("choice")
    press("register-door-1", lambda: state()["door"] == "courriel", "The second door cannot be chosen")
    f.wait(lambda: "register-token" not in layout(), "The mail door still asks for a token")
    f.capture("choice-mail")

    choose_server(f, state, layout, type_into, "ecole.test", ["fournisseur"])
    f.wait(lambda: "login-provider-1" in layout() and "register-next" not in layout(), "Providers missing from sign-up")
    f.capture("provider")
    choose_server(f, state, layout, type_into, "page.test", ["navigateur"])
    f.capture("browser")
    press("register-next", lambda: state()["step"] == "browser", "Browser sign-up did not start")
    f.capture("browser-waiting")
    press("login-cancel", lambda: state()["step"] == "server", "Cancel did not bring the server step back")

    # A pasted link fills in the server and opens the account; expired, it says
    # so.
    choose_server(f, state, layout, type_into, "ferme.test", "closed")
    type_into("register-token", "sion:inscription?serveur=sion.test&jeton=previewInvite44")
    f.wait(lambda: fields()["server"] == "sion.test" and state()["step"] == "account", "A pasted link did not open the account step")
    press("register-back", lambda: state()["step"] == "server", "Change did not return to the server")
    type_into("register-token", "sion:inscription?serveur=sion.test&jeton=previewOld&expire=1000")
    f.wait(lambda: state()["spent"] and "register-spent" in layout(), "An expired invitation is not explained")
    assert not (log.read_text().count("previewInvite44") or log.read_text().count("previewOld")), "The token reached the log"
    f.capture("spent")
    print("OK doors: invitation, closed, unknown step, unreachable, choice, provider, browser, pasted link", flush=True)


def account(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    f.wait(lambda: "login-form" in layout(), "Sign-in screen missing")
    open_sign_up(status, press)
    choose_server(f, state, layout, type_into, "sion.test", ["invitation"])
    sign_up_to_step_two(f, state, layout, type_into, press)
    f.capture("empty")

    # Identifier: refused characters, taken, then free.
    type_into("register-username", "hugo bernard")
    f.wait(lambda: not fields()["ready"], "A space was accepted")
    f.capture("name-forbidden")
    type_into("register-username", "trinity")
    f.wait(lambda: state()["name"] == "taken", "A taken name is not reported")
    f.capture("name-taken")
    type_into("register-username", "@Hugo:sion.test")
    f.wait(lambda: fields()["localpart"] == "hugo" and state()["name"] == "free", "Name not reduced to its local part")
    type_into("login-password", "court")
    f.click("register-create")
    time.sleep(.4)
    assert not state()["pending"] and not fields()["ready"], "A short password created the account"
    f.capture("password-short")
    type_into("login-password", "motdepasse-1")
    f.wait(lambda: fields()["ready"], "A valid form stays blocked")
    form = f.bounds("login-form")
    for key in ("register-username", "login-password", "register-create", "register-recap"):
        assert inside(f.bounds(key), form), (key, f.bounds(key), form)
    f.capture("ready")

    # Back to the server: nothing is lost.
    press("register-back", lambda: state()["step"] == "server", "Change did not return to the server")
    press("register-next", lambda: state()["step"] == "account", "Continue did not return to the account")
    assert fields()["localpart"] == "hugo" and fields()["ready"], fields()

    # Creation: the account waits for approval.
    press("register-create", lambda: state()["pending"], "The new account did not reach approval")
    f.wait(lambda: all(k in layout() for k in ("login-waiting", "pending-check", "pending-logout")), "Approval screen missing")
    assert fields()["user"] == "@hugo:sion.test" and state()["pending_fresh"], (fields(), state())
    assert "register-signin" not in layout(), "Approval screen still offers to switch"
    f.capture("approval")
    press("pending-check", lambda: state()["pending_checked"], "Manual check did not complete")
    f.capture("approval-checked")
    press("pending-logout", lambda: not state()["pending"] and not status()["register"], "Sign-out did not leave the approval screen")
    assert fields()["user"] is None, fields()

    # Second sign-up, approved: the space opens.
    open_sign_up(status, press)
    sign_up_to_step_two(f, state, layout, type_into, press)
    press("register-create", lambda: state()["pending"], "Second sign-up did not reach approval")
    (f.profile / "preview-login-approved").write_text("1")
    press("pending-check", lambda: not state()["pending"], "Approval was not detected")
    f.wait(lambda: "workspace" in layout() and "login-form" not in layout(), "Workspace did not open after approval")
    f.capture("approved")
    print("OK account: name check, password rules, back, approval, sign-out, workspace", flush=True)


def waiting(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    f.wait(lambda: "login-form" in layout(), "Sign-in screen missing")
    open_sign_up(status, press)

    # E-mail, terms and rules of the server (12 characters, one digit).
    choose_server(f, state, layout, type_into, "courriel.test", ["courriel"])
    f.capture("mail-door")
    press("register-next", lambda: state()["step"] == "account", "The mail door did not open the account step")
    type_into("register-username", "hugo")
    type_into("register-email", "hugo@exemple")
    f.click("login-password")
    f.wait(lambda: "register-email-hint" in layout(), "Email hint missing")
    time.sleep(.3)
    f.capture("mail-incomplete")
    type_into("register-email", "hugo+sion@exemple.org")
    type_into("login-password", "matrice-verte")
    f.wait(lambda: state()["name"] == "free" and not fields()["ready"], "A password without digit was accepted")
    type_into("login-password", "matrice-verte-42")
    time.sleep(.3)
    assert not fields()["ready"], "The terms were not required"
    bounds = f.bounds("register-terms")
    f.point(bounds[0] + 10, bounds[1] + bounds[3] / 2)
    f.xdo("click", 1)
    f.wait(lambda: state()["terms"] and fields()["ready"], "The terms cannot be accepted")
    f.capture("mail-ready")
    press("register-create", lambda: state()["step"] == "mail", "The mail screen did not open")
    f.capture("mail-waiting")
    press("login-resend", lambda: state()["mails"] >= 2, "The mail cannot be sent again")
    f.wait(lambda: "login-waiting-note" in layout(), "The second mail is not confirmed")
    f.capture("mail-resent")
    press("login-cancel", lambda: state()["step"] == "account", "Change address did not return to the form")
    assert fields()["email"] == "hugo+sion@exemple.org" and state()["error"] is None, (fields(), state())

    # Captcha: filled in Sion, passed in the browser.
    press("register-back", lambda: state()["step"] == "server", "Change did not return to the server")
    choose_server(f, state, layout, type_into, "captcha.test", ["captcha"])
    press("register-next", lambda: state()["step"] == "account", "The captcha door did not open the account step")
    f.wait(lambda: fields()["ready"], "The form kept for the new server is not ready")
    press("register-create", lambda: state()["step"] == "captcha", "The captcha screen did not open")
    assert (f.profile / "preview-login-page.txt").read_text() == "https://captcha.test/captcha"
    f.capture("captcha-waiting")
    (f.profile / "preview-login-page.txt").unlink()
    press("login-reopen", lambda: (f.profile / "preview-login-page.txt").exists(), "The page cannot be opened again")
    press("login-cancel", lambda: state()["step"] == "account", "Cancel did not return to the form")
    print("OK waiting: mail, resend, terms, server password rules, captcha", flush=True)


def english(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    f.wait(lambda: "login-form" in layout(), "Sign-in screen missing (EN)")
    open_sign_up(status, press)
    choose_server(f, state, layout, type_into, "choix.test", ["invitation", "courriel"])
    f.wait(lambda: "register-door-1" in layout(), "Choice missing (EN)")
    f.capture("en-choice")
    choose_server(f, state, layout, type_into, "sion.test", ["invitation"])
    sign_up_to_step_two(f, state, layout, type_into, press)
    type_into("register-username", "hugo")
    type_into("login-password", "motdepasse-1")
    f.wait(lambda: fields()["ready"], "A valid form stays blocked (EN)")
    f.capture("en-account")
    # The language changes without erasing anything.
    f.click("login-language")
    time.sleep(.4)
    f.capture("en-language-menu")
    f.key("Down")
    f.key("Return")
    time.sleep(.5)
    f.capture("en-language-changed")
    assert fields()["localpart"] == "hugo" and fields()["ready"] and state()["step"] == "account", "Changing the language lost the form"
    print("OK English: choice, account, language menu", flush=True)


def qr(window, process, log, destination):
    """Computer signed in by scanning its QR code with a phone."""
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    choose_server(f, state, layout, type_into, "ecole.test", ["fournisseur"])
    f.wait(lambda: all(k in layout() for k in ("login-qr", "login-server", "login-password", "login")), "QR button missing")
    assert f.bounds("login-qr")[1] < f.bounds("login-server")[1] < f.bounds("login")[1], "The QR button must come first"
    f.capture("qr-sign-in")

    # QR code displayed, then given up: the form comes back as it was.
    press("login-qr", lambda: state()["step"] == "qr", "The QR code did not show")
    f.wait(lambda: "login-qr-image" in layout() and "login-qr-steps" in layout(), "QR code or steps missing")
    size = f.bounds("login-qr-image")
    assert abs(size[2] - size[3]) <= 1 and size[2] >= 240, size
    time.sleep(.3)
    f.capture("qr-scan")
    press("login-cancel", lambda: state()["step"] == "server", "Cancel did not bring the form back")
    assert state()["error"] is None, state()
    time.sleep(2.6)
    assert state()["step"] == "server", "A cancelled QR code came back"

    # Wrong code: refused under the button, and one can start again.
    def scanned():
        press("login-qr", lambda: state()["step"] in ("qr", "qr-code"), "The QR code did not show again")
        f.wait(lambda: state()["step"] == "qr-code" and "login-qr-code" in layout(), "The code is not asked")

    scanned()
    f.key("4")
    f.key("Return")
    time.sleep(.3)
    assert state()["step"] == "qr-code", "One digit was enough"
    f.key("BackSpace")
    f.key("0")
    f.key("0")
    press("login-qr-send", lambda: state()["error"], "A wrong code says nothing")
    assert state()["step"] == "server" and "M_SION" not in state()["error"], state()
    f.wait(lambda: "login-error" in layout() and f.bounds("login-error")[1] < f.bounds("login-server")[1], "The refusal is not under the QR button")
    time.sleep(.3)
    f.capture("qr-refused")

    # Right code, authorisation, keys, arrival; the workspace waits for a click.
    scanned()
    f.key("4")
    f.key("7")
    time.sleep(.3)
    f.capture("qr-code")
    f.key("Return")
    f.wait(lambda: state()["step"] == "qr-allow", "The authorisation is not announced")
    time.sleep(.3)
    f.capture("qr-allow")
    f.wait(lambda: state()["step"] == "qr-keys", "The keys are not announced")
    f.wait(lambda: state()["step"] == "qr-arrived" and "login-qr-open" in layout(), "The arrival is not announced")
    time.sleep(.3)
    f.capture("qr-arrived")
    press("login-qr-open", lambda: state()["step"] == "server", "Open Sion does nothing")
    f.wait(lambda: "login-form" not in layout(), "The space did not open")
    print("OK QR: scan, cancel, wrong code, right code, authorisation, arrival", flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    scenarios = {"signin": signin, "doors": doors, "account": account, "waiting": waiting, "english": english, "qr": qr}
    for name in sys.argv[1:] or scenarios:
        destination = ROOT / "sion-gpui/artifacts/entry" / name
        destination.mkdir(parents=True, exist_ok=True)
        feedback.ui.run_scenario(binary, destination, "login-en" if name == "english" else "login", exercise=scenarios[name])
