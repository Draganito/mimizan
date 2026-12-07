# Interpolation-Free Monochrome Negatives and Three-Colour Plates from Bayer Mosaics by Carrier Separation

**The Mimizan Bayer algorithm — a complete description**

Dragan Bojovic, November 2026. Version of record for the published
separation, as of Mimizan 0.20.15 (`github.com/Draganito/mimizan`,
GPL-3.0-or-later). §7.6 is the set a Bayer file opens on in 0.99.10;
`mimizan negative` without a flag stays on the published separation.
Where this text and the code disagree, the code and its tests are right
and this text has a bug.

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
(§7.5). The print is made on a model of a variable-contrast paper exposed
in two passes through the negative, with the two exposures as its only
tone controls and dodging and burning as times under a hand or a card
(§6.5–6.6). On a
24-picture Kodak benchmark re-mosaicked at lens-like sharpness the
default reaches 51.6 dB luminance PSNR against 51.5 dB for the best of
sixteen demosaicers (DCB, RawTherapee); band-limited at 2× it reaches
51.8 dB against 49.1 dB; on four Nikon Z f files at the camera's own band
limit 54.0 dB against 50.7 dB (RCD). The whole method, including every
constant, is given here so that it can be re-implemented without access to
the source.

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
(§7.5) adds nothing to the separation: it is the mixing of §5 run three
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
the soft pass the measured grade-00 curve of a real paper, the hard one
set by the ISO range of grade 5, the two sharing the silver. The two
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
estimator of §4.3 can leave luminance alone (Siemens star MTF10 0.405 →
0.451, the true value). All of §§4–5 operate on balanced channels.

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
| directional estimator (4.3–4.4) | 0.15 / 0.30 / 0.25 | 0.15 | 40 dB | 3.40 | 15 |
| base band of the tensor (4.3) | 0.30 | 0.15 | 40 dB | 3.40 | 15 |

(The core kernel runs on the 2× decimated chroma estimate, so its 37 taps
at half resolution are the 73 taps a 0.05 / 0.05 design would have at full
resolution.)

The separable product has a *square* pass band ($|f_x| < f_c$ and
$|f_y| < f_c$). For $f_c = 0.15$ the corners lie at 0.21 c/px, inside the
chroma limit of 0.25.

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
separable low-passes. $\mathrm{LP}_n$ is the narrow kernel ($f_c = 0.15$),
$\mathrm{LP}_w$ the wide one ($f_c = 0.30$), both with $\Delta f = 0.15$,
$A = 40$ dB; subscripts $x, y$ say along which axis the kernel runs.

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

**Local energies and weight.** With $G_\sigma$ a normalised separable
Gaussian of $\sigma = 3$ px (half-length $\lceil 3\sigma \rceil$):

$$ e_a = G_\sigma * \hat C_{2a}^2, \qquad e_b = G_\sigma * \hat C_{2b}^2, \qquad
   w_H = \begin{cases} e_b / (e_a + e_b) & e_a + e_b > 10^{-18} \\ 0.5 & \text{otherwise} \end{cases} $$

The copy with the *smaller* local energy is the trustworthy one: the
chrominance is in both, the excess is luminance.

**Base-band orientation.** The energy ratio fails where the chrominance
itself is strong: both copies carry it, $w_H \to 0.5$, and the contaminated
copy gets half the weight exactly at a coloured edge, where the leak is
largest. Measured with the estimator *without the tensor* — energy weight
and coherence ring alone, `tensor_power` = `ring_tensor` = 0,
`DuboisParams::without_tensor()` in the code — on the lens-like set (§7.3): a
neutral copy of each picture separates at 57.3 dB, a flat-luminance copy
with the picture's chrominance at 61.2 dB, the picture itself at 50.2 dB —
5.6 dB below what the sum of the two error powers would give (55.8 dB);
the interaction, not either part, is the gap.
The base band of the mosaic is free of chrominance below the transition
band and carries the orientation of the luminance whatever the colour. With
$b = \mathrm{LP}_{t,x}\mathrm{LP}_{t,y}\, m$ the square low-pass of the
mosaic at `tensor_band` = 0.30 c/px, second differences
$\partial^2_x b = b(x+1) - 2b(x) + b(x-1)$ (likewise $\partial^2_y$), and
$G_{\sigma_t}$ a Gaussian of $\sigma_t$ = 2 px:

$$ J_{xx} = G_{\sigma_t} * (\partial^2_x b)^2, \qquad J_{yy} = G_{\sigma_t} * (\partial^2_y b)^2, \qquad
   t = \begin{cases} J_{yy} / (J_{xx} + J_{yy}) & J_{xx} + J_{yy} > 10^{-18} \\ 0.5 & \text{otherwise} \end{cases} $$

$t$ is the share of vertical second differences: 1 for horizontal
structure (hypothesis H), 0 for vertical, 0.5 where the base band is flat
or isotropic. It enters the weight as a second factor,

$$ w_H = \frac{e_b\, t^{\beta}}{e_a\, (1-t)^{\beta} + e_b\, t^{\beta}}, \qquad \beta = 0.5 $$

