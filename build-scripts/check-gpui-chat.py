#!/usr/bin/env python3
"""Exercise real Markdown blocks and voice membership in isolated GPUI views."""
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("gpui_ui", ROOT / "build-scripts/check-gpui-ui.py")
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)


def exercise(window, process, log, destination):
    profile = Path(next(line.removeprefix("sion-preview-profile: ") for line in log.read_text().splitlines() if line.startswith("sion-preview-profile: ")))
    assert profile.name.startswith("sion-gpui-preview-")

    def geometry():
        return json.loads((profile / "preview-layout.json").read_text())

    def xdo(*arguments):
        subprocess.run(["xdotool", *map(str, arguments)], check=True, capture_output=True, timeout=5)

    if log.stem == "parity-voice-roster":
        bounds = geometry()
        assert "voice-roster-!preview-3:sion.test" in bounds, "Participants absents avant de rejoindre le vocal"
        xdo("windowactivate", "--sync", window)
        row = bounds["voice-roster-!preview-3:sion.test"]
        # Toggle the channel twice; the known membership must still be shown.
        for _ in range(2):
            xdo("mousemove", "--window", window, round(row[0] + 5), round(row[1] - 18))
            xdo("click", 1)
            time.sleep(0.4)
        assert "voice-roster-!preview-3:sion.test" in geometry()
        print("OK participants Matrix visibles sans rejoindre le vocal", flush=True)
        return

    checks = []

    def verify(label, expected_size=None):
        # Bounds are recorded during prepaint. Resizing on software Vulkan
        # can expose an intermediate snapshot with the row map just cleared.
        # Wait for a complete, stable snapshot instead of a fixed sleep.
        deadline = time.monotonic() + 8
        previous = None
        while time.monotonic() < deadline:
            bounds = geometry()
            ready = (
                (expected_size is None or bounds.get("workspace", [])[2:] == list(expected_size))
                and any(key.startswith("message-overflow-") for key in bounds)
                and any(key.startswith("markdown-message-content-overflow-") for key in bounds)
            )
            if ready and bounds == previous:
                break
            previous = bounds
            time.sleep(0.15)
        else:
            raise AssertionError(f"{label}: géométrie complète et stable absente")
        rows = {key: rect for key, rect in bounds.items() if key.startswith("message-overflow-")}
        blocks = 0
        for key, rect in bounds.items():
            match = re.match(r"^markdown-message-content-(overflow-\d+)(?:-|$)", key)
            if not match:
                continue
            owner = rows.get("message-" + match[1])
            if owner is None:
                continue
            assert rect[1] >= owner[1] - 1, f"{label}: {key} dépasse le haut de son message"
            assert rect[1] + rect[3] <= owner[1] + owner[3] + 1, f"{label}: {key} déborde sur le message suivant"
            blocks += 1
        assert rows and blocks, f"{label}: géométrie des messages absente"
        ordered = sorted(rows.values(), key=lambda r: r[1])
        for previous, current in zip(ordered, ordered[1:]):
            assert previous[1] + previous[3] <= current[1] + 1, f"{label}: messages superposés"
        checks.append({"case": label, "messages": len(rows), "blocks": blocks})
        subprocess.run(["import", "-window", window, str(destination / f"chat-{label}.png")], check=True, timeout=10)

    xdo("windowactivate", "--sync", window)
    assert subprocess.check_output(["xdotool", "getwindowfocus"], text=True).strip() == window
    verify("wide")
    for width, height in [(900, 650), (1100, 740), (1440, 900)]:
        xdo("windowsize", "--sync", window, width, height)
        verify(f"{width}x{height}", (float(width), float(height)))
        bounds = geometry()["chat"]
        xdo("mousemove", "--window", window, round(bounds[0] + bounds[2] / 2), round(bounds[1] + 180))
        for index in range(3):
            xdo("click", "--repeat", 3, "--delay", 60, 4)
            verify(f"{width}-scroll-{index}")
    (destination / "chat-checks.json").write_text(json.dumps(checks, indent=2) + "\n")
    print("OK chat : blocs contenus, messages séparés, défilement et trois tailles", flush=True)


if __name__ == "__main__":
    destination = ROOT / "sion-gpui/artifacts/regressions"
    destination.mkdir(parents=True, exist_ok=True)
    for scenario in ["parity-chat-overflow", "parity-voice-roster"]:
        ui.run_scenario(ROOT / "src-tauri/target/debug/sion-gpui", destination, scenario, exercise=exercise)
