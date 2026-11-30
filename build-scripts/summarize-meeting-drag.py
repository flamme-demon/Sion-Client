#!/usr/bin/env python3
"""Tableau récapitulatif des glissers mesurés (lecture seule)."""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from importlib import import_module

corr = import_module("correlate-meeting-drag")

SECTIONS = ["chat", "channels", "meeting_card", "nav_bottom",
            "meeting_sync", "meeting_controller", "sync_chat_video"]


def pct(values, q):
    if not values:
        return 0.0
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, max(0, round(q * (len(ordered) - 1))))]


def analyse(directory, label):
    directory = Path(directory)
    drag = json.loads((directory / "drag-probe.json").read_text())
    frames, moves, presses = corr.parse_app(directory / "trace.render")
    draws, presents, events = corr.parse_gpui(directory / "trace")
    start, end = drag["started_us"], drag["ended_us"]
    for d in draws:
        inside = [f for f in frames if d["start"] <= f["render_end"] <= d["end"]]
        d["render"] = inside[-1]["total"] if inside else 0
        d["frame"] = inside[-1] if inside else None
    in_drag_draws = [d for d in draws if d["end"] >= start and d["start"] <= end]
    in_drag_pres = [p for p in presents if p["end"] >= start and p["start"] <= end]
    ends = [p["end"] for p in in_drag_pres]
    intervals = [ends[i+1] - ends[i] for i in range(len(ends)-1)]
    pressed = [e for e in events if e["pressed"] and start <= e["t"] <= end]
    # paint staleness: present end - newest pressed event the frame used
    stale = []
    for d in in_drag_draws:
        p = next((p for p in in_drag_pres if p["start"] >= d["end"] - 1000), None)
        ev = [e for e in pressed if e["t"] <= d["end"]]
        if p and ev:
            stale.append(p["end"] - ev[-1]["t"])
    sections = {}
    for s in SECTIONS:
        sections[s] = [f["sections"].get(s, 0) for f in frames
                       if start <= f["render_end"] <= end]
    totals = [d["render"] for d in in_drag_draws]
    durs = [d["dur"] for d in in_drag_draws]
    pres = [p["dur"] for p in in_drag_pres]
    layouts = [d["dur"] - d["render"] for d in in_drag_draws]
    unspanned = [f["total"] - f["sum"] for f in frames if start <= f["render_end"] <= end]
    return {
        "label": label,
        "frames": len(in_drag_draws),
        "msgs": drag.get("messages"),
        "streams": drag.get("selected"),
        "interval": (pct(intervals, .5)/1000, pct(intervals, .95)/1000,
                     max(intervals)/1000 if intervals else 0),
        "draw": (pct(durs, .5)/1000, pct(durs, .95)/1000, max(durs)/1000),
        "render": (pct(totals, .5)/1000, pct(totals, .95)/1000, max(totals)/1000),
        "layout": (pct(layouts, .5)/1000, pct(layouts, .95)/1000, max(layouts)/1000),
        "present": (pct(pres, .5)/1000, pct(pres, .95)/1000, max(pres)/1000),
        "sections": {s: (pct(v, .5)/1000, pct(v, .95)/1000, max(v)/1000 if v else 0)
                     for s, v in sections.items()},
        "unspanned_render": (pct(unspanned, .5)/1000, pct(unspanned, .95)/1000,
                             max(unspanned)/1000 if unspanned else 0),
        "moves": len(pressed),
        "moves_per_frame": len(pressed)/max(1, len(in_drag_draws)),
        "stale": (pct(stale, .5)/1000, pct(stale, .95)/1000, max(stale)/1000 if stale else 0),
        "shortfall": (drag["drag_delta"][0] - (drag["card_after"][0] - drag["card_before"][0]),
                      drag["drag_delta"][1] - (drag["card_after"][1] - drag["card_before"][1])),
        "fps": len(in_drag_draws) / ((end-start)/1e6),
        "cpu": drag.get("cpu_total"),
        "cpu_frac": drag.get("cpu_fraction"),
    }


def fmt(t):
    return f"{t[0]:7.2f} {t[1]:7.2f} {t[2]:7.2f}"


if __name__ == "__main__":
    rows = [analyse(path, label) for path, label in
            (pair.split("=", 1) for pair in sys.argv[1:])]
    for r in rows:
        print(f"\n### {r['label']}  ({r['msgs']} msgs, {r['streams']} streams, "
              f"{r['frames']} frames pendant le glisser, {r['fps']:.1f} fps, "
              f"cpu {r['cpu']}s={r['cpu_frac']:.2f} core)")
        print(f"  interval ms   p50={r['interval'][0]:7.1f} p95={r['interval'][1]:7.1f} "
              f"max={r['interval'][2]:7.1f}   (~{1000/r['interval'][0]:.1f} fps)")
        print(f"  D (draw)  ms  p50={r['draw'][0]:7.1f} p95={r['draw'][1]:7.1f} max={r['draw'][2]:7.1f}")
        print(f"    render()    p50={r['render'][0]:7.2f} p95={r['render'][1]:7.2f} "
              f"max={r['render'][2]:7.2f}  ({100*r['render'][0]/r['draw'][0]:.1f}% of D)")
        print(f"    layout+pnt  p50={r['layout'][0]:7.1f} p95={r['layout'][1]:7.1f} "
              f"max={r['layout'][2]:7.1f}  ({100*r['layout'][0]/r['draw'][0]:.1f}% of D)")
        print(f"  P (present)   p50={r['present'][0]:7.1f} p95={r['present'][1]:7.1f} "
              f"max={r['present'][2]:7.1f}")
        print(f"  moves {r['moves']} ({r['moves_per_frame']:.1f}/frame)  "
              f"card staleness p50={r['stale'][0]:.0f} p95={r['stale'][1]:.0f} ms  "
              f"drop at mouseup {r['shortfall'][0]:.0f},{r['shortfall'][1]:.0f} px")
        print("  sections ms (p50 / p95 / max, pendant le glisser):")
        for name in SECTIONS:
            t = r["sections"][name]
            print(f"    {name:20} {fmt(t)}")
        print(f"    {'UNSPANNED in render':20} {fmt(r['unspanned_render'])}")
