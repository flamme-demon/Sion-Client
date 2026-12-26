#!/usr/bin/env python3
"""Correlates the application trace (.render) and the gpui trace (D/P/E) of a drag."""
import json
import sys
from pathlib import Path

SECTIONS = ["nav_bottom", "channels", "chat", "meeting_card",
            "meeting_controller", "meeting_sync", "sync_chat_video"]


def pct(values, q):
    if not values:
        return 0.0
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, max(0, round(q * (len(ordered) - 1))))]


def parse_app(path):
    frames, moves, presses = [], [], []
    current = {"sections": {}, "card": None}
    for line in Path(path).read_text().splitlines():
        parts = line.split(" ", 2)
        if len(parts) < 3:
            continue
        us, label, detail = int(parts[0]), parts[1], parts[2]
        if label == "MOVE":
            v = [float(x) for x in detail.split()]
            moves.append({"t": us, "x": v[0], "y": v[1], "rect": v[2:4]})
            continue
        if label == "PRESS":
            presses.append({"t": us})
            continue
        if label == "TOTAL":
            current["total"] = int(detail)
            current["render_end"] = us
            frames.append(current)
            current = {"sections": {}, "card": None}
            continue
        if label == "CARD":
            current["card"] = [float(v) for v in detail.split()]
            continue
        current["sections"][label] = int(detail)
    for f in frames:
        f["render_start"] = f["render_end"] - f["total"]
        f["sum"] = sum(f["sections"].values())
    return frames, moves, presses


def parse_gpui(path):
    draws, presents, events = [], [], []
    for line in Path(path).read_text().splitlines():
        parts = line.split(" ", 2)
        if len(parts) < 3:
            continue
        us, kind, detail = int(parts[0]), parts[1], parts[2]
        if kind == "D":
            draws.append({"end": us, "dur": int(detail)})
        elif kind == "P":
            presents.append({"end": us, "dur": int(detail)})
        elif kind == "E":
            v = detail.split()
            events.append({"t": us, "x": float(v[0]), "y": float(v[1]),
                           "pressed": v[2] == "1"})
    for d in draws:
        d["start"] = d["end"] - d["dur"]
    for p in presents:
        p["start"] = p["end"] - p["dur"]
    return draws, presents, events