(0.5 where the denominator is $\le 10^{-18}$). Where the base band is flat
the factor is 1 on both sides and Dubois' weight is unchanged; on a neutral
picture and on a flat-luminance picture the figures of §7.3 move by less
than 0.1 dB (57.30 → 57.33, 61.19 → 61.13), the gain is the interaction
case only. Second differences
were chosen over first (+0.1 dB) because they weight the upper half of the
base band, where the leak originates; `tensor_power` = 0 leaves Dubois'
weight alone. The same weight picks the
orientation of the $C_1$ band:

$$ \hat C_2 = w_H\, \hat C_{2a} + (1 - w_H)\, \hat C_{2b}, \qquad
   \hat C_1 = w_H\, \hat C_{1,H} + (1 - w_H)\, \hat C_{1,V}, $$

$$ \boxed{\, \hat L = m - \varepsilon\, s_x s_y\, \hat C_1 - (a\, s_x + b\, s_y)\, \hat C_2 \,} $$

(The energies $e_a, e_b$ are computed from the estimates *before* the
coherence opening of 4.4; the opening is applied to $\hat C_{2a}, \hat C_{2b}$
before they are blended with $w_H$.)

The limit of the wide band: under V, $C_1$ at $(0.5, 0.5)$ and $\hat C_{2b}$
at $(0, 0.5)$ both want to be wide along the same line $v = 0.5$ and meet at
$u = 0.25$; with the 0.15 transition they overlap from 0.35 on (measured
dip at 0.40). Hence `wide` = 0.30 and not more.

Properties verified by unit tests, each with and without the tensor: a
flat colour field separates exactly (`flat_colour_is_exact`); a neutral
vertical line pattern at 0.42 c/px survives with under 10 % of the error
of the fixed estimator (`neutral_vertical_lines_survive`); a sharp colour
edge under flat luminance separates the same with and without the tensor
to within 2·10⁻³ (`flat_luminance_ignores_the_tensor`); a coloured
horizontal line pattern at 0.38 c/px, where both copies carry strong
chrominance and the leak sits in copy b, separates with under 70 % of the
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

$$ \kappa = \mathrm{clamp}\!\left( \frac{G_\sigma * (r_A\, r_B)}{\sqrt{(G_\sigma * r_A^2)\,(G_\sigma * r_B^2)}},\ 0,\ 1 \right)^{\!2}
   \qquad (\kappa = 0 \text{ if the denominator} \le 10^{-18}), $$

i.e. the normalised cross-correlation of the two rings in the window
$G_\sigma$ ($\sigma = 3$ px, the same window as 4.3), negative correlation
set to 0, squared (`ring_power` = 2). Then

$$ \hat C_{2a} := \hat C_{2a} + \kappa\,\big(\mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(a\, s_x\, m) - \hat C_{2a}\big), $$
$$ \hat C_{2b} := \hat C_{2b} + \kappa\,\big(\mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(b\, s_y\, m) - \hat C_{2b}\big), $$

followed by the $w_H$ blend of 4.3, and, after the directional blend of
$C_1$ (`ring_c1` = true),

$$ \hat C_1 := \hat C_1 + \kappa\,\big(\mathrm{LP}_{r,x}\mathrm{LP}_{r,y}(\varepsilon\, s_x s_y\, m) - \hat C_1\big). $$

`ring_wide` = 0.25 is the only working value: 0.30 loses in every
condition (same overlap argument as above), 0.20 lies inside the transition
band of the narrow filter and measures nothing. `ring_wide` = 0 switches the
step off, together with the clean copy's ring below; with `tensor_power` =
0 as well what remains is Dubois' energy weight on the elongated bands
(the second column of §7.2).

**The clean copy's ring.** At an oriented coloured edge the contaminated
copy's ring carries leak, $\kappa$ drops, and the clean copy loses chroma
bandwidth exactly where the edge needs it. Under a confident hypothesis the
clean copy's ring is chrominance whatever the other ring says — a
horizontal structure has no horizontal frequencies at 0.25–0.35 c/px, which
is all copy a's ring could pick up. With the anisotropy
$c = \min(1,\ \gamma\, |2t - 1|)$ of the tensor, $\gamma$ = `ring_tensor` = 0.5,
each copy gets its own gain, scaled by its own weight:

$$ \kappa_a = \kappa + (1 - \kappa)\, c\, w_H, \qquad \kappa_b = \kappa + (1 - \kappa)\, c\, (1 - w_H), $$

$\hat C_{2a}$ is opened with $\kappa_a$, $\hat C_{2b}$ with $\kappa_b$, and
$\hat C_1$ with $w_H \kappa_a + (1 - w_H) \kappa_b$. This step is a trade:
on flat-luminance pictures it changes less than 0.1 dB (61.13 → 61.19), on
neutral pictures it costs
1.2 dB (a neutral oriented edge is never perfectly one-dimensional, and the
opened ring takes some luminance with it); on the pictures the coloured
edges outweigh that in every condition of §7.2. $\gamma$ swept 0.3–2:
lens-like peaks at 0.5 and loses at 1 and 2 (−0.3, −1.0); band-limited 2×
peaks at 0.7 (+0.07 dB); the real files at 1× stay within 0.01 dB between
0.5 and 0.7, and at the camera's own band limit they keep rising, +0.06 dB
at 0.7 and +0.16 dB at 2.

