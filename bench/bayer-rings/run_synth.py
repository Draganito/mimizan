#!/usr/bin/env python3
"""Synthetic part of the colour-ring bench.

Renders every chart for every palette and lens, samples it through an RGGB
mosaic with base-ISO noise, writes the DNG, develops it with every method
that is installed and measures each tile against the original.

    python bench/bayer-rings/run_synth.py --out out/bayer-rings

Everything is cached under `--out`; a second run only measures.
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

import numpy as np

import developers as dev
import dngio
import metrics
import scenes

LENSES = {
    "sharp": (0.0, "pixelscharf: nur die Pixelfläche, kein Objektiv (MTF an der Nyquist-Grenze 64 %)"),
    "lens": (0.5, "scharfes Objektiv ohne Tiefpassfilter: Gauß σ 0,5 px (MTF an der Nyquist-Grenze 19 %)"),
    "soft": (0.75, "Objektiv mit Tiefpassfilter: Gauß σ 0,75 px (MTF an der Nyquist-Grenze 4 %)"),
}


def scene_name(chart, palette, lens):
    return f"{chart}-{palette}-{lens}"


def run_scene(out: Path, chart: str, palette: str, lens: str, methods, progs, force_measure=False):
    name = scene_name(chart, palette, lens)
    work = out / "synth" / name
    work.mkdir(parents=True, exist_ok=True)
    truth_path, meta_path, dng_path = work / "truth.npy", work / "scene.json", work / "scene.dng"
    if not (truth_path.exists() and meta_path.exists() and dng_path.exists()):
        truth, tiles = scenes.render(chart, palette, LENSES[lens][0])
        np.save(truth_path, truth)
        meta = {
            "chart": chart,
            "palette": palette,
            "lens": lens,
            "sigma": LENSES[lens][0],
            "tiles": [t.meta() for t in tiles],
        }
        meta_path.write_text(json.dumps(meta))
        dngio.write_cfa_dng(dng_path, scenes.mosaic(truth, seed=1), model=name)
    truth = np.load(truth_path)
    meta = json.loads(meta_path.read_text())
    colours = scenes.palette(palette)
    mosaic = None
    records_path = work / "records.json"
    done = json.loads(records_path.read_text()) if records_path.exists() and not force_measure else {}
    todo = [(m.key, m) for m in methods]
    for key, m in todo:
        if key in done:
            continue
        if not dev.available(m, progs):
            continue
        if m.program == "reference" and mosaic is None:
            mosaic = scenes.mosaic(truth, seed=1).astype(np.float64) / 65535.0
        try:
            img, info = dev.develop(m, dng_path, work, progs, mosaic=mosaic)
        except Exception as e:  # a developer that fails is reported, not fatal
            print(f"  {name}: {key} failed: {str(e)[:300]}", file=sys.stderr)
            done[key] = {"error": str(e)[:300]}
            continue
        ox, oy = info.get("offset", [0, 0])
        if (ox, oy) != (0, 0) or img.shape != truth.shape:
            full = np.zeros_like(truth)
            hh, ww = min(img.shape[0], truth.shape[0] - oy), min(img.shape[1], truth.shape[1] - ox)
            full[oy : oy + hh, ox : ox + ww] = img[:hh, :ww]
            img = full
        cm, residual = metrics.fit_colour(img, truth, meta["tiles"])
        maps = metrics.Maps(metrics.apply_colour(img, cm), truth)
        recs = []
        for i, t in enumerate(meta["tiles"]):
            for r in metrics.tile_records(maps, t, colours):
                r["tile"] = i
                recs.append(r)
        done[key] = {
            "seconds": info.get("seconds"),
            "colour_matrix_off_identity": float(np.abs(cm - np.eye(3)).max()),
            "colour_residual": residual,
            "records": recs,
        }
        records_path.write_text(json.dumps(done))
    records_path.write_text(json.dumps(done))
    return done


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", type=Path, default=dev.REPO / "out" / "bayer-rings")
    ap.add_argument("--charts", default=",".join(scenes.CHARTS))
    ap.add_argument("--palettes", default="cam,sat")
    ap.add_argument("--lenses", default=",".join(LENSES))
    ap.add_argument("--methods", default="", help="comma-separated keys; default every method")
    ap.add_argument("--remeasure", action="store_true", help="measure again from the cached developments")
    a = ap.parse_args()
    progs = dev.programs()
    for k, v in progs.items():
        print(f"{k}: {v or 'not found, skipped'}")
    methods = [dev.BY_KEY[k] for k in a.methods.split(",")] if a.methods else dev.METHODS
    a.out.mkdir(parents=True, exist_ok=True)
    (a.out / "versions.json").write_text(json.dumps(dev.versions(progs), indent=1))
    for palette in a.palettes.split(","):
        for lens in a.lenses.split(","):
            for chart in a.charts.split(","):
                t0 = time.time()
                done = run_scene(a.out, chart, palette, lens, methods, progs, a.remeasure)
                ok = sum(1 for v in done.values() if "records" in v)
                print(f"{scene_name(chart, palette, lens)}: {ok} methods, {time.time() - t0:.0f} s", flush=True)


if __name__ == "__main__":
    main()
