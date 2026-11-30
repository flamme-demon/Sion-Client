#!/usr/bin/env python3
"""Measure native playback in real GPUI on a private software display.

PSS and CPU include Sion's complete child process tree. This is a controlled
development benchmark, not a claim about the user's GPU or gaming workload.
"""
import importlib.util
import argparse
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def snapshot(root):
    processes = {}
    for path in Path("/proc").glob("[0-9]*/stat"):
        try:
            fields = path.read_text().rsplit(") ", 1)[1].split()
            processes[int(path.parent.name)] = (int(fields[1]), int(fields[11]) + int(fields[12]))
        except (FileNotFoundError, PermissionError, ProcessLookupError, IndexError):
            pass
    tree = {root}
    while True:
        expanded = tree | {pid for pid, (parent, _) in processes.items() if parent in tree}
        if tree == expanded:
            break
        tree = expanded
    pss = 0
    commands = []
    for pid in tree:
        try:
            lines = Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
            pss += next(int(line.split()[1]) for line in lines if line.startswith("Pss:"))
            commands.append(Path(f"/proc/{pid}/comm").read_text().strip())
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            pass
    return {"time": time.monotonic(), "ticks": {pid: processes[pid][1] for pid in tree if pid in processes}, "pss_kib": pss, "processes": commands}


def main():
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture", type=Path,
                        help="reel 1080p 30 im/s (défaut : artifacts/video-native/benchmark-1080p.mkv)")
    args = parser.parse_args()
    destination = ROOT / "sion-gpui/artifacts/video-native"
    destination.mkdir(parents=True, exist_ok=True)
    # Aucun programme ffmpeg : le reel de mesure est un artefact produit une
    # fois (ou fourni par --fixture), comme les fixtures des contrôles.
    video = args.fixture or destination / "benchmark-1080p.mkv"
    if not video.is_file():
        raise SystemExit(f"Reel de mesure absent : {video} (fournir --fixture)")
    os.environ["SION_GPUI_PREVIEW_VIDEO"] = str(video)
    report = {}

    def measure(name):
        def exercise(window, process, log, _):
            fixture = feedback.Fixture(window, process, log, destination)
            fixture.wait(lambda: fixture.status()["background_ticks"] >= 12, "Video did not start")
            assert fixture.status()["native_video"] is True
            time.sleep(2)
            start = snapshot(process.pid)
            before = fixture.status()
            samples = []
            for _ in range(16):
                time.sleep(.5)
                samples.append(snapshot(process.pid))
            after = fixture.status()
            end = samples[-1]
            elapsed = end["time"] - start["time"]
            ticks = sum(value - start["ticks"].get(pid, value) for pid, value in end["ticks"].items())
            report[name] = {"duration_s": elapsed, "cpu_percent_one_core": ticks / os.sysconf("SC_CLK_TCK") / elapsed * 100, "mean_tree_pss_mib": sum(s["pss_kib"] for s in samples) / len(samples) / 1024, "last_tree_pss_mib": end["pss_kib"] / 1024, "first_tree_pss_mib": start["pss_kib"] / 1024, "processes": end["processes"], "presented_frames": after["background_ticks"]-before["background_ticks"], "texture_updates": after["texture_reuses"]-before["texture_reuses"]}
            fixture.capture(f"benchmark-{name}")
            print(json.dumps({name: report[name]}), flush=True)
            (destination / "performance.partial.json").write_text(json.dumps(report, indent=2)+"\n")
            # Lavapipe renders the full application in software, on one worker.
            # Record the actual cadence instead of assuming hardware frame rates.
            assert report[name]["presented_frames"] >= 30, "Video presentation stalled"
            assert report[name]["texture_updates"] >= report[name]["presented_frames"] - 2, "GPU texture allocation not reused"
        return exercise

    feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-video-performance", exercise=measure("native"))
    (destination / "performance.json").write_text(json.dumps({"scope":"development, software Vulkan, native decoder, 1080p30 source -> 1024x576 at 12 fps, no audio", **report}, indent=2)+"\n")


if __name__ == "__main__":
    main()
