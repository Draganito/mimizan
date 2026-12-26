"""Experimental light transmission correction for centred, linear RGB crops."""

from functools import lru_cache

import numpy as np
from scipy.ndimage import gaussian_filter
from scipy.optimize import least_squares


@lru_cache(16)
def grid(n, r):
    y, x = np.mgrid[:n, :n] - (n // 2)
    x = x / r
    y = y / r
    d = np.hypot(x, y)
    ring = (d > 1.08) & (d < 1.56)
    return y, x, d, ring


def luminance(img):
    return 0.25 * img[..., 0] + 0.5 * img[..., 1] + 0.25 * img[..., 2]


def profile(img, r):
    """Fit a transmission surface against the background measured in the outer ring."""
    y, x, d, ring = grid(len(img), r)
    z = -np.log(luminance(img).clip(0.0001))
    # Fit the background on the collar first. Keep fine noise out of the model.
    lum = gaussian_filter(z, max(0.62, r * 0.047))
    plane = np.stack([np.ones_like(d), x, y], axis=-1)
    out = plane[ring]
    z0 = lum[ring]
    a = np.linalg.lstsq(out, z0, rcond=None)[0]
    for _ in range(2):
        err = z0 - out @ a
        spread = max(0.0005, np.median(abs(err)) * 1.48)
        w = 1 / np.hypot(1, err / (2 * spread))
        a = np.linalg.lstsq(out * w[:, None], z0 * w, rcond=None)[0]
    residual = lum - plane @ a
    noise = max(0.0007, np.median(abs((z - lum)[ring])) * 1.48)
    scale = max(0.0015, spread, noise * 0.18)
    center = np.median(residual[d < 0.26])
    amp = np.clip(1.0 - np.exp(-max(0.0, center)), 0.015, 0.86)
    sample = np.flatnonzero(d < 1.38)
    if len(sample) > 1800:
        sample = sample[np.linspace(0, len(sample) - 1, 1800, dtype=int)]
    X = x.flat[sample]
    Y = y.flat[sample]
    obs = residual.flat[sample]
    initial = np.array([amp, 0.0, 0.0, 0.385, 0.385, 0.0, 1.25, 0.0, 0.0, 0.0])
    reg = np.array([2.0, 0.34, 0.34, 0.31, 0.31, 0.58, 1.2, scale, scale, scale])

    def field(p, X, Y):
        A, i, j, u, v, k, t, _dc, _gx, _gy = p
        U = (X - i) / u
        V = (Y - j) / v
        B = U * U + V * V + 2 * k * U * V + 1e-10
        q = B**t
        G = np.exp(-0.5 * q)
        return -np.log1p(-A * G), U, V, B, q, G

    def fun(p):
        return np.r_[
            (field(p, X, Y)[0] + p[7] + p[8] * X + p[9] * Y - obs) / scale,
            (p - initial) / reg,
        ]

    def jac(p):
        A, _i, _j, u, v, k, t, _dc, _gx, _gy = p
        _h, U, V, B, q, G = field(p, X, Y)
        w = A * G / (1.0 - A * G)
        m = w * t * q / B
        dx = m * (U + k * V) / u
        dy = m * (V + k * U) / v
        cols = [
            w / A,
            dx,
            dy,
            dx * U,
            dy * V,
            -m * U * V,
            -0.5 * w * q * np.log(B),
            np.ones_like(X),
            X,
            Y,
        ]
        return np.vstack([np.stack(cols, 1) / scale, np.diag(1 / reg)])

    p = least_squares(
        fun,
        initial,
        jac=jac,
        bounds=(
            [0.002, -0.43, -0.43, 0.09, 0.09, -0.65, 0.59, -2, -2, -2],
            [0.96, 0.43, 0.43, 0.85, 0.85, 0.65, 5.0, 2, 2, 2],
        ),
        loss="soft_l1",
        ftol=1e-5,
        max_nfev=22,
    ).x
    h, U, V, _B, _q, G = field(p, x, y)
    # C1 falloff within the brush, preserving original pixels on its perimeter.
    taper = np.clip((1.0 - d) * r / max(1.8, r * 0.155), 0, 1)
    h *= taper * taper * (3 - 2 * taper)
    fixed = img * np.exp(h[..., None])
    core = d < 0.85
    local = residual - plane @ p[7:]
    remainder = local - h
    tone = abs(np.median(remainder[G > 0.56])) if (G > 0.56).any() else 99.0
    over = np.percentile(abs(remainder[core]), 97) / scale
    sat = (fixed[core].max(-1) > 1.005).mean()
    # Support on all sides of the fitted peak, not just one edge.
    angle = np.arctan2(V, U)
    strength = 1 - np.sum(abs(remainder[core])) / max(0.001, np.sum(abs(local[core])))
    evidence = (abs(remainder) < 0.48 * h + 1.7 * scale) & (h > 1.25 * scale)
    vote = []
    for t in range(-3, 3):
        sel = (
            (angle >= t * np.pi / 3)
            & (angle < (t + 1) * np.pi / 3)
            & (h > h.max() * 0.26)
        )
        vote.append(float(np.mean(evidence[sel])) if sel.any() else 0.0)
    # High frequency changes due to division indicate loss of information.
    hp = z - gaussian_filter(z, 0.86)
    zz = z - h
    hp2 = zz - gaussian_filter(zz, 0.86)
    detail = max(0.001, np.percentile(abs(hp[ring]), 90))
    delta = np.percentile(abs(hp2[core]), 90) / detail
    # A true neutral shadow attenuates the three channels together.
    c = np.log(img.clip(0.0002)) + z[..., None]
    colour = (
        np.max(abs(np.median(c[G > 0.5], 0) - np.median(c[ring], 0)))
        if (G > 0.5).any()
        else 99.0
    )
    v = np.array(
        [
            *p,
            strength,
            over,
            min(vote),
            tone / scale,
            delta,
            colour,
            scale,
            noise,
            sat,
            center,
        ]
    )
    return fixed.clip(0, 1), v


def approved(v):
    (
        a,
        x,
        y,
        sx,
        sy,
        k,
        exp,
        _dc,
        _bx,
        _by,
        gain,
        peak,
        vote,
        tone,
        det,
        col,
        scale,
        _noise,
        sat,
        _center,
    ) = v
    return bool(
        0.013 < a < 0.90
        and np.hypot(x, y) < 0.36
        and abs(k) < 0.61
        and min(sx, sy) > 0.1
        and max(sx, sy) < 0.76
        and 0.63 < exp < 4.97
        and gain > 0.35
        and peak < 3.65
        and vote > 0.56
        and tone < 1.75
        and 0.50 < det < 1.46
        and col < 0.13
        and sat < 0.005
        and a > 3 * scale
    )


@lru_cache(16)
def coords(r):
    s = int(1.35 * r) + 1
    y, x = np.mgrid[-s : s + 1, -s : s + 1] / r
    d = np.hypot(x, y)
    i = np.arange(d.size).reshape(d.shape)
    p, q = [], []
    for step in sorted({1, round(r * 0.25), round(r * 0.52)}):
        for a, b in [(i[step:], i[:-step]), (i[:, step:], i[:, :-step])]:
            ok = (d.ravel()[a] < 1.21) & (d.ravel()[b] < 1.21)
            sel = np.linspace(0, ok.sum() - 1, min(ok.sum(), 255)).astype(int)
            p.extend(a[ok][sel])
            q.extend(b[ok][sel])
    return s, x.ravel(), y.ravel(), d.ravel(), np.array(p), np.array(q)


def estimate(inp, r):
    """Estimate shadow geometry independently from pairwise log-luminance differences."""
    # Input: damaged linear RGB only. No spot class, clean reference or donor.
    n = len(inp) // 2
    s, x, y, d, p, q = coords(r)
    region = np.s_[n - s : n + s + 1, n - s : n + s + 1]
    tile = inp[region]
    lum = (tile[:, :, 0] + tile[:, :, 1] * 2 + tile[:, :, 2]).ravel() * 0.25
    z = -np.log(np.maximum(0.00005, lum))
    # Fit a common transmission field to pairs of pixels. Physical image edges are outliers.
    delta = z[p] - z[q]
    near = (d[p] < 0.85) & (d[q] < 0.85)
    outside = (d[p] > 0.75) & (d[q] > 0.75)
    sep = np.hypot(x[p] - x[q], y[p] - y[q])
    scale = np.clip(np.median(abs(delta[outside])) * 1.1, 0.018, 0.18) * (1 + sep)
    amp = np.clip(
        1 - np.exp(np.median(z[d > 0.9]) - np.median(z[d < 0.19])), 0.27, 0.88
    )
    init = np.array([amp, 0.0, 0.0, 0.29, 0.29, 0.0, 0.0, 0.0])
    prior = np.array([0.50, 0.0, 0.0, 0.28, 0.28, 0.0, 0.0, 0.0])
    width = np.array([0.26, 0.18, 0.18, 0.115, 0.115, 0.39, 0.35, 0.35])

    def field(v):
        a, cx, cy, sx, sy, k, _bx, _by = v[:8]
        u = (x - cx) / sx
        w = (y - cy) / sy
        z2 = u * u + w * w + 2 * k * u * w
        g = np.exp(-0.5 * (z2 if len(v) == 8 else (z2 + 1e-10) ** v[8]))
        return -np.log1p(-a * g), g, u, w

    def residual(v):
        h = field(v)[0] + x * v[6] + y * v[7]
        return np.r_[(h[p] - h[q] - delta) / scale, (v - prior) / width]

    def jac(v):
        a, _cx, _cy, sx, sy, k, _bx, _by = v[:8]
        _h, g, u, w = field(v)
        t = a * g / (1.0 - a * g)
        j = t * (u + k * w) / sx
        l = t * (w + k * u) / sy
        if len(v) == 8:
            J = np.stack([t / a, j, l, j * u, l * w, -t * u * w, x, y], axis=1)
        else:
            z2 = u * u + w * w + 2 * k * u * w + 1e-10
            mult = v[8] * z2 ** (v[8] - 1.0)
            J = np.stack(
                [
                    t / a,
                    j * mult,
                    l * mult,
                    j * u * mult,
                    l * w * mult,
                    -t * u * w * mult,
                    x,
                    y,
                    -0.5 * t * z2 ** v[8] * np.log(z2),
                ],
                axis=1,
            )
        return np.vstack([(J[p] - J[q]) / scale[:, None], np.diag(1 / width)])

    v = least_squares(
        residual,
        init,
        jac=jac,
        loss="soft_l1",
        bounds=(
            [0.04, -0.38, -0.38, 0.085, 0.085, -0.65, -1.5, -1.5],
            [0.985, 0.38, 0.38, 0.55, 0.55, 0.65, 1.5, 1.5],
        ),
        ftol=1e-5,
        max_nfev=24,
    ).x
    first = field(v)[0]
    width = np.r_[width, 0.23]
    prior = np.r_[prior, 1.0]
    v = least_squares(
        residual,
        np.r_[v, 1.0],
        jac=jac,
        loss="cauchy",
        f_scale=1.4,
        bounds=(
            [0.04, -0.38, -0.38, 0.085, 0.085, -0.65, -1.5, -1.5, 0.69],
            [0.985, 0.38, 0.38, 0.55, 0.55, 0.65, 1.5, 1.5, 1.8],
        ),
        ftol=1e-5,
        max_nfev=28,
    ).x
    h, g, _u, _w = field(v)
    corr = np.exp(h * np.clip((1 - d) * r / 1.5, 0, 1))
    out = inp.copy()
    out[region] = np.clip(tile * corr.reshape(tile.shape[:2] + (1,)), 0, 1)
    # Measure agreement and remaining outliers on both sides of the peak.
    est = h[p] - h[q]
    rel = delta - (x[p] - x[q]) * v[6] - (y[p] - y[q]) * v[7]
    err = rel - est
    weight = abs(est) / scale

    def improvement(a, b):
        return 1 - np.sum(np.minimum(abs(a), np.maximum(0.1, abs(est) * 1.5))) / max(
            1e-8, np.sum(np.minimum(abs(b), np.maximum(0.1, abs(est) * 1.5)))
        )

    def agreement(mask):
        good = abs(err) < abs(est) * 0.7
        return (np.minimum(weight, 3.0) * mask * good).sum() / max(
            0.01, (np.minimum(weight, 3.0) * mask).sum()
        )

    ang = np.arctan2((y[p] + y[q]) / 2 - v[2], (x[p] + x[q]) / 2 - v[1])
    quadrant = [
        agreement((ang >= (j - 2) * np.pi / 2) & (ang < (j - 1) * np.pi / 2))
        for j in range(4)
    ]
    central = g >= min(0.66, g.max())
    inner = g >= min(0.4, g.max())
    clipped = (tile.reshape(-1, 3)[inner] * corr[inner, None] > 1.03).mean()
    residualpeak = np.median(z[central] - h[central]) - np.median(z[d > 0.88])
    stats = [
        *v[:8],
        improvement(err, rel),
        agreement(near),
        min(quadrant),
        clipped,
        residualpeak,
        np.percentile(abs(err[near]), 90),
    ]
    # Compare transmission profiles across different robust costs and families.
    stats += [v[8], np.sqrt(np.sum((first - h) ** 2) / max(0.01, np.sum(h * h)))]
    return out, np.array(stats)


def linear(v):
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def srgb(v):
    return np.where(
        v <= 0.0031308, 12.92 * v, 1.055 * np.maximum(0, v) ** (1 / 2.4) - 0.055
    )


def quant(v):
    return np.uint16(np.rint(np.clip(srgb(v), 0, 1) * 65535))


def guard(v):
    amp, cx, cy, sx, sy, k, _bx, _by, imp, ag, weak, clip, peak, p90 = v[:14]
    return (
        0.16 < amp < 0.89
        and np.hypot(cx, cy) < 0.32
        and max(sx, sy) < 0.455
        and min(sx, sy) > 0.09
        and abs(k) < 0.6
        and imp > 0.17
        and ag > 0.60
        and weak > 0.39
        and clip < 0.02
        and abs(peak) < max(0.18, p90 * 0.8)
    )


def weak(v):
    return (
        approved(v)
        and v[0] < 0.19
        and abs(v[7]) < v[0] * 0.12
        and v[15] < 0.045
        and v[10] > 0.60
        and v[12] > 0.80
        and v[16] < 0.032
    )


def vote(v, g=None):
    # No surface solution may offset the whole subject.
    if weak(v):
        return 1
    if g is None:
        return 0
    if (
        not guard(g)
        or g[8] < 0.245
        or g[9] < 0.66
        or g[10] < 0.48
        or g[15] > 0.24
        or abs(g[12]) > 0.14
    ):
        return 0
    # Confirm orientation, position and amplitude by an independent surface fit.
    same = np.hypot(v[1] - g[1], v[2] - g[2]) < 0.084 and abs(v[0] - g[0]) < 0.115
    if (
        same
        and v[18] < 0.005
        and v[15] < 0.08
        and v[11] < 4.3
        and v[14] < 1.25
        and v[12] > 0.44
        and v[10] > 0.29
        and abs(v[7]) < 0.05
    ):
        return 2
    return 0


def check(raw, candidate, base, r):
    # No new bright island, deep residual, or high frequency rim versus the original repair.
    y, x, d, ring = grid(len(raw), r)
    stack = np.stack([candidate, base, raw])
    z = np.log(luminance(stack).clip(0.0001))
    X = np.stack([np.ones_like(x), x, y], -1)
    e = z - X @ np.linalg.lstsq(X[ring], z[2, ring], rcond=None)[0]
    blur = gaussian_filter(e, (0, max(0.82, 0.061 * r), max(0.82, 0.061 * r)))
    s = max(0.002, np.std(blur[2, ring]))
    peaks = np.percentile(abs(blur[:, d < 0.84]), 98, 1)
    if peaks[0] > max(peaks[1] * 1.36, 2.6 * s) or peaks[0] > 0.92 * peaks[2]:
        return False
    err = e - gaussian_filter(e, (0, 0.85, 0.85))
    grain = np.mean(err[:, ring] ** 2, 1) ** 0.5
    boundary = (d < 1.02) & (d > 0.82)
    rim = np.mean(err[:, boundary] ** 2, 1) ** 0.5
    return rim[0] < max(0.0003, 1.25 * max(rim[1], grain[2], rim[2]))


def subtle(inp, r, v, estimate_surface):
    # Explicit *faint* dust only. Confidence controls geometry and magnitude.
    # Never amplify an unknown edge with a deep inverse.
    _y, _x, d, _ring = grid(len(inp), r)
    center = np.array(v[1:3])
    t = np.clip((v[10] - 0.30) / 0.50, 0, 1) * np.clip((v[12] - 0.4) / 0.45, 0, 1)
    t *= np.clip((0.5 - np.hypot(*center)) / 0.20, 0, 1) * np.clip(
        (0.10 - v[0]) / 0.05, 0, 1
    )
    if weak(v):
        t = 1.0
    field = np.log(
        np.maximum(luminance(estimate_surface), 0.0001) / luminance(inp).clip(0.0001)
    )
    w = np.clip((1.0 - d) / 0.16, 0, 1)
    generic = 0.029 * np.exp(-0.5 * (d / 0.39) ** 2) * w * w * (3 - 2 * w)
    q = t * np.clip(field, 0, 0.032 + 0.042 * t) + (1.0 - t) * generic
    gain = np.minimum(np.exp(q), 1.0 / inp.max(-1).clip(0.0001, 1))
    return inp * gain[..., None]


def correct(raw, r, mode="subtle", base=None):
    """Odd square, centred, RGB float64 [0,1], linear light. Use the unmodified input.
    base is the normal brush result for the same click; required for dual.
    Returns (new linear image, selected operation). Not an in-place filter.
    """
    if (
        raw.ndim != 3
        or raw.shape[0] != raw.shape[1]
        or raw.shape[-1] != 3
        or len(raw) % 2 != 1
    ):
        raise ValueError("Expected odd square RGB patch")
    if (
        raw.dtype != np.float64
        or not np.isfinite(raw).all()
        or raw.min() < 0
        or raw.max() > 1
    ):
        raise ValueError("Use finite linear RGB float64 within [0,1]")
    if not isinstance(r, int) or not 6 <= r <= 80 or len(raw) // 2 < 1.56 * r:
        raise ValueError("Radius or collar out of range")
    out, v = profile(raw, r)
    if mode == "subtle":
        return subtle(raw, r, v, out), "subtle"
    if mode != "dual" or base is None or base.shape != raw.shape:
        raise ValueError("dual requires original brush output")
    # Gradient estimator calibrated for small spots, not large sky areas.
    if r > 21:
        code = vote(v)
        candidate = out
    else:
        alt, g = estimate(raw, r)
        code = vote(v, g)
        candidate = linear(quant(out if code == 1 else alt) / 65535.0)
    if code and check(raw, candidate, base, r):
        return candidate, ("surface" if code == 1 else "gradient")
    return base.copy(), "fallback"
