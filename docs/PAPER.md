# Interpolation-Free Monochrome Negatives and Three-Colour Plates from Bayer Mosaics by Carrier Separation

**The Mimizan Bayer algorithm — a complete description**

Dragan Bojovic, December 2026. Version of record for the separation,
as of Mimizan Lab 0.99.47 (`github.com/Draganito/mimizan`,
GPL-3.0-or-later). A Bayer file opens on the default bands. An
optional chroma-noise gate takes colour at the noise floor of that
file; it starts off, and the luminance stays. The figures of §7 are
the default set. Where this text and the code disagree, the code and
its tests are right and this text has a bug.

---

## Abstract

A Bayer colour-filter array does not sample three colour channels; it
samples one signal in which luminance sits at base band and two chrominance
components ride on carriers at the Nyquist frequency. A monochrome
photograph needs only the luminance. Mimizan therefore never demosaics:
it demodulates and low-pass-filters the chrominance, subtracts it from the
mosaic, and keeps what is left as the negative. Every output pixel is a
weighted sum of measured sensor values, the photosite itself minus low-pass
filters of the demodulated mosaic, so no missing sample is interpolated and
there is no zipper. The chrominance estimate is made directional
by a two-hypothesis scheme after Dubois (2005), extended here to both
chrominance components, to a coherence test between the two carrier copies
that opens the chroma band wherever it demonstrably carries no luminance,
and to a structure tensor of the chroma-free base band that decides the
orientation where the chrominance itself is too strong for the energy ratio
to decide it. In that estimator the weights are read from the picture: from
local energy, from the agreement of the two copies and from the orientation
of the base band. They blend measured estimates and never produce a value
(§4.6).
The weighting of the three colour responses (the "mix" — panchromatic,
filter emulation, or a fitted copy of a monochrome sensor) is applied after
separation and is band-limited, so resolution and grain are those of the
luminance estimate for every mix. Every output pixel is a sum of measured
photosites; the pipeline has no computed pixel anywhere.
The same separation, mixed three times through three taking filters and
printed through one paper, gives a three-colour plate in Prokudin-Gorsky's
sense: colour without demosaicing, in register by construction, with the
colour band-limited to the carriers and the drawing that of the negative
(§7.3). The print is made on a model of a variable-contrast paper exposed
in two passes through the negative, with the two exposures as its only
tone controls and dodging and burning as times under a hand or a card
(§6.5–6.6). On a
24-picture Kodak benchmark the separation reaches 39.18 dB luminance PSNR
on the pictures as they stand (§7.4). It is behind the best of the
sixteen demosaicers. Adobe DNG Converter 18.7, on the same pictures, is
0.48 dB over the separation and 3.4 dB under LMMSE (§7.4). The whole
method, including every constant, is given here so that it can be
re-implemented without access to the source.

---

## 1. Problem and idea

A monochrome conversion of a Bayer RAW is normally made in two steps: a
demosaicer estimates R, G and B at every photosite (AMaZE, RCD, DCB, LMMSE,
AHD …), and a weighted sum of the three channels is taken. Both steps are
wrong for the task. The demosaicer solves a harder problem than the one
posed (three channels instead of one) and pays for it with directional
decisions, interpolation and their failure modes (zippers, mazes, false
colour that, after the sum, becomes false luminance texture). The weighted
sum then throws two-thirds of the computed information away.

The frequency-domain view of the mosaic (Alleysson, Süsstrunk and Hérault
2002/2005; Dubois 2005) makes the direct route obvious. Written as a single
signal, the mosaic is

$$ m(x,y) = L(x,y) + \text{(chrominance)} \times \text{(carriers at Nyquist)} , $$

so luminance is base band and the only thing that stands between the mosaic
and a monochrome picture is the chrominance on its carriers. Estimating the
chrominance well is a problem of two-dimensional low-pass filter design, not
of interpolation. Mimizan implements exactly that, with four additions that
the measurements of §7 forced:

1. the separation runs on *white-balanced* photosites, so that neutral
   subjects put nothing on the carriers and the carriers are free to carry
   luminance evidence;
2. the chrominance estimate is *directional* in the sense of Dubois: each
   chroma component is estimated under two hypotheses about the local
   orientation of structure and the two are combined by local energy;
3. a *coherence test* between the two carrier copies of the red-blue
   chrominance opens the chroma pass band wherever both copies agree, since
   any one luminance component can only ever reach one of them;
4. a *structure tensor* of the base band, which is free of chrominance,
   supplies the orientation where the energy ratio of (2) cannot: at a
   coloured edge both copies carry the chrominance and the ratio tends to
   one half exactly where the leak is largest.

The remainder of the way to the negative — mixing (§5) and the file
(§6.1–6.3) — is deliberately simple; the method's claim rests on §§2–4.
The print (§6.4–6.6) is a piece of work of its own. The colour plate
(§7.3) adds nothing to the separation: it is the mixing of §5 run three
times, which is why it inherits every guarantee of §4.6 and every limit
of §9.

### 1.1 What is taken and what is built here

§4 rests on two published papers and on work done here; it should be
clear which is which.

Alleysson, Süsstrunk and Hérault supplied the theory. A CFA picture is one
scalar signal, luminance plus modulated chrominance; the luminance
$(R + 2G + B)/4$ is not a choice but the only projection a fixed kernel
can take at every photosite (their eq. 9); the chrominance sits at the
Nyquist corners and edges, with less room at the edges than in the
corners; and every demosaicing artefact is aliasing between the two. Their
sentence that luminance "is not subject to interpolation" but can be read
from the mosaic at full resolution is the licence for this method. Their
own algorithm goes the other way — one fixed low-pass for the luminance,
the remainder interpolated as chrominance — and is a demosaicer.

Dubois supplied the lever. He wrote the model in the compact form of §2.2
and saw that $C_2$ is present twice, at $(0.5, 0)$ and $(0, 0.5)$, and
that in any one place luminance mostly leaks into only one of them. From
that he built two estimators: asymmetric filters that take the vertical
band of $C_2$ from one copy and the horizontal band from the other, and an
adaptive weight $w = e_y / (e_x + e_y)$ from local energies of the CFA
signal on the two axes at 0.375 c/px, between the base band and each
carrier. $C_1$ he filtered once, fixed; the luminance he took as the
mosaic minus the remodulated chrominance. His algorithm too reconstructs
RGB.

What is built here began as a narrower question — keep $\hat L$ and stop —
and most of §4 followed from it, usually after a measurement had shown
the previous version wrong. The separation runs on white-balanced
photosites (§3.5), so a grey subject puts nothing on the carriers; neither
paper needed that, both work on balanced test images. Dubois' two
estimators are run as one: the elongated bands of the first under the
weight of the second, with the energy taken from the filtered copies
themselves rather than from band-passes on the mosaic, and $C_1$ made
directional with the same weight (§4.3). The coherence test (§4.4) turns
his observation around: any one luminance component can reach only one
copy, so whatever the two copies share in the ring outside the narrow band is chrominance,
and the band can be opened there — that is the step that returns the
detail the elongated bands had given up. The structure tensor of the
chroma-free base band (§4.3) answers the case the energy ratio cannot,
where the chrominance itself is strong, and the opening of the clean
copy's ring rests on it. The kernels, the fused demodulation, the
deterministic arithmetic, the mixing rule of §5 with its colour ceiling, the
file formats and the plate are the engineering around that core. The
first draft (`docs/whitepaper_v1.pdf`) had the decomposition, a block
mask over a full FFT and a POCS loop; the mask is Appendix A, the loop is
gone, and the estimator of §4.3–4.4 is what the measurements of §7 left
standing.

The print is the second thing built here, and it takes nothing from the
two papers. Its tone is not a curve but a paper (§6.5): a variable-contrast
paper exposed in a soft and a hard pass through a straight-line negative,
the soft pass the grade-00 curve of a real paper and the hard one its
grade-5 curve, both read from the maker's chart, the two sharing the
silver. The two
exposures, in stops of time, are all there is to set. Dodging and burning
(§6.6) are times as well: a hand or a card over the paper, with the
penumbra of a lens that is a disc of light and not a point, in closed
form. What
is taken there is sensitometry as the standard defines it (ISO 6846, the
speed point and the range) and the maker's data sheet; the model of the
two passes, its constants and the strokes are built here.

---

## 2. Signal model

### 2.1 Conventions

$x$ is the column (0 = left), $y$ the row (0 = top). Define the two
alternating signs

$$ s_x = (-1)^x , \qquad s_y = (-1)^y . $$

Frequencies are in cycles per pixel (c/px); Nyquist is $0.5$. All image
values are `f64`, normalised so that the white level is $1.0$ and the black
level $0.0$. $\mathrm{LP}$ denotes a separable low-pass filter (rows, then
columns, same 1-D kernel unless two kernels are named).

### 2.2 The mosaic as a modulated signal

Let $R, G, B$ be the (hypothetical) full-resolution colour planes and let
$p_R, p_G, p_B \in \{0,1\}$ be the Bayer sampling functions,
$p_R + p_G + p_B = 1$. For the RGGB phase (R at even/even, B at odd/odd)

$$ p_R = \tfrac14 (1 + s_x)(1 + s_y), \qquad
   p_B = \tfrac14 (1 - s_x)(1 - s_y), \qquad
   p_G = 1 - p_R - p_B = \tfrac12 (1 - s_x s_y). $$

Expanding $m = R\,p_R + G\,p_G + B\,p_B$ and collecting terms gives

$$ m = \underbrace{\tfrac14 (R + 2G + B)}_{L}
     + s_x s_y \cdot \underbrace{\tfrac14 (R - 2G + B)}_{-C_1}
     + (s_x + s_y) \cdot \underbrace{\tfrac14 (R - B)}_{C_2} . $$

With the definitions

$$ L = \frac{R + 2G + B}{4}, \qquad
   C_1 = \frac{-R + 2G - B}{4}, \qquad
   C_2 = \frac{R - B}{4}, $$

the general form for the four Bayer phases is

$$ \boxed{\, m(x,y) = L + \varepsilon\, s_x s_y\, C_1 + C_2\,(a\, s_x + b\, s_y) \,} $$

| Phase (colour at (0,0),(1,0),(0,1),(1,1)) | $\varepsilon$ | $a$ | $b$ |
|---|---|---|---|
| RGGB | −1 | +1 | +1 |
| BGGR | −1 | −1 | −1 |
| GRBG | +1 | −1 | +1 |
| GBRG | +1 | +1 | −1 |

(For a general phase write $p_R = \tfrac14(1 + r_x s_x)(1 + r_y s_y)$ with
$r_x, r_y = \pm 1$ according to where R sits, $p_B$ with the opposite signs,
$p_G = 1 - p_R - p_B$, and read off the coefficients. Dubois writes the
same model for the GRBG phase with $C_2$ of the opposite sign,
$(B - R)/4$; his eq. 5 is the GRBG row of the table.)

The inverse, needed for the mix:

$$ G = L + C_1, \qquad R = L - C_1 + 2 C_2, \qquad B = L - C_1 - 2 C_2 . $$

### 2.3 Spectral picture

The carrier $s_x s_y$ moves $C_1$ to $(u, v) = (0.5, 0.5)$. The carrier
$s_x + s_y$ places *two copies* of $C_2$, at $(0.5, 0)$ (the $s_x$ copy,
"copy a") and at $(0, 0.5)$ (the $s_y$ copy, "copy b"). Red and blue are
each sampled on a lattice of pitch 2, so the mosaic holds chrominance
unambiguously only within $|f| \le 0.25$ c/px of its carrier. The sampling
does not limit the chrominance to that band; that pictures have little of
it beyond is an assumption about pictures. Luminance occupies the whole
plane; whatever of it lies within the chroma pass bands is irrecoverably
mixed with chrominance — that overlap is the only information loss of the
method and the subject of §4.3–4.4.

### 2.4 Scope

Input: Bayer RAW with a 2×2 pattern (RGGB, BGGR, GRBG, GBRG), integer
(≤ 16 bit) or float, and monochrome DNGs (`LinearRaw` / `BlackIsZero` with
one component, for which $L = m$ and nothing below applies). A linear DNG
with three components (`LinearRaw`) is read as its three channels: $L$, $C_1$
and $C_2$ are those of the model above, computed from the channels, and
nothing is separated; what the channels are worth was decided by whatever
wrote the file. An X-Trans RAF is not separated here: the demosaic of
[PAPER-XTRANS.md](PAPER-XTRANS.md) writes it out as a linear DNG first, and
this path then reads the three channels. Excluded with an error, no fallback: full-resolution Quad-Bayer, Foveon, Nikon
High-Efficiency NEF, files without a usable CFA description.