### 4.5 Parameters of the default path

| Parameter | Default | Meaning |
|---|---|---|
| `c1_narrow` | 0.15 c/px | $C_1$ across the structure direction |
| `c1_wide` | 0.30 c/px | $C_1$ along the structure direction |
| `c2_narrow` | 0.15 c/px | $C_2$ across the carrier (towards luminance) |
| `c2_wide` | 0.30 c/px | $C_2$ along the carrier |
| `transition` | 0.15 c/px | transition width of all four |
| `attenuation_db` | 40 dB | stop-band attenuation |
| `energy_sigma` | 3 px | Gaussian window of the local energies and of $\kappa$ |
| `ring_wide` | 0.25 c/px | square wide band of the coherence ring; 0 = off |
| `ring_power` | 2 | exponent on $\kappa$ |
| `ring_c1` | true | open $C_1$ with $\kappa$ too |
| `tensor_band` | 0.30 c/px | square band of the base band the tensor reads |
| `tensor_sigma` | 2 px | Gaussian window of the tensor |
| `tensor_power` | 0.5 | exponent $\beta$ of the orientation in $w_H$; 0 = Dubois' weight alone |
| `ring_tensor` | 0.5 | $\gamma$ of the clean copy's ring opening; 0 = off |

Cost on a 24.4-MP file (Ryzen 7 5700U, 16 threads, f64): separation 2.7 s
with the default path, 3.7 s from file to TIFF; 2.17 s without the tensor
(1.12 s without the ring, 0.75 s for the fixed estimator). The tensor is
one separable low-pass of the mosaic, the two squared second differences
and two Gaussian passes. The estimate peaks at nine full f64 planes of
the mosaic it is given, including that mosaic, eight without the tensor:
the two wide copies of the coherence step are convolved a second time
where the bands are opened rather than held across the step (the same
bits, 1.5 % of the time). The program gives the default path one window
of the frame at a time, and the quoted hold of a 24-megapixel file is
1.0 GB. The times above, and the 1.8 GB of nine planes of the whole
frame, are the measurement of the whole frame.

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
exactly; every other weight needs the (band-limited, ≤ 0.15–0.30 c/px)
chrominance, so the edge resolution and the pixel-to-pixel noise remain
those of $\hat L$ for every mix and a filter adds only band-limited chroma
noise (measured on the Z f: 19–21 % σ on smooth areas for the red filter,
pixel-to-pixel noise unchanged). There is no derived weight set: the
weights are the default, a camera file's fitted triple (§5.4), or three
given numbers; the camera's colour matrix enters only the plate (§7.5).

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
of colour $c$ reads $k_c$, with $k_G = 1$ and $k_R, k_B$ above it (1.6 to
2.3 on a daylight file). A burnt-out neutral therefore enters the
separation as $(k_R, 1, k_B)$: a chrominance $\hat C_1 = (2 - k_R - k_B)/4
< 0$ that no scene had, false in the same direction, towards magenta,
whatever the scene was. Any mix with $w_G \ne w_R + w_B$ shows it, and the
plate of §7.5 shows it most, since the camera matrix's negative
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
tiles of 1024 px; a tile with a photosite above $c$ in it or within the
estimator's reach (a margin of 64 px for the default estimator of §4.5,
which reaches 16 px, 128 px for the fixed kernel and the block mask of
Appendix A) is estimated again on its own window of $\bar m$. For the default estimator the tiles
give the chrominance of the whole held mosaic to the bit (a test holds
it). A file with nothing above the ceiling is separated once. On a 45 MP
frame with 13 % of the photosites above the ceiling the second estimate
took 17 tiles and half the time of the first.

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

**The hard pass** (filter 5) is a normal CDF in log exposure,

$$ b = \Phi\!\left(\frac{\log_{10}E_h - \mu_h}{\sigma_h}\right), \qquad
   \sigma_h = \frac{R_h/100}{\Phi^{-1}(0.9) - \Phi^{-1}(0.02)} = 0.150 , \quad R_h = 50 , $$

its width set by the ISO range of grade 5 (ISO 6846): the log exposure
between a density of 0.04 above the base (the fraction
$0.04/D_{\max} = 0.02$) and 90 % of $D_{\max}$.

**The soft pass** (filter 00) is the measured grade-00 curve of Ilford
Multigrade RC Deluxe, as the logit of the silver fraction:

$$ a = \frac{1}{1 + e^{-z(h)}}, \qquad h = h_s + 2\,(\log_{10}E_s - \mu_s), \qquad
   z(h) = c_0 + c_1 h + c_2 h^2 + c_3 h^3 \quad (h_1 \le h \le h_2) , $$

