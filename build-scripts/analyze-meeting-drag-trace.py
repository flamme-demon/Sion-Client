#!/usr/bin/env python3
"""Analyse la trace de frame d'un glisser de carte (lecture seule)."""
import json
import statistics as st
import sys
from pathlib import Path

SECTIONS = ["nav_bottom", "channels", "chat", "meeting_card",
            "meeting_controller", "meeting_sync", "sync_chat_video"]


def parse(path):
    frames, moves, presses = [], [], []
    current = {"sections": {}, "card": None}
    for line in Path(path).read_text().splitlines():
        parts = line.split(" ", 2)
        if len(parts) < 3:
            continue
        us, label, detail = int(parts[0]), parts[1], parts[2]
        if label == "MOVE":
            values = [float(v) for v in detail.split()]
            moves.append({"t": us, "x": values[0], "y": values[1],
                          "rect": values[2:4]})
            continue
        if label == "PRESS":
            presses.append({"t": us, "detail": detail})
            continue
        if label == "TOTAL":
            current["total"] = int(detail)
            current["end"] = us
            frames.append(current)
            current = {"sections": {}, "card": None}
            continue
        if label == "CARD":
            current["card"] = [float(v) for v in detail.split()]
            continue
        current["sections"][label] = int(detail)
    # Frame start = end - total (render body only); paint follows.
    for frame in frames:
        frame["start"] = frame["end"] - frame["total"]
        frame["sum"] = sum(frame["sections"].values())
        frame["unspanned"] = frame["total"] - frame["sum"]
    return frames, moves, presses


def pct(values, q):
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, round(q * (len(ordered) - 1))))
    return ordered[index]