---

## 3. Pre-processing

### 3.1 Normalisation

Black level per photosite from the file's CFA-tile black levels
(`(y mod h)·w + (x mod w)`; a single value applies to all), white level a
single value or one per CFA colour. Crop: the manufacturer's recommended
area, else the active area, else the whole frame; the crop origin is forced
even (moved inward by one pixel if necessary) so that the phase is
preserved.

$$ m = \frac{\mathrm{raw} - \mathrm{black}}{\mathrm{white} - \mathrm{black}} . $$

Values below 0 stay negative (noise must not be clipped); values above 1
stay above 1 until the saturation rule.

### 3.2 Saturation

A photosite is saturated if $\mathrm{raw} \ge \mathrm{white}\,(1 -
\mathrm{sat\_margin})$ with $\mathrm{sat\_margin} = 0.02$. The saturation
mask is dilated by 2 px (the same-phase neighbours share the estimation
error). Saturated photosites keep their clipped value in the picture; they
are excluded from every statistic and fit and marked 255 in the mask sidecar
(§6.2). The lowest balanced level at which a photosite of any colour is
saturated is the colour ceiling of §5.5; the report carries it as
`colour_ceiling` and the count of photosites above it as `above_ceiling`.

### 3.3 Noise model

Standard deviation in normalised units at (balanced-before) raw level $s$:

$$ \sigma(s) = \mathrm{noise\_a} \sqrt{\max(s, 0)} + \mathrm{noise\_b}, \qquad
   \mathrm{noise\_a} = 0.005, \quad \mathrm{noise\_b} = 2\cdot 10^{-4} $$

until a dark-frame fit replaces the defaults (a 24-MP camera at base ISO
measures ≈ 28 DN at 14 bit; the model gives ≈ 34 DN at a level of 0.14; the
level of the measurement is not recorded here; `noise_b` is ≈ 3 DN).
After white balance (3.5) a photosite of colour $c$ with balanced level $s$
has variance $k_c^2\,\sigma^2(s / k_c)$. The mean variance of a block is the
Bayer-weighted mean $\tfrac14 \mathrm{Var}_R + \tfrac12 \mathrm{Var}_G +
\tfrac14 \mathrm{Var}_B$ formed from the *per-channel* block means (a common
block mean underestimates red blocks by up to 15 %).

### 3.4 Defects

For each photosite $v$ take the eight same-phase neighbours (distance 2 in
$x$ and/or $y$), their median $\mathrm{med}$, minimum $\mathrm{lo}$ and
maximum $\mathrm{hi}$. If

$$ \max(v - \mathrm{hi},\ \mathrm{lo} - v) > \max\big(8\,\sigma(\mathrm{med}),\ \mathrm{hi} - \mathrm{lo}\big) $$

$v$ is a defect. It is counted in the negative's description in every
case; it is replaced by $\mathrm{med}$ only on request (`--repair-defects`;
the desktop never does), for a hot pixel from a long exposure or a sensor
without its own pixel map. The default leaves it as measured. The
neighbour range $\mathrm{hi} - \mathrm{lo}$
is a model-free noise scale (≈ 3σ for eight samples) that keeps the rule
valid above the ISO the defaults describe. Comparing to the median alone
would flag one pixel at every sharp edge (8 % of all photosites on the Z f
test file); a defect lies *outside* the neighbour range, an edge does not.
Saturated photosites and their neighbours are exempt.

### 3.5 Channel balance

Each photosite is multiplied by the multiplier of its colour,
$k_R, k_G = 1, k_B$: by default the as-shot white balance of the file
normalised to green; alternatives are grey-world ($k_c = \bar G / \bar c$
over unsaturated photosites), none, or three given numbers.

This is a deliberate departure from the original idea of separating on raw
levels. On raw levels a neutral subject is *not* neutral — $C_1, C_2 \propto
L$ — and the whole luminance spectrum sits as a copy on every carrier; any
adaptive stage then has to call everything chrominance and is useless. With
balance the carriers of neutral subjects are empty and the directional
estimator of §4.3 can leave luminance alone (Siemens star of the synthetic
bench, MTF10: 0.405 with the fixed estimator of §4.2, 0.449 with the
directional one, 0.451 the truth). All of §§4–5 operate on balanced
channels.

---

## 4. The separation (the default path)

### 4.1 The low-pass kernel

All separation filters are separable Kaiser-windowed sincs with three
parameters: cutoff $f_c$ (−6 dB point), transition width $\Delta f$ and
stop-band attenuation $A$ in dB.

$$ \beta = \begin{cases}
  0.1102\,(A - 8.7) & A > 50 \\
  0.5842\,(A - 21)^{0.4} + 0.07886\,(A - 21) & 21 \le A \le 50 \\
  0 & A < 21
\end{cases} $$

$$ N = \left\lceil \frac{A - 8}{2.285 \cdot 2\pi\,\Delta f} \right\rceil , \quad \text{rounded up to odd}; \qquad
   M = \frac{N - 1}{2} . $$

For $i = 0 \dots N-1$, $t = i - M$:

$$ h_i = \mathrm{sinc}_{f_c}(t) \cdot \frac{I_0\!\left(\beta \sqrt{1 - (2t/(N-1))^2}\right)}{I_0(\beta)},
   \qquad \mathrm{sinc}_{f_c}(t) = \begin{cases} 2 f_c & t = 0 \\ \dfrac{\sin(2\pi f_c t)}{\pi t} & t \ne 0 \end{cases} $$

($I_0$ the modified Bessel function of order zero, power series
$\sum_k (x^2/4)^k / (k!)^2$). The formula for $N$ is Kaiser's estimate of
the filter *order*; it is used here as the tap count, so the kernels are
two taps shorter than his length rounded up to odd, and $A$ and $\Delta f$
are nominal in that sense.

**Exact DC and Nyquist constraints.** The kernel is then corrected by a
constant plus an alternating constant so that its sum is exactly 1 and its
response at 0.5 c/px is exactly 0. With $S = \sum_i h_i$ and
$T = \sum_i (-1)^i h_i$ (for odd $N$, $\sum_i (-1)^i = 1$), solve

$$ \begin{pmatrix} N & 1 \\ 1 & N \end{pmatrix}
   \begin{pmatrix} \alpha \\ \gamma \end{pmatrix} =
   \begin{pmatrix} 1 - S \\ -T \end{pmatrix}, \qquad
   h_i := h_i + \alpha + (-1)^i \gamma . $$

Because the carriers sit exactly at Nyquist, this makes a flat colour field
separate into a flat luminance with *no* 2-px residue at all; without the
correction every flat colour field shows a faint checkerboard at the level
of the window's leakage.

Borders are mirrored without repeating the edge pixel ("reflect-101":
… 2 1 | 0 1 2 … n−2 n−1 | n−2 n−3 …).

Two kernel sets are used:

| Set | $f_c$ | $\Delta f$ | $A$ | $\beta$ | $N$ |
|---|---|---|---|---|---|
| fixed estimator (4.2) | 0.15 | 0.05 | 60 dB | 5.65 | 73 |
| chroma core (Appendix A), designed at half resolution | 0.10 (= 0.05 at full resolution) | 0.10 (= 0.05) | 60 dB | 5.65 | 37 |
| directional estimator (4.3–4.4) | 0.116 ($C_1$) and 0.095 ($C_2$) narrow; 0.284 ($C_1$) and 0.26 ($C_2$) wide; 0.25 ring | 0.25 | 45 dB | 3.98 | 11 |
| base band of the tensor (4.3) | 0.35 | 0.25 | 45 dB | 3.98 | 11 |

(The core kernel runs on the 2× decimated chroma estimate, so its 37 taps
at half resolution are the 73 taps a 0.05 / 0.05 design would have at full
resolution.)

The separable product has a *square* pass band ($|f_x| < f_c$ and
$|f_y| < f_c$). For the narrow $C_2$ band, $f_c = 0.095$, the corners lie
at 0.13 c/px, inside the ring at 0.25.

### 4.2 The fixed estimator (`--mask off`)

Demodulate each carrier and low-pass:

$$ \hat C_1 = \mathrm{LP}(\varepsilon\, s_x s_y\, m), \qquad
   \hat C_{2a} = \mathrm{LP}(a\, s_x\, m), \qquad
   \hat C_{2b} = \mathrm{LP}(b\, s_y\, m), \qquad
   \hat C_2 = \tfrac12 (\hat C_{2a} + \hat C_{2b}) , $$

$$ \hat L = m - \varepsilon\, s_x s_y\, \hat C_1 - (a\, s_x + b\, s_y)\, \hat C_2 . $$

For the luminance this is one fixed kernel on the mosaic, as in Alleysson et
al., reached from the other side: they design the luminance filter and take
the chrominance as the remainder; here the chrominance is filtered and the
luminance is the remainder (the carriers are fixed, so the "full FFT" of
the original idea is a convolution with a fixed kernel: faster,
deterministic, identical up to rounding). It is kept as
an option and as the reference that the tests compare against. Its defect,
measured in §7, is that it averages the two $C_2$ copies although in most
places luminance leaks into only one of them, and that it cannot widen the chroma band
along the carrier where the only neighbour is the other chroma component.

### 4.3 The directional estimator (default, `--mask dubois`)

Two hypotheses about the local structure, each with its own pair of
separable low-passes. $\mathrm{LP}_n$ is the narrow kernel of that
component and $\mathrm{LP}_w$ the wide one, the cutoffs of §4.5, both
with $\Delta f = 0.25$, $A = 45$ dB; subscripts $x, y$ say along which
axis the kernel runs.

**Hypothesis H** — horizontal structure, luminance spectrum extended along
$v$, so copy b at $(0, 0.5)$ is contaminated and copy a at $(0.5, 0)$ is
clean. Bands narrow in $u$ (towards base band), wide in $v$ (along the
carrier line):

$$ \hat C_{2a} = \mathrm{LP}_{n,x}\, \mathrm{LP}_{w,y}\,(a\, s_x\, m), \qquad
   \hat C_{1,H} = \mathrm{LP}_{n,x}\, \mathrm{LP}_{w,y}\,(\varepsilon\, s_x s_y\, m). $$

**Hypothesis V** — vertical structure, spectrum extended along $u$, copy b
clean:

$$ \hat C_{2b} = \mathrm{LP}_{w,x}\, \mathrm{LP}_{n,y}\,(b\, s_y\, m), \qquad
   \hat C_{1,V} = \mathrm{LP}_{w,x}\, \mathrm{LP}_{n,y}\,(\varepsilon\, s_x s_y\, m). $$

**Local energies and weight.** $G_\sigma$ is a normalised separable
Gaussian of $\sigma = 4.5$ px. Every Gaussian in §4.3 and §4.4 has
half-length $\lceil 3\sigma \rceil$, at least one pixel, and reflect-101
borders.

$$ e_a = G_\sigma * \hat C_{2a}^2, \qquad e_b = G_\sigma * \hat C_{2b}^2, \qquad
   w_H = \begin{cases} e_b / (e_a + e_b) & e_a + e_b > 10^{-18} \\ 0.5 & \text{otherwise} \end{cases} $$

The copy with the *smaller* local energy is the trustworthy one: the
chrominance is in both, the excess is luminance.

**Base-band orientation.** The energy ratio fails where the chrominance
itself is strong: both copies carry it, $w_H \to 0.5$, and the contaminated
copy gets half the weight exactly at a coloured edge, where the leak is
largest. The base band of the mosaic is free of chrominance below the transition
band and carries the orientation of the luminance whatever the colour. With
$m_0 = \mathrm{LP}_{t,x}\mathrm{LP}_{t,y}\, m$ the square low-pass of the
mosaic at `tensor_band` = 0.35 c/px, second differences
$\partial^2_x m_0 = m_0(x+1) - 2m_0(x) + m_0(x-1)$ (likewise $\partial^2_y$), and
$G_{\sigma_t}$ the same Gaussian at $\sigma_t$ = 0.75 px:

$$ J_{xx} = G_{\sigma_t} * (\partial^2_x m_0)^2, \qquad J_{yy} = G_{\sigma_t} * (\partial^2_y m_0)^2, \qquad
   t = \begin{cases} J_{yy} / (J_{xx} + J_{yy}) & J_{xx} + J_{yy} > 10^{-18} \\ 0.5 & \text{otherwise} \end{cases} $$

$t$ is the share of vertical second differences: 1 for horizontal
structure (hypothesis H), 0 for vertical, 0.5 where the base band is flat
or isotropic. It enters the weight as a second factor,