with $c_0 = -0.054165$, $c_1 = 1.144778$, $c_2 = 0.042942$,
$c_3 = 0.177084$, $h_1 = -0.853383$, $h_2 = 2.048872$; $h$ counts half
units of $\log_{10}E$. Between $h_1$ and $h_2$ lies the stroke of the data
sheet's chart on which grade 00 runs apart from the other grades; it is
the measurement. Above $h_2$ the logit goes on in a straight line of slope
$z'(h_2)$. Below $h_1$ the grades share one line on the chart, so the toe
is not a measurement: it is the quadratic
$z(h_1) + z'(h_1)\,u + \tau u^2$, $u = h - h_1$, with $\tau$ set so that
the fraction 0.02 lies 1.60 in $\log_{10}E$ below the fraction 0.9, the
ISO range R 160 of grade 00 ($\tau = -1.7405$).

**Speed matching.** Each pass alone at $t = 0$ puts the grey card at the
ISO speed point, a density of 0.6 above the base, the fraction 0.3:

$$ \mu_h = \log_{10}E(0.18,\, 0) - \Phi^{-1}(0.3)\,\sigma_h , \qquad
   \mu_s = \log_{10}E(0.18,\, 0) , \quad a(h_s) = 0.3 . $$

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
that white and the unexposed paper: $L = 1.34$ at $v = 0.944$, where the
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

The claim about the negative rests on §§2–4 and does not depend on
§§6.4–6.6. The paper and the strokes are a second piece of work built here
(§1.1): a model of the darkroom's sensitometry, fixed, with two exposures
and the hand as its only controls.

---

## 7. Evaluation

### 7.1 Benchmark

Kodak set (24 pictures). 8-bit sRGB → linear → RGGB mosaic → 16 bit. The
same samples go to Mimizan (`separate`, native mix) and, as a minimal CFA
DNG (ColorMatrix1 = XYZ→sRGB, AsShotNeutral 1,1,1), to libraw 0.21 (VNG,
PPG, AHD, DCB, DHT, AAHD) and RawTherapee 5.11 (fast, VNG4, AHD, EAHD, HPHD,
DCB, LMMSE, IGV, AMaZE, RCD); bilinear is computed in-house. The tables
below name the best of these sixteen per condition: DCB (RawTherapee) in
the lens-like and 2× conditions, LMMSE (RawTherapee) on pixel-sharp
material, RCD on the real files. Their RGB is reduced
with $(R + 2G + B)/4$. Ground truth is the same luminance of the linear
source. PSNR on sRGB-encoded 0..255 values, 16-px border excluded. Converter
chains were verified on a smooth synthetic picture (every method ≥ 59 dB:
no tone curve, scaling or offset is left in the external path).

Conditions: **pixel-sharp** (the Kodak pixels as they are, content sharper
than any lens delivers), **lens-like** (Gaussian σ = 0.75 px before
mosaicking), **band-limited 2×** (picture upscaled 2× before mosaicking), and
two **real** conditions from Nikon Z f NEFs: every 2×2 cell binned to one
RGB pixel (the photosites as ingested, defects counted and not repaired,
§3.4), the 3024×2016 result is the truth and is re-mosaicked with the
camera's noise model, at 1× (twice as sharp as the camera saw it) and
upscaled 2× ("soft", the camera's own band limit).

### 7.2 The separation

Mean luminance PSNR (dB). The columns are the three stages of §4.3–4.4,
each reachable with the parameters of §4.5: the energy weight on the
elongated bands alone (`ring_wide` = 0, `tensor_power` = `ring_tensor` =
0), plus the coherence ring (`DuboisParams::without_tensor()`), plus the
base-band tensor (the default):

| Condition | fixed (4.2) | Dubois weight (4.3) | + ring (4.4), no tensor | **+ tensor (4.3–4.4), default** | best of 16 demosaicers |
|---|---|---|---|---|---|
| pixel-sharp (24) | 34.60 | 36.45 | 36.55 | **37.29** | LMMSE (RT) 43.09, AMaZE 40.72 |
| lens-like σ 0.75 (24) | 43.95 | 49.41 | 50.21 | **51.59** | DCB (RT) 51.47, RCD 50.59 |
| band-limited 2× (24) | 44.02 | 49.32 | 50.80 | **51.83** | DCB (RT) 49.13, RCD 48.88 |
| Z f binned (4) | 37.23 | 40.31 | 40.40 | **41.37** | RCD 42.81, DCB (RT) 42.65 |
| Z f binned, ×2 (4) | 42.65 | 48.20 | 51.95 | **53.97** | RCD 50.71, DCB (libraw) 50.54 |

Per picture: lens-like, every picture gains from the tensor (0.3 to
2.9 dB) and 9 of 24 are at or above the best of the sixteen demosaicers
(without the tensor: 5), the largest gaps are kodim19, the fence
(−2.4 dB), and kodim08 (−2.1); at 2× all 24 are above every demosaicer
(without the tensor: 21), the smallest margin 0.5 dB; on the real files at
the camera's own band limit all four are above every demosaicer (+2.4,
+2.9, +4.3 and +3.3 dB over the best on each picture, RCD on three and DCB
of libraw on the fourth; without the tensor: three of four). The binned real
files at twice the camera's sharpness behave like the pixel-sharp set,
0.5–1.9 dB behind RCD.

