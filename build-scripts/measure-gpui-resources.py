#!/usr/bin/env python3
"""Mesure isolée RSS/PSS/FD/threads/enfants/CPU/DRM d'un scénario GPUI.

Pilote extrait de `docs/audit-ressources-gpui.md` §3.6, étendu pour conserver :
- l'empreinte du binaire et du module `libsion_video.so` réellement mappé ;
- les noms de threads (décodeurs `sion-video-native` / `sion-audio-*`) ;
- la distinction sortie propre Ctrl+Q / arrêt de secours du harnais ;
- un inventaire des fichiers d'import après sortie confirmée.

Aucun réseau, aucun compte, aucune caméra : uniquement les fixtures de preview.
Les métriques ne portent que sur le PID lancé par ce script et ses descendants ;
`vram_bytes`/`gtt_bytes` valent `null` quand le noyau ne les expose pas (jamais 0).
"""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
import os
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "build-scripts/fixtures/media"
CLOCK = os.sysconf("SC_CLK_TCK")
DECODER_HINTS = ("sion-video", "sion-audio", "ffmpeg")
# S2 charge la même image locale que `check-gpui-images.py` ; le serveur
# n'écoute que sur 127.0.0.1 et le cache produit reste borné à 32 MiB / 256.
IMAGE_FIXTURE = ROOT / "public/branding/demarrage-desktop.webp"
IMAGE_ENTRIES = 1600
IMAGE_CACHE_LIMIT = 32 * 1024 * 1024


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


feedback = load(ROOT / "build-scripts/check-gpui-feedback.py", "feedback")
ui = feedback.ui


def text(path):
    try:
        return Path(path).read_text()
    except (FileNotFoundError, PermissionError, ProcessLookupError, OSError):
        return ""


def kib(value):
    """Valeur /proc en KiB (les champs s'appellent `*_kib`)."""
    parts = value.split()
    if len(parts) != 2:
        return None
    try:
        number = int(parts[0])
    except ValueError:
        return None
    if parts[1] in ("kB", "KiB"):
        return number
    if parts[1] == "B":
        return number // 1024
    return None


def bytes_of(value):
    """Valeur /proc en octets (compteurs DRM, exprimés en kB par le noyau)."""
    size = kib(value)
    return size * 1024 if size is not None else None


def stat_fields(pid):
    return text(f"/proc/{pid}/stat").rsplit(") ", 1)[1].split()


def tree(root):
    processes = {}
    for path in Path("/proc").glob("[0-9]*/stat"):
        try:
            pid = int(path.parent.name)
            fields = stat_fields(pid)
            processes[pid] = (int(fields[1]), int(fields[11]) + int(fields[12]))
        except (FileNotFoundError, PermissionError, ProcessLookupError,
                IndexError, ValueError):
            pass
    result, changed = {root}, True
    while changed:
        changed = False
        for pid, (parent, _) in processes.items():
            if parent in result and pid not in result:
                result.add(pid)
                changed = True
    return result, processes


def thread_names(pid):
    names = {}
    for path in Path(f"/proc/{pid}/task").glob("*/comm"):
        try:
            name = path.read_text().strip()
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            continue
        names[name] = names.get(name, 0) + 1
    return names


def drm_clients(pid):
    clients = {}
    for path in Path(f"/proc/{pid}/fdinfo").glob("*"):
        fields = {}
        for line in text(path).splitlines():
            key, separator, value = line.partition(":")
            if separator:
                fields[key] = value.strip()
        if not fields.get("drm-driver") or not fields.get("drm-client-id"):
            continue
        memory = {}
        for name, value in fields.items():
            if name.startswith(("drm-memory-", "drm-resident-", "drm-shared-")):
                size = bytes_of(value)
                if size is not None:
                    memory[name] = size
        if memory:
            clients[(fields.get("drm-pdev", ""), fields["drm-client-id"])] = memory
    return clients


def hashed(path):
    path = Path(path)
    try:
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
        return {"path": str(path), "size": path.stat().st_size,
                "sha256": digest.hexdigest()}
    except (FileNotFoundError, PermissionError, OSError):
        return None


def mapped_video_module(pid):
    paths = set()
    for line in text(f"/proc/{pid}/maps").splitlines():
        if "libsion_video" not in line:
            continue
        candidate = line.split()[-1]
        if candidate.startswith("/"):
            paths.add(candidate.removesuffix(" (deleted)"))
    return [entry for entry in (hashed(path) for path in sorted(paths)) if entry]


