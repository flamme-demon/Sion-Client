#!/usr/bin/env python3
"""Check Sion administration on private Xvfb/Lavapipe, using fictitious data.

No account, server mutation, real device or desktop interaction.
"""
import importlib.util
import json
import os
from pathlib import Path
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    large = "large" in log.stem
    def state():
        return f.status()["admin_state"]
    def command(action, **fields):
        (f.profile / "preview-admin-command.json").write_text(json.dumps({"action":action, **fields}))
    def type_into(name, text):
        f.click(name)
        f.key("ctrl+a")
        f.xdo("type", "--window", window, "--clearmodifiers", text)
        time.sleep(.15)
    def stable():
        time.sleep(.3)
        return f.load("preview-layout.json")

    f.click("header-admin")
    f.wait(lambda: state()["open"] and state()["accounts"] == (1512 if large else 8), "Admin data did not load")
    panel=f.bounds("admin-panel")
    assert panel[2] == 280. and not state()["dialog"], panel
    for key in ("admin-actions", "admin-pending", "admin-users-card", "admin-rooms-card", "admin-server-card"):
        bounds=f.bounds(key)
        assert panel[0] <= bounds[0] and bounds[0]+bounds[2] <= panel[0]+panel[2]+1,(key,bounds,panel)
    f.capture("panel")

    if not large:
        f.click("admin-create")
        f.wait(lambda:state()["form"] is not None,"Create dialog missing")
        assert state()["form"]["flags"] == {"voice":False,"public":True,"encrypted":False}
        assert state()["form"]["room"] == "", "Server creation inherited the active Space"
        type_into("admin-field-name","Validation admin")
        f.click("admin-choice-voice-true")
        f.click("admin-choice-encrypted-true")
        f.capture("create")
        f.click("admin-form-submit")
        f.wait(lambda:(f.profile/"preview-admin-action.json").exists(),"Create action missing")
        action=f.load("preview-admin-action.json")
        assert action["action"]=="create-room" and action["room"]=="",action
        assert action["fields"]["name"]=="Validation admin" and action["fields"]["voice"] and action["fields"]["encrypted"],action
        f.wait(lambda:state()["form"] is None and state()["open"],"Creating a room discarded the sidebar")

    started=time.monotonic()
    f.click("admin-permissions")
    f.wait(lambda:state()["dialog"]=="permissions" and "admin-account-1" in f.load("preview-layout.json"),"Permissions missing")
    elapsed=time.monotonic()-started
    bounds=stable()
    visible=[k for k in bounds if k.startswith("admin-account-")]
    assert 1<=len(visible)<35,("Account list is not virtualized",len(visible))
    f.capture("permissions")
    if not large:
        f.click("admin-promote-2")
        f.wait(lambda:state()["form"] is not None,"Permission confirmation missing")
        assert f.status()["fields"]["target"]=="@membre0002:sion.test"
        f.click("admin-form-submit")
        f.wait(lambda:state()["form"]["done"],"Permission result missing")
        assert f.load("preview-admin-action.json")["action"]=="promote"
        f.click("admin-form-cancel")
        f.wait(lambda:state()["form"] is None and state()["dialog"]=="permissions","Closing confirmation lost the permissions dialog")
    type_into("admin-search","membre1511" if large else "membre0003")
    target="admin-account-1511" if large else "admin-account-3"
    f.wait(lambda:target in f.load("preview-layout.json"),"Account search failed")
    f.capture("search")
    f.key("Escape")
    f.wait(lambda:state()["dialog"] is None and state()["open"],"Closing permissions discarded sidebar")

    f.click("admin-rooms")
    f.wait(lambda:state()["dialog"]=="rooms" and "admin-filter-dm" in f.load("preview-layout.json"),"Room manager missing")
    f.capture("rooms")
    f.click("admin-filter-dm")
    f.wait(lambda:state()["filter"]=="dm","DM filter failed")
    time.sleep(.3)
    assert not any(k.startswith("admin-delete-") for k in stable()),"Delete exposed for direct messages"
    f.capture("direct-messages")
    f.click("admin-filter-channels")
    f.wait(lambda:state()["filter"]=="channels","Channel filter failed")
    f.click("admin-delete-0")
    f.wait(lambda:state()["confirm"] is not None,"Room confirmation missing")
    f.capture("room-confirm")
    f.click("admin-room-cancel")
    f.wait(lambda:state()["confirm"] is None,"Room cancellation failed")
    f.click("admin-delete-0")
    f.click("admin-room-confirm")
    f.wait(lambda:state()["confirm"] is None and not state()["deleting"],"Room removal did not finish")
    assert f.load("preview-admin-action.json")["action"]=="delete-room"
    f.xdo("windowsize","--sync",window,950,650)
    f.wait(lambda:f.bounds("workspace")[2:]==[950.,650.],"Small window not ready")
    dialog=f.bounds("admin-dialog")
    assert 0<=dialog[0] and dialog[0]+dialog[2]<=950 and 0<=dialog[1] and dialog[1]+dialog[3]<=650,dialog
    f.capture("small")
    f.key("Escape")
    f.wait(lambda:state()["dialog"] is None,"Rooms dialog did not close")
    f.xdo("windowsize","--sync",window,1440,900)
    f.wait(lambda:f.bounds("workspace")[2:]==[1440.,900.],"Window not restored")

    command("hold")
    f.wait(lambda:len(state()["requests"])==3,"Held queries missing")
    old=list(state()["requests"])
    command("scope")
    f.wait(lambda:state()["scope"]=="!preview-secondary:sion.test","Admin scope did not change")
    retired=next(i for i in old if i not in state()["requests"])
    command("late-error",request=retired)
    time.sleep(.3)
    assert state()["global_error"] is None,"An old Space request surfaced a global error"
    command("fail-accounts")
    f.wait(lambda:"accounts" in state()["errors"],"Account error missing")
    f.capture("accounts-error")
    command("release")
    f.wait(lambda:not state()["requests"],"Held requests did not finish")
    f.click("admin-refresh")
    f.wait(lambda:not state()["errors"] and state()["accounts"]>0,"Refresh did not recover")
    f.capture("recovered")
    command("revoke")
    f.wait(lambda:not state()["open"] and not f.status()["server_admin"],"Revocation left admin controls active")
    (destination/"report.json").write_text(json.dumps({"accounts":1512 if large else 8,"visible_account_rows":len(visible),"permissions_open_observed_s":elapsed,"search":True,"room_confirmation":True,"stale_scope_result_ignored":True,"revocation":True},indent=2)+"\n")
    print(f"OK administration: {1512 if large else 8} accounts, {len(visible)} rendered rows, dialogs, search, scope and revocation",flush=True)


if __name__=="__main__":
    assert os.environ.get("SION_GPUI_HEADLESS")=="1","Use run-gpui-headless.py"
    for case in ("authorized","large"):
        destination=ROOT/"sion-gpui/artifacts/admin-nov9"/case
        destination.mkdir(parents=True,exist_ok=True)
        feedback.ui.run_scenario(ROOT/"src-tauri/target/debug/sion-gpui",destination,f"parity-admin-{case}",exercise=exercise)
