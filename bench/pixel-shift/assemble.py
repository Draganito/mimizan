"""Ground truth of a real exposure from a pixel-shift series.

A pixel-shift series is four exposures of one scene from a tripod, the
sensor moved by one photosite between them, so that every point of the scene
is measured once through red, twice through green and once through blue.
The first exposure is an ordinary Bayer exposure of that scene; the four
together are its three colours at every photosite, with the camera's own
lens, noise and sampling and without any demosaicing.

    python3 assemble.py OUT FRAME0 FRAME1 FRAME2 FRAME3
    python3 assemble.py OUT FILE

With four files each one is a frame (Sony: four ARW). With one file its four
raw images are the frames (Pentax: one PEF or DNG). Written are

- `OUT.ppm`: the three colours at every photosite, 16 bit, linear, between
  black and white, as-shot balance, clipped at white: the truth.
- `OUT.pgm`: the first exposure in the same units: the mosaic.
- `OUT.still.pgm`: 255 where the scene held still, 0 where it did not.

All three are cropped by a few photosites so that the mosaic starts on a
red photosite of an RGGB pattern.

Every point has two green measurements, from two frames. Where nothing
moved they differ by noise alone. Over blocks of 16 photosites the mean
square of that difference is taken against the green level; the fifth part
of the blocks that differ least at each level is taken for the noise, and a
block that differs more than 1.6 times as much, or lies next to one that
does, is marked as moved: water, leaves, clouds, or a frame that is not in
register. In a picture that moves nearly everywhere at some level the mark
fails there.

How the sensor moved is not read from the file. It is the one of the 24
ways to put the four frames on the corners of a unit square, the first frame
on one of them, under which the green photosites of the frames that lie
diagonally to each other agree best. The residual of that way and of the
next best are printed, as mean absolute difference in units of white, and so
is the gain that brings each frame to the mean level of the first. A sensor
goes round the square one photosite at a time. A way that jumps across the
diagonal says the frames are not in register, by wind in the whole picture
or a tripod that gave way, and nothing is written.
"""

from __future__ import annotations

import itertools
import sys

import numpy as np
import rawpy


def read_frame(path, shot):
    raw = rawpy.RawPy()
    raw.set_unpack_params(shot_select=shot)
    raw.open_file(path)
    raw.unpack()
    desc = raw.color_desc.decode()
    pattern = raw.raw_pattern
    if pattern.shape != (2, 2):
        raise SystemExit(f"{path}: not a Bayer file")
    cfa = [[desc[pattern[y][x]] for x in range(2)] for y in range(2)]
    data = raw.raw_image_visible.astype(np.float32)
    black = raw.black_level_per_channel
    white = float(raw.white_level)
    for y in range(2):
        for x in range(2):
            b = float(black[pattern[y][x]])
            data[y::2, x::2] = (data[y::2, x::2] - b) / (white - b)
    wb = raw.camera_whitebalance
    gains = {"R": wb[0] / wb[1], "G": 1.0, "B": wb[2] / wb[1]}
    raw.close()
    return data, cfa, gains


def moved(frame, shift):
    """`frame` as the scene sees it: the scene point `p` is at photosite `p - shift`."""
    sx, sy = shift
    return np.roll(frame, (sy, sx), axis=(0, 1))


