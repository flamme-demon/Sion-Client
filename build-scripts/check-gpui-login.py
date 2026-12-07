#!/usr/bin/env python3
"""Check the split sign-in screen and the three-step sign-up (mockup B).

Run with run-gpui-headless.py. Servers, tokens and the pending account are
preview fixtures (sion.test, ouvert.test, ferme.test): no network, no real
account, no server mutation.
"""
import importlib.util
import json
import os
from pathlib import Path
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
        """Clic synthétique avec reprise : un clic peut se perdre en frame."""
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


def sign_up_to_step_two(f, state, layout, type_into, press):
    f.wait(lambda: state()["probe"] == "token" and "register-token" in layout(), "Token field missing for sion.test")
    type_into("register-token", "r10tL4u3PLUsmZQd")
    f.wait(lambda: state()["token_check"] == "idle", "Token check not reset by typing")
    press("register-next", lambda: state()["step"] == "account", "A valid token did not open step 2")
    f.wait(lambda: all(key in layout() for key in (
        "register-display-name", "register-username", "register-password", "register-confirm",
        "register-back", "register-address", "register-aside-step-2",
    )), "Step 2 fields missing")


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)

    # 1. Écran partagé : volet de 400 px à gauche, formulaire à droite.
    keys = ("login-aside", "login-form", "login-server-card", "login-server-change", "login-username",
            "login-password", "login", "registration", "login-tab-signin", "login-tab-register")
    f.wait(lambda: all(key in layout() for key in keys), "Split sign-in screen missing")
    aside, form = f.bounds("login-aside"), f.bounds("login-form")
    assert abs(aside[2] - 400.) <= 1 and aside[0] <= 1, aside
    assert form[0] >= aside[0] + aside[2], (form, aside)
    card = f.bounds("login-server-card")
    assert inside(card, aside) and card[1] > aside[1] + aside[3] / 2, ("Server card not at the bottom of the aside", card, aside)
    assert not status()["register"] and state()["step"] == "invitation", state()

    # 2. « Changer » ouvre le champ du serveur ; la sonde suit la frappe.
    press("login-server-change", lambda: state()["server_edit"], "Server field did not open")
    type_into("login-server-input", "sion.test")
    f.wait(lambda: state()["probe_target"] == "sion.test" and state()["probe"] == "token", "sion.test was not probed")
    assert state()["software"] == "Continuwuity 0.5.0", state()
    press("login-server-ok", lambda: not state()["server_edit"], "Server field did not close")
    f.wait(lambda: "login-server-state" in layout(), "Server state missing from the card")
    time.sleep(.5)
    f.capture("signin")

    # 3. Fenêtre étroite : plus de volet, le serveur se change dans le
    # formulaire, et rien ne déborde.
    f.xdo("windowsize", "--sync", window, 720, 760)
    f.wait(lambda: "login-aside" not in layout() and "login-server-input" in layout(), "Narrow sign-in keeps the aside")
    workspace = [0, 0, 720, 760]
    for key in ("login-form", "login-username", "login-password", "login", "login-server-input"):
        f.wait(lambda key=key: inside(f.bounds(key), workspace), f"{key} overflows the narrow window")
    time.sleep(.4)
    f.capture("signin-narrow")
    f.xdo("windowsize", "--sync", window, 1440, 900)
    f.wait(lambda: "login-aside" in layout(), "Aside did not come back")

    # 4. Inscription, étape 1 : volet de 340 px avec les trois étapes.
    press("registration", lambda: status()["register"], "Sign-up did not open")
    f.wait(lambda: all(key in layout() for key in (
        "register-aside-step-1", "register-aside-step-2", "register-aside-step-3",
        "register-server", "register-server-state", "register-next", "register-signin", "register-step",
    )), "Sign-up step 1 missing")
    aside = f.bounds("login-aside")
    assert abs(aside[2] - 340.) <= 1, aside
    for index in (1, 2, 3):
        assert inside(f.bounds(f"register-aside-step-{index}"), aside), f"Step {index} overflows the aside"
    # Sans token, « Continuer » ne fait rien.
    f.click("register-next")
    time.sleep(.5)
    assert state()["step"] == "invitation" and state()["token_check"] == "idle", state()
    time.sleep(.3)
    f.capture("signup-invitation")

    # Régimes : fermé (bandeau), injoignable, ouvert (pas de token).
    type_into("register-server", "ferme.test")
    f.wait(lambda: state()["probe"] == "closed" and "register-closed" in layout(), "Closed server banner missing")
    assert "register-token" not in layout()
    time.sleep(.3)
    f.capture("signup-closed")
    f.click("register-next")
    time.sleep(.4)
    assert state()["step"] == "invitation", "Closed server let the sign-up continue"
    type_into("register-server", "inconnu.test")
    f.wait(lambda: state()["probe"] == "unreachable" and "register-regime" in layout(), "Unreachable hint missing")
    type_into("register-server", "ouvert.test")
    f.wait(lambda: state()["probe"] == "open" and "register-token" not in layout(), "Open server still asks for a token")
    type_into("register-server", "sion.test")

    # Token refusé, puis accepté.
    f.wait(lambda: state()["probe"] == "token" and "register-token" in layout(), "Token field missing for sion.test")
    type_into("register-token", "invalide")
    press("register-next", lambda: state()["token_check"] == "invalid", "An invalid token was accepted")
    assert state()["step"] == "invitation"
    time.sleep(.3)
    f.capture("signup-token-invalid")
    sign_up_to_step_two(f, state, layout, type_into, press)

    # 5. Étape 2 : adresse en direct, identifiant invalide, mots de passe.
    type_into("register-display-name", "Hugo Bernard")
    type_into("register-username", "@Hugo:sion.test")
    f.wait(lambda: fields()["localpart"] == "hugo" and fields()["valid"], "Username not reduced to its local part")
    type_into("register-username", "hugo bernard")
    f.wait(lambda: not fields()["valid"], "Invalid username accepted")
    type_into("register-password", "motdepasse-1")
    type_into("register-confirm", "motdepasse-2")
    f.wait(lambda: not fields()["passwords_match"] and "register-password-hint" in layout(), "Password mismatch not shown")
    time.sleep(.3)
    f.capture("signup-account-errors")
    press("register-next", lambda: state()["tried"], "Create did not validate the form")
    time.sleep(.3)
    assert state()["step"] == "account" and not state()["pending"], "An invalid form created the account"
    type_into("register-username", "Hugo")
    type_into("register-confirm", "motdepasse-1")
    f.wait(lambda: fields()["passwords_match"] and fields()["valid"] and "register-password-hint" not in layout(), "Fixed form still shows errors")
    form = f.bounds("register-form")
    for key in ("register-password", "register-confirm"):
        assert inside(f.bounds(key), form), (key, f.bounds(key), form)
    assert abs(f.bounds("register-password")[2] - f.bounds("register-confirm")[2]) <= 1, "Password fields differ in width"
    time.sleep(.3)
    f.capture("signup-account")
    # « Retour » garde les champs.
    press("register-back", lambda: state()["step"] == "invitation", "Back did not return to step 1")
    press("register-next", lambda: state()["step"] == "account", "Continue did not return to step 2")
    assert fields()["localpart"] == "hugo" and fields()["display_name"] == "Hugo Bernard", fields()

    # 6. Création : le compte attend la validation (étape 3).
    press("register-next", lambda: state()["pending"], "The new account did not reach approval")
    f.wait(lambda: all(key in layout() for key in ("pending-card", "pending-check", "pending-logout", "pending-status", "pending-body")), "Approval screen missing")
    assert fields()["user"] == "@hugo:sion.test", fields()
    assert state()["held_name"] == "Hugo Bernard", state()
    assert state()["pending_fresh"], "A new account shows the returning-account title"
    assert "register-signin" not in layout() and "login-tab-register" not in layout(), "Approval screen still offers to switch tabs"
    time.sleep(.4)
    f.capture("pending")
    press("pending-check", lambda: state()["pending_checked"], "Manual check did not complete")
    assert state()["pending"], "Check let a pending account in"
    time.sleep(.3)
    f.capture("pending-checked")

    # Se déconnecter : retour à la connexion, l'inscription repart de zéro.
    press("pending-logout", lambda: not state()["pending"] and not status()["register"], "Sign-out did not leave the approval screen")
    f.wait(lambda: "login-form" in layout(), "Sign-in screen did not come back")
    assert fields()["user"] is None, fields()

    # 7. Seconde inscription, puis validation par un admin : l'espace s'ouvre.
    press("login-tab-register", lambda: status()["register"], "Sign-up tab did not open")
    f.wait(lambda: state()["step"] == "invitation", "Sign-up did not restart at step 1")
    sign_up_to_step_two(f, state, layout, type_into, press)
    press("register-next", lambda: state()["pending"], "Second sign-up did not reach approval")
    (f.profile / "preview-login-approved").write_text("1")
    press("pending-check", lambda: not state()["pending"], "Approval was not detected")
    f.wait(lambda: "workspace" in layout() and "register-form" not in layout(), "Workspace did not open after approval")
    time.sleep(.4)
    f.capture("approved")
    (destination / "report.json").write_text(json.dumps({
        "split_sign_in": True, "narrow": True, "regimes": ["token", "closed", "unreachable", "open"],
        "token_check": True, "validation": True, "approval": True, "sign_out": True,
    }, indent=2) + "\n")
    print("OK login: split sign-in, server change, narrow window, sign-up regimes, token check, account validation, approval, sign-out", flush=True)