Why the fixed estimator trails the best demosaicer by 5.1 to 8.5 dB (first
column against the last) — three defects, all in the separation: (1) the
two $C_2$ copies were averaged although luminance mostly leaks into only one;
(2) an earlier block-wise texture/chroma mask (Appendix A)
could not distinguish a line pattern inside the band from chrominance and
reduced to the average almost everywhere; (3) the square band wasted chroma
bandwidth along the carrier. 4.3 fixes (1) and (2), 4.4 fixes (3).

Negative results kept for the record: cross-term rounds (re-estimate
$\hat L$, demodulate, subtract the estimated leak from the copies,
re-weight): −1 dB at 2×, none at 1×. Noise-energy subtraction in the
weights: no effect in any condition.

### 7.3 Design sweep for the base-band tensor

Mean luminance PSNR of the default path, lens-like / band-limited 2×,
against the estimator without the tensor at 50.21 / 50.80. The two
decompositions used
above: *neutral* replaces every picture by its luminance (every error is
leak), *flat* sets the luminance to 0.5 and keeps the picture's
chrominance (every error is chrominance the estimate missed).

| Variant | lens | 2× | neutral (lens) | flat (lens) |
|---|---|---|---|---|
| without the tensor (energy weight, coherence ring) | 50.21 | 50.80 | 57.30 | 61.19 |
| tensor in $w_H$, $\beta$ 0.5, band 0.30, $\sigma_t$ 2, second differences | 51.40 | 51.43 | 57.33 | 61.13 |
| — $\beta$ 0.3 / 0.7 / 1.0 / 2.0 | 51.25 / 51.38 / 51.23 / 50.78 | 51.45 / 51.30 / 51.09 / 50.70 | | |
| — band 0.10 / 0.15 / 0.25 / 0.35 | 51.01 / 51.20 / 51.36 / 51.44 | 51.28 / 51.38 / 51.43 / 51.43 | | |
| — $\sigma_t$ 1.5 / 3 / 5 / 8 | 51.44 / 51.33 / 51.20 / 51.07 | 51.43 / 51.41 / 51.36 / 51.31 | | |
| — first differences; band-pass 0.15–0.30 | 51.19; 51.24 | 51.41; 51.42 | | |
| **+ clean copy's ring, $\gamma$ 0.5 (default)** | **51.59** | **51.83** | 56.10 | 61.19 |
| — $\gamma$ 0.3 / 0.7 / 1.0 / 2.0 | 51.58 / 51.52 / 51.27 / 50.63 | 51.71 / 51.90 / 51.88 / 51.73 | | |

The $\beta$, band and $\sigma_t$ rows are each one parameter of the row
above them changed, measured with the code as it is, and they join it:
on lens-like $\beta$ 0.5 (51.40) stands above 0.3 (51.25) and 0.7 (51.38),
and the figure falls steadily with a narrower band and a wider window. Three
neighbours are level with the default or a few hundredths above it: band
0.35 and $\sigma_t$ 1.5 on lens-like (51.44), $\beta$ 0.3 at 2× (51.45
against 51.43). The row of first differences and the band-pass is older:
the code has only second differences on the low-pass now, so it could not
be measured again, and on which state of the estimator it was taken is not
recorded: the three rows above it, as they stood here before, lay up to
0.4 dB from what the code gives now. It is kept for the record and does not
compare with the row above to that precision.

Rejected, all measured against the same baseline:

- *Leak-power weights.* The shared part $S = G_\sigma * (\hat C_{2a,n}
  \hat C_{2b,n})$ of the square narrow copies as the chrominance, $n = e -
  S$ as the leak, $w_H = n_B / (n_A + n_B)$: 47.7 / 48.3. Regularised with
  $n + \lambda S$: $\lambda$ 0.1 49.8, 0.3 50.1, never above the baseline. The
  shared-part estimate is too noisy in a 3-px window; Dubois' dilution by
  the common chrominance is a regulariser, not a defect. The same with the
  energies of the elongated extensions only ($\hat C_{2a} - \hat C_{2a,n}$):
  47.4 / 48.5.
- *Per-copy ring gains* $G_\sigma*(r_A r_B) / G_\sigma * r_A^2$ instead of
  the common normalised correlation: 50.12 on lens-like.
- *Two-observation MMSE ring.* Weights by leak power, Wiener gain
  $S / (S + n_A n_B / (n_A + n_B))$, one wide estimate for both copies:
  50.42 / 51.23 alone, but 52.80 against 53.63 for the tensor alone at the
  camera's band limit and no gain on the real files at 1×.
- *Inner core ring.* Shrink towards a 0.08 or 0.10 c/px square band where
  the ring between core and narrow band is incoherent: 47.8–49.0. The inner
  ring carries most of the chrominance edge energy.
- *Bands.* Narrow 0.12 / 0.13 (−0.4 to −0.8); narrow 0.18 with transition
  0.10 / 0.075 / 0.05 (lens −1.0, 2× +1.1, the trade already described
  under 4.3); attenuation 60 dB (−0.2); elongated bands 0.33 / 0.35 with
  the tensor weight (−0.5 / −1.4), $C_2$ alone at 0.35 (−1.0). The 0.25
  c/px overlap of $C_1$ and $C_2$ along the carrier holds.