$$ w_H = \frac{e_b\, t^{\beta}}{e_a\, (1-t)^{\beta} + e_b\, t^{\beta}}, \qquad \beta = 1.375 $$

(0.5 where the denominator is $\le 10^{-18}$). Where the base band is flat
the factor is 1 on both sides and Dubois' weight is unchanged. Second differences
weight the upper half of the base band, where the leak originates;
`tensor_power` = 0 leaves Dubois' weight alone. The same weight picks the
orientation of the $C_1$ band:

$$ \hat C_2 = w_H\, \hat C_{2a} + (1 - w_H)\, \hat C_{2b}, \qquad
   \hat C_1 = w_H\, \hat C_{1,H} + (1 - w_H)\, \hat C_{1,V}, $$

$$ \boxed{\, \hat L = m - \varepsilon\, s_x s_y\, \hat C_1 - (a\, s_x + b\, s_y)\, \hat C_2 \,} $$

(The energies $e_a, e_b$ are computed from the estimates *before* the
coherence opening of 4.4; the opening is applied to $\hat C_{2a}, \hat C_{2b}$
before they are blended with $w_H$.)

The limit of the wide band: under V, $C_1$ at $(0.5, 0.5)$ and $\hat C_{2b}$
at $(0, 0.5)$ both want to be wide along the same line $v = 0.5$ and meet at
$u = 0.25$. The wide cutoffs of §4.5, 0.284 for $C_1$ and 0.26 for $C_2$,
stay on the near side of that meeting.

Properties verified by unit tests, each with and without the tensor: a
flat colour field separates exactly (`flat_colour_is_exact`); a neutral
vertical line pattern at 0.42 c/px survives with under 10 % of the error
of the fixed estimator (`neutral_vertical_lines_survive`); a sharp colour
edge under flat luminance separates the same with and without the tensor
to within 2·10⁻³ (`flat_luminance_ignores_the_tensor`); a coloured
horizontal line pattern at 0.38 c/px, where both copies carry strong
chrominance and the leak sits in copy b, separates with under 85 % of the
error of the estimator without the tensor
(`oriented_colour_edges_gain_from_the_tensor`).

### 4.4 The coherence ring

The elongated bands of 4.3 pay with chroma bandwidth everywhere, also where
no luminance lies near the carrier. A luminance component can leak into only
one $C_2$ copy; chrominance is in both. So where the *ring* between the
narrow square band and a wider square band carries the same content in both copies, that
ring is chrominance and the band may be opened to the wide square shape.

Let $\mathrm{LP}_r$ be the square low-pass at `ring_wide` = 0.25 c/px (same
$\Delta f$, $A$). Before the weighting of the copies:

$$ r_A = \mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(a\, s_x\, m) - \mathrm{LP}_{n,x}\mathrm{LP}_{n,y}(a\, s_x\, m), \qquad
   r_B = \mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(b\, s_y\, m) - \mathrm{LP}_{n,x}\mathrm{LP}_{n,y}(b\, s_y\, m), $$

$$ \kappa = \mathrm{clamp}\!\left( \frac{G_\sigma * (r_A\, r_B)}{\sqrt{(G_\sigma * r_A^2)\,(G_\sigma * r_B^2)}},\ 0,\ 1 \right)^{\!1.20}
   \qquad (\kappa = 0 \text{ if the denominator} \le 10^{-18}), $$

i.e. the normalised cross-correlation of the two rings in the window
$G_\sigma$ ($\sigma = 4.5$ px, the same window as 4.3), negative correlation
set to 0, raised to `ring_power` = 1.20.

At an oriented coloured edge the contaminated copy's ring carries leak,
$\kappa$ drops, and the clean copy would lose chroma bandwidth exactly where
the edge needs it. Under a confident hypothesis the clean copy's ring is
chrominance whatever the other ring says — a horizontal structure has no
horizontal frequencies at 0.25–0.405 c/px, which is all copy a's ring could
pick up. With the anisotropy $c = \min(1,\ \gamma\, |2t - 1|)$ of the
tensor, $\gamma$ = `ring_tensor` = 0.290, each copy gets its own gain,
scaled by its own weight:

$$ \kappa_a = \kappa + (1 - \kappa)\, c\, w_H, \qquad \kappa_b = \kappa + (1 - \kappa)\, c\, (1 - w_H). $$

$$ \hat C_{2a} := \hat C_{2a} + \kappa_a\,\big(\mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(a\, s_x\, m) - \hat C_{2a}\big), $$
$$ \hat C_{2b} := \hat C_{2b} + \kappa_b\,\big(\mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(b\, s_y\, m) - \hat C_{2b}\big), $$

followed by the $w_H$ blend of 4.3, and, after the directional blend of
$C_1$ (`ring_c1` = true),

$$ \hat C_1 := \hat C_1 + \big(w_H \kappa_a + (1 - w_H)\, \kappa_b\big)\,\big(\mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(\varepsilon\, s_x s_y\, m) - \hat C_1\big). $$

`ring_wide` = 0.25 is the only working value: 0.30 loses in every
condition (same overlap argument as above), 0.20 lies inside the transition
band of the narrow filter and measures nothing. `ring_wide` = 0 switches the
step off; with `tensor_power` = 0 as well what remains is Dubois' energy
weight on the elongated bands. $\gamma$ = 0 leaves both copies on $\kappa$.
$\gamma$ is the value in §4.5.

### 4.5 Parameters

`DuboisParams::default()` in the code. A Bayer file opens on this set.
The table is that set. `C1` stands at 0.116 and 0.284, the ring is
opened with power 1.20, and the tensor is 0.290.

`DuboisParams::pixel_sharp()` is the other set: the bands measured for a
pixel-sharp picture, luminance $(R+2G+B)/4$, sRGB 0..255, a border of
16 px, the 24 Kodak pictures, no blur. It differs in four numbers:
`c1_narrow` 0.095, `c1_wide` 0.23, `ring_power` 1.5, `ring_tensor` 0.125.

| Parameter | Value | Meaning |
|---|---|---|
| `c1_narrow` | 0.116 c/px | $C_1$ across the structure direction |
| `c1_wide` | 0.284 c/px | $C_1$ along the structure direction |
| `c2_narrow` | 0.095 c/px | $C_2$ across the carrier (towards luminance) |
| `c2_wide` | 0.26 c/px | $C_2$ along the carrier |
| `transition` | 0.25 c/px | transition width of all four |
| `attenuation_db` | 45 dB | stop-band attenuation |
| `energy_sigma` | 4.5 px | Gaussian window of the local energies and of $\kappa$ |
| `ring_wide` | 0.25 c/px | square wide band of the coherence ring; 0 = off |
| `ring_power` | 1.20 | exponent on $\kappa$ |
| `ring_c1` | true | open $C_1$ with $\kappa$ too |
| `tensor_band` | 0.35 c/px | square band of the base band the tensor reads |
| `tensor_sigma` | 0.75 px | Gaussian window of the tensor |
| `tensor_power` | 1.375 | exponent $\beta$ of the orientation in $w_H$; 0 = Dubois' weight alone |
| `ring_tensor` | 0.290 | $\gamma$ of the clean copy's ring opening; 0 = off |

Cost on a 24.4-MP file (Ryzen 7 5700U, 16 threads, f64), the estimate on
the whole frame: 2.6 s with the default path, 2.0 s without the tensor,
0.8 s without the tensor and the ring. The tensor is
one separable low-pass of the mosaic, the two squared second differences
and two Gaussian passes. The estimate peaks at nine full f64 planes of
the mosaic it is given, including that mosaic, eight without the tensor:
the two wide copies of the coherence step are convolved a second time
where the bands are opened rather than held across the step (the same
bits). The program gives the default path one window of the frame at a
time and estimates the chrominance a second time where the frame stands
above the ceiling (§5.5): on four files of that size the separation takes
2.8 to 4.3 s and the whole run, file to TIFF, 3.9 to 5.4 s; with the
fixed estimator 1.2 to 1.8 s and 2.2 to 2.9 s. The
quoted hold of a 24-megapixel file is 1.0 GB, and the command peaked at
1.2 to 1.3 GB. The 1.8 GB of nine planes are those of the whole frame.

### 4.6 What the separation guarantees

Every operation in §4 is a convolution with a fixed kernel, a per-pixel
product, or a per-pixel convex combination of two such results with weights
that depend on *local energy* and on the *orientation of the base band*,
never on the value being estimated. With those weights the default path is
not a linear filter, as the fixed estimator of §4.2 is: the weights are
functions of the mosaic. Every output is still a blend of linear filter
outputs of the mosaic. The orientation term is a model of the
picture (structure is locally one-dimensional) and in that sense a step
towards a prior; but it never produces a value, it only chooses between two
measured estimates, and where the base band is flat it is silent. Hence:

- a flat field of any colour gives a flat $\hat L$ (exact, to rounding);
- a neutral subject gives $\hat L = m$ up to the noise the chroma filters
  remove from the carriers (the filters have zero response at the carriers,
  so the mosaic's own 2-px structure cannot survive);
- the resolution of $\hat L$ is that of the sensor: nothing is interpolated,
  the MTF is the lens–sensor MTF minus whatever luminance fell inside the
  chroma pass bands;
- the error, where it exists, is a periodic residue at the carrier
  frequencies (a faint 2-px grid), never a zipper, maze or smeared line.

---

## 5. Mixing

### 5.1 Weights

Three weights $w_R, w_G, w_B \ge 0$, $\sum w = 1$, on *balanced* channels;
default $0.25 / 0.50 / 0.25$. From the inverse of §2.2,

$$ \boxed{\, \mathrm{out} = \hat L + (w_G - w_R - w_B)\, \hat C_1 + 2\,(w_R - w_B)\, \hat C_2 \,} $$

For $0.25/0.50/0.25$ the chroma terms vanish and $\mathrm{out} = \hat L$
exactly; every other weight needs the chrominance, band-limited to the
bands of §4.5, so the edge resolution and the pixel-to-pixel noise remain
those of $\hat L$ for every mix and a filter adds only band-limited chroma
noise. Pixel-to-pixel noise is unchanged. There is no derived weight set: the
weights are the default, a camera file's fitted triple (§5.4), or three
given numbers; the camera's colour matrix enters only the plate (§7.3).

### 5.2 Weight spaces

The formula consumes weights on balanced channels. A monochrome camera has a
fixed spectral response and knows no balance; its emulation is a fixed
triple on the *raw* channels. The two spaces are related exactly by the
balance multipliers,

$$ w_{\mathrm{bal},c} \propto \frac{w_{\mathrm{raw},c}}{k_c}, \qquad
   w_{\mathrm{raw},c} \propto w_{\mathrm{bal},c}\, k_c , $$

each normalised to sum 1. Camera files store fitted weights in raw space
and the development converts them per picture. (Z f, same scene, daylight vs
tungsten: balanced-space weights jump from 0.171/0.489/0.340 to
0.297/0.550/0.153 because the as-shot multipliers are folded in; raw-space
weights stay at 0.284/0.404/0.312 vs 0.302/0.444/0.254.)

### 5.3 Contrast filters

A colour filter in front of a monochrome sensor is a spectral weighting
before the sum — exactly what the mix does. With channel transmissions
$T_R, T_G, T_B$ on balanced channels the base weights become

$$ w'_c = \frac{w_c\, T_c}{\sum_j w_j\, T_j}. $$

The filter factor cancels in the normalisation; digitally it costs no
exposure. Transmissions are approximations of typical curves over typical
channel bands, not measurements:

| Filter | Wratten | $T_R$ | $T_G$ | $T_B$ |
|---|---|---|---|---|
| yellow-8 | 8 (K2) | 1.00 | 0.90 | 0.10 |
| yellow-green-11 | 11 | 0.55 | 1.00 | 0.25 |
| orange-16 | 16 | 1.00 | 0.50 | 0.02 |
| red-25 | 25 | 1.00 | 0.08 | 0.00 |
| green-58 | 58 | 0.10 | 1.00 | 0.10 |
| blue-47 | 47 | 0.03 | 0.25 | 1.00 |

### 5.4 Fitting the weights to a monochrome reference

Colour chart as RAW and as the reference camera's JPEG (sRGB decoded to
linear) or a list of values. Per patch, balanced means $(R_i, G_i, B_i)$
without saturated photosites. Model $s\,(w_R R_i + w_G G_i + w_B B_i) \approx
\mathrm{ref}_i$ with free exposure scale $s$, $w \ge 0$, $\sum w = 1$;
exhaustive search on the simplex (step 0.01, refined to 0.001):
deterministic, no local minima. Pass: RMSE ≤ 5 % of the mean reference
brightness. The result is converted to raw space with the multipliers of the
calibration shot and written to the camera file.