def report(path, drag, label):
    frames, moves, presses = parse(path)
    start, end = drag["started_us"], drag["ended_us"]
    print(f"\n=== {label} : {path} ===")
    print(f"frames total={len(frames)} moves={len(moves)} "
          f"drag={ (end-start)/1000:.0f} ms messages={drag.get('messages')}")
    inside = [f for f in frames if f["end"] >= start and f["start"] <= end]
    print(f"frames overlapping drag: {len(inside)}  "
          f"({len(inside)/((end-start)/1e6):.1f} fps)")
    print("\n-- per frame (t=ms depuis début du glisser) --")
    header = (f"{'t_end':>8} {'total':>7} {'sum':>7} {'unsp':>6} {'gap':>6} "
              f"{'move':>4} " + " ".join(f"{s[:9]:>9}" for s in SECTIONS))
    print(header)
    for frame in inside:
        t = (frame["end"] - start) / 1000
        gap = ""
        index = frames.index(frame)
        prev_end = frames[index-1]["end"] if index else 0
        moves_in = sum(1 for m in moves if prev_end < m["t"] <= frame["end"])
        print(f"{t:8.0f} {frame['total']/1000:7.2f} {frame['sum']/1000:7.2f} "
              f"{frame['unspanned']/1000:6.2f} {gap:>6} {moves_in:4} "
              + " ".join(f"{frame['sections'].get(s,0)/1000:9.2f}" for s in SECTIONS))
    # intervals
    gaps = [inside[i+1]["end"] - inside[i]["end"] for i in range(len(inside)-1)]
    totals = [f["total"] for f in inside]
    print(f"\ninterval ms: p50={pct(gaps, .5)/1000:.1f} p95={pct(gaps, .95)/1000:.1f} "
          f"max={max(gaps)/1000 if gaps else 0:.1f}")
    print(f"render TOTAL ms: p50={pct(totals, .5)/1000:.2f} "
          f"p95={pct(totals, .95)/1000:.2f} max={max(totals)/1000:.2f}")
    sums = [f["sum"] for f in inside]
    print(f"sum spans ms: p50={pct(sums,.5)/1000:.2f} p95={pct(sums,.95)/1000:.2f}")
    print(f"unspanned  ms: p50={pct([f['unspanned'] for f in inside],.5)/1000:.2f} "
          f"p95={pct([f['unspanned'] for f in inside],.95)/1000:.2f}")
    # per-section aggregates
    print("\n-- sections (frames overlapping drag) --")
    print(f"{'section':22} {'p50':>7} {'p95':>7} {'max':>7} {'sum':>9} {'%total':>7}")
    grand = sum(totals)
    for section in sorted({s for f in inside for s in f["sections"]},
                          key=lambda s: -sum(f["sections"].get(s, 0) for f in inside)):
        values = [f["sections"].get(section, 0) for f in inside]
        print(f"{section:22} {pct(values,.5)/1000:7.2f} {pct(values,.95)/1000:7.2f} "
              f"{max(values)/1000:7.2f} {sum(values)/1000:9.2f} "
              f"{100*sum(values)/grand if grand else 0:7.1f}")
    print(f"{'UNSPANNED':22} {pct([f['unspanned'] for f in inside],.5)/1000:7.2f} "
          f"{pct([f['unspanned'] for f in inside],.95)/1000:7.2f} "
          f"{max(f['unspanned'] for f in inside)/1000:7.2f} "
          f"{sum(f['unspanned'] for f in inside)/1000:9.2f} "
          f"{100*sum(f['unspanned'] for f in inside)/grand if grand else 0:7.1f}")

    # moves per frame: assign each move to the first frame ending after it
    print("\n-- moves --")
    assigned, painted = 0, 0
    lags, stale = [], []
    for frame in frames:
        if frame["end"] < start - 2_000_000 or frame["end"] > end + 2_000_000:
            continue
        window_moves = [m for m in moves
                        if m["t"] <= frame["end"]]
        # moves since the previous frame end
        idx = frames.index(frame)
        prev_end = frames[idx-1]["end"] if idx else 0
        between = [m for m in window_moves if m["t"] > prev_end]
        if between:
            assigned += 1
        if frame["card"] and between:
            last = between[-1]
            painted += 1
            lags.append(frame["end"] - last["t"])
            stale.append(frame["end"] - last["t"])
    moves_drag = [m for m in moves if start <= m["t"] <= end]
    print(f"moves inside drag: {len(moves_drag)} "
          f"({len(moves_drag)/((end-start)/1e6):.1f}/s)")
    per_frame = []
    for frame in frames:
        idx = frames.index(frame)
        prev_end = frames[idx-1]["end"] if idx else 0
        per_frame.append(sum(1 for m in moves_drag if prev_end < m["t"] <= frame["end"]))
    during = [c for c in per_frame if c]
    print(f"moves per frame: max={max(per_frame) if per_frame else 0} "
          f"mean(non-zero)={sum(during)/len(during) if during else 0:.2f}")
    if lags:
        print(f"painted-frame staleness ms: p50={pct(lags,.5)/1000:.1f} "
              f"p95={pct(lags,.95)/1000:.1f} max={max(lags)/1000:.1f}")
    # explicit lag: first frame whose CARD rect matches each move rect
    unresolved = 0
    lags_match = []
    for move in moves_drag:
        hit = next((f for f in frames
                    if f["end"] >= move["t"] and f["card"]
                    and abs(f["card"][0] - move["rect"][0]) < .6
                    and abs(f["card"][1] - move["rect"][1]) < .6), None)
        if hit:
            lags_match.append(hit["end"] - move["t"])
        else:
            unresolved += 1
    print(f"moves coalesced (rect never painted): {unresolved}/{len(moves_drag)}")
    if lags_match:
        print(f"move->matching frame ms: p50={pct(lags_match,.5)/1000:.1f} "
              f"p95={pct(lags_match,.95)/1000:.1f} max={max(lags_match)/1000:.1f}")
    # card rect mismatch vs pointer: painted card offset from origin+delta
    print("\n-- frame list (all) --")
    for frame in frames:
        t = (frame["end"] - start) / 1000
        card = frame["card"]
        print(f"{t:8.1f} total={frame['total']/1000:6.2f} "
              f"card={('%.1f,%.1f' % (card[0], card[1])) if card else '-':>14} "
              f"moves={sum(1 for m in moves if m['t'] <= frame['end'] and m['t'] > (frames[frames.index(frame)-1]['end'] if frames.index(frame) else 0))}")
    if presses:
        print("\nPRESS:", presses)


if __name__ == "__main__":
    drag = json.loads(Path(sys.argv[1]).read_text())
    report(sys.argv[2], drag, sys.argv[3] if len(sys.argv) > 3 else "")