def main(app_path, gpui_path, drag_path, label):
    drag = json.loads(Path(drag_path).read_text())
    frames, moves, presses = parse_app(app_path)
    draws, presents, events = parse_gpui(gpui_path)
    start, end = drag["started_us"], drag["ended_us"]
    print(f"\n=== {label} ===")
    print(f"drag { (end-start)/1000:.0f} ms, {drag['steps']} xdotool steps, "
          f"chat={drag.get('messages')} msgs, card {drag['card_before']} -> {drag['card_after']}")
    print(f"draws={len(draws)} presents={len(presents)} app frames={len(frames)} "
          f"mouse moves seen by gpui={len(events)}")
    print(f"press->release card movement: dx={drag['card_after'][0]-drag['card_before'][0]:.0f} "
          f"dy={drag['card_after'][1]-drag['card_before'][1]:.0f} "
          f"(requested {drag['drag_delta']}), shortfall "
          f"{drag['drag_delta'][0]-(drag['card_after'][0]-drag['card_before'][0]):.0f},"
          f"{drag['drag_delta'][1]-(drag['card_after'][1]-drag['card_before'][1]):.0f} px")
    print(f"cpu during drag: {drag.get('cpu_total')} s "
          f"({drag.get('cpu_fraction')} of one core) {drag.get('cpu_seconds')}")

    # attach render TOTAL to the draw containing it
    for d in draws:
        inside = [f for f in frames
                  if d["start"] <= f["render_end"] <= d["end"]]
        d["render"] = inside[-1]["total"] if inside else None
        d["frame"] = inside[-1] if inside else None
    drag_draws = [d for d in draws if d["end"] >= start - 1_000_000
                  and d["start"] <= end + 1_000_000]
    drag_presents = [p for p in presents if p["end"] >= start - 1_000_000
                     and p["start"] <= end + 1_000_000]

    print("\n-- frame pipeline (t = ms depuis début du glisser; D/P en ms) --")
    print(f"{'t_D_end':>8} {'D':>7} {'render':>7} {'layout+paint':>12} "
          f"{'P':>7} {'t_P_end':>8} {'E<D':>4} {'E<D,press':>9} {'gap_ms':>7} {'card':>14}")
    previous_present = None
    for d in drag_draws:
        p = next((p for p in drag_presents if p["start"] >= d["end"] - 1000), None)
        ev = [e for e in events if d["start"] <= e["t"] <= d["end"]]
        gap = "" if previous_present is None else f"{(d['end']-previous_present)/1000:.0f}"
        card = d["frame"]["card"] if d["frame"] else None
        card_text = f"{card[0]:.0f},{card[1]:.0f}" if card else "-"
        render = d["render"] or 0
        print(f"{(d['end']-start)/1000:8.0f} {d['dur']/1000:7.1f} {render/1000:7.2f} "
              f"{(d['dur']-render)/1000:12.1f} "
              f"{(p['dur']/1000 if p else 0):7.1f} "
              f"{((p['end']-start)/1000 if p else 0):8.0f} "
              f"{len(ev):4} {sum(1 for e in ev if e['pressed']):9} {gap:>7} {card_text:>14}")
        if p:
            previous_present = p["end"]

    # aggregates
    durs = [d["dur"] for d in drag_draws]
    renders = [d["render"] or 0 for d in drag_draws]
    layouts = [d["dur"] - (d["render"] or 0) for d in drag_draws]
    pres = [p["dur"] for p in drag_presents]
    ends = [p["end"] for p in drag_presents]
    intervals = [ends[i+1] - ends[i] for i in range(len(ends)-1)]
    print(f"\n-- aggregates over frames overlapping the drag ({len(drag_draws)}) --")
    print(f"frame interval (present end -> next present end) ms: "
          f"p50={pct(intervals,.5)/1000:.0f} p95={pct(intervals,.95)/1000:.0f} "
          f"max={max(intervals)/1000 if intervals else 0:.0f}  "
          f"fps={len(intervals)/((end-start)/1e6):.1f}")
    print(f"render (element tree) ms:  p50={pct(renders,.5)/1000:.2f} "
          f"p95={pct(renders,.95)/1000:.2f} max={max(renders)/1000:.2f} "
          f"share={100*sum(renders)/sum(durs):.1f}%")
    print(f"layout+prepaint+paint ms:  p50={pct(layouts,.5)/1000:.1f} "
          f"p95={pct(layouts,.95)/1000:.1f} max={max(layouts)/1000:.1f} "
          f"share={100*sum(layouts)/sum(durs):.1f}%")
    print(f"present (D -> P) ms:       p50={pct(pres,.5)/1000:.1f} "
          f"p95={pct(pres,.95)/1000:.1f} max={max(pres)/1000:.1f} "
          f"share={100*sum(pres)/(sum(durs)+sum(pres)):.1f}% of D+P")
    busy = sum(durs) + sum(pres)
    print(f"D+P busy per frame: p50={pct([d+p for d,p in zip(durs,pres)],.5)/1000:.0f} ms ; "
          f"CPU used {drag.get('cpu_total')}s over {(end-start)/1e6:.2f}s "
          f"=> {(end-start)/1e6 - drag.get('cpu_total',0):.2f}s blocked/idle")

    print("\n-- cpu vs wall per window (sampled every 10 ms) --")
    timeline = drag.get("cpu_timeline") or []

    def cpu_over(lo, hi):
        samples = [s for s in timeline if lo <= s["t"] <= hi]
        if len(samples) < 2:
            return None
        return {
            "cpu": samples[-1]["cpu"] - samples[0]["cpu"],
            "main": (samples[-1]["main"] - samples[0]["main"])
            if samples[0]["main"] is not None else 0,
            "running": sum(1 for s in samples if s["state"] == "R"),
            "n": len(samples),
            "wall": (samples[-1]["t"] - samples[0]["t"]) / 1e6,
        }

    print(f"{'window':10} {'wall_ms':>8} {'cpu_ms':>7} {'main_ms':>8} "
          f"{'main_R%':>8} {'cpu%':>6}")
    for kind, items in (("draw", drag_draws), ("present", drag_presents)):
        stats = [cpu_over(i["start"], i["end"]) for i in items]
        stats = [s for s in stats if s]
        if not stats:
            continue
        wall = sum(s["wall"] for s in stats)
        cpu_ms = sum(s["cpu"] for s in stats) * 1000
        main_ms = sum(s["main"] for s in stats) * 1000
        running = sum(s["running"] for s in stats)
        n = sum(s["n"] for s in stats)
        print(f"{kind:10} {wall*1000:8.0f} {cpu_ms:7.0f} {main_ms:8.0f} "
              f"{100*running/n:8.0f} {100*cpu_ms/(wall*1000):6.0f}")

    print("\n-- per frame cpu --")
    print(f"{'t_D_end':>8} {'D_ms':>6} {'D_cpu':>6} {'D_main':>7} {'D_R%':>5} "
          f"{'P_ms':>6} {'P_cpu':>6} {'P_main':>7} {'P_R%':>5}")
    for d in drag_draws:
        p = next((p for p in drag_presents if p["start"] >= d["end"] - 1000), None)
        ds = cpu_over(d["start"], d["end"])
        ps = cpu_over(p["start"], p["end"]) if p else None

        def cell(entry, key, scale=1000):
            return f"{entry[key]*scale:6.0f}" if entry else f"{'-':>6}"

        def running(entry):
            return f"{100*entry['running']/entry['n']:5.0f}" if entry else f"{'-':>5}"

        print(f"{(d['end']-start)/1000:8.0f} {d['dur']/1000:6.0f} "
              f"{cell(ds,'cpu',1000)} {cell(ds,'main')} {running(ds)} "
              f"{(p['dur']/1000 if p else 0):6.0f} {cell(ps,'cpu',1000)} "
              f"{cell(ps,'main')} {running(ps)}")

    print("\n-- top sections inside render --")
    inside_frames = [f for f in frames if start - 1_000_000 <= f["render_end"] <= end + 1_000_000]
    grand = sum(f["total"] for f in inside_frames) or 1
    rows = []
    for s in {k for f in inside_frames for k in f["sections"]}:
        values = [f["sections"].get(s, 0) for f in inside_frames]
        rows.append((sum(values), s, pct(values,.5), pct(values,.95), max(values)))
    for total, s, p50, p95, mx in sorted(rows, reverse=True)[:8]:
        print(f"{s:20} p50={p50/1000:6.2f} p95={p95/1000:6.2f} max={mx/1000:6.2f} "
              f"sum={total/1000:7.2f} ({100*total/grand:.1f}% of render)")

    # lag: pointer moves (pressed) -> first presented frame painting that rect
    print("\n-- lag: pointer move (button held) -> presented frame --")
    pressed = [e for e in events if e["pressed"] and start - 200_000 <= e["t"] <= end + 200_000]
    print(f"moves with button held seen by gpui: {len(pressed)} "
          f"({len(pressed)/((end-start)/1e6):.1f}/s)")
    lag_events, never = [], 0
    for e in pressed:
        hit = next((f for f in frames
                    if f["card"] and f["render_end"] >= e["t"]
                    and abs(f["card"][0] - (drag["card_before"][0]
                            + (e["x"] - drag["drag_origin"][0]))) < 1.0), None)
        if hit:
            present = next((p for p in presents if p["end"] >= hit["render_end"]), None)
            if present:
                lag_events.append(present["end"] - e["t"])
                continue
        never += 1
    if lag_events:
        print(f"event -> first presented matching rect: p50={pct(lag_events,.5)/1000:.0f} ms "
              f"p95={pct(lag_events,.95)/1000:.0f} ms max={max(lag_events)/1000:.0f} ms")
    print(f"events never painted at their own position: {never}/{len(pressed)}")
    # staleness: for each presented frame, age of newest processed event
    stale = []
    for d in drag_draws:
        p = next((p for p in drag_presents if p["start"] >= d["end"] - 1000), None)
        ev = [e for e in pressed if e["t"] <= d["end"]]
        if p and ev:
            stale.append(p["end"] - ev[-1]["t"])
    if stale:
        print(f"painted card staleness (present end - newest event it used): "
              f"p50={pct(stale,.5)/1000:.0f} p95={pct(stale,.95)/1000:.0f} max={max(stale)/1000:.0f} ms")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], sys.argv[3],
         sys.argv[4] if len(sys.argv) > 4 else "")