- *Plateau.* Weight exponent on the energies 1.5 / 2 (±0.02), $\sigma$ of
  the energy window 2 / 2.5 (+0.01 / +0.07 at 2×), ring power 1.5 (+0.03 /
  +0.16), 3 (−0.1 / −0.3).

Upper bound of any linear estimator with a square chroma band (true
chrominance low-passed, no leak at all), lens-like: 45.3 dB at 0.15 c/px,
50.2 at 0.20, 54.8 at 0.25, 59.5 at 0.30. The directional estimator at
51.6 sits between the 0.20 and 0.25 square bands while keeping its
0.15 c/px width towards the luminance.

### 7.4 Other measurements

- Siemens star on the Z f: MTF10 0.405 c/px separating on raw levels,
  0.451 on balanced levels (= the true value of the chart). The star
  contrast is normalised to the outermost ring sampled, so the figures are
  relative to the chart's own low-frequency contrast, not absolute MTF.
- Weighting does not change resolution or pixel-to-pixel noise; a filter
  adds band-limited chroma noise only (red filter 19–21 % σ on smooth areas).
- Synthetic bench (`measure synth --size 1024`, RMSE/σ, default):
  star 3.96 (MTF10 0.447), zone plate 10.53, edge 0.91, patches 2.62,
  wedge 0.94, colour fabric 0.82 (2.76 without the coherence ring). Against
  the estimator without the tensor (3.77, 10.05, 0.90, 2.87, 0.96, 0.86)
  the two neutral Nyquist targets pay for the clean copy's ring, as §4.4
  says, and the coloured targets gain.
- Determinism: results are bit-identical between the machine's full
  thread pool (16 on the test machine) and a pool of 3 threads
  (`separation_is_deterministic_across_thread_counts`).

---

### 7.5 The three-colour plate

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
file's response or the native one, never the mix; or the bare channels), printed through one paper with one pair of exposures and three
lamps, are Prokudin-Gorsky's additive process on the separation. No
demosaicing enters; the drawing of the colour print is the drawing of the
negative, and the colour resolves to the carriers' band limit, about
0.25 c/px, like the red layer of a tripack film.

CPSNR on sRGB-encoded values, Kodak set, `bench plate`, channels filters,
against the best of the sixteen demosaicers of §7.1: pixel-sharp 33.5 dB
against LMMSE 39.4, 0 of 24 ahead; behind a lens (σ 0.75 px) 45.0 against
RCD 46.2 and LMMSE 46.2, 3 of 24 ahead; at twice the sampling 47.2 against
RCD 45.4, 22 of 24 ahead. The plate's green is
its strongest channel in every condition, 3–5 dB above its own red and
5–10 dB above its blue, and behind a lens and at twice the sampling it is above every
demosaicer's green (by 0.3 and 3.4 dB): it is
`L̂ + Ĉ1'`, not interpolated; the blue is the weakest, where the camera's
balance gain is largest. Method, file format and limits are in
`docs/PLATE.md`.

### 7.6 The pixel-sharp bands

`DuboisParams::pixel_sharp()` is the same estimator with the bands measured
for the pixel-sharp luminance of §7.1: the 24 Kodak pictures, no blur.
These bands are the set intended to replace the default of §4.5. The
lens-like condition, the twice-the-size condition and the plate were not
the objective of that measurement, and the test of them is not finished.
§4.5 and the default column of §7.2 stay the published separation until
that test is done. A Bayer file in the window opens on this set so the
test can be made; `mimizan negative` without a flag stays on the default.
The comparison pages draw it beside the original, and the published
separation to its right.

| Parameter | pixel-sharp | default (§4.5) |
|---|---|---|
| `c1_narrow` | 0.095 c/px | 0.15 |
| `c1_wide` | 0.23 c/px | 0.30 |
| `c2_narrow` | 0.095 c/px | 0.15 |
| `c2_wide` | 0.26 c/px | 0.30 |
| `transition` | 0.25 c/px | 0.15 |
| `attenuation_db` | 45 dB | 40 |
| `energy_sigma` | 4.5 px | 3 |
| `ring_wide` | 0.25 c/px | 0.25 |
| `ring_power` | 1.5 | 2 |
| `ring_c1` | true | true |
| `tensor_band` | 0.35 c/px | 0.30 |
| `tensor_sigma` | 0.75 px | 2 |
| `tensor_power` | 1.375 | 0.5 |
| `ring_tensor` | 0.125 | 0.5 |

Mean luminance PSNR (dB), the figure of §7.2. Ahead is the number of
pictures at or above every one of the sixteen demosaicers.

| Condition | pixel-sharp bands | published default | ahead | best of 16 |
|---|---|---|---|---|
| pixel-sharp (24) | **39.39** | 37.29 | 0/24 | LMMSE (RT) 43.09, AMaZE 40.72, DCB (RT) 39.79 |
| lens-like σ 0.75 (24) | **50.01** | 51.59 | 3/24 | DCB (RT) 51.47, RCD 50.59 |
| band-limited 2× (24) | **49.37** | 51.83 | 5/24 | DCB (RT) 49.13, RCD 48.88 |