### 5.5 The colour ceiling at saturation

The balance of §3.5 sets where each channel clips: a saturated photosite
of colour $c$ reads $k_c$, with $k_G = 1$ and $k_R, k_B$ above it (about
2.0 and 1.1 on the daylight file of §5.2, 1.56 and 1.47 on the file of
§6.1). A burnt-out neutral therefore enters the
separation as $(k_R, 1, k_B)$: a chrominance $\hat C_1 = (2 - k_R - k_B)/4
< 0$ that no scene had, false in the same direction, towards magenta,
whatever the scene was. Any mix with $w_G \ne w_R + w_B$ shows it, and the
plate of §7.3 shows it most, since the camera matrix's negative
coefficients send the green plate below paper white while red and blue go
over it (pink highlights).

The colour ceiling is the lowest balanced level at which a photosite of
any colour counts as saturated (§3.2),

$$ c = \min_{t} \; k_{c(t)}\, \frac{\mathrm{white}_t\,(1 - \mathrm{sat\_margin}) - \mathrm{black}_t}{\mathrm{white}_t - \mathrm{black}_t} $$

over the four positions $t$ of the Bayer tile: about 0.98 where green
clips first, lower when a multiplier is below 1. Above $c$ two channels can no
longer be compared, since one of them may have stopped there. The rule is:
what a photosite reads above the ceiling counts as light and not as
colour. The luminance $\hat L$ is estimated from the mosaic $m$ as it is.
The chrominance handed to §5.1 is the estimate, by the same estimator, of
the mosaic held to the ceiling, $\bar m = \min(m, c)$:

$$ \mathrm{out} = \hat L + (w_G - w_R - w_B)\,\bar C_1' + 2\,(w_R - w_B)\,\bar C_2' $$

The bar marks the estimate of $\bar m$. The prime, here and in §7.3, marks
the chrominance as it is handed to the mix; in the path of Appendix A it
carries the mask gains.

What follows from it:

- $\hat L$ is not touched, so the native mix is unchanged to the bit, and
  every other mix and each of the three plates has $\hat L$ as its
  luminance.
- A burnt-out neutral is the constant $c$ in $\bar m$ and has no
  chrominance: the three plates are $\hat L$ there, a neutral, and go
  towards paper white together.
- A channel measured below the ceiling keeps its distance to the ones
  that are held: beside burnt-out red and green, blue stays as far below
  them as it was measured below $c$.
- A channel that alone stands $e$ above the ceiling is held at $c$, and
  its excess is light: $e/4$ for red or blue, $e/2$ for green, in all
  three plates. A burnt-out red is still red, and paler the further it is
  over; it goes to white with the exposure, not to a flat red.
- $\min(m, c)$ is continuous in the scene and the estimator is the same
  on both sides, so no edge appears where a channel crosses the ceiling,
  and the rule is the same for every set of weights.

The second estimate is run only where it differs. The frame is cut into
cells as wide as the estimator's margin (64 px for the estimator of §4.5,
which reaches 19 px, 128 px for the fixed kernel and the block mask of
Appendix A). A cell with a photosite above $c$ in it, and every cell next
to one, is estimated again: such cells are gathered into rectangles, and
each rectangle is estimated on its own window of $\bar m$, a margin wider
on every side. For the default estimator and the fixed kernel the
rectangles give the chrominance of the whole held mosaic to the bit (a
test holds it). The block mask takes whole tiles of 1024 px instead. A
file with nothing above the ceiling is separated once. On a 33 MP frame
with 7 % of the photosites above the ceiling the second estimate ran on
23 rectangles and took a quarter of the time of the first.

Up to 0.18.14 a gate stood here: the chrominance was multiplied by 0 on
burnt-out green and by the measured share of its support around it. A
neutral highlight was right, but the gate closed on green alone, so a
sky that burnt out one channel after the other lost all its colour at the
first burnt-out green, with a hard edge. The ceiling has no edge there.
Nothing is reconstructed in either.

---

## 6. The negative

### 6.1 File

16-bit TIFF, one channel, `PhotometricInterpretation = BlackIsZero`,
$\mathrm{value} = \mathrm{round}(\mathrm{clamp}(\mathrm{out}/r, 0, 1)\cdot 65535)$,
with $r$ the *range* of the file: the highest value of the plane, and 1
when nothing stands above 1.
Embedded ICC: grey, D50, `kTRC` = gamma 1.0 (linear grey). `ImageDescription`
holds JSON with camera, phase, balance, weights in both spaces, mask mode,
rounds, noise parameters, defect count and whether the defects were
repaired, program version, and `range` when it is above 1. A reader
multiplies the samples by the range and has the scene values again; a
file without one is read as it stands. The RAW
orientation is carried as the TIFF `Orientation` tag; pixels are not turned
(source: the raw IFD; if it reports nothing turned, the EXIF orientation).
A plate (`--plate`) is the same file three frames tall, blue, green, red
from the top, in sensor orientation, with a `plate` object in the JSON
(frame order, frame height, filter set, the three weight triples); the
mask sidecar is one frame for all three, and so is the range.

**What stands above 1.** The scale is the balance's (§3.5): 1 is the
level at which green is full. Red and blue are full at $k_R$ and $k_B$
(§5.5), so where green has stopped and another channel still measures,
the luminance goes on rising above 1. It ends where all three are full,
at $(k_R + 2 + k_B)/4$ for the native mix, 1.26 on a file with the
multipliers 1.56 and 1.47, and a little higher when the file's white
level lies below the sensor's real clip (1.34 on that file, 0.42 stops
above 1). The gradation between 1 and that end is measured: it is the
light of the channels that had not stopped. At the end itself nothing is
measured any more, and the negative is flat there.

Up to 0.18.15 the file ended at 1: what stood above it was written as 1
and printed as one tone, the clip's, which no burn could take apart. On
the 45 MP frame of §5.5 that was the sky around the sun: 13.6 % of the
print lay within half an 8-bit step of its lightest tone. With the range
it is 0.3 %, at the base print and with a stop more of both lights; the
rest of that sky has its gradation (§6.6). A file with nothing
above 1 has the range 1 and is the file it was, sample for sample. A
program up to 0.18.15 does not know the range and reads such a file by
its samples: the picture $\log_2 r$ scene stops darker.

### 6.2 Mask sidecar

`<name>.mask.tif`, 8 bit. In the default path it is 204 everywhere
(= threshold 0.8, "sharpening allowed": the carriers are suppressed by the
low-pass in every block) and 255 at dilated saturated photosites. The
print stage sharpens only where $0.8 \le \mathrm{mask} < 1.0$; any value
in that range, from any version of the sidecar, is read as "allowed".

### 6.3 The linear DNG

For a converter other than Mimizan's print stage, the plate of the bare
channels (`PlateWeights::channels()`: $\hat L + $ its band-limited
chrominance on each balanced channel, §5.1) is written as a DNG 1.4 with
`PhotometricInterpretation = LinearRaw` (34892), three 16-bit samples per
pixel, uncompressed, one IFD. Each channel is divided by its balance
multiplier $k_c$ before quantisation, so the samples are in the camera's
raw space again and a neutral reads the as-shot neutral; `WhiteLevel` is
65535 per channel and `BlackLevel` 0. `ColorMatrix1` is the file's
XYZ→camera matrix as `SRATIONAL`, `CalibrationIlluminant1` the EXIF
light source it was measured under (0 when the file does not say, which
converters read as D65), `AsShotNeutral` $(1/k_R, 1, 1/k_B)$, and
`UniqueCameraModel` the make and model, so the converter applies the
profile it has for that camera. The DNG has no range: a sample ends at
its white level, as a RAW of that camera does. Orientation and crop are applied to the
pixels (a permutation and a window; nothing is resampled) and the file
carries orientation 1. `ImageDescription` holds the negative's JSON with
the plate object. The monochrome counterpart of this export is the
negative TIFF of §6.1 framed the same way, with its mask sidecar.

### 6.4 Output stage

Order (one pass over the f64 planes, driven by a *recipe* that the TIFF
carries as JSON): mix → orientation → crop window (whole pixels of the
upright negative; omitted, the full frame) → size → placing, the strokes
and tone in one step (multiplicative exposure, $L' = L\cdot 2^{p}$, the
local time of each pass, then the paper; §6.5, §6.6) →
sheet (with a size, the file is that sheet turned the picture's way, the
picture fitted into what the black edge and the paper border leave and
centred, the border being the least paper; without one, the picture's
pixels plus the rings) → [deconvolution →] USM → peak → one quantisation →
file. Resizing is separable in
f64. The convolution kernels are stretched by the scale factor when
shrinking; the kernel is a parameter (B-spline default, Lanczos-3,
Mitchell, Catmull-Rom, or area). Area is the overlap of the pixel
rectangles: the mean of the covered samples when shrinking, the sample
held when enlarging, mixed only where an output pixel crosses a source
edge.

Scale compensation of an enlargement uses
$\sigma = k\,s$ print pixels, $s$ the long-side scale and $k$ fitted per
kernel to the 10–90 % ramp of a step (Lanczos-3 0.281, Catmull–Rom 0.275,
Mitchell 0.330, B-spline 0.515; area is 0, a hold rather than a fitted
ramp). USM is
$x + a(x - G_\sigma \ast x)$, masked as in 6.2; Richardson–Lucy inverts
that same Gaussian, 1–10 passes, every pixel, before the USM. At native
size, when shrinking, and for an area enlargement, $\sigma = 0$ and that
pass is a copy. *Peak*, the desktop's sharpening, is a high-pass on the
print after the paper, $x + a\,(x - G_r \ast x)$; the recipe stores $r$ in
pixels of the negative (0.3–8) and $a$ up to 4, and the print applies
$r \cdot s$ with $s$ the long-side scale, so the radius on the sheet may
exceed 8. The desktop measures them
once on the native-size print: short edge profiles across the picture,
the soft ones dropped, the sharpest tenth averaged, and the smallest
$(r, a)$ that bring that edge to MTF50 = 0.35 c/px without the contrast at
0.25 c/px passing 0.70 (`peak.rs`); a picture without such an edge keeps
the default radius and $a = 0$. The radius is then multiplied by the
print's scale; the paper border is left out. A plate is printed by running this pass three times over its three
frames with the same crop, size, paper and two exposures, the lamps
added as stops to the placing of the red and the blue pass, peak with the
one radius on each; the three positives are the channels of an RGB
TIFF (or JPEG) whose profile is a matrix/TRC profile of the projection
primaries (sRGB by default, Adobe RGB 1998 on request). The Adobe RGB
file keeps the paper's gamma 2.2, which is that space's own curve. The
sRGB file is written on the sRGB curve, each value $v$ as the sRGB
encoding of the light $v^{2.2}$ it stands for, under the profile of that
name: the light is the same, and the file is sRGB to a reader that only
assumes it. The desktop's window shows a plate in sRGB in those samples,
by the writer's own rule, and counts $v$ in its histogram. The TIFF has 16 bits a sample, or 8 on request, and a grey
sheet can be written as RGB with three equal channels, in sRGB by the
same encoding, for a print service that takes no greyscale file. The file
still records the one-arc-minute radius
$r_{\mathrm{px}} = 1.15\cdot 10^{-5}\, d_{\mathrm{mm}}\, \mathrm{DPI}$;
that number is not applied. There is no
output for screens: the display's losses are not known to the printer,
and the print is one file.

### 6.5 The paper

The tone is a *paper*, not a curve: a variable-contrast paper exposed in
two passes (split grade), modelled as two emulsion components behind a
straight-line negative. A print has two numbers, the soft and the hard
exposure, in stops of time; there is nothing to draw. What the darkroom
can do to a tone scale (place it, stretch it, compress it, give it a toe
and a shoulder) follows from the two; what it cannot do (a kink, a local
steepening, a zone squeezed to nothing) cannot be said here either.

**The negative** is a straight line of $\gamma_n = 0.6$ (normal
development). A scene value $L$ (grey card 0.18, clip 1) gives the paper,
at an exposure time of $t$ stops,

$$ \log_{10}E = \log_{10}2\,(t - \gamma_n \log_2 L) . $$

A stop of time is worth $1/\gamma_n$ scene stops: the negative has
compressed the scene. The line does not end at the clip: a value above 1
(§6.1) is a denser negative and prints lighter than the clip, towards the
unexposed paper. $L \le 0$ is a clear negative and prints the paper's
black.

**The two passes** each expose one emulsion component, and each component
is a curve of the data sheet of Ilford Multigrade RC Deluxe: the soft pass
(filter 00) is the chart's grade 00, the hard pass (filter 5) its grade 5.
A curve is the silver fraction against the chart's relative log exposure
$x$,