def english(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    status, state, fields, layout, type_into, press, inside = helpers(f, window)
    f.wait(lambda: "login-aside" in layout() and "login-form" in layout(), "Split sign-in missing (EN)")
    press("login-server-change", lambda: state()["server_edit"], "Server field did not open (EN)")
    type_into("login-server-input", "sion.test")
    press("login-server-ok", lambda: not state()["server_edit"], "Server field did not close (EN)")
    f.wait(lambda: state()["probe"] == "token", "sion.test was not probed (EN)")
    time.sleep(.5)
    f.capture("en-signin")
    press("registration", lambda: status()["register"], "Sign-up did not open (EN)")
    aside = f.bounds("login-aside")
    f.wait(lambda: all(inside(f.bounds(f"register-aside-step-{i}"), aside) for i in (1, 2, 3)), "Steps overflow the aside (EN)")
    time.sleep(.3)
    f.capture("en-signup-invitation")
    sign_up_to_step_two(f, state, layout, type_into, press)
    time.sleep(.3)
    f.capture("en-signup-account")
    print("OK login EN: split sign-in and sign-up steps", flush=True)


if __name__ == "__main__":
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    binary = ROOT / "src-tauri/target/debug/sion-gpui"
    destination = ROOT / "sion-gpui/artifacts/login-b"
    destination.mkdir(parents=True, exist_ok=True)
    feedback.ui.run_scenario(binary, destination, "login", exercise=exercise)
    english_destination = destination / "en"
    english_destination.mkdir(parents=True, exist_ok=True)
    feedback.ui.run_scenario(binary, english_destination, "login-en", exercise=english)