On the pixel-sharp pictures the bands gain 2.10 dB on the default. They
are 0.40 dB behind DCB, ahead of RCD (38.48) and DHT (38.30), and behind
AMaZE (40.72) and LMMSE. kodim19, the fence, moves from 37.09 to 38.95.
Behind a lens the published separation leads these bands by 1.58 dB, and
leads DCB by 0.1 dB on the mean; it is ahead of every one of the sixteen
on 9 of 24, these bands on 3. At twice the size the published separation
is ahead on all 24 and leads these bands by 2.46 dB; these bands stay
0.24 dB above DCB on the mean and are ahead on 5 of 24. The numbers are
the test so far. They are not yet the decision to drop the default.

The plate is the weighted sum of §7.5, the channels as they are, before a
negative channel is lifted. CPSNR and the three channels, sRGB 0..255, a
border of 16 px.

| Condition | CPSNR | R | G | B | published CPSNR | ahead |
|---|---|---|---|---|---|---|
| pixel-sharp (24) | **34.81** | 35.91 | 39.27 | 32.27 | 33.46 | 0/24 |
| lens-like σ 0.75 (24) | **43.72** | 46.39 | 49.62 | 40.58 | 44.98 | 2/24 |
| band-limited 2× (24) | **45.20** | 46.30 | 49.62 | 42.78 | 47.24 | 3/24 |

On the sharp pictures the plate gains 1.35 dB and remains behind the five
(LMMSE 39.42). Behind a lens it gives up 1.26 dB and trails RCD (46.19);
the published plate is ahead on 3 of 24. At twice the size it gives up
2.04 dB. The published plate leads, ahead on 22 of 24, and these bands
stand with RCD (45.42) and DCB (45.22), ahead on 3 of 24.

The guarantees of §4.6 are unchanged. The bands choose which measured
estimate is kept. Every pixel is still a sum of measured photosites.

### 7.7 McMaster

The same measurement on the 18 McMaster pictures, 500×500, as published
by Zhang, Wu, Buades and Li, Journal of Electronic Imaging 20(2),
023016, 2011. Each picture is linearised, sampled through an RGGB mosaic
and quantised to 16 bit, as it stands: no blur, no extra scale. Border
16 px. The pictures themselves are not in this tree.

Luminance `(R + 2G + B)/4`, sRGB 0..255. Ahead is a picture at or above
every one of the sixteen demosaicers. Both separations are ahead on
none of the 18. RCD leads eight pictures, AAHD four, LMMSE three, DCB
of RawTherapee two, and AMaZE one.

| Method | PSNR |
|---|---|
| RCD (RawTherapee) | **38.94** |
| DCB (RawTherapee) | 38.57 |
| AMaZE (RawTherapee) | 38.50 |
| AAHD (libraw) | 38.38 |
| AHD (libraw) | 38.29 |
| PPG (libraw) | 38.05 |
| **pixel-sharp bands** | **37.72** |
| VNG (libraw) | 37.69 |
| EAHD (RawTherapee) | 37.65 |
| AHD (RawTherapee) | 37.60 |
| **published separation** | **37.59** |
| DCB (libraw) | 37.43 |
| fast (RawTherapee) | 37.15 |
| DHT (libraw) | 36.80 |
| LMMSE (RawTherapee) | 36.75 |
| HPHD (RawTherapee) | 36.72 |
| VNG4 (RawTherapee) | 36.02 |
| Bilinear | 34.76 |
| IGV (RawTherapee) | 34.59 |

The pixel-sharp bands are 0.13 dB above the published separation, and
above it on 7 of the 18. The largest gain is picture 7, 40.36 against
37.39, and picture 4, 40.72 against 38.80. The largest loss is picture
16, 30.24 against 31.73.

The plate is the weighted sum of §7.5, the channels as they are.
CPSNR, sRGB 0..255, the same border. Both plates are ahead on none of
the 18. The bands are 0.10 dB above the published plate.

| Method | CPSNR | R | G | B |
|---|---|---|---|---|
| DHT (libraw) | **34.00** | 32.81 | 37.27 | 33.80 |
| RCD (RawTherapee) | 33.93 | 33.11 | 38.89 | 32.74 |
| LMMSE (RawTherapee) | 33.58 | 32.31 | 36.44 | 33.53 |
| AMaZE (RawTherapee) | 33.17 | 31.94 | 38.80 | 32.24 |
| DCB (RawTherapee) | 32.98 | 31.87 | 39.14 | 31.89 |
| **pixel-sharp bands** | **32.39** | 33.72 | 36.93 | 29.71 |
| **published plate** | **32.29** | 33.37 | 36.89 | 29.71 |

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
- The plate (§7.5) is three calls of the mixing step of §5 on one
  separation, nothing in the separation changes. The taking filters are
  three weight triples on the balanced channels (`plate.rs`): `camera`
  inverts `xyz_to_cam · rgb_to_xyz` after normalising each row so every
  camera channel sees the output white as 1 (the as-shot balance of §3.5
  therefore stays the only white balance); `wratten` multiplies the
  panchromatic weights by the transmissions of Wratten 25/58/47; `channels`
  is the identity. Without a camera matrix `camera` falls back to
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
  sliders under the paper's exposures, and the strip shows slides. Plate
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
- On real sensor noise at the sensor's pixel count the method is 0.5–1.9 dB
  behind the best demosaicer (RCD) in luminance PSNR. The gap closes at the
  camera's own band limit (lens plus AA/pixel aperture), which is the
  condition real pictures are in.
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
  costs 1–6 dB CPSNR against the edge-directed demosaicers, which place
  colour at the pixel (§7.5). The gap closes behind a lens and reverses at
  twice the sampling.
