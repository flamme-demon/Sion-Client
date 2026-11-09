#!/usr/bin/env python3
"""Check streaming backpressure while no graphics frame can be submitted.

Private Xvfb/Lavapipe only. The development fixture feeds real atlas updates
in one UI callback, reproducing an occluded/minimized Wayland window without
using the host GPU, account, microphone or desktop focus.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import time
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("feedback", ROOT / "build-scripts/check-gpui-feedback.py")
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", action="store_true", help="Demonstrate the old accumulation with at most 64 frames")
    parser.add_argument("--frames", type=int, default=2000)
    parser.add_argument("--batches", type=int, default=3)
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Use run-gpui-headless.py"
    count = min(args.frames, 64) if args.baseline else args.frames
    assert 1 <= count <= 10000 and 1 <= args.batches <= 10
    os.environ["SION_GPUI_ATLAS_STALL_FRAMES"] = str(count)
    destination = ROOT / "sion-gpui/artifacts/gpu-crash-nov9" / ("baseline" if args.baseline else "fixed")
    destination.mkdir(parents=True, exist_ok=True)
    reports = []

    def exercise(window, process, log, _):
        f = feedback.Fixture(window, process, log, destination)
        # The background must already own a painted tile, not just a CPU frame.
        f.wait(lambda: f.status()["background_frames"] > 0, "The background did not load")
        time.sleep(1)
        for index in range(1 if args.baseline else args.batches):
            report_path = f.profile / "preview-atlas-stall.json"
            report_path.unlink(missing_ok=True)
            (f.profile / "preview-atlas-trigger").write_text("run")
            f.wait(lambda: report_path.exists(), "The atlas probe did not run")
            report = f.load(report_path.name)
            assert report["reused"] == count, report
            frame_bytes = report["frame_bytes"]
            assert frame_bytes == 1280 * 720 * 4  # static background decoder's current output
            if args.baseline:
                assert report["queued"]["pending_uploads"] >= count
                assert report["queued"]["pending_bytes"] >= frame_bytes * count
            else:
                assert report["queued"]["pending_uploads"] == 1, report
                assert report["queued"]["pending_bytes"] == frame_bytes, report
                assert report["queued"]["live_keys"] == report["before"]["live_keys"]
                assert report["queued"]["live_textures"] == report["before"]["live_textures"]
                assert report["after_drop"]["pending_uploads"] == 0, report
            capture = f.capture(f"batch-{index}")  # the renderer must resume normally
            red, _, blue = Image.open(capture).convert("RGB").getpixel((1320, 650))
            assert red > blue + 50, "The final queued image was not painted"
            reports.append(report)
            (destination / "report.json").write_text(json.dumps(reports, indent=2) + "\n")
            print(f"batch {index}: {count} frames, {report['queued']['pending_uploads']} pending, {report['queued']['pending_bytes']/1024/1024:.2f} MiB", flush=True)

    if not args.baseline:
        os.environ["SION_GPUI_ATLAS_STALL_DROP"] = "1"
    feedback.ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, "parity-atlas-stall", exercise=exercise)


if __name__ == "__main__":
    main()