class Sampler:
    def __init__(self, metrics, root, provenance):
        self.metrics = metrics
        self.root = root
        self.provenance = provenance
        self.entries = []
        self.previous = None
        self.module = None
        self.executable = None

    def sample(self, label, scenario, phase, cycle, extra=None):
        pids, processes = tree(self.root)
        totals = {"rss": 0, "pss": 0, "peak": 0, "swap": 0, "dirty": 0,
                  "fds": 0, "threads": 0, "ticks": 0}
        readable = {"rss": 0, "pss": 0, "peak": 0, "swap": 0, "dirty": 0}
        missing = []
        names = {}
        clients = {}
        children = []
        for pid in sorted(pids):
            status = text(f"/proc/{pid}/status")
            if not status:
                missing.append(pid)
                continue
            for line in status.splitlines():
                key, _, value = line.partition(":")
                if key == "VmRSS":
                    size = kib(value.strip())
                    if size is not None:
                        totals["rss"] += size
                        readable["rss"] += 1
                elif key == "VmHWM":
                    size = kib(value.strip())
                    if size is not None:
                        totals["peak"] += size
                        readable["peak"] += 1
                elif key == "Threads":
                    try:
                        totals["threads"] += int(value)
                    except ValueError:
                        pass
            rollup = text(f"/proc/{pid}/smaps_rollup")
            for line in rollup.splitlines():
                key, _, value = line.partition(":")
                target = {"Pss": "pss", "Swap": "swap",
                          "Private_Dirty": "dirty"}.get(key)
                if target:
                    try:
                        totals[target] += int(value.split()[0])
                        readable[target] += 1
                    except (ValueError, IndexError):
                        pass
            try:
                totals["fds"] += len(list(Path(f"/proc/{pid}/fd").iterdir()))
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                missing.append(pid)
            if pid in processes:
                totals["ticks"] += processes[pid][1]
            for name, count in thread_names(pid).items():
                names[name] = names.get(name, 0) + count
            clients.update(drm_clients(pid))
            if pid != self.root:
                children.append({"pid": pid, "cmd": text(f"/proc/{pid}/comm").strip()})
        now = time.monotonic()
        cpu_pct = None
        if self.previous:
            elapsed = now - self.previous[0]
            if elapsed > 0:
                cpu_pct = round((totals["ticks"] - self.previous[1])
                                / CLOCK / elapsed * 100, 1)
        vram_values = [memory["drm-memory-vram"] for memory in clients.values()
                       if "drm-memory-vram" in memory]
        gtt_values = [memory["drm-memory-gtt"] for memory in clients.values()
                      if "drm-memory-gtt" in memory]
        if not self.module:
            self.module = mapped_video_module(self.root)
        if self.executable is None:
            target = os.readlink(f"/proc/{self.root}/exe")
            self.executable = hashed(target)
        entry = {
            "t": now, "wall": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
            "label": label, "scenario": scenario, "phase": phase,
            "cycle": cycle, "pid": self.root,
            "rss_kib": totals["rss"] if readable["rss"] else None,
            "pss_kib": totals["pss"] if readable["pss"] else None,
            "peak_rss_kib": totals["peak"] if readable["peak"] else None,
            "swap_kib": totals["swap"] if readable["swap"] else None,
            "private_dirty_kib": totals["dirty"] if readable["dirty"] else None,
            "fds": totals["fds"], "threads": totals["threads"],
            "ticks": totals["ticks"], "cpu_pct": cpu_pct,
            "children": children, "child_count": len(children),
            "missing_pids": missing, "thread_names": names,
            "decoder_threads": {name: count for name, count in names.items()
                                if any(hint in name for hint in DECODER_HINTS)},
            "drm_clients": len(clients),
            "vram_bytes": sum(vram_values) if vram_values else None,
            "gtt_bytes": sum(gtt_values) if gtt_values else None,
            "video_module": self.module, "executable": self.executable,
        }
        if extra:
            entry.update(extra)
        with self.metrics.open("a") as stream:
            stream.write(json.dumps(entry) + "\n")
        self.previous = (now, totals["ticks"])
        self.entries.append(entry)
        print(json.dumps({
            "label": label, "cycle": cycle, "rss_mib": round((entry["rss_kib"] or 0) / 1024, 1),
            "pss_mib": round((entry["pss_kib"] or 0) / 1024, 1),
            "fds": entry["fds"], "threads": entry["threads"],
            "decoders": entry["decoder_threads"],
            "vram": entry["vram_bytes"], "children": entry["child_count"],
        }), flush=True)
        return entry

    def summary(self):
        phases = {}
        for entry in self.entries:
            bucket = phases.setdefault(entry["phase"], [])
            bucket.append(entry)
        result = {}
        for phase, entries in phases.items():
            def values(key):
                return [e[key] for e in entries if e[key] is not None]
            rss, pss, fds, threads = values("rss_kib"), values("pss_kib"), values("fds"), values("threads")
            result[phase] = {
                "samples": len(entries),
                "rss_mib_median": round(statistics.median(rss) / 1024, 1) if rss else None,
                "rss_mib_min": round(min(rss) / 1024, 1) if rss else None,
                "rss_mib_max": round(max(rss) / 1024, 1) if rss else None,
                "pss_mib_median": round(statistics.median(pss) / 1024, 1) if pss else None,
                "pss_mib_min": round(min(pss) / 1024, 1) if pss else None,
                "pss_mib_max": round(max(pss) / 1024, 1) if pss else None,
                "fds_min": min(fds) if fds else None,
                "fds_max": max(fds) if fds else None,
                "threads_min": min(threads) if threads else None,
                "threads_max": max(threads) if threads else None,
                "vram_bytes": sorted({e["vram_bytes"] for e in entries}),
                "decoder_residual_samples": sum(
                    1 for e in entries if e["decoder_threads"]),
            }
        return {"root_pid": self.root, "samples": len(self.entries),
                "phases": result, "provenance": self.provenance}


