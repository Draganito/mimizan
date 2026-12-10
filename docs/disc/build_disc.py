#!/usr/bin/env python3
"""A spoke disc after Tutubalin's description (LibRaw, 1 Dec 2010).

Copyright (C) 2026 Dragan Bojovic. This program is free software under
the GNU General Public License, version 3 or any later version, the same
terms as the rest of Mimizan Lab. The two DNG files it writes are too.

The article gives no command and no formula. Choices the text leaves open,
fixed here:

- 1000×1000, the size of the pictures on that page.
- Paper white, black spokes. The text never says which is which.
- Centre at the middle of the raster, (499.5, 499.5). Spokes run out to a
  circle of radius 499.5, so the corners stay paper.
- 0° is east. Angles run counterclockwise in mathematics, so 90° is up.
- Right half, every 2°: angles with a positive cosine, including 0°.
  Left half, every 1°: angles with a negative cosine, including 180°.
  The two verticals, 90° and 270°, belong to neither open half; both are drawn.
- Upper half, including 90°, is antialiased (Xiaolin Wu). ImageMagick is not
  installed here, so this is not their rasteriser. Lower half, including 0°,
  180° and 270°, is Bresenham, one pixel wide, no grey.
- Where spokes overlap, the darker coverage wins.
- Saturation, the DNG white level, is 65535. Paper is two stops under it,
  16384. Ink is four stops under that paper, 1024. The black-level tag stays
  0: those two numbers are the codes of the drawing.
- The colour matrix is the identity, as the article says. The mosaic is RGGB,
  which the article does not state; on a grey drawing the samples do not
  depend on the phase.
- The soft disc is the sharp drawing after a separable Gaussian of sigma 1,
  support ±3 pixels, paper outside the frame, then rounded to a code.
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

import numpy as np

N = 1000
CX = CY = (N - 1) / 2.0
RADIUS = (N - 1) / 2.0
SATURATION = 65535
PAPER = 16384                    # 65536/4, two stops; one code above 65535/4
INK = 1024                       # 16384/16, four stops under the paper
OUT = Path(__file__).resolve().parent

# DNG ColorMatrix1, identity. Row-major XYZ -> camera.
IDENTITY = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]


def angles():
    """(degrees, antialias) for every spoke."""
    out = []
    for deg in range(360):
        rad = math.radians(deg)
        c = math.cos(rad)
        if abs(c) < 1e-12:
            side = "vertical"
        elif c > 0:
            side = "right"
        else:
            side = "left"
        if side == "right" and deg % 2:
            continue
        # Upper half of the picture, and the upward vertical.
        antialias = 0 < deg < 180
        out.append((deg, antialias))
    return out


def endpoint(deg: float):
    rad = math.radians(deg)
    return CX + RADIUS * math.cos(rad), CY - RADIUS * math.sin(rad)


def draw(antialiased_only: bool | None = None) -> np.ndarray:
    """Coverage of ink, 0 paper .. 1 ink. `antialiased_only` selects a half."""
    coverage = np.zeros((N, N), np.float64)

    def plot(x: int, y: int, c: float):
        if c <= 0 or not (0 <= x < N and 0 <= y < N):
            return
        if c > coverage[y, x]:
            coverage[y, x] = c

    def wu(x0, y0, x1, y1):
        steep = abs(y1 - y0) > abs(x1 - x0)
        if steep:
            x0, y0 = y0, x0
            x1, y1 = y1, x1
        if x0 > x1:
            x0, x1 = x1, x0
            y0, y1 = y1, y0
        dx = x1 - x0
        gradient = (y1 - y0) / dx if dx != 0 else 1.0

        def ipart(x):
            return math.floor(x)

        def fpart(x):
            return x - math.floor(x)

        def rfpart(x):
            return 1.0 - fpart(x)

        def point(px, py, bright):
            if steep:
                plot(py, px, bright)
            else:
                plot(px, py, bright)

        xend = math.floor(x0 + 0.5)
        yend = y0 + gradient * (xend - x0)
        xgap = rfpart(x0 + 0.5)
        xpxl1 = xend
        ypxl1 = ipart(yend)
        point(xpxl1, ypxl1, rfpart(yend) * xgap)
        point(xpxl1, ypxl1 + 1, fpart(yend) * xgap)
        intery = yend + gradient

        xend = math.floor(x1 + 0.5)
        yend = y1 + gradient * (xend - x1)
        xgap = fpart(x1 + 0.5)
        xpxl2 = xend
        ypxl2 = ipart(yend)

        for x in range(xpxl1 + 1, xpxl2):
            point(x, ipart(intery), rfpart(intery))
            point(x, ipart(intery) + 1, fpart(intery))
            intery += gradient

        point(xpxl2, ypxl2, rfpart(yend) * xgap)
        point(xpxl2, ypxl2 + 1, fpart(yend) * xgap)

    def bresenham(x0, y0, x1, y1):
        x0 = math.floor(x0 + 0.5)
        y0 = math.floor(y0 + 0.5)
        x1 = math.floor(x1 + 0.5)
        y1 = math.floor(y1 + 0.5)
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        while True:
            plot(x0, y0, 1.0)
            if x0 == x1 and y0 == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x0 += sx
            if e2 <= dx:
                err += dx
                y0 += sy

    for deg, aa in angles():
        if antialiased_only is not None and aa != antialiased_only:
            continue
        x1, y1 = endpoint(deg)
        if aa:
            wu(CX, CY, x1, y1)
        else:
            bresenham(CX, CY, x1, y1)
    return coverage


def codes_of(coverage: np.ndarray) -> np.ndarray:
    """Linear mix of ink and paper, rounded to a 16-bit code."""
    value = PAPER + coverage * (INK - PAPER)
    return np.clip(np.rint(value), 0, SATURATION).astype(np.uint16)


def gaussian(codes: np.ndarray) -> np.ndarray:
    """Separable Gaussian, sigma 1, support ±3, paper beyond the frame."""
    radius = 3
    axis = np.arange(-radius, radius + 1, dtype=np.float64)
    k = np.exp(-0.5 * (axis / 1.0) ** 2)
    k /= k.sum()
    src = np.pad(codes.astype(np.float64), radius, mode="constant", constant_values=float(PAPER))
    horizontal = np.full_like(src, float(PAPER))
    width = src.shape[1] - 2 * radius
    horizontal[radius:-radius, radius:-radius] = 0.0
    for i, w in enumerate(k):
        horizontal[radius:-radius, radius:-radius] += w * src[radius:-radius, i : i + width]
    vertical = np.full_like(src, float(PAPER))
    height = src.shape[0] - 2 * radius
    vertical[radius:-radius, radius:-radius] = 0.0
    for i, w in enumerate(k):
        vertical[radius:-radius, radius:-radius] += w * horizontal[i : i + height, radius:-radius]
    cropped = vertical[radius:-radius, radius:-radius]
    return np.clip(np.rint(cropped), 0, SATURATION).astype(np.uint16)


def write_dng(path: Path, samples: np.ndarray, model: str):
    """Uncompressed 16-bit CFA DNG, one strip, the layout of `write_dng`."""
    assert samples.shape == (N, N)
    cfa = bytes([0, 1, 1, 2])  # RGGB

    def ascii_tag(tag, s):
        data = s.encode() + b"\x00"
        return tag, 2, len(data), data

    def shorts(tag, vals):
        data = b"".join(struct.pack("<H", v) for v in vals)
        return tag, 3, len(vals), data

    def longs(tag, vals):
        data = b"".join(struct.pack("<I", v) for v in vals)
        return tag, 4, len(vals), data

    def rationals(tag, vals):
        data = b"".join(struct.pack("<II", n, d) for n, d in vals)
        return tag, 5, len(vals), data

    def srationals(tag, vals):
        parts = []
        for x in vals:
            n = int(round(x * 10000))
            parts.append(struct.pack("<iI", n, 10000))
        return tag, 10, len(vals), b"".join(parts)

    entries = [
        longs(254, [0]),
        longs(256, [N]),
        longs(257, [N]),
        shorts(258, [16]),
        shorts(259, [1]),
        shorts(262, [32803]),
        ascii_tag(271, "Mimizan"),
        ascii_tag(272, model),
        longs(273, [0]),
        shorts(274, [1]),
        shorts(277, [1]),
        longs(278, [N]),
        longs(279, [N * N * 2]),
        shorts(284, [1]),
        ascii_tag(305, "mimizan disc"),
        shorts(33421, [2, 2]),
        (33422, 1, 4, cfa),
        (50706, 1, 4, bytes([1, 4, 0, 0])),
        (50707, 1, 4, bytes([1, 1, 0, 0])),
        ascii_tag(50708, f"Mimizan {model}"),
        shorts(50711, [1]),
        longs(50714, [0]),
        longs(50717, [SATURATION]),
        srationals(50721, IDENTITY),
        rationals(50728, [(1, 1), (1, 1), (1, 1)]),
        shorts(50778, [21]),
    ]
    entries.sort(key=lambda e: e[0])

    ifd_len = 2 + 12 * len(entries) + 4
    extra = 8 + ifd_len
    offsets = []
    for _tag, _typ, _count, data in entries:
        if len(data) > 4:
            offsets.append(extra)
            extra += len(data) + (len(data) & 1)
        else:
            offsets.append(None)
    strip = extra
    entries = [
        (tag, typ, count, struct.pack("<I", strip) if tag == 273 else data)
        for (tag, typ, count, data) in entries
    ]

    out = bytearray()
    out += b"II*\x00"
    out += struct.pack("<I", 8)
    out += struct.pack("<H", len(entries))
    for (tag, typ, count, data), off in zip(entries, offsets):
        out += struct.pack("<HHI", tag, typ, count)
        if off is None:
            field = data + b"\x00" * (4 - len(data))
            out += field[:4]
        else:
            out += struct.pack("<I", off)
    out += struct.pack("<I", 0)
    for (_tag, _typ, _count, data), off in zip(entries, offsets):
        if off is not None:
            out += data
            if len(data) & 1:
                out += b"\x00"
    assert len(out) == strip
    out += samples.astype("<u2").tobytes()
    path.write_bytes(out)


def write_png(path: Path, codes: np.ndarray):
    """sRGB preview of the drawing, paper white and ink black."""
    lin = (codes.astype(np.float64) - INK) / (PAPER - INK)
    lin = np.clip(lin, 0.0, 1.0)
    enc = np.where(lin <= 0.0031308, lin * 12.92, 1.055 * np.power(lin, 1 / 2.4) - 0.055)
    grey = np.clip(np.rint(enc * 255), 0, 255).astype(np.uint8)
    raw = b"".join(b"\x00" + grey[y].tobytes() for y in range(N))
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 0, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    path.write_bytes(png)


def main():
    spokes = angles()
    n_aa = sum(1 for _, aa in spokes if aa)
    n_hard = len(spokes) - n_aa
    print(f"spokes {len(spokes)}  antialiased {n_aa}  hard {n_hard}")

    coverage = draw()
    sharp = codes_of(coverage)
    soft = gaussian(sharp)
    write_dng(OUT / "disc-sharp.dng", sharp, "disc-sharp")
    write_dng(OUT / "disc-blur.dng", soft, "disc-blur")
    write_png(OUT / "disc-sharp.png", sharp)
    write_png(OUT / "disc-blur.png", soft)
    # The original is the grey drawing. One code per pixel, for the measurement.
    np.save(OUT / "disc-sharp.npy", sharp)
    np.save(OUT / "disc-blur.npy", soft)

    def report(name, img):
        u = np.unique(img)
        print(
            f"{name}: min {int(img.min())} max {int(img.max())} "
            f"unique {u.size} paper {(img == PAPER).mean()*100:.1f}% "
            f"ink {(img == INK).mean()*100:.1f}%"
        )

    report("sharp", sharp)
    report("blur", soft)
    # A hard spoke should be only ink or paper. 270° goes straight down.
    col = sharp[500:, 500]
    grey = ((col != INK) & (col != PAPER)).sum()
    print(f"hard downward column x=500, rows 500..999: grey pixels {int(grey)}")
    # An antialiased spoke leaves the centre upward and must have intermediate codes.
    col = sharp[:500, 500]
    grey = ((col != INK) & (col != PAPER)).sum()
    print(f"upward column x=500, rows 0..499: grey pixels {int(grey)}")


if __name__ == "__main__":
    main()