$$ F_g(x) = \frac{D_g(x) - D_{g,\mathrm{base}}}{D_{g,\mathrm{top}} - D_{g,\mathrm{base}}} , $$

with $D_g$ the density of the grade's stroke, read every 0.02 of $x$ and
joined by a cubic that rises wherever the entries do (Fritsch and
Carlson), $D_{g,\mathrm{base}}$ the density of the line before its foot
and $D_{g,\mathrm{top}}$ that of its plateau:

| grade | base | plateau | first entry | last entry |
|---|---|---|---|---|
| 00 | 0.0605 | 2.0799 | $x = 1.62$ | $x = 3.66$ |
| 5 | 0.0590 | 2.0704 | $x = 2.12$ | $x = 3.42$ |

From the plateau on the fraction is 1. From $x \approx 3.6$ the strokes of
both charts climb again, by four pixels at the most, and at that same
exposure whatever the grade, though grade 3 has reached its shoulder at 2.6
and grade 5 at 2.9; that is no part of an emulsion's curve, and the tables
end before it. The first entry is where the stroke stands a hundredth of
the way to its plateau. Below it the chart has less than a stroke's width
between the curve and its base line, and the logit of $F_g$ goes on in a
straight line with the slope it has at that entry, 15.9 per unit of $x$
for grade 00 and 17.9 for grade 5.

The charts are drawings: a pixel is 0.0045 of log exposure and 0.0044 of
density, a stroke 5 px wide. Where the stroke of a grade runs apart from
the others the curve lies within 0.2 px of its centre for half of the
stroke and within 0.6 px for 95 % of it. Where strokes lie on each other
the centre is half a stroke from the edge of the band that is the grade's
own (`paper/multigrade.rs`).

On the exposure axis of the print the two fractions are

$$ a = F_{00}\!\left(x_{00} + \frac{\log_{10}E_s - \mu}{k_{00}}\right), \qquad
   b = F_{5}\!\left(x_{5} + \frac{\log_{10}E_h - \mu}{k_{5}}\right), \qquad
   \mu = \log_{10}E(0.18,\, 0) . $$

**Speed matching.** Each pass alone at $t = 0$ puts the grey card at the
ISO speed point, a density of 0.6 above the base, the fraction 0.3:
$x_g$ is where the chart's curve has it, $F_g(x_g) = 0.3$, at
$x_{00} = 2.1676$ and $x_5 = 2.3700$.

**The range.** The ISO range (ISO 6846) is the log exposure between a
density of 0.04 above the base (the fraction $0.04/D_{\max} = 0.02$) and
90 % of $D_{\max}$. The data sheet gives it to the ten: R 160 for grade
00, R 50 for grade 5. The charts' own curves have 156.9 and 50.3. $k_g$
stretches the exposure axis about the speed point until the range is the
data sheet's, $k_{00} = 1.0196$ and $k_5 = 0.9942$.

**The silver.** The two passes expose the same sheet and share its silver,

$$ \frac{D}{D_{\max}} = 1 - (1 - a)(1 - b) , \qquad D_{\max} = 2.0 . $$

The soft pass, with its long toe, is what the highlights see first; the
hard pass, steep, is what fills the shadows. That is the darkroom's rule
of thumb, and here it is the arithmetic.

**The print value** is the reflectance $10^{-D}$ relative to the base,
with the paper's black taken to the output's black, encoded with the
gamma of the rest of the pipeline:

$$ v = \left( \frac{10^{-D} - 10^{-D_{\max}}}{1 - 10^{-D_{\max}}} \right)^{1/2.2} . $$

Unexposed paper is 1.

**The base exposure** is the pair of times that puts the grey card at
$D = 0.67$ and the clip ($L = 1$) at $D = 0.10$, a textured white, solved
once from the constants above by two nested bisections (the density rises
with either time). What the negative holds above the clip prints between
that white and the unexposed paper: $L = 1.34$ at $v = 0.954$, where the
clip is at $v = 0.900$. The two exposures of a print are stops of time from
that pair. A pair is read as a printer reads it: the grade is the hard
exposure over the soft, the exposure is what both have beyond the pair of
that grade which prints the grey card at $D = 0.67$. The exposure stays
within ±3 stops of that speed-matched pair. The grade is changed in
twelfths of a stop with that mid-grey held (`SplitGrade::graded`), from
00 to 5 at every such exposure, as changing one speed-matched filter for
another does; one filter's time may then stand beyond ±3 stops. The same
stops added to both change the exposure alone.