def inline_state(f):
    return f.status().get("inline")


def wait_inline_playing(f):
    def playing():
        value = inline_state(f)
        return (value and value.get("request") is None and value.get("frame")
                and value.get("native") is True
                and value.get("player_id") == value.get("frame_player"))
    f.wait(playing, "lecture non demarree / pas de vraie frame native")


def run_inline(f, out, provenance, warmup, lot_cycles, lots, rest):
    metrics = out / "metrics.jsonl"
    metrics.unlink(missing_ok=True)
    sampler = Sampler(metrics, f.process.pid, provenance)
    f.wait(lambda: "video-inline-file" in f.load("preview-layout.json"), "video absente")
    f.wait(lambda: "file-inline-48" in f.load("preview-layout.json"), "piece jointe absente")
    sampler.sample("inline/base", "inline", "base", None)
    total = warmup + lot_cycles * lots
    for cycle in range(total):
        phase = "warmup" if cycle < warmup else f"lot{(cycle - warmup) // lot_cycles + 1}"
        lot = None if cycle < warmup else (cycle - warmup) // lot_cycles + 1
        f.click("video-inline-file")
        wait_inline_playing(f)
        first = inline_state(f)
        position = first.get("position") or 0
        time.sleep(0.5)
        second = inline_state(f)
        advanced = (second.get("position") or 0) - position
        assert second and advanced > 80, ("position ne progresse pas", first, second)
        sampler.sample("inline/playing", "inline", phase, cycle,
                       {"lot": lot, "position_ms": second.get("position"),
                        "player_id": second.get("player_id"), "advanced_ms": advanced})
        time.sleep(max(0.0, 1.3))
        f.click("inline-close-row")
        f.wait(lambda: inline_state(f) is None, "fermeture non appliquee")
        time.sleep(1.0)
        sampler.sample("inline/closed+1s", "inline", phase, cycle, {"lot": lot})
        time.sleep(1.0)
        sampler.sample("inline/closed+2s", "inline", phase, cycle, {"lot": lot})
    for _ in range(max(1, rest // 10)):
        time.sleep(10)
        sampler.sample("inline/rest", "inline", "rest", None)
    summary = sampler.summary()
    (out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    return summary


def run_share(f, out, provenance, warmup, lot_cycles, lots, rest):
    metrics = out / "metrics.jsonl"
    metrics.unlink(missing_ok=True)
    sampler = Sampler(metrics, f.process.pid, provenance)
    counter = [0]

    def command(action, **fields):
        counter[0] += 1
        sequence = counter[0]
        path = f.profile / "preview-share-command.json"
        temp = path.with_suffix(".tmp")
        temp.write_text(json.dumps({"action": action, "id": sequence, **fields}))
        temp.replace(path)
        f.wait(lambda: f.load("preview-share-report.json")["id"] == sequence, action)
        return f.load("preview-share-report.json")

    f.wait(lambda: f.status().get("frame", 0) > 0, "partage non demarre")
    assert command("status")["streams"] >= 1, "aucun flux injecte"
    sampler.sample("share/base", "share", "base", None)

    def opened(kind, windows):
        report = command("status")
        return report["windows"] == windows and report[kind] is not None

    def pip_closed():
        report = command("status")
        return report["pip_open"] is False and report["pip"] is None

    def removed():
        report = command("status")
        return report["streams"] == 0 and report["windows"] == 1

    def streamed():
        return command("status")["streams"] >= 1

    total = warmup + lot_cycles * lots
    for cycle in range(total):
        phase = "warmup" if cycle < warmup else f"lot{(cycle - warmup) // lot_cycles + 1}"
        lot = None if cycle < warmup else (cycle - warmup) // lot_cycles + 1
        if cycle:
            f.wait(streamed, "flux non rearme apres join")
        command("frame", count=32)
        time.sleep(0.35)
        sampler.sample("share/frames", "share", phase, cycle, {"lot": lot})
        command("detach")
        f.wait(lambda: opened("popout", 2), "popout non ouvert")
        opened_popout = command("status")
        command("frame", count=16)
        time.sleep(0.2)
        report = command("status")
        assert report["popout"]["keys"] <= opened_popout["popout"]["keys"] + 2, report
        sampler.sample("share/popout", "share", phase, cycle, {"lot": lot})
        command("pip")
        f.wait(lambda: opened("pip", 3), "PiP non ouvert")
        opened_pip = command("status")
        command("frame", count=16)
        time.sleep(0.2)
        report = command("status")
        assert report["pip"]["keys"] <= opened_pip["pip"]["keys"] + 2, report
        sampler.sample("share/pip", "share", phase, cycle, {"lot": lot})
        command("pip-back")
        f.wait(pip_closed, "retour PiP non applique")
        sampler.sample("share/pip-back", "share", phase, cycle, {"lot": lot})
        command("remove")
        f.wait(removed, "flux non retire")
        sampler.sample("share/removed", "share", phase, cycle, {"lot": lot})
        command("leave")
        f.wait(lambda: command("status")["windows"] == 1, "appel non quitte")
        sampler.sample("share/left", "share", phase, cycle, {"lot": lot})
        command("join")
        command("frame", count=8)
        f.wait(streamed, "flux non rearme")
    for _ in range(max(1, rest // 10)):
        time.sleep(10)
        sampler.sample("share/rest", "share", "rest", None)
    # État laissé par le dernier cycle : le pilote réarme un flux avant le
    # repos. On copie le rapport existant sans commande supplémentaire, pour
    # distinguer ce repos armé du checkpoint propre `share/removed`.
    try:
        (out / "final-share-report.json").write_text(
            json.dumps(f.load("preview-share-report.json"), indent=2) + "\n")
    except (FileNotFoundError, KeyError, json.JSONDecodeError):
        pass
    summary = sampler.summary()
    (out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    return summary


def visible_board_cards(geometry, panel):
    """Cartes de bibliothèque dont le rectangle touche le panneau memeboard.

    `preview-layout.json` conserve les clés des cartes déjà peintes puis
    sorties du viewport ; compter les clés brutes gonflerait le nombre de
    cartes visibles. Le filtre garde la preuve de défilement honnête.
    """
    cards = {}
    if not panel:
        return cards
    px, py, pw, ph = panel
    for key, rect in geometry.items():
        if not key.startswith("board-card-$load-"):
            continue
        try:
            index = int(key.rsplit("-", 1)[1])
            x, y, w, h = rect
        except (TypeError, ValueError):
            continue
        if y + h <= py + 4 or y >= py + ph - 4:
            continue
        if x + w <= px or x >= px + pw:
            continue
        cards[index] = rect
    return cards


def capture_window(f, path):
    subprocess.run(["import", "-window", str(f.window), str(path)],
                   check=True, timeout=10)


def pixel_changed_ratio(before, after):
    """Fraction de pixels gris dont l'écart dépasse 8/255 (captures redimensionnées)."""
    from PIL import Image, ImageChops
    size = (480, 300)
    with Image.open(before) as left, Image.open(after) as right:
        left = left.convert("L").resize(size)
        right = right.convert("L").resize(size)
        difference = ImageChops.difference(left, right)
        histogram = difference.histogram()
    return round(sum(histogram[8:]) / (size[0] * size[1]), 4)


def run_images(f, out, provenance, warmup, lot_cycles, lots, rest, requests):
    """S2 court : charge réelle, défilement, évictions et rechargements du cache.

    `requests` est la liste des GET réellement reçus par le serveur local ;
    `preview-images.json` donne l'état interne du cache (`loaded`, `bytes`).
    """
    metrics = out / "metrics.jsonl"
    metrics.unlink(missing_ok=True)
    sampler = Sampler(metrics, f.process.pid, provenance)
    deadline = time.monotonic() + 30
    stable_since = time.monotonic()
    last = -1
    cache = {}

    def read_cache():
        try:
            return f.load("preview-images.json")
        except (FileNotFoundError, KeyError, json.JSONDecodeError):
            return {}

    while time.monotonic() < deadline:
        if len(requests) != last:
            last = len(requests)
            stable_since = time.monotonic()
        cache = read_cache()
        if (last >= 5 and cache.get("loaded") == last
                and time.monotonic() - stable_since >= 2):
            break
        assert f.process.poll() is None, "processus arrete pendant le chargement initial"
        time.sleep(0.2)
    initial_requests = len(requests)
    assert 5 <= initial_requests <= 40, (
        "requetes initiales inattendues", initial_requests, cache)
    assert len(set(requests)) == initial_requests, (
        "la meme image a ete demandee deux fois au chargement", requests)
    geometry = f.load("preview-layout.json")
    assert "memeboard" in geometry, "panneau memeboard absent"
    panel = geometry["memeboard"]
    cards = visible_board_cards(geometry, panel)
    assert 4 <= len(cards) <= 20, ("cartes visibles inattendues", sorted(cards))
    sampler.sample("images/base", "images", "base", None, {
        "requests": initial_requests, "unique_requests": initial_requests,
        "cache_loaded": cache.get("loaded"), "cache_bytes": cache.get("bytes"),
        "painted_cards": len(cards), "min_card": min(cards),
        "max_card": max(cards),
    })

    def snapshot():
        now_geometry = f.load("preview-layout.json")
        now_panel = now_geometry.get("memeboard") or panel
        now_cards = visible_board_cards(now_geometry, now_panel)
        now_cache = read_cache()
        return {
            "requests": len(requests), "unique_requests": len(set(requests)),
            "loaded": now_cache.get("loaded"), "bytes": now_cache.get("bytes"),
            # `preview-layout.json` conserve les rectangles des cartes déjà
            # peintes : ce nombre est cumulatif, pas le nombre visible.
            "painted_cards": len(now_cards),
            "min_card": min(now_cards) if now_cards else None,
            "max_card": max(now_cards) if now_cards else None,
        }

    def wait_for_scroll(previous, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            current = snapshot()
            if (current["requests"] > previous["requests"]
                    and (current["max_card"] or 0) > (previous["max_card"] or 0)):
                return current
            assert f.process.poll() is None, "processus arrete pendant le defilement"
            time.sleep(0.1)
        raise AssertionError(("defilement sans nouvelles cartes", previous, snapshot()))

    total = warmup + lot_cycles * lots
    previous = snapshot()
    diffs = []
    for cycle in range(total):
        phase = "warmup" if cycle < warmup else f"lot{(cycle - warmup) // lot_cycles + 1}"
        lot = None if cycle < warmup else (cycle - warmup) // lot_cycles + 1
        before_png = out / f"images-cycle-{cycle:02d}-avant.png"
        after_png = out / f"images-cycle-{cycle:02d}-apres.png"
        capture_window(f, before_png)
        f.xdo("mousemove", "--window", f.window,
              round(panel[0] + panel[2] / 2), round(panel[1] + panel[3] / 2))
        # 128 crans : assez pour charger plusieurs rangées et atteindre le
        # plafond du cache (32 MiB / 256 entrées) sur 10 cycles.
        f.xdo("click", "--repeat", 128, "--delay", 15, 5)
        wait_for_scroll(previous)
        time.sleep(2.0)
        after = snapshot()
        capture_window(f, after_png)
        changed = pixel_changed_ratio(before_png, after_png)
        diffs.append(changed)
        assert (after["max_card"] or 0) > (previous["max_card"] or 0), (
            "defilement insuffisant", previous, after)
        assert after["requests"] > previous["requests"], ("aucune image chargee", after)
        assert (after["bytes"] or 0) <= IMAGE_CACHE_LIMIT, ("cache hors limite", after)
        # La fixture renvoie la même image pour toutes les cartes : après
        # quelques écrans, deux captures peuvent être identiques alors que la
        # liste a bien avancé. La preuve de défilement est l'index de carte
        # maximale + les GET ; le diff pixel est gardé et vérifié au moins une
        # fois sur la passe.
        sampler.sample("images/scrolled", "images", phase, cycle, {
            "lot": lot, **after, "pixel_changed": changed,
        })
        previous = after

    assert diffs and max(diffs) >= 0.02, (
        "aucun changement visuel pendant la passe", diffs)
    # Retour en haut : 6 × 100 crans, puis on laisse le rendu et les
    # rechargements se stabiliser. La passe mesurée a utilisé ce retour.
    top_png = out / "images-retour-haut.png"
    for _ in range(6):
        f.xdo("click", "--repeat", 100, "--delay", 10, 4)
        time.sleep(0.2)
    time.sleep(2.0)
    top = snapshot()
    capture_window(f, top_png)
    assert (top["bytes"] or 0) <= IMAGE_CACHE_LIMIT, ("cache hors limite", top)
    assert (top["loaded"] or 0) <= 256, ("trop d'entrees en cache", top)
    sampler.sample("images/top", "images", "top", None, top)
    evicted = top["requests"] > (top["loaded"] or 0)
    repeated = top["requests"] - top["unique_requests"]
    if evicted:
        assert repeated > 0, ("eviction sans rechargement au retour", top)
    for _ in range(max(1, rest // 10)):
        time.sleep(10)
        sampler.sample("images/rest", "images", "rest", None)

    summary = sampler.summary()
    (out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    lots_summary = {}
    for lot_name in ("lot1", "lot2", "lot3"):
        entries = [entry for entry in sampler.entries if entry["phase"] == lot_name]
        if not entries:
            continue
        def median(key):
            values = [entry[key] for entry in entries if entry.get(key) is not None]
            return round(statistics.median(values), 2) if values else None
        lots_summary[lot_name] = {
            "samples": len(entries),
            "requests_median": median("requests"),
            "loaded_median": median("loaded"),
            "cache_bytes_median": median("bytes"),
            "max_card_median": median("max_card"),
            "pixel_changed_median": median("pixel_changed"),
        }
    images_summary = {
        "scenario": "images", "cycles": total, "entries": len(sampler.entries),
        "initial_requests": initial_requests,
        "final_requests": top["requests"], "unique_requests": top["unique_requests"],
        "repeated_requests": repeated,
        "cache_loaded_final": top["loaded"], "cache_bytes_final": top["bytes"],
        "cache_limit_bytes": IMAGE_CACHE_LIMIT,
        "eviction_observed": evicted,
        "pixel_changed_min": min(diffs) if diffs else None,
        "pixel_changed_median": round(statistics.median(diffs), 4) if diffs else None,
        "lots": lots_summary,
        "note": "requests = GET HTTP reels ; loaded/bytes = preview-images.json",
    }
    (out / "images-summary.json").write_text(
        json.dumps(images_summary, indent=2) + "\n")
    return summary


def profile_from_log(log):
    for line in text(log).splitlines():
        if line.startswith("sion-preview-profile: "):
            return Path(line.split(": ", 1)[1])
    return None


def inventory(folder):
    entries = []
    if folder.is_dir():
        for path in sorted(folder.rglob("*")):
            if path.is_file():
                try:
                    size = path.stat().st_size
                except OSError:
                    continue
                entries.append({"path": str(path), "size": size})
    return {"files": entries, "count": len(entries),
            "bytes": sum(entry["size"] for entry in entries)}


def run_close_import(binary, out, mode, quit_path="keyboard"):
    destination = out / f"close-import-{mode}"
    destination.mkdir(parents=True, exist_ok=True)
    meme = mode.endswith("meme")
    scenario = "parity-import-meme" if meme else "parity-import-sound"
    prepare = mode.startswith("leave-open-prepared")
    staged = {}
    prepared = {}
    sentinel = {}
    original_file = {}
    holder = {}

    def exercise(window, process, log, _):
        holder["process"] = process
        f = feedback.Fixture(window, process, log, destination)
        folder = f.profile / "cache/imports"
        folder.mkdir(parents=True, exist_ok=True)
        # Un fichier d'une autre instance ne doit jamais être balayé : il porte
        # un nom que l'import courant ne possède pas et reste après la sortie.
        marker = folder / "sentinelle-autre-job.bin"
        marker_bytes = b"sentinelle d'une autre instance\n"
        marker.write_bytes(marker_bytes)
        sentinel.update({"path": str(marker), "before": hashed(marker),
                         "exists_after": None})
        # L'original choisi par l'utilisateur vit hors de cache/imports et ne
        # doit être ni déplacé ni supprimé par le nettoyage.
        drafts = f.profile / "drafts"
        drafts.mkdir(parents=True, exist_ok=True)
        original = drafts / f"original-sentinelle.{'mp4' if meme else 'wav'}"
        original.write_bytes(b"original utilisateur, jamais touche\n")
        original_file.update({"path": str(original), "before": hashed(original),
                              "exists_after": None})

        add = "add-memeboard" if meme else "add-soundboard"
        f.wait(lambda: add in f.load("preview-layout.json"), "bouton Ajouter absent")
        f.click(add)
        f.wait(lambda: "board-import-dialog" in f.load("preview-layout.json"),
               "carte import absente")
        f.click("import-mode-file", "board-import-dialog")
        f.wait(lambda: bool(f.load("preview-import-draft.json").get("source_staged")),
               "source non stagee")
        draft = f.load("preview-import-draft.json")
        path = Path(draft["source_staged"])
        staged.update({
            "path": str(path), "size": path.stat().st_size if path.is_file() else None,
            "exists_after_stage": path.is_file(),
            "source_name": draft.get("source_name"),
            "source_mime": draft.get("source_mime"),
            "duration": draft.get("duration"),
        })
        if prepare:
            f.click("prepare-import", "board-import-dialog")
            f.wait(lambda: bool(f.load("preview-import-draft.json").get("prepared_key")),
                   "clip non prepare")
            ready = f.load("preview-import-draft.json")
            clip = Path(ready["prepared_key"])
            thumbnails = sorted(str(item) for item in folder.glob("*_apercu.*"))
            prepared.update({
                "path": str(clip),
                "exists_after_prepare": clip.is_file(),
                "size": clip.stat().st_size if clip.is_file() else None,
                "thumbnails": thumbnails,
            })
        if mode == "close-modal":
            f.key("Escape")
            f.wait(lambda: "board-import-dialog" not in f.load("preview-layout.json"),
                   "la modale ne se ferme pas")
            time.sleep(0.5)
            staged["exists_after_close"] = path.is_file()
            if prepared:
                prepared["exists_after_close"] = Path(prepared["path"]).is_file()
        else:
            staged["exists_after_close"] = None  # modale laissée ouverte
            if prepared:
                prepared["exists_after_close"] = None
        (destination / "staged.json").write_text(json.dumps(staged, indent=2) + "\n")
        if prepared:
            (destination / "prepared.json").write_text(
                json.dumps(prepared, indent=2) + "\n")

    started = time.monotonic()
    error = None
    # WM_DELETE_WINDOW est le chemin « gestionnaire de fenêtre » ; le rendu
    # reste headless (capture Xvfb), la sortie seule change.
    if quit_path == "window-manager":
        os.environ["SION_GPUI_QUIT"] = "window"
    try:
        ui.run_scenario(binary, destination, scenario, exercise=exercise)
    except BaseException as exception:  # le harnais a tué le processus : on le dit
        error = repr(exception)
    finally:
        os.environ.pop("SION_GPUI_QUIT", None)
    duration = round(time.monotonic() - started, 2)
    process = holder.get("process")
    returncode = process.poll() if process else None
    log = destination / f"{scenario}.log"
    profile = profile_from_log(log)
    imports = inventory(profile / "cache/imports") if profile else None
    drafts = inventory(profile / "drafts") if profile else None
    profile_bytes = None
    if profile and profile.is_dir():
        profile_bytes = sum(path.stat().st_size for path in profile.rglob("*")
                            if path.is_file())
    if sentinel:
        marker = Path(sentinel["path"])
        sentinel["exists_after"] = marker.is_file()
        sentinel["after"] = hashed(marker)
        sentinel["content_after"] = text(marker)
    if original_file:
        original = Path(original_file["path"])
        original_file["exists_after"] = original.is_file()
        original_file["after"] = hashed(original)
    if prepared:
        prepared["exists_after_quit"] = Path(prepared["path"]).is_file()
        prepared["thumbnails_after_quit"] = [
            item for item in prepared.get("thumbnails", []) if Path(item).is_file()
        ]
    result = {
        "mode": mode, "scenario": scenario, "quit_path": quit_path,
        "skipped": False, "completed": error is None and returncode == 0,
        "error": error, "returncode": returncode, "duration_s": duration,
        "exit_path": (quit_path if error is None and returncode == 0 else
                      "signal" if returncode is not None and returncode < 0 else
                      "unknown"),
        "profile": str(profile) if profile else None,
        "staged": staged, "prepared": prepared or None,
        "sentinel": sentinel or None, "original": original_file or None,
        "cache_imports": imports, "drafts": drafts,
        "profile_bytes": profile_bytes,
        "panic_lines": text(log).count("[panic]"),
        "log_tail": text(log).splitlines()[-12:],
    }
    (destination / "close-import.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({"mode": mode, "completed": result["completed"],
                      "returncode": returncode, "cache_imports": imports,
                      "sentinel_exists": (sentinel or {}).get("exists_after"),
                      "prepared_exists": (prepared or {}).get("exists_after_quit"),
                      "staged_exists_after_close": staged.get("exists_after_close")}),
          flush=True)
    return result


def provenance(binary, out):
    status = subprocess.check_output(["git", "-C", str(ROOT), "status", "--porcelain"],
                                     text=True).splitlines()
    video = ROOT / "src-tauri/target/debug/sion-gpui-libs/libsion_video.so"
    data = {
        "started": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "display": os.environ.get("DISPLAY"),
        "software_renderer": os.environ.get("VK_DRIVER_FILES"),
        "binary": hashed(binary),
        "video_module_on_disk": hashed(video),
        "head": subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", "HEAD"],
                                        text=True).strip(),
        "branch": subprocess.check_output(["git", "-C", str(ROOT), "branch",
                                           "--show-current"], text=True).strip(),
        "status_count": len(status),
        "status_sha256": hashlib.sha256("\n".join(status).encode()).hexdigest(),
        "kernel": os.uname().release,
        "python": sys.version.split()[0],
    }
    (out / "provenance.json").write_text(json.dumps(data, indent=2) + "\n")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path,
                        default=ROOT / "src-tauri/target/debug/sion-gpui")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--scenarios", default="close-import")
    parser.add_argument("--quit-path", choices=("keyboard", "window-manager"),
                        default="keyboard",
                        help="Sortie des scénarios close-import : Ctrl+Q ou WM_DELETE_WINDOW")
    parser.add_argument("--warmup", type=int, default=3)
    parser.add_argument("--lots", type=int, default=3)
    parser.add_argument("--cycles-per-lot", type=int, default=3)
    parser.add_argument("--rest", type=int, default=60)
    args = parser.parse_args()
    assert os.environ.get("SION_GPUI_HEADLESS") == "1", "Utiliser run-gpui-headless.py"
    args.out.mkdir(parents=True, exist_ok=True)
    data = provenance(args.binary, args.out)
    print(json.dumps({"provenance": data}, indent=2), flush=True)
    results = {}
    captured = {}
    os.environ["SION_GPUI_PREVIEW_VIDEO"] = str(FIXTURES / "inline-320x180-40s.mkv")
    for scenario in [item.strip() for item in args.scenarios.split(",") if item.strip()]:
        if scenario == "inline":
            out = args.out / "inline"
            out.mkdir(exist_ok=True)

            def inline_exercise(w, p, l, d):
                captured["inline"] = run_inline(
                    feedback.Fixture(w, p, l, d), d, data, args.warmup,
                    args.cycles_per_lot, args.lots, args.rest)

            ui.run_scenario(args.binary, out, "parity-inline-video",
                            exercise=inline_exercise)
            results["inline"] = captured.get("inline")
        elif scenario == "share":
            out = args.out / "share"
            out.mkdir(exist_ok=True)

            def share_exercise(w, p, l, d):
                captured["share"] = run_share(
                    feedback.Fixture(w, p, l, d), d, data, args.warmup,
                    args.cycles_per_lot, args.lots, args.rest)

            ui.run_scenario(args.binary, out, "parity-share-stream",
                            exercise=share_exercise)
            results["share"] = captured.get("share")
        elif scenario == "images":
            out = args.out / "images"
            out.mkdir(exist_ok=True)
            image_requests = []
            image_data = IMAGE_FIXTURE.read_bytes()

            class Images(BaseHTTPRequestHandler):
                def do_GET(self):
                    image_requests.append(self.path)
                    self.send_response(200)
                    self.send_header("Content-Type", "image/webp")
                    self.send_header("Content-Length", str(len(image_data)))
                    self.end_headers()
                    self.wfile.write(image_data)

                def log_message(self, format, *arguments):
                    pass

            server = ThreadingHTTPServer(("127.0.0.1", 0), Images)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            os.environ["SION_GPUI_TEST_IMAGE_ORIGIN"] = (
                f"http://127.0.0.1:{server.server_port}")
            # Boucle locale : refusée hors d'un aperçu de fixture.
            os.environ["SION_GPUI_PREVIEW_LINK_FIXTURE"] = "1"
            os.environ["SION_GPUI_TEST_BOARD_ENTRIES"] = str(IMAGE_ENTRIES)
            try:
                def images_exercise(w, p, l, d):
                    captured["images"] = run_images(
                        feedback.Fixture(w, p, l, d), d, data, args.warmup,
                        args.cycles_per_lot, args.lots, args.rest, image_requests)

                ui.run_scenario(args.binary, out, "parity-image-load",
                                exercise=images_exercise)
                results["images"] = captured.get("images")
            finally:
                os.environ.pop("SION_GPUI_TEST_IMAGE_ORIGIN", None)
                os.environ.pop("SION_GPUI_TEST_BOARD_ENTRIES", None)
                os.environ.pop("SION_GPUI_PREVIEW_LINK_FIXTURE", None)
                server.shutdown()
                server.server_close()
        elif scenario == "close-import":
            results["close-modal"] = run_close_import(
                args.binary, args.out, "close-modal", args.quit_path)
            results["leave-open"] = run_close_import(
                args.binary, args.out, "leave-open", args.quit_path)
            results["leave-open-prepared"] = run_close_import(
                args.binary, args.out, "leave-open-prepared", args.quit_path)
            results["leave-open-prepared-meme"] = run_close_import(
                args.binary, args.out, "leave-open-prepared-meme", args.quit_path)
        else:
            raise SystemExit(f"scenario inconnu: {scenario}")
    (args.out / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps({"done": sorted(results)}), flush=True)


if __name__ == "__main__":
    main()
