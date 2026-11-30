#!/usr/bin/env python3
"""Sonde de glisser de la carte réunion (diagnostic seulement).

Ouvre la carte interne de la fixture `parity-camera-meeting`, fait un vrai
glisser X de l'en-tête `meeting-drag` (60 pas sur ~1 s) et écrit les
horodatages du geste à côté de la trace `SION_GPUI_FRAME_TRACE`.

Lancer sous run-gpui-headless.py :
  SION_PREVIEW_CHAT_MESSAGES=400 python3 build-scripts/probe-gpui-meeting-drag.py \
      --messages 400 --destination sion-gpui/artifacts/drag-probe/chat400
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)

LOCAL = "camera:local-preview"
STEPS = 60
DURATION = 1.0
DX, DY = -150.0, -120.0


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)
    f.xdo("windowactivate", "--sync", window)
    f.xdo("windowsize", "--sync", window, 760, 620)
    time.sleep(.6)

    def report():
        return f.load("preview-meeting-report.json")

    def layout():
        return f.load("preview-layout.json")

    def bounds(name):
        for _ in range(40):
            try:
                return f.bounds(name)
            except (KeyError, FileNotFoundError, json.JSONDecodeError):
                time.sleep(.05)
        raise AssertionError(f"Rectangle illisible : {name}")

    def frames():
        try:
            return int((f.profile / "preview-frame-count").read_text())
        except (FileNotFoundError, ValueError):
            return -1

    f.wait(lambda: f"camera-meeting-{LOCAL}" in layout(), "Tuile caméra absente")
    before = frames()
    f.wait(lambda: f"camera-meeting-{LOCAL}" in layout(), "Tuile caméra absente")
    card_tile = f.bounds(f"camera-meeting-{LOCAL}")
    f.point(card_tile[0] + card_tile[2] / 2, card_tile[1] + card_tile[3] / 2)
    f.xdo("click", 1)
    f.wait(lambda: report()["mode"] == "internal", "La carte interne ne s'ouvre pas")
    f.wait(lambda: "meeting-card" in layout(), "Carte absente")
    time.sleep(.6)
    card = bounds("meeting-card")
    settled = frames()

    only = os.environ.get("SION_PROBE_ONLY", "")
    if only:
        def tap(name):
            box = f.bounds(name)
            f.point(box[0] + box[2] / 2, box[1] + box[3] / 2)
            f.xdo("click", 1)
            time.sleep(.4)

        f.wait(lambda: "meeting-choose" in layout(), "Sélecteur absent")
        tap("meeting-choose")
        f.wait(lambda: "meeting-picker" in layout(), "Le sélecteur ne s'ouvre pas")
        target = f"meeting-only-{only}"
        f.wait(lambda: target in layout(), f"Bouton « Seul » absent : {target}")
        tap(target)
        f.wait(lambda: len(report()["selected"]) == 1, "« Seul » ne garde pas un flux")
        time.sleep(.8)
        tap("meeting-choose")
        time.sleep(.8)
        card = bounds("meeting-card")
        settled = frames()

    # En-tête : 30 px depuis le bord gauche, 20 px depuis le haut (même point
    # que check-gpui-meeting.py), hors des boutons de droite.
    ox, oy = card[0] + 30, card[1] + 20

    # Un mouvement avant le bouton pour que la fenêtre connaisse le pointeur.
    f.point(ox - 4, oy - 4)
    time.sleep(.08)
    f.point(ox, oy)
    time.sleep(.12)

    step_sleep = DURATION / STEPS
    chain = ["mousemove", "--window", window, round(ox), round(oy),
             "sleep", ".05", "mousedown", "1", "sleep", ".02"]
    for index in range(1, STEPS + 1):
        fraction = index / STEPS
        chain += ["mousemove", "--window", window,
                  round(ox + DX * fraction), round(oy + DY * fraction),
                  "sleep", f"{step_sleep:.4f}"]
    chain += ["mouseup", "1"]

    def cpu_snapshot(pid):
        threads = {}
        for task in Path(f"/proc/{pid}/task").iterdir():
            try:
                fields = (task / "stat").read_text().rsplit(")", 1)[1].split()
                comm = (task / "comm").read_text().strip()
                threads[task.name] = {
                    "comm": comm,
                    "cpu": (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK"),
                    "state": fields[0],
                }
            except (FileNotFoundError, ProcessLookupError, IndexError, ValueError):
                continue
        return threads

    started = time.time()
    frame_at_start = frames()
    before_cpu = cpu_snapshot(process.pid)
    main_tid = min(before_cpu, key=int)
    sampling = {"samples": 0, "running": 0}
    timeline = []
    perf = None
    if os.environ.get("SION_PROBE_PERF") == "1":
        perf_path = destination / "perf.data"
        perf = subprocess.Popen(
            ["perf", "record", "-F", "700", "-g", "-o", str(perf_path),
             "-p", str(process.pid)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(.4)
    child = subprocess.Popen(["xdotool", *map(str, chain)],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    while child.poll() is None:
        states = cpu_snapshot(process.pid)
        sampling["samples"] += 1
        sampling["running"] += sum(1 for t in states.values() if t["state"] == "R")
        main = states.get(main_tid)
        try:
            wchan = (Path(f"/proc/{process.pid}/task/{main_tid}/wchan")
                     .read_text().strip()) if main else ""
        except OSError:
            wchan = ""
        timeline.append({
            "wchan": wchan,
            "t": int(time.time() * 1e6),
            "cpu": round(sum(v["cpu"] for v in states.values()), 4),
            "main": round(main["cpu"], 4) if main else None,
            "state": main["state"] if main else "?",
        })
        time.sleep(.01)
    child.wait()
    ended = time.time()
    if perf is not None:
        perf.send_signal(2)
        try:
            perf.wait(timeout=10)
        except subprocess.TimeoutExpired:
            perf.kill()
        perf_out = subprocess.run(
            ["perf", "report", "--stdio", "-i", str(destination / "perf.data"),
             "--sort", "comm,dso,symbol", "--no-children", "--percent-limit", "0.3"],
            capture_output=True, text=True, timeout=120)
        (destination / "perf-report.txt").write_text(perf_out.stdout + perf_out.stderr)
    after_cpu = cpu_snapshot(process.pid)
    cpu = {}
    for tid, entry in after_cpu.items():
        previous = before_cpu.get(tid, {"cpu": 0.0})
        delta = entry["cpu"] - previous["cpu"]
        if delta > 0.001:
            cpu[entry["comm"] + "#" + tid] = round(delta, 3)
    time.sleep(1.0)

    final = bounds("meeting-card")
    moved = (final[0], final[1], card[2], card[3])
    desired = (round(card[0] + DX), round(card[1] + DY))
    result = {
        "card_before": list(card),
        "card_after": list(final),
        "drag_origin": [ox, oy],
        "drag_delta": [DX, DY],
        "desired": list(desired),
        "started_us": int(started * 1e6),
        "ended_us": int(ended * 1e6),
        "steps": STEPS,
        "step_sleep_s": step_sleep,
        "frames_before_open": before,
        "frames_after_settle": settled,
        "frames_at_drag_start": frame_at_start,
        "frames_after_drag": frames(),
        "messages": os.environ.get("SION_PREVIEW_CHAT_MESSAGES", "0"),
        "meeting_mode": report()["mode"],
        "selected": len(report()["selected"]),
        "cpu_seconds": cpu,
        "cpu_total": round(sum(cpu.values()), 3),
        "cpu_fraction": round(sum(cpu.values()) / (ended - started), 3),
        "sampling": sampling,
        "cpu_timeline": timeline,
    }
    (destination / "drag-probe.json").write_text(
        json.dumps(result, indent=2) + "\n")
    print("PROBE " + json.dumps({k: v for k, v in result.items()
                                 if k != "cpu_timeline"}), flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--destination", required=True)
    parser.add_argument("--scenario", default="parity-camera-meeting")
    parser.add_argument("--trace", required=True)
    parser.add_argument("--messages", default="0")
    parser.add_argument("--only", default="")
    args = parser.parse_args()
    destination = Path(args.destination)
    destination.mkdir(parents=True, exist_ok=True)
    os.environ["SION_PREVIEW_CHAT_MESSAGES"] = str(args.messages)
    if args.only:
        os.environ["SION_PROBE_ONLY"] = args.only
    os.environ["SION_GPUI_FRAME_TRACE"] = args.trace
    trace = Path(args.trace + ".render")
    if trace.exists():
        trace.unlink()
    feedback.ui.run_scenario(
        ROOT / "src-tauri/target/debug/sion-gpui", destination,
        args.scenario, exercise=exercise)


if __name__ == "__main__":
    if os.environ.get("SION_GPUI_HEADLESS") != "1":
        raise SystemExit("Utiliser run-gpui-headless.py")
    main()