The print evaluates the paper exactly at every pixel; the desktop reads
it from tables of each pass's exposure, within a thousandth, above the
clip as below it. Beside the
paper, a look (monotone PCHIP through points in $[0,1]^2$
after encoding; `neutral` is pure gamma 2.2, `reference` is fitted from a
grey wedge against a monochrome camera's JPEG) remains for the
measurement pipeline.

### 6.6 Dodging and burning

The local tone parameters are the darkroom's *dodging and
burning*, a list of strokes in the recipe (`burns`): movements of the
hand, or of a card, over the upright negative, in coordinates
normalised to its long side (origin at the centre, $x$ right, $y$ down,
so a stroke is independent of the crop, the straighten and the print
size, and a 90° turn of the picture maps it by $(x, y) \to (-y, x)$),
each with a time in stops $s_i$ and the light it is done under (both
passes, soft alone, hard alone). At a point of the picture the time of a
pass is $T = 1 + \sum_i w_i\,(2^{s_i} - 1)$, clamped at 0, with $w_i \ge 0$
the share of the stroke's time the point received. Times add rather
than stops, as seconds under the enlarger do, so two overlapping
one-stop passes are three times the base, not four. The pass is then
exposed for $t + \log_2 T$ stops and the two passes share the silver as
before; a stroke under one light leaves the other pass as printed, which
is the split-grade burn of the highlights or the shadows alone. Because
the stroke changes the time and not the scene value, a clipped highlight
dodged to $T = 0$ goes to paper white, and a look with a single light is
evaluated at $L/T$. A highlight above the clip (§6.1) is burnt in like
any other tone: $T = L^{\gamma_n}$ on both passes prints the scene value
$L$ where the clip printed, 0.25 stops of time for $L = 1.34$, and what
lies around it comes down with it, each value keeping its distance.

No edge is a line: the lens is a disc of light above the hand, and its
shadow has a penumbra, the lit fraction of that disc past a straight
edge at signed distance $d$, $P(\tau) = (\arccos\tau -
\tau\sqrt{1 - \tau^2})/\pi$, $\tau = d/f$, with $f$ the half-width of
the penumbra, the hand's height above the paper as one number. The
*hand* is a tip, an ellipse with half-axes $r_x, r_y$, turned by an
angle, with such an edge; the weight of a resting tip at a point is $P$
of the point's distance to the outline. Moved along a path at a steady
pace, the share a point receives is the dwell, the path length over
which the tip covered it, in units of the dwell of a pass straight
through the tip's centre in the direction of travel: $w = \int
P\,\mathrm{d}s \,/\, 2h_u$, where $2h_u$ is the integral of the tip's
weight along the central line in direction $u$, the chord when the
feather fits inside the tip (the penumbra is symmetric about the edge)
and more when it does not. So a straight pass through a point gives it
exactly the stroke's stops, a pass that brushes it gives the chord
profile $\sqrt{1 - d^2/r^2}$ across, going back and forth adds, and a
hand set down and not moved is the tip itself. The hand is set down at
the start of the path and lifted at its end, each for half a pass, so a
stroke begins and ends with its stops where a tip only moving would
give them half a chord, and a path of no length is the resting tip
again; a stroke shorter than the tip holds what is under it for more
than a pass, as it would. The path is sampled at a
fixed step from its start, a sixteenth of the smaller half-axis, or of
twice the feather when that is finer, down to a 64th of the half-axis,
the last part shorter than a step as one sample with that part's share,
so the same recipe gives the same print on every machine and a path
that grows keeps the samples it had; a moving stroke's dwell is then
summed once on a grid a sixteenth of the half-axis apart and read
bilinearly, which is within a part of a percent of the sum where the
edge is softer than the grid and softens a harder one by less than a
sixteenth of the tip. The *card* is a straight edge pushed a distance
$\ell$ along its normal: the paper beyond where it ends up had the
light the whole time, the paper behind where it started none of it, and
between them the edge's shadow averaged over the push, in closed form
$w(s) = \frac{f}{\ell}\,[Q((\ell - s)/f) - Q(-s/f)]$ with $Q$ the
antiderivative of $P$, $Q(\tau) = [\tau\arccos\tau - \sqrt{1 -
\tau^2} + (1 - \tau^2)^{3/2}/3]/\pi$ on $(-1, 1)$, $\tau$ below and $0$
above; a card held still ($\ell = 0$) is the edge's penumbra. The
strokes are read through the same affine map as the pixels, so the
fitted print, the desktop's 1:1 window, its preview and its histogram
all show the same stroke.

### 6.7 A photographed film negative

The file may be the negative itself: a film negative on a light table,
photographed (`negative --film bw|colour`; in the window, the film row of
the Development panel). Then the negative of §6.5 is not thought up. The
camera measured the light the film lets through, and that light is what
an enlarger puts on the paper. Nothing is inverted and no curve is drawn:
the planes stay the film's transmission through the separation, the mix,
the enlargement and the strokes, and the paper darkens where more light
arrives.

**The clear film.** One thing has to be known: what the film's base and
fog let through on the three raw channels, $b_R, b_G, b_B$, each a part
of its full scale. The channels are balanced on it,
$[b_G/b_R,\, 1,\, b_G/b_B]$, in place of the white balance (§3.5), so the
colour of the lamp and of the film, the orange mask of a colour negative,
leave with it; and every plane is divided by $b_G$. A value $n$ is then
the transmission above the base, 1 for the clear film, 0.5 for a density
of 0.30. Light beside the film, a sprocket hole, stands above 1 and is
kept (§6.1). The clear film is read from the frame: the block means of
16×16 photosites in the middle of the frame (0.6 of its width and of its
height, so the rebate, the holes and the holder lie outside), blocks with
a saturated photosite left out, and of those on each channel the level
under which 99.5 % lie. That is the thinnest place of the picture, and it
is the clear film when the picture has a shadow without detail. Where it
has none the print comes out a little dark and the time puts it right; a
measured base (`--film-base r,g,b`, or a click on the rebate in the
window, the mean of 32×32 photosites) is exact.

**Black and white.** The film holds no colour. What the channels still
differ by is noise, so $\hat C_1$ and $\hat C_2$ are set to zero: the
negative is $\hat L$ at the sensor's full resolution, whatever the mix.

**Colour.** A colour negative (C-41) has three layers, and through a
camera's channels they do not have one contrast. The density range above
the clear film of four negatives by four photographers, as the channels
read it and after the matching below. The figures are measured on RAW
files their authors shared on discuss.pixls.us under CC BY-SA 4.0, and
are not a data sheet's; a row is named after its author. The set is
twelve such files, ten of them Bayer, and is not in the repository:

| film | red | green | blue | red, matched | green | blue, matched |
|---|---|---|---|---|---|---|
| jjbraun | 0.59 | 0.71 | 0.83 | 0.69 | 0.71 | 0.69 |
| europlatus | 0.70 | 0.84 | 1.05 | 0.83 | 0.84 | 0.87 |
| hpbirkeland | 0.72 | 0.84 | 1.01 | 0.85 | 0.84 | 0.84 |
| clennep | 0.32 | 0.43 | 0.59 | 0.38 | 0.43 | 0.49 |

A colour paper has three emulsions made for that. This paper has one, so
the film is matched: each channel is raised to the power $1/\kappa_c$,
$\kappa = (0.85,\, 1,\, 1.2)$, its density divided by the contrast of its
layer, and the three stand as one film of the green layer's contrast. The
two constants are the whole colour model. Three of the four films agree
on them; the fourth, a thin negative, has a red layer flatter still and a
blue one steeper, and keeps a part of that. The plate (§7.3) of a colour
negative is always the three channels: a camera's matrix and the Wratten
glasses are made for the light of a scene, and behind the film there are
three dyes. With one pair of exposures and the two lamps it is a colour
print. Without the plate the same film prints in black and white.

**The paper under the film** gets, at an exposure time of $t$ stops,

$$ \log_{10}E = \log_{10}2\,(t + \log_2 n + s_f) , \qquad
   s_f = \frac{0.10}{\log_{10}2} - \gamma_n \log_2 L_{\mathrm{I}} = 4.22 . $$

The constant lays the film where the model's negative lies: the film's
speed point, a density of 0.10 above the clear film, passes the light the
model's negative passes for Zone I, $L_{\mathrm{I}} = 0.18 \cdot 2^{-4}$.
A film exposed at its speed and developed to $\gamma_n$ prints at the
base exposure as the scene itself would. The paper, its two passes and
their times are those of §6.5. No light is unexposed paper; the black
edge of the sheet is what the clear film prints, not the paper's black.
A stop of placing and a stop of a lamp remain stops of the scene: the
factor on the planes is $2^{-\gamma_n s}$, a lighter scene being a denser
film. The strokes of §6.6 are times, and need nothing.

**The reading.** A real negative is thin or dense, flat or hard, and the
base exposure prints few of them well. The development reads the negative
as a darkroom analyser does: block means of 8×8 pixels in the middle of
the plane, the level under which 1 % of them lie as the dense place, the
level above which 1 % lie as the thin one. The pair of exposures is the
grade whose range is the negative's and the time at which the dense place
prints at a density of 0.04 above the base and the thin one at 90 % of
$D_{\max}$, the two ends of the ISO range (§6.5), on twelfths of a stop.
A negative flatter than grade 5 or longer than grade 00 gets that grade
and misses both ends by the same exposure. Of a colour negative's plate
each of the three frames is read; the pair is the green frame's, and the
lamps are $\log_2(m_c/m_G)/\gamma_n$ stops for red and blue, $m$ the
geometric mean of a frame's two places, to a hundredth and within ±2
stops. Of the ten Bayer files of the set one is the bare light table and
is refused, and one holds parts of three frames and an opaque bar of the
holder, which the reading takes for its densest place until the picture
is cropped.
The other eight read density ranges of 0.43 to 0.84 and grades from 2½
to 5. The lamps are within 0.07 stops of zero for the first three films
of the table, 0.18 for the fourth, and +0.48 on both for a film whose red
and blue layers are both flatter than its green. The reading is written
into the negative's description, and `print` starts from it when nothing
else is said (`--paper auto` says it). It is a place to start from, as
any pair is: a print is judged by looking at it.

### 6.8 Spotting

A film on a light table carries what lay on it: dust, a hair, a scratch.
In the darkroom such a place is spotted out on the print with a fine
brush. Here it is taken off the negative, before the mix (§5), so it is
gone under every filter, on every paper and in every crop (`spots` in
the recipe; in the window, the *Spotting* brush). A spot is the brush set
down once or drawn along a path: a diameter, at most 0.02 of the long
side, and points on the upright negative in the coordinates of the
strokes (§6.6). No frame is searched for dust: a place is spotted because it was
painted. The development chooses the medium. Neither film nor digital
spotting changes the raw file.

**Adaptive single clicks (28C).** New single clicks carry `adaptive: true`.
With a diameter of 14–42 sensor pixels the same estimator handles digital
colour, digital monochrome and both kinds of film. Paths, other sizes and
spots without the marker use the conventional methods below. An older
reader that rejects unknown fields cannot open the new marker.

The estimates use a 257 × 257 window of the original, reflected at the
image edges. A common scale includes negative values and highlight
headroom. Only the model inputs and intermediate estimates are expressed
in 16-bit sRGB. No print curve or inversion enters the calculation.
Two conventional reconstructions supply candidate colour and gradients.
A transmission fit tests whether the grain under a shadow can be kept.
Otherwise a residual estimate is checked against local contrast and
its agreement across eight views. A learned blend combines those
estimates with the original and two local repairs.

Two contour estimators locate compact defects and narrow scratches.
If the strongest plausible centre is slightly displaced, the brush
computes a second repair there. Tone and fine detail are combined
separately, accounting for the covariance of the two grain patterns.
Elongated residuals can take texture from a nearby patch. A fine line
in the subject can still be mistaken for a defect. A click is not a
guarantee of improvement.

The radius used for inference is rounded to the nearest pixel. Writes
are limited to its intersection with the actual painted circle and skip
pixels changed by earlier repairs. Only the resulting differences are
applied to the original linear samples. The four fixed networks run
locally in Rust; neither a network service nor a Python runtime is used.

**Conventional single speck on film.** For one click 4.5 to 24 sensor pixels
across, the ring limits the repair; it is not the outline of the dust.
The widest fit is 23.5 pixels across, also for the default 24-pixel ring.
The brush looks for a nearby peak of either sign in optical density at
five scales. On a 32 × 32 patch it fits a soft ellipse against the
spectrum of the grain measured around it. The three colour channels
give a second estimate of the contrast common to them. Where the
film still shows through, the brush can subtract density; where detail
is lost it can borrow structure and grain. It can also leave the
picture alone. A second fit sized to the peak is used only if the two
corrections agree in sign and shape and stay close to that peak.

The fit reads the original scan. Neighbouring peaks limit which samples
belong to the speck. Of those, only samples inside the painted circle
not already corrected by another centre may change. If two corrections
would claim the same sample, the first has it: reversing their order can
give a different picture.

**Repeated clicks, digital and film.** Between drawn strokes, the brush
keeps one click per sensor pixel. The same diameter keeps the first
position, even if the pointer shifts within that pixel. A new diameter
replaces that click in its original place in the sequence. The old
repair comes off before the replacement is computed, including when
the new ring is smaller. The window does this before recording history
and the developer also does it when reading a recipe. A drawn stroke
starts a new sequence; old grouped film recipes are exempt.

**Opaque dust and damaged emulsion.** A dense fleck can hide the grain entirely.
For a small click on film the brush first compares the centre
with a four-pixel ring outside the brush, in log transmission. A strong peak
is at least 0.35 away from the median and 0.15 beyond the 3rd or
97th percentile on its side. A single sample separated from all eight
neighbours by more than 0.25 in the same direction is repaired alone.
Otherwise the brush follows the connected mark of that sign
out to the local noise level and includes a pixel of its shoulder, still
within the brush. It requires at least four samples above half height.
On silver film a strong dust shadow goes directly to the patch search
only for a dense plateau: a peak of at least 1.3 with at least a third
of the half-height core above 85 % of the peak.

For a rounded shadow on silver film the brush first checks the proposed
density fit without applying it. This check requires a peak at least
0.15 and four local standard deviations above the median, and at least
0.06 beyond the 97th percentile. The spread is estimated as 1.4826
times the median absolute deviation. If at least four samples and at
least an eighth of the core remain more than 0.04 and four such
deviations above the median, the brush uses the patch search instead.
Otherwise it keeps the fit and the grain that survived the shadow.
A previous repair at a different centre is protected in both cases.

For those marks, and for paths and other diameters on colour film,
the brush uses the patch search below. It compares log transmission,
expressed as luminance and, where available, two colour differences.
The paper grade, lamps and chosen print process play no part in the search.

**Paths and other diameters on black-and-white film.** What was painted is replaced by film of the same frame, and the hand
does not choose it. The ring of film around the painted place is
compared, as densities (the logarithm of the luminance, in which the
grain of a film is of one size in its thin and its dense parts), with
the ring around every place within reach, six diameters and at least 24
pixels, and the place whose surroundings agree best is taken. An edge
that runs under the dust is continued, because only a place on that
edge has a ring that agrees. The film moves with its grain; nothing is
blurred into the hole. It is a little lighter or darker than where it
goes: that ratio is read on the ring, smoothed until it holds no grain,
carried across the hole as the harmonic surface, and the film is
multiplied by it. This is the healing brush of Georgiev (2004), after
Pérez et al. (2003), with the source found and not given. The join is
not the painted outline but the closed line around the hole, within the
ring, along which the two films differ least, so dust that was not quite
covered lies inside it; everything inside the join is replaced.

The ring is not always film alone. A brush set down a little beside the
speck leaves dust on it, and something may end on the ring that the film
moved in does not hold. A density on the ring that fewer than 0.2 % of
the film within reach share, to within 0.15, is left out of the
comparison. The ratio is read only where the two films are the same
film: a plane is laid through the differences on the ring, and a place
further from it than three times their spread is left out. What is moved
in is held between the thinnest and the densest sample of the two films,
so a spot does not widen the range of the negative (§6.1). Everything is
decided on the luminance, and the
same film is then moved in all three planes of the separation: a spot
does not depend on the mix, the plate or the lamps.

These strokes run in order. The join may not change an earlier repair
outside the new stroke. Film spots already saved by 0.99.36 or earlier
retain the old method: neighbouring spots are solved together, and
everything painted in the group is excluded as a source. New film
strokes carry `"ordered": true` in the recipe and follow the older
groups without refitting them. Earlier versions reject that new field.
The description counts the strokes (`spots`).

Those samples are film from elsewhere in the frame, scaled. A place with no
film within reach, a frame smaller than the reach or painted all over,
is closed from its rim alone and has no grain if a rim exists.

**Digital picture.** Each stroke works on the picture the preceding
strokes left. Only pixels under the new stroke can change, even when it
crosses an earlier repair. Cover the whole mark, including any coloured
fringe, in one stroke: a later stroke cannot tell an earlier one what to
avoid. A sample under the current stroke is neither a clue nor a source,
even on the smallest image of the pyramid. The comparison uses the square root
of the luminance and the two signed colour planes scaled with it. Two
colours of equal luminance can therefore carry an edge across the brush.

A translation that matches the rim all round can continue a fine line
or a repeating pattern. Otherwise the search goes from coarse to fine.
Across a narrow scratch, matching profiles on opposite sides give a
direction to start from. For a thin line that can be followed over
three clear rows or columns on each side, a cubic curve joins the
two ends with their measured slopes. For a wider gap, the brush can
follow a soft line over six rows on each side. It checks both profiles
and their slopes, then carries the measured shoulders along the curve.
If a broad isolated line has no sharp peak, the brush measures its
centre of contrast on two five-pixel rings around a round hole. Only
when the directions and profiles at both ends agree does it interpolate
between the two profiles along the chord.
Overlapping 7 × 7 patches try the offsets of
their neighbours and search around the best one in shrinking steps
(after Barnes et al., *PatchMatch*, 2009). The sequence is fixed.
The cost allows a change in illumination and penalises loss of texture.
The patches vote on the colour. At full size a screened Poisson solve
fits the gradients to those votes with the original rim held fixed.

**Fine texture in the patch search.** Averaging unrelated
patches can give the right colour and still leave a visibly smooth disk.
Where a single translation has not already matched the contour, the
brush looks for one intact piece of texture. On a five-pixel collar
it measures first and second differences in both directions, keeping
luminance and colour separate. It compares those energies with the
interior of each candidate and checks the colours against both the rim
and the provisional repair. The whole translated footprint must be clear.
For a close match, that one source supplies the gradients in every
available plane, including on a monochrome sensor. The amplitude ratios
adjust the luminance and colour gradients separately, limited to 0.8–1.25.
Inside the repair the screen term also includes the source's fine
detail relative to its four neighbours. The gradient across the boundary
to the original is not boosted. Without a close match
the gradients come from individual patches as before.

Where no whole patch fits, the estimate comes from the
surrounding samples alone. Long strokes are solved in tiles with context
on all sides.

The window and the command line replay strokes in recipe order. Undoing
the last stroke restores the samples underneath it. Removing a stroke in
the middle replays the ones after it on the changed picture. Nearby digital
spots saved by 0.99.36 may therefore look different on reopening: that
version could solve them together. The stored points and diameters have
not changed. Reopening a digital or ordered film recipe recomputes
the repair with the current brush. `print` from a
developed negative does not spot: the spots are the development's.

**Reproducing the checks.** Run `cargo run --release --locked -p mimizan-core
--example spot_quality` (append `-- --detail` for individual cases).
For each of four media, three fixed seeds, five backgrounds and five
defects give 75 paired first-click tests. The program reports linear
error on the damaged pixels, changes elsewhere inside the brush, gradient
errors at the two outlines and the difference in texture strength.
Matching texture strength is not the same as recovering the lost samples.
The fixtures are controlled patterns, not a ranking against other software.

The claim about the negative rests on §§2–4 and does not depend on
§§6.4–6.8; it is not made where a spot lies. The paper, the strokes, the
film and the spots are a second piece of work built here (§1.1): a model
of the darkroom's sensitometry, fixed, with two exposures and the hand
as its only controls.

---

## 7. Evaluation

### 7.1 Benchmark

Kodak set (24 pictures). 8-bit sRGB → linear → RGGB mosaic → 16 bit. The
same samples go to Mimizan (`separate`, native mix) and, as a minimal CFA
DNG (ColorMatrix1 = XYZ→sRGB, AsShotNeutral 1,1,1), to libraw 0.21 (VNG,
PPG, AHD, DCB, DHT, AAHD) and RawTherapee 5.11 (fast, VNG4, AHD, EAHD, HPHD,
DCB, LMMSE, IGV, AMaZE, RCD); bilinear is computed in-house. The tables
below name the best of these sixteen: LMMSE (RawTherapee). Their RGB is reduced
with $(R + 2G + B)/4$. Ground truth is the same luminance of the linear
source. PSNR on sRGB-encoded 0..255 values, 16-px border excluded. Converter
chains were verified on a smooth synthetic picture (every method ≥ 59 dB:
no tone curve, scaling or offset is left in the external path).

Adobe DNG Converter 18.7 for Windows reads that same DNG and, with `-l
-u`, writes a linear DNG: three channels of 16 bit from black 0 to white
65535, the size of the mosaic, uncompressed. The luminance is
$(R + 2G + B)/4$ of that picture, and the comparison of the plate is the
picture itself. The converter has no setting for sharpening or noise reduction.
Enhance, the separate step Lightroom and Camera Raw offer, was not
measured. A smooth picture through this path comes back at 100.0 dB of
luminance and 96.8 dB of colour. Shifted by a pixel, each of the 42
pictures scores lower than unshifted. It is drawn on the pages and it is
not one of the sixteen.

The pictures are the Kodak pixels as they are.

### 7.2 Determinism

The scores are §7.4. Results are bit-identical between the machine's full
thread pool (16 on the test machine) and a pool of 3 threads
(`separation_is_deterministic_across_thread_counts`).

### 7.3 The three-colour plate

The mixing rule of §5 gives, for the pure weights (1,0,0), (0,1,0) and
(0,0,1), the three colour separations themselves:

```
R̂ = L̂ − Ĉ1' + 2Ĉ2'      Ĝ = L̂ + Ĉ1'      B̂ = L̂ − Ĉ1' − 2Ĉ2'
```

each the full-resolution luminance plus a band-limited chrominance, each
pixel a weighted sum of measured photosites, the three in register by
construction. Three such mixes through a set of taking filters (the
camera's matrix towards the output primaries, inverted and row-normalised;
or Wratten 25/58/47 in front of the panchromatic emulsion, the camera
file's response or the native one, never the mix; or the bare channels;
or one of five looks, the camera's set with a fixed table in front of it), printed through one paper with one pair of exposures and three
lamps, are Prokudin-Gorsky's additive process on the separation. No
demosaicing enters; the drawing of the colour print is the drawing of the
negative, and the colour resolves to the carriers' band limit, about
0.25 c/px, like the red layer of a tripack film.

CPSNR on sRGB-encoded values, Kodak set, channels filters, the plate of
§7.4: 34.71 dB on the pictures as they stand, against LMMSE 39.42, ahead
of all sixteen on none of 24. Green is the strongest channel. It is
`L̂ + Ĉ1'`, not interpolated; the blue is the weakest, as it is on the
mean for every one of the sixteen. Method, file format and limits are in
`docs/PLATE.md`.

### 7.4 The separation

The parameters are the default set of §4.5. A Bayer file opens on this
set. The comparison pages draw that set beside the original.

Mean luminance PSNR (dB) on the 24 pictures as they stand. Ahead is the
number of pictures at or above every one of the sixteen demosaicers.

| separation | ahead | best of 16 |
|---|---|---|
| **39.18** | 0/24 | LMMSE (RT) 43.09, AMaZE 40.72, IGV 40.27, HPHD 40.00, DCB (RT) 39.79 |

Five of the sixteen are ahead on the mean: LMMSE, AMaZE (40.72), IGV
(40.27), HPHD (40.00) and DCB (RT), which is 0.61 dB ahead. The
separation is ahead of the other eleven, RCD (38.48) and DHT (38.30)
among them. Adobe DNG Converter sits at 39.66, 0.48 dB over the separation
and 0.13 dB under DCB. It is above the separation on 16 pictures and
behind it on 8, and on kodim02 it is above every one of the sixteen.
kodim19, the fence, is 38.76. On the same pictures the pixel-sharp set
is 39.39 dB.

The plate is the weighted sum of §7.3, the channels as they are, before a
negative channel is lifted. CPSNR and the three channels, sRGB 0..255, a
border of 16 px.

| CPSNR | R | G | B | ahead |
|---|---|---|---|---|
| **34.71** | 35.57 | 38.93 | 32.31 | 0/24 |

The plate remains behind LMMSE (39.42), ahead of all sixteen on none of
the 24. Adobe DNG Converter is 36.79 (R 36.78, G 38.19, B 35.88), 2.1 dB
over the plate and above it on all 24, 0.3 dB over AMaZE and above it on
13, and 2.6 dB under LMMSE.

The guarantees of §4.6 are unchanged. The bands choose which measured
estimate is kept. Every pixel is still a sum of measured photosites.

### 7.5 McMaster

The same measurement on the 18 McMaster pictures, 500×500, as published
by Zhang, Wu, Buades and Li, Journal of Electronic Imaging 20(2),
023016, 2011. Each picture is linearised, sampled through an RGGB mosaic
and quantised to 16 bit, as it stands: no blur, no extra scale. Border
16 px. The pictures themselves are not in this tree.

Luminance `(R + 2G + B)/4`, sRGB 0..255. The number is the mean over
the 18 pictures.

| Method | PSNR |
|---|---|
| RCD (RawTherapee) | **38.94** |
| DCB (RawTherapee) | 38.57 |
| AMaZE (RawTherapee) | 38.50 |
| AAHD (libraw) | 38.38 |
| AHD (libraw) | 38.29 |
| Adobe DNG Converter 18.7 | 38.18 |
| **separation** | **38.10** |
| PPG (libraw) | 38.05 |
| VNG (libraw) | 37.69 |
| EAHD (RawTherapee) | 37.65 |
| AHD (RawTherapee) | 37.60 |
| DCB (libraw) | 37.43 |
| fast (RawTherapee) | 37.15 |
| DHT (libraw) | 36.80 |
| LMMSE (RawTherapee) | 36.75 |
| HPHD (RawTherapee) | 36.72 |
| VNG4 (RawTherapee) | 36.02 |
| Bilinear | 34.76 |
| IGV (RawTherapee) | 34.59 |

The separation is 0.8 dB behind RCD on the mean. Adobe DNG Converter is
0.1 dB over the separation and 0.8 dB under RCD. On the same pictures
the pixel-sharp set is 37.72 dB.

The plate is the weighted sum of §7.3, the channels as they are.
CPSNR, sRGB 0..255, the same border. The number is the mean over the
18 pictures. The plate is 1.4 dB behind DHT on the mean. Adobe DNG Converter is 0.6 dB
over DHT. The rows of the demosaicers are what the comparison page draws.
The means of the other eleven are not in this record.

| Method | CPSNR | R | G | B |
|---|---|---|---|---|
| Adobe DNG Converter 18.7 | **34.63** | 33.61 | 38.92 | 33.70 |
| DHT (libraw) | 34.00 | 32.81 | 37.27 | 33.80 |
| RCD (RawTherapee) | 33.93 | 33.11 | 38.89 | 32.74 |
| LMMSE (RawTherapee) | 33.58 | 32.31 | 36.44 | 33.53 |
| AMaZE (RawTherapee) | 33.17 | 31.94 | 38.80 | 32.24 |
| DCB (RawTherapee) | 32.98 | 31.87 | 39.14 | 31.89 |
| **the plate** | **32.63** | 33.88 | 37.56 | 29.91 |

## 8. Implementation notes

- All arithmetic in f64; the mosaic and all estimates are full planes.
- Convolutions sum their taps in fixed index order $t = 0 \dots N-1$; 16
  outputs are computed together in registers (lanes), the column pass in
  bands of 32 rows × 512 columns so the source rows stay in L2.
- The carriers ($\pm 1$) are applied while filling a row or as row signs in
  the column pass: two row passes and three column passes serve the three
  chrominance estimates instead of three modulations and six passes;
  bit-identical to the plain reference (`fused_demodulation_matches_reference`).
- Parallel reductions (grey world, convergence tests) are formed per row
  and added in row order.
- The second differences of the tensor (§4.3) clamp their neighbours at
  the frame edge ($x \pm 1$ held at 0 and $w - 1$) instead of mirroring;
  the Gaussian passes that follow mirror as every other convolution does.
- The defect test forms the median only for pixels outside the neighbour
  range (identical result, no per-pixel sort).
- Allocator: mimalloc (glibc returns 200-MB blocks to the kernel at once and
  every new plane paid its page faults again).
- The plate (§7.3) is three calls of the mixing step of §5 on one
  separation, nothing in the separation changes. The taking filters are
  three weight triples on the balanced channels (`plate.rs`): `camera`
  inverts `xyz_to_cam · rgb_to_xyz` after normalising each row so every
  camera channel sees the output white as 1 (the as-shot balance of §3.5
  therefore stays the only white balance); `wratten` multiplies the
  panchromatic weights by the transmissions of Wratten 25/58/47; `channels`
  is the identity. The looks `standard`, `vivid`, `documentary`, `album` and
  `bleach` are `camera` in linear sRGB with a fixed 3×3 table in front of
  it, every row summing to one, stated in the output primaries and
  row-normalised again; they are weights like the others, and grey stays
  grey. Without a camera matrix `camera` and the looks fall back to
  `channels`.
- The plate file is one 16-bit linear grey TIFF with the three mixes
  stacked, blue, green, red from the top, in sensor orientation, and a
  `plate` object in the JSON description (frame order, frame height, filter
  set, weight triples). Any viewer shows it as the three-frame plate; the
  monochrome print path prints it as a contact copy. The mask sidecar is
  one frame for all three.
- `print` recognises the `plate` object and runs its one pass three times
  (`render_plate`) with the same layout, crop, paper and the two exposures;
  the lamps are added as stops to the paper exposure of the red and blue
  pass (`recipe.place += lamp`), nothing else differs between the passes.
  Peak (the high-pass of the print) runs on each positive with the radius
  measured on the monochrome mix, so the three positives share one
  sharpening and stay in register.
- The output is an RGB TIFF (16 bit, or 8) or JPEG whose primaries are
  the projection filters, sRGB by default, Adobe RGB (1998) on request
  (its transfer curve is the gamma 2.2 of the paper encoding); the
  embedded profile is a matrix/TRC display profile with D50-adapted
  colorants (`icc.rs`), built the same way as the grey profile. The sRGB
  file is encoded again on the sRGB curve when it is written
  (`print::write_as`) and its profile, `sRGB IEC61966-2.1`, carries that
  curve as a parametric curve; the Adobe RGB file's profile is named
  `compatible with Adobe RGB (1998)`, the wording Adobe asks for on a
  profile that is not its own.
- The desktop treats the plate as a re-mix of the resident separation
  (`ViewParams.plate`): the fitted view, the 100 % view and the print box
  carry an RGB buffer next to the grey one and go through the same tone
  table (the 16-bit codes up to 1, then steps of 1/8192 up to 9, the
  paper itself beyond); the print histogram stays the monochrome mix's,
  with the three channels as outlines over it. The negative histogram
  counts the samples of the negative's file, over its range (§6.1). The plate is the desktop's
  second process, switched in the Enlarger's title: the taking filters and the
  primaries stand in the Enlarger where the mix stands, the lamps are two
  sliders under the paper's exposures, and the contact sheet shows slides. Plate
  and lamps are part of the development the history undoes; the recipe
  beside the RAW carries them (`plate`) and the mix (`mix`), and `negative
  --recipe` and `print --recipe` read the same file.
- Without `--plate` the plate code is not entered: the monochrome
  negative is the one mix of §5, and the only trace of the colour matrix
  is the `xyz_to_cam` entry in the metadata where the file has one.

---

## 9. Limitations

- The information loss of the method is the luminance inside the chroma
  pass bands; it shows as a faint periodic residue on achromatic Nyquist
  texture. The directional estimator, the coherence ring and the base-band
  tensor shrink that region; what remains inside the chroma bands no
  linear filter returns, and the method does not fill it with a model of
  the picture, as a demosaicer's colour-difference prior would at the
  price of computed pixels.
- The Kodak figures are §7.4. Real sensor noise at the sensor's pixel
  count has not been measured on this set.
- Filter transmissions are approximations; a measured variant would be
  fitted like the monochrome weights.
- The noise model defaults describe a 24-MP camera at base ISO; the defect
  rule's model-free fallback keeps it safe.
- Only 2×2 CFAs. An X-Trans mosaic has its carriers at other positions, with
  more copies, and that demosaic is a different algorithm,
  [PAPER-XTRANS.md](PAPER-XTRANS.md). This path still refuses the RAF.
- The plate's colour is the chrominance of the carriers and resolves to
  their band limit, about 0.25 c/px: half as fine as the drawing. On a
  print that is the red layer of a tripack film; on a pixel-sharp chart it
  costs CPSNR against the edge-directed demosaicers, which place
  colour at the pixel (§7.3). The figures are §7.4.
- The Ĉ1 leak on diagonal colour alternation at 3–4 px period, which the
  monochrome negative showed as grey beads, is false colour on the plate.
  Same cause, same answer: nothing is reconstructed there.
- The chrominance carries low-frequency colour noise, colour mottle like
  dye clouds (§5.1). No noise reduction, as a matter of principle; the
  plate's chroma noise has not been measured.
- Above the colour ceiling (§5.5) the plate carries only the colour that
  is still measured: a burnt-out neutral is a neutral in all three and
  goes towards paper white, and a channel that goes over the ceiling
  alone is held there and pales
  towards white with its excess, where a brighter colour would have been
  true. The ceiling stands where the file's white level puts it; a white
  level set below the sensor's real clip lowers it. There is no highlight
  reconstruction.
- What the negative holds above 1 (§6.1) is the light of the channels
  that had not stopped, not the scene's: with green full, the luminance
  there rises a quarter as fast as red or blue does, and where all three
  are full it is one flat level. A burn brings the sky around the sun
  down with its gradation, and in the plate without its colour; the sun's
  disc is there as an outline only if a channel still measured across
  it. At the hard edge of a burnt-out area the estimate can overshoot
  the area's level; up to 0.18.15 the clip at 1 hid that, now it may
  show as a fine lighter rim under a strong burn.
- Adobe DNG Converter 18.7 was measured on the pictures as they stand,
  through the same mosaic DNG as libraw and RawTherapee. Enhance in
  Lightroom and Camera Raw was not.
- On film, a small click can miss weak dust or mistake detail for dust.
  For longer strokes on black-and-white film, Spotting (§6.8) finds film whose surroundings agree with the ring
  around the dust. On an irregular texture that has no like place within
  reach, the film moved in is the nearest match and can be seen for what
  it is; a thin line that bends under the dust is continued straight or
  not at all; a fringe of colour wider than the brush stays. On a
  digital picture or colour film, unique details such as letters cannot be recovered
  from their surroundings; tight curves may kink and texture may soften.
- A photographed film negative (§6.7) is printed with two constants for
  the contrast of a colour negative's layers, found on four films. A film
  that does not follow them, expired or cross-processed, keeps a cast that
  changes with density, and the two lamps take only its middle. The clear
  film read from the frame is the thinnest place of the picture, not the
  rebate. The development reads the middle of the frame; a holder or a
  second frame there is read with the picture, and the window's measure
  reads the crop instead. A negative photographed through its base is
  mirrored, and there
  is no mirror yet; the contact sheet shows such a file as the
  negative it is.
- The plate has two lamps and nothing else: no saturation, no hue, no
  per-channel curve. The filter transmissions of `wratten` are the same
  approximations as the monochrome weights; the `camera` matrix is the
  maker's, not measured.

---

## References

- D. Alleysson, S. Süsstrunk, J. Hérault, "Color demosaicing by estimating
  luminance and opponent chromatic signals in the Fourier domain", CIC 2002;
  "Linear demosaicing inspired by the human visual system", IEEE Trans.
  Image Processing 14(4), 2005.
- E. Dubois, "Frequency-domain methods for demosaicking of Bayer-sampled
  color images", IEEE Signal Processing Letters 12(12), 2005.
- J. F. Kaiser, "Nonrecursive digital filter design using the I0-sinh window
  function", ISCAS 1974 (the $\beta$ and $N$ formulas of §4.1).
- W. H. Richardson, "Bayesian-based iterative method of image restoration",
  JOSA 62(1), 1972; L. B. Lucy, Astron. J. 79, 1974.
- P. Pérez, M. Gangnet, A. Blake, "Poisson image editing", ACM Trans.
  Graphics 22(3), 2003; T. Georgiev, "Photoshop healing brush: a tool for
  seamless cloning", ECCV Workshop on Applications of Computer Vision,
  2004 (the harmonic correction of §6.8).
- ISO 6846:1992, "Photography — Black-and-white continuous-tone papers —
  Determination of ISO speed and ISO range for printing" (the speed point
  and the range of §6.5).
- Ilford Photo, technical information for Multigrade RC Deluxe paper (the
  characteristic curves; grade 00 is the soft pass of §6.5 and grade 5 the
  hard pass).
- D. Bojovic, `docs/whitepaper_v1.pdf` (the original idea). Where this text
  and the code disagree, the code and its tests are right.

---

## Appendix A. The superseded block mask (`--mask adaptive`)

Kept as an option and documented because it is the honest account of a
failed design. Blocks 64×64, step 32, 2-D Hann, 2-D FFT in f64, block mean
removed before the window. Per block and carrier $k \in \{C_1, C_{2a},
C_{2b}\}$, from the block spectrum $M(f)$ of $m$ (sup-norm distances, matching
the square pass band):

| Region | Distance to carrier | Role |
|---|---|---|
| core | $\|f - f_k\|_\infty < 0.05$ | always chrominance (block hue, colour edges) |
| band | $0.05 \le \|f - f_k\|_\infty < 0.15$ | contested: $P_C = \sum \|M\|^2$ |
| ring | $0.15 \le \|f - f_k\|_\infty < 0.35$ | luminance evidence: $P_L = \sum \|M\|^2$ |

Expected noise energy per bin $N_{\mathrm{bin}} = \mathrm{Var}_{\mathrm{block}} \sum w^2$
(3.3, per-channel block means), $n_C, n_L$ bins per region:

$$ E_L = \max(P_L - n_L N_{\mathrm{bin}} - 3 N_{\mathrm{bin}} \sqrt{16\, n_L},\ 0), \qquad
   E_C = \max(P_C - n_C N_{\mathrm{bin}} - 3 N_{\mathrm{bin}} \sqrt{8\, n_C},\ 0), $$

$$ M_k = \begin{cases}
   0 & E_L = 0 \\
   1 & E_C = 0 \\
   \min\!\Big( \min(1,\ 0.3\, E_L / E_C)^2,\ \sqrt{n_C N_{\mathrm{bin}} / (E_C - 0.3\, E_L)} \Big) & \text{otherwise}
\end{cases} $$

(The factors 16 and 8 are the measured excess fluctuation of Hann-windowed
Bayer noise sums over independent $\chi^2$ bins; 0.3 is the share of ring
energy a $1/f^2$ edge spectrum puts into the band and the core,
$\int_{0.35}^{0.5} f^{-2} / \int_{0.15}^{0.35} f^{-2} \approx 0.225$, with
some slack; for the band alone, 0.35 to 0.45, it is 0.167. The square-root
cap applies only where $E_C > 0.3\,E_L$; otherwise it is 1 and $M_k = 1$.)
Blocks with more than
25 % saturated photosites get $M_k = 0$. The block grid is eroded with a
3×3 minimum, then bilinearly interpolated to pixels (clamped outside the
outermost block centres). Each chroma estimate is split into core (low-pass
at 0.05 c/px, computed at half resolution) and band:

$$ \hat C_k' = g_k \hat C_k + (1 - g_k)\, \mathrm{Core}(\hat C_k), \qquad
   g_1 = 1 - M_1, \quad g_{2a} = g_{2b} = \max(\rho_a, \rho_b), \qquad
   \rho_a = 1 - M_{2a}, \quad \rho_b = 1 - M_{2b}, $$

(both $C_2$ copies are opened with the *same* gain, the larger of the two,
so that the copy the other one vouches for is not narrowed; $\rho_a, \rho_b$
then weight the combination:)

$$ \hat C_2' = \frac{\rho_a \hat C_{2a}' + \rho_b \hat C_{2b}'}{\rho_a + \rho_b} \ (\rho_a + \rho_b > 10^{-9}), \quad
   \text{else } \tfrac12 (\hat C_{2a}' + \hat C_{2b}'), $$

and $\hat L$ as in 4.2 with the primed estimates. It keeps carrier energy
it classifies as texture. An optional
Gauss–Seidel cross-term loop (subtract the other carriers' current estimates
before demodulating each one; stop at relative change $< 10^{-4}$ or at
the round cap) changed no figure beyond the fourth
decimal and doubled the run time; default one round.

## Appendix B. Reproduction recipe

```
input:  raw CFA array, black/white levels, CFA phase (ε, a, b), as-shot WB
1.  m := (raw − black) / (white − black)                      §3.1
2.  sat := raw ≥ white·0.98, dilate 2 px                       §3.2
3.  defect rule on same-phase 8-neighbourhood, σ(s) of §3.3;
    count always, replace only with --repair-defects            §3.4
4.  m := m · k_c  (k_G = 1, as-shot normalised to G)           §3.5
5.  kernels: Kaiser-sinc, Δf 0.25, A 45 dB, 11 taps, DC/Nyquist-corrected,
    fc = 0.116 (C1 n), 0.095 (C2 n), 0.284 (C1 w) and 0.26 (C2 w),
    0.25 (r), 0.35 (t);
    every Gaussian: half-length ⌈3σ⌉, at least 1, reflect-101;
    G σ 4.5 px, tensor G σ 0.75 px                                  §4.1
6.  C2a := LPn,x LPw,y (a·sx·m);  C2b := LPw,x LPn,y (b·sy·m)
    C1H := LPn,x LPw,y (ε·sx·sy·m);  C1V := LPw,x LPn,y (ε·sx·sy·m)
    m0 := LPt,x LPt,y m  (fc 0.35);  Jxx := Gt*(∂²x m0)², Jyy := Gt*(∂²y m0)²
    t := Jyy / (Jxx + Jyy)  (0.5 where the sum ≤ 10⁻¹⁸)
    wH := G*C2b²·t^1.375 / (G*C2a²·(1−t)^1.375 + G*C2b²·t^1.375)
         (0.5 where the denominator ≤ 10⁻¹⁸)                        §4.3
7.  rA := LPr,x LPr,y(a·sx·m) − LPn,x LPn,y(a·sx·m);  rB likewise with b·sy
    κ := clamp(G*(rA·rB) / sqrt(G*rA² · G*rB²), 0, 1)^1.20
         (0 where the denominator ≤ 10⁻¹⁸)
    c := min(1, 0.290·|2t − 1|);  κa := κ + (1−κ)·c·wH;  κb := κ + (1−κ)·c·(1−wH)
    C2a += κa·(LPr²(a·sx·m) − C2a);  C2b += κb·(LPr²(b·sy·m) − C2b)   §4.4
8.  C2 := wH·C2a + (1−wH)·C2b;  C1 := wH·C1H + (1−wH)·C1V
    C1 += (wH·κa + (1−wH)·κb)·(LPr²(ε·sx·sy·m) − C1)
9.  L := m − ε·sx·sy·C1 − (a·sx + b·sy)·C2                    §4.3
10. out := L + (wG − wR − wB)·C1 + 2·(wR − wB)·C2              §5
11. TIFF 16 bit linear grey + JSON description; mask sidecar   §6

plate (--plate [camera|wratten|channels|<look>]):              §7.3
12. W := filter rows w_R, w_G, w_B (camera: row-normalised
    (xyz_to_cam · rgb_to_xyz)⁻¹; wratten: Wratten 25/58/47 × emulsion (camera file's weights, else
    native);
    channels: identity;
    look (standard|vivid|documentary|album|bleach): its table · camera
    in sRGB, then into the output primaries)
13. plate_c := step 10 with w := W_c, for c = R, G, B
14. TIFF 16 bit linear grey, frames stacked B, G, R from the top,
    `plate` object in the JSON (order, frame height, filters, W)
15. print: steps of the monochrome print ×3, same layout/crop/paper/
    exposures; place_R += lamp_R, place_B += lamp_B; peak radius from the
    monochrome mix; RGB TIFF/JPEG, matrix/TRC profile (sRGB on the
    sRGB curve by default, Adobe RGB 1998 with gamma 2.2 on request)
```

Every constant in this recipe is `DuboisParams::default()` and can be
checked against `crates/mimizan-core/src/{filter,dubois,mix}.rs`,
for the plate `{plate,print,icc}.rs`, and their tests. The pixel-sharp
set is the same recipe with `c1_narrow` 0.095, `c1_wide` 0.23,
`ring_power` 1.5 and `ring_tensor` 0.125.

The colour benchmark of §7.3 is `mimizan bench plate`. It scores the
plate against the demosaiced RGB of libraw and RawTherapee 5.11;
CPSNR on sRGB-encoded values, border 16 px, report and JSON in `out/plate/`.