- The Ĉ1 leak on diagonal colour alternation at 3–4 px period, which the
  monochrome negative showed as grey beads, is false colour on the plate.
  Same cause, same answer: nothing is reconstructed there.
- The chrominance carries low-frequency colour noise (19–21 % σ for the
  red filter on the Z f, §5.1), colour mottle like dye clouds. No noise
  reduction, as a matter of principle; the plate's chroma noise has not
  been measured yet.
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
- ISO 6846:1992, "Photography — Black-and-white continuous-tone papers —
  Determination of ISO speed and ISO range for printing" (the speed point
  and the range of §6.5).
- Ilford Photo, technical information for Multigrade RC Deluxe paper (the
  characteristic curves; grade 00 is the soft pass of §6.5).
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
Blocks with
> 25 % saturated photosites get $M_k = 0$. The block grid is eroded with a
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

and $\hat L$ as in 4.2 with the primed estimates. Measured: neutral at 1×,
−1.5 to −3 dB in the band-limited condition against the fixed estimator,
because it keeps carrier energy it classifies as texture. An optional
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
5.  kernels: Kaiser-sinc, Δf 0.15, A 40 dB, 15 taps, DC/Nyquist-corrected,
    fc = 0.15 (n), 0.30 (w), 0.25 (r), 0.30 (t); G_σ: Gaussian σ 3 px   §4.1
6.  C2a := LPn,x LPw,y (a·sx·m);  C2b := LPw,x LPn,y (b·sy·m)
    C1H := LPn,x LPw,y (ε·sx·sy·m);  C1V := LPw,x LPn,y (ε·sx·sy·m)
    b := LPt,x LPt,y m  (fc 0.30);  Jxx := Gt*(∂²x b)², Jyy := Gt*(∂²y b)²  (Gt: σ 2 px)
    t := Jyy / (Jxx + Jyy)  (0.5 where the sum is ~0)
    wH := G*C2b²·t^0.5 / (G*C2a²·(1−t)^0.5 + G*C2b²·t^0.5)      §4.3
7.  rA := LPr,x LPr,y(a·sx·m) − LPn,x LPn,y(a·sx·m);  rB likewise with b·sy
    κ := clamp(G*(rA·rB) / sqrt(G*rA² · G*rB²), 0, 1)²
    c := min(1, 0.5·|2t − 1|);  κa := κ + (1−κ)·c·wH;  κb := κ + (1−κ)·c·(1−wH)
    C2a += κa·(LPr²(a·sx·m) − C2a);  C2b += κb·(LPr²(b·sy·m) − C2b)   §4.4
8.  C2 := wH·C2a + (1−wH)·C2b;  C1 := wH·C1H + (1−wH)·C1V
    C1 += (wH·κa + (1−wH)·κb)·(LPr²(ε·sx·sy·m) − C1)
9.  L := m − ε·sx·sy·C1 − (a·sx + b·sy)·C2                    §4.3
10. out := L + (wG − wR − wB)·C1 + 2·(wR − wB)·C2              §5
11. TIFF 16 bit linear grey + JSON description; mask sidecar   §6

plate (--plate [camera|wratten|channels]):                     §7.5
12. W := filter rows w_R, w_G, w_B (camera: row-normalised
    (xyz_to_cam · rgb_to_xyz)⁻¹; wratten: Wratten 25/58/47 × emulsion (camera file's weights, else
    native);
    channels: identity)
13. plate_c := step 10 with w := W_c, for c = R, G, B
14. TIFF 16 bit linear grey, frames stacked B, G, R from the top,
    `plate` object in the JSON (order, frame height, filters, W)
15. print: steps of the monochrome print ×3, same layout/crop/paper/
    exposures; place_R += lamp_R, place_B += lamp_B; peak radius from the
    monochrome mix; RGB TIFF/JPEG, matrix/TRC profile (sRGB on the
    sRGB curve by default, Adobe RGB 1998 with gamma 2.2 on request)
```

Every constant in this recipe is a default of the published code and can be
checked against `crates/mimizan-core/src/{filter,dubois,mix}.rs`,
for the plate `{plate,print,icc}.rs`, and their tests.

The colour benchmark of §7.5 is `mimizan bench plate` (pixel-sharp),
`mimizan bench plate --blur 0.75` (behind a lens) and
`mimizan bench plate --scale 2` (twice the sampling); each run scores the
plate against the demosaiced RGB of libraw and RawTherapee 5.11;
CPSNR on sRGB-encoded values, border 16 px, report and JSON in `out/plate/`.