def main():
    if len(sys.argv) not in (3, 6):
        raise SystemExit(__doc__)
    out = sys.argv[1]
    sources = [(sys.argv[2], k) for k in range(4)] if len(sys.argv) == 3 else [(f, 0) for f in sys.argv[2:6]]
    frames, cfa, gains = [], None, None
    for path, shot in sources:
        data, c, g = read_frame(path, shot)
        frames.append(data)
        if cfa is None:
            cfa, gains = c, g
        elif c != cfa or data.shape != frames[0].shape:
            raise SystemExit(f"{path}: another pattern or size than the first frame")
    h, w = frames[0].shape
    h, w = h // 2 * 2, w // 2 * 2
    frames = [f[:h, :w] for f in frames]
    colour = np.empty((h, w), dtype="U1")
    for y in range(2):
        for x in range(2):
            colour[y::2, x::2] = cfa[y][x]

    mid = (slice(h // 4, 3 * h // 4), slice(w // 4, 3 * w // 4))
    level = [float(f[mid].mean()) for f in frames]
    frames = [f * (level[0] / l) for f, l in zip(frames, level)]
    print("gain of the frames:", " ".join(f"{level[0] / l:.5f}" for l in level))

    green = colour == "G"

    def residual(i, j, si, sj):
        a, b = moved(frames[i], si), moved(frames[j], sj)
        both = moved(green, si) & moved(green, sj)
        both[: h // 4] = both[3 * h // 4 :] = False
        both[:, : w // 4] = both[:, 3 * w // 4 :] = False
        return float(np.abs(a[both] - b[both]).mean())

    ways = []
    for cx, cy in itertools.product((1, -1), (1, -1)):
        corners = [(cx, 0), (0, cy), (cx, cy)]
        for order in itertools.permutations(corners):
            shifts = [(0, 0), *order]
            diagonal = shifts.index((cx, cy))
            others = [k for k in (1, 2, 3) if k != diagonal]
            r = residual(0, diagonal, shifts[0], shifts[diagonal]) + residual(
                others[0], others[1], shifts[others[0]], shifts[others[1]]
            )
            ways.append((r / 2, shifts))
    ways.sort(key=lambda t: t[0])
    (best, shifts), (second, _) = ways[0], ways[1]
    print(f"sensor moved by {shifts}: green residual {best:.5f}, next best way {second:.5f}")
    steps = [(b[0] - a[0], b[1] - a[1]) for a, b in zip(shifts, shifts[1:])]
    if any(abs(dx) + abs(dy) != 1 for dx, dy in steps):
        raise SystemExit("that is no way round the square: the frames are not in register")

    total = {c: np.zeros((h, w), dtype=np.float32) for c in "RGB"}
    count = {c: np.zeros((h, w), dtype=np.uint8) for c in "RGB"}
    for frame, shift in zip(frames, shifts):
        value, seen = moved(frame, shift), moved(colour, shift)
        for c in "RGB":
            here = seen == c
            total[c][here] += value[here]
            count[c][here] += 1
    if not ((count["R"] == 1).all() and (count["G"] == 2).all() and (count["B"] == 1).all()):
        raise SystemExit("the four frames do not give every photosite R, G, G and B")

    # The two green measurements of every point: their mean square difference.
    square = np.zeros((h, w), dtype=np.float32)
    for frame, shift in zip(frames, shifts):
        value, seen = moved(frame, shift), moved(colour, shift)
        here = seen == "G"
        square[here] += value[here] ** 2
    square = np.maximum(square - total["G"] ** 2 / 2, 0.0)
    block = 16
    by, bx = h // block, w // block
    blocks = lambda plane: plane[: by * block, : bx * block].reshape(by, block, bx, block).mean((1, 3))
    level, spread = blocks(total["G"] / 2), blocks(square)
    edges = np.quantile(level, np.linspace(0.0, 1.0, 41))
    centre, floor = [], []
    for lo, hi in zip(edges[:-1], edges[1:]):
        inside = (level >= lo) & (level <= hi)
        if inside.sum() >= 20:
            centre.append(float(np.median(level[inside])))
            floor.append(float(np.quantile(spread[inside], 0.2)))
    order = np.argsort(centre)
    noise = np.interp(level, np.array(centre)[order], np.array(floor)[order])
    moving = spread > 1.6 * noise
    grown = moving.copy()
    grown[1:] |= moving[:-1]
    grown[:-1] |= moving[1:]
    grown[:, 1:] |= moving[:, :-1]
    grown[:, :-1] |= moving[:, 1:]
    still = np.zeros((h, w), dtype=np.uint8)
    still[: by * block, : bx * block] = np.repeat(np.repeat(np.where(grown, 0, 255).astype(np.uint8), block, 0), block, 1)
    print(f"held still: {100.0 * (1.0 - grown.mean()):.1f} % of the blocks")

    # Two photosites off every edge (the frames wrap around there), then on
    # to the first red photosite.
    y0 = 2 + next(y for y in range(2) if "R" in cfa[y])
    x0 = 2 + cfa[y0 % 2].index("R")
    hh, ww = (h - 2 - y0) // 2 * 2, (w - 2 - x0) // 2 * 2
    crop = (slice(y0, y0 + hh), slice(x0, x0 + ww))

    def units(plane, c):
        return np.round(np.clip(plane * gains[c], 0.0, 1.0) * 65535.0).astype(">u2")

    truth = np.stack([units(total["R"][crop], "R"), units(total["G"][crop] / 2, "G"), units(total["B"][crop], "B")], -1)
    mosaic = np.zeros((hh, ww), dtype=">u2")
    first, first_colour = frames[0][crop], colour[crop]
    for c in "RGB":
        here = first_colour == c
        mosaic[here] = units(first[here], c)
    with open(out + ".ppm", "wb") as f:
        f.write(f"P6\n{ww} {hh}\n65535\n".encode())
        f.write(truth.astype(">u2").tobytes())
    with open(out + ".pgm", "wb") as f:
        f.write(f"P5\n{ww} {hh}\n65535\n".encode())
        f.write(mosaic.astype(">u2").tobytes())
    with open(out + ".still.pgm", "wb") as f:
        f.write(f"P5\n{ww} {hh}\n255\n".encode())
        f.write(still[crop].tobytes())
    print(f"{out}: {ww}x{hh}, balance R {gains['R']:.4f} B {gains['B']:.4f}")


if __name__ == "__main__":
    main()
