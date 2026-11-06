#!/usr/bin/env python3
"""Compare geometry in equivalent, isolated React/GPUI captures.

This checks placement, not pixel/color/interaction parity. GPUI canvas bounds
are clipped to the border's inner edge; React reports border boxes.
"""
import argparse
import html
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def border_box(key, rect):
    x, y, width, height = rect
    if key in {"chat", "espaces"}:
        return [x - 1, y - 1, width + 2, height + 2]
    if key in {"profile", "composer"}:
        return [x, y - 1, width, height + 1]
    if key == "header":
        return [x, y, width, height + 1]
    return rect


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scenarios", nargs="*", default=["shell", "rail", "hidden", "nav-left", "nav-top", "nav-right", "sidebar-right"])
    args = parser.parse_args()
    destination = ROOT / "sion-gpui/artifacts/matched"
    reports = {}
    failed = False
    for scenario in args.scenarios:
        reference = json.loads((ROOT / f"sion-gpui/artifacts/reference/{scenario}.json").read_text())
        native = json.loads((destination / f"parity-{scenario}.layout.json").read_text())
        differences = {}
        for key, expected in reference.items():
            if expected is None:
                continue
            if key.startswith("bubble-"):
                # A virtualized message completely outside the viewport need
                # not exist. Font line metrics round per native list item.
                if expected[1] + expected[3] <= reference["header"][1] + reference["header"][3]:
                    continue
                tolerance = 4
            else:
                tolerance = 2
            actual = native.get(key)
            if actual is None:
                differences[key] = {"pass": False, "reason": "missing native rectangle"}
                failed = True
                continue
            actual = border_box(key, actual)
            delta = [round(a - e, 3) for a, e in zip(actual, expected)]
            success = max(map(abs, delta)) <= tolerance
            differences[key] = {"pass": success, "delta_xywh": delta, "tolerance_px": tolerance}
            failed |= not success
        reports[scenario] = differences
        bad = [key for key, result in differences.items() if not result["pass"]]
        print(f"{'FAIL' if bad else 'OK'} {scenario}: {', '.join(bad) if bad else str(len(differences)) + ' rectangles'}")
    (destination / "geometry-comparison.json").write_text(json.dumps(reports, indent=2) + "\n")
    choices = args.scenarios + ["soundboard", "soundboard-bottom", "memeboard", "memeboard-bottom"]
    options = "".join(f'<option value="{html.escape(name)}">{html.escape(name)}</option>' for name in dict.fromkeys(choices))
    viewer = """<!doctype html><html lang="fr"><meta charset="utf-8">
<title>Sion — comparaison GPUI</title><style>
body{margin:0;background:#101215;color:#e2e4e8;font:14px system-ui}header{position:sticky;top:0;z-index:2;display:flex;align-items:center;gap:20px;padding:16px;background:#202328;flex-wrap:wrap}h1{font-size:16px;margin:0}select,button{font:inherit;color:inherit;background:#30343b;border:1px solid #565e6b;border-radius:8px;padding:6px}main{padding:16px;display:grid;grid-template-columns:1fr 1fr;gap:12px}figure{margin:0;min-width:0}img{display:block;width:100%;height:auto}figcaption{padding:8px;color:#a8c7fa}.overlay{display:block;position:relative;max-width:1440px;margin:auto}.overlay figure:last-child{position:absolute;inset:16px}.overlay figcaption{display:none}p{margin:0;padding:12px 16px;color:#afb7c5}
</style><header><h1>Référence Sion / GPUI</h1><select id="scene">OPTIONS</select>
<button id="mode">Superposer</button><label>Opacité GPUI <input id="mix" type="range" min="0" max="100" value="50"></label></header>
<p>Profils fictifs, mêmes données et fenêtre 1440 × 900. La géométrie seule ne valide pas la fidélité visuelle.</p>
<main><figure><figcaption>Sion React (référence)</figcaption><img id="reference" alt="Référence Sion"></figure><figure><figcaption>GPUI natif</figcaption><img id="native" alt="GPUI natif"></figure></main>
<script>
const scene=document.querySelector('#scene'),main=document.querySelector('main'),mix=document.querySelector('#mix');
function refresh(){document.querySelector('#reference').src='../reference/'+scene.value+'.png';document.querySelector('#native').src='parity-'+scene.value+'.png';document.querySelector('figure:last-child').style.opacity=main.classList.contains('overlay')?mix.value/100:1;}
scene.onchange=refresh;mix.oninput=refresh;document.querySelector('#mode').onclick=()=>{main.classList.toggle('overlay');document.querySelector('#mode').textContent=main.classList.contains('overlay')?'Séparer':'Superposer';refresh();};refresh();
</script></html>""".replace("OPTIONS", options)
    (destination / "comparison.html").write_text(viewer)
    raise SystemExit(int(failed))


if __name__ == "__main__":
    main()
