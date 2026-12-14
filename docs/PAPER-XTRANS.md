# Least-Squares Carrier Demultiplexing of a Fuji X-Trans Mosaic

**The Mimizan X-Trans algorithm — a complete description**

Dragan Bojovic, December 2026. Version of record for the demosaic a Fuji
X-Trans file is opened with in Mimizan Lab 0.99.16
(`github.com/Draganito/mimizan`, GPL-3.0-or-later). It is not the Bayer
separation of [PAPER.md](PAPER.md). Where this text and the code disagree,
the code and its tests are right and this text has a bug.

---

## Abstract

An X-Trans colour-filter array does not sample three colour channels. It
samples one signal on a 6×6 tile in which a luminance and two chrominances
are tied together at thirty-six frequencies. The carriers sit closer
together than a Bayer mosaic's, and none of them sits at Nyquist, so a
low-pass around each carrier — the Bayer separation — loses the colour's
detail. Mimizan therefore estimates the luminance and both chrominances of
each tied set at once, by least squares under a prior, and the prior is the
one the mosaic itself makes most probable. Twenty-one such priors are then
weighed at each pixel by how well each explains the mosaic around it, and a
second step restores colour at a hard edge of two colours, kept only where
it leaves the luminance smoother. The white balance multiplies the noise of
the red and the blue photosites with them, and the prior holds that noise
apart from the green one's, so that a noisy frame is not taken for a
coloured one. What is slow in the picture is taken from the photosites
themselves and not from the prior. The three channels that come out are a
demosaic: one photosite goes in and three colour values come out. They are
written as a linear DNG, and the darkroom of the Bayer paper prints that
DNG as it prints any other linear DNG, without a second separation. On the
24 Kodak pictures, sampled through the X-Trans tile as they stand, the
demosaic leads RawTherapee's Markesteijn on every picture, by 5.7 dB,
Iridient X-Transformer 4.5 on every picture, by 5.3 dB, Adobe DNG
Converter 18.7 on every picture, by 6.4 dB, and Capture One 16.9.2 on
every picture, by 6.5 dB (§6.2).
The whole method, including every
constant of the path that ships, is given here so that it can be
re-implemented without access to the source.

---

## 1. Problem and idea

The Bayer paper never demosaics. Every pixel of that negative is a weighted
sum of photosites the sensor measured. An X-Trans file cannot take that
path. Green is on a period of three, five of nine photosites, and red and
blue exchange places on the rest. Read as one signal, the colour rides on
twelve carriers, and the nearest of them lie about 0.24 c/px apart where a
Bayer mosaic's lie 0.5 apart. A band narrow enough to keep one carrier's
neighbours out of it is too narrow for the colour. The source records that
attempt, one low-pass per copy in the way of the Bayer separation, and it
was left out.

What ships solves a different problem, and it is a demosaic. The 6×6 tile
ties thirty-six frequencies into one set and ties that set to nothing else.
Luminance and both chrominances of the set are one 36×36 solve under a
prior on their spectra. The prior — how fast luminance and colour fall with
frequency, how much colour there is, how much noise, how much more of it
on red and blue than on green, how soft the lens — is searched on the
mosaic. A bank of priors around the one found is then
weighed pixel by pixel. A second step follows where the picture is two
colours on a line, which is the case a hard colour edge is, and puts the
colour back at the mosaic's own resolution there.

Three things follow, and they are the difference from the Bayer paper.

1. The output is three colour values at every pixel. The colour at a
   photosite the sensor did not measure in that colour is estimated.
2. The photosite that was measured is met exactly. Once the chrominance is
   chosen, the luminance is whatever makes the mosaic equation hold at that
   photosite (§4.8). Nothing is written that would disagree with the
   reading.
3. The darkroom does not separate the file again. The DNG is three
   channels, and [PAPER.md](PAPER.md) §2.4 reads a linear DNG as the
   channels it already has.

### 1.1 What is taken and what is built here

The frequency picture is the one Alleysson, Süsstrunk and Hérault gave for
a colour-filter array, and Dubois's observation that a chrominance present
in more than one copy can be told from the luminance that leaks into only
one of them. Both are used as the reason a per-carrier filter was tried.
Neither paper treats a 6×6 tile, and the estimator that ships is not
theirs.

Built here:

1. the signal model of the 6×6 tile (§2);
2. the least-squares demultiplexer under a power-law prior, one solve for
   the thirty-six tied frequencies (§4.1–4.3);
3. the search for that prior on the mosaic, Whittle's likelihood, from
   four starts, with the shares and the colour's exponent held weakly to
   where they usually are (§4.4);
4. the bank of twenty-one priors and the local evidence that weighs them
   (§4.5–4.6);
5. the second step at a two-colour edge, kept by a roughness test (§4.7);
6. the separation under the sRGB curve, each channel taken back (§3.4);
7. the noise of the red and the blue photosites beside the green ones' in
   the prior, and what they have beyond green given to $C_2$ and not left
   in the luminance (§4.2–4.4);
8. the slow picture held, each colour's photosites averaged and put back
   as they were measured (§4.9);
9. the means in light, where a noisy colour between its photosites comes
   back from the curve too dark (§4.10).

The Markesteijn demosaic is not this method. It is the comparison, run from
RawTherapee 5.11, and it is also the other reading the darkroom can write
into the same DNG (§5).

### 1.2 What was tried and left out

The source keeps the record. The code of the abandoned steps is still
there, and the tests still hold it to account. In the order that record
gives:

1. One low-pass per copy. A carrier that is not at Nyquist demodulates to a
   complex copy; the chrominance is real, so the imaginary part is only the
   leak, and the weight is the inverse of that leak (`Weighting::Quadrature`).
   The carriers are too close. Left as the path `XParams::lmmse` does not take.
2. Rings and sectors around every copy, averaged by the inverse of the
   variances of their differences. Worse than (1).
3. Choosing the prior by how smooth a luminance it leaves, rather than by
   the evidence. A prior with too much colour takes luminance for colour
   and is rewarded for the smoother rest.
4. One level per window of the search, instead of one for the frame.
   A frame at ISO 3200 then gets hardly any noise and no lens.
5. A separate noise at the red, the green and the blue photosites, and
   nothing more. The search finds the noise more surely, and the picture
   is 0.1 to 0.5 dB worse, with the noisier photosites left in the
   luminance as a dotted grain. It was taken out, and it is back since
   0.99.15 with what it lacked: the noise red and blue have beyond green
   goes to $C_2$ (§4.3).
6. One noise for the three colours, with the noise no higher than the
   luminance's own power at $0.25$ c/px. That shipped through 0.99.14. A
   dark frame at ISO 12800 with most of it out of focus has two hundred
   times that noise. The search stood at that wall and at two more, both
   exponents at $1$, and what could not be noise was a colour as white as
   noise is. Of the 8.0 % of the luminance that the mosaic of that frame
   has as colour in blocks of 24 px, the picture kept 1.4 (§4.4, §4.9).

Kept, and each is a section below: the joint solve (3 in that note), the
second step (5), the tone curve (6), the search from four starts (7), and
what the note numbers 11 to 14: the walls of the search (§4.4), the noise
of each colour (§4.2–4.3), the slow picture held (§4.9) and the means in
light (§4.10). The
arithmetic was later rearranged so that a set's system is factored once per
prior and not once per tile (10 in that note). On 26 million photosites
that note records 170 s brought to 36 s. The picture is the same except at
half the sampling rate of an oriented prior, which had told $+1/2$ from
$-1/2$: one step of 255 at one value in ten thousand. The shipping
`bin_power` takes the mean of the two, so the estimate stays a real
picture. With 0.99.18 it was laid out once more, for memory this time
(15 in that note): 47 s brought to 29 s on a 26-megapixel frame. Of five
frames two are the same in every sixteen-bit value. Three differ by one
step at fewer than three values in a hundred thousand, each a level that
lies exactly between two steps.

---

## 2. Signal model

### 2.1 Conventions

$x$ is the column (0 = left), $y$ the row (0 = top). Frequencies are in
cycles per pixel; Nyquist is $0.5$. The mosaic is normalised so that black
is $0$ and white is $1$ (§3.2). The colour tile is 6×6, indexed `[y][x]`,
and it is the tile rawler reports. For every X-Trans sensor that library
reads, at the sensor origin of an X-Pro3, the 36 letters row-major are

```
GGRGGBGGBGGRBRGRBGGGBGGRGGRGGBRBGBRG
```

(`XTile::FUJI`). A frame whose corner is not the sensor origin uses the
same tile shifted by that corner (`XTile::shifted`).

### 2.2 The mosaic as a modulated signal

Let $g$ be the share of green photosites. On this tile $g = 5/9$, which
`the_tile_has_the_carriers_the_header_names` checks. Write $p_G$ for the
green sampling function, $1$ on green and $0$ elsewhere, and likewise
$p_R$, $p_B$. The two modulation patterns, stored as `pg` and `pd`, are

$$ p_g = p_G - g, \qquad p_d = p_R - p_B. $$

So $p_g$ is $1 - g$ on green and $-g$ on red and on blue, and $p_d$ is
$+1$ on red, $-1$ on blue and $0$ on green. With

$$ L = g\, G + (1 - g)\, \frac{R + B}{2}, \qquad
   C_1 = G - \frac{R + B}{2}, \qquad
   C_2 = \frac{R - B}{2}, $$

the mosaic of any full-resolution $(R, G, B)$ is exactly

$$ \boxed{\, m = L + C_1\, p_g + C_2\, p_d \,} $$

and the same identity read the other way is the reconstruction of §4.8.
The test checks the identity at every photosite of the tile on a flat
colour $(0.7, 0.4, 0.2)$.

$L$ is not $(R + 2G + B)/4$. Green is five ninths of the photosites, not a
half, and the luminance is the projection that a constant colour puts on
the mosaic with nothing left on the carriers.

### 2.3 The carriers

The patterns are periodic of period 6, so each is a sum of complex
exponentials at the frequencies $(k/6,\ l/6)$, $k, l \in \{0,\ldots,5\}$.
The coefficient the code stores is the DFT

$$ a[l][k] = \frac{1}{36} \sum_{x=0}^{5} \sum_{y=0}^{5}
   p[y][x]\, \exp\!\big(-2\pi i\, (kx + ly)/6\big), $$

and the test checks the magnitudes. $p_g$ is nonzero at eight frequencies,
four independent copies of $C_1$:

| Frequency | Bins $(k, l)$ | $\|a\|$ |
|---|---|---|
| $(\pm 1/3,\ \pm 1/3)$ | both of $\{2, 4\}$ | $2/9$ |
| $(\pm 1/3,\ 0)$ and $(0,\ \pm 1/3)$ | one of $\{2, 4\}$, the other $0$ | $1/9$ |

$p_d$ is nonzero at four frequencies, two copies of $C_2$, each of
magnitude $1/3$:

| Frequency | Bins $(k, l)$ |
|---|---|
| $(1/2,\ \pm 1/6)$ | $(3,\ 1)$ and $(3,\ 5)$ |
| $(\pm 1/6,\ 1/2)$ | $(1,\ 3)$ and $(5,\ 3)$ |

Every other bin of both patterns is empty. No carrier sits at Nyquist.
The nearest $C_1$ copies are $1/3$ c/px apart along an axis; a $C_2$ copy
lies $1/6$ c/px off the axis Nyquist. That is the whole of the spectral
picture the estimator uses. It does not assume a pass band of $0.25$ c/px,
which is the Bayer paper's figure for a carrier at Nyquist.

### 2.4 Scope

Input: a RAF whose CFA is this 6×6 tile, as rawler
decodes it. A file with another mosaic is refused ("not an X-Trans
mosaic"). The darkroom's Bayer path still refuses the RAF itself
([PAPER.md](PAPER.md) §2.4); it opens the DNG this algorithm has written.

The benchmark of §6 is not a RAF. It is the Kodak pictures sampled through
`FUJI` and quantised to 16 bit, the same protocol as the plate of the Bayer
paper, with the balance left at $1, 1, 1$ and with nothing treated as
burnt out.

---

## 3. Pre-processing

### 3.1 The frame

Mirroring a finite frame at its edges continues the mosaic only when the
first and last column and the first and last row are symmetry lines of the
tile (`XTile::mirrors`, reflect-101). `convert::frame` takes the largest
such frame inside the file's crop. At most seven columns and seven rows of
the crop are left out. A $6240 \times 4160$ crop comes out
$6238 \times 4159$, and a $6000 \times 4000$ crop comes out
$5998 \times 3997$. A crop under 24 pixels on a side is refused. The tile
stored with the frame is the sensor tile shifted to the frame's origin, and
every later shift is from that origin.

### 3.2 Black, white and balance

Each photosite is $(r - b)/(w - \bar b)$, where $b$ is that photosite's
black level (the file may give a different black on each phase of its
black tile), $\bar b$ is the mean of those black levels and $w$ is the
file's white level. The result is not the value that
is written. The written channels run from $0$ to $65535$ (`WHITE`), four
steps to each step of a 14-bit file, so the quantisation is not coarser
than the photosites'. The file's own black level is not carried in the DNG.
darktable 5.0 does not read that tag on a
three-channel picture and showed the file grey and magenta. Values the
noise puts below black are cut to $0$.

The balance is the camera's as-shot white balance, divided so that green
is $1$. When the file has no positive finite coefficients, the balance is
the one that makes the mean of each colour over the frame equal, green
still $1$. The photosites are multiplied by it before the separation. The
written channels are divided by it again, so the DNG holds the camera's own
colours and the as-shot neutral is left in the tags for the developer. The
Kodak benchmark multiplies by nothing: the picture is already the colour.

### 3.3 The colour ceiling

A photosite at white measures nothing but "at least this much". After the
balance, the three channels reach white at three different mosaic values.
The ceiling is the lowest of the three. Cutting the mosaic there makes a
burnt area flat and neutral, and the colour of the balance does not spread
from it.

The darkroom asks for the other choice, `keep_highlights` (`fuji::plate_options`).
The prior is still searched on the cut mosaic. The separation then runs on
the mosaic as recorded, so a channel that still holds something above the
ceiling stays in the DNG for a developer's highlight recovery. The prior
either way is not told about the burnt area: a burnt area has the
balance's colour and a hard edge, and it says nothing about the picture
around it. Mimizan Lab keeps the highlights. The cut is the other setting of
the same step. The benchmark cuts nothing.

### 3.4 The sRGB curve

A curve applied to every photosite of the mosaic is the mosaic of the
picture under that curve. The separation runs there, each channel is taken
back, and $L$, $C_1$ and $C_2$ are rebuilt from the linear channels
(`XSeparation::mapped`). The curve that ships is sRGB, IEC 61966-2-1, its
linear foot continued below zero and its power left in force above one:

$$
\begin{aligned}
s(v) &= 12.92\, v && v \le 0.0031308, \\
s(v) &= 1.055\, v^{1/2.4} - 0.055 && \text{otherwise,}
\end{aligned}
$$

and the inverse $s^{-1}(v) = v/12.92$ for $v \le 0.04045$, otherwise
$((v + 0.055)/1.055)^{2.4}$.

The note records why this curve and not the linear mosaic: under it the
photon noise is nearly the same at every level, so one prior can serve the
shadows and the lights, and the error is made small where it is measured.
That note's own figures, not recomputed here: about 1 dB on linear camera
pictures, 2 to 5 dB on the Kodak pictures. A square-root curve was tried
and is still in `Curve::Root`; it is not the path that ships.

The curve has a price. A mean taken under a bent curve is not the curve's
value at the mean, and a value comes back from the curve the darker the
less it scatters. §4.10 is what is done about that.

---

## 4. The demultiplexer

### 4.1 The prior

A picture is assumed to have a spectrum that falls with frequency, colour
a share of that, white noise beside both, and a Gaussian lens in front.
Write $f^2 = f_u^2 + f_v^2$ and $f_0$ for the knee. The two powers, up to
the lens and the direction, are

$$
P_L = \left( \frac{f_0^2 + f^2}{f_0^2 + 1/16} \right)^{-\alpha/2}, \qquad
P_C = \left( \frac{f_0^2 + f^2}{f_0^2 + 1/16} \right)^{-\alpha_C/2}.
$$

At $f = 0.25$ both are $1$. The lens is $\exp(-4\pi^2 \sigma^2 f^2)$, with
$\sigma$ in pixels, and $0$ means no lens. An oriented prior holds the
spectrum to one direction $\theta$ by $(\cos^2 \phi)^k$, where $\cos\phi$
is the projection of the frequency onto $\theta$. Below $0.03$ c/px that
hold fades out,

$$
d = \frac{f^2}{f^2 + 0.03^2}\, \max\!\big((\cos^2\phi)^k,\ 10^{-3}\big)
  + \left(1 - \frac{f^2}{f^2 + 0.03^2}\right),
$$

and the power is the lens times $d$ times $P_L$ or $P_C$. The slow part is
left without a direction because a prior that denies the slow colour
across its angle moves the level of a flat area. The note records the
size of that move on one noisy dark patch at ISO 3200: red $+4.8\,\%$,
blue $-3.9\,\%$. A bin at exactly half the sampling rate stands for $+1/2$
and $-1/2$ at once; an oriented prior would tell them apart, so that bin
gets the mean of the two powers.

The chrominance powers are this $P_C$, times the lens and the direction,
times a share: `chroma[0]` for $C_1$ and `chroma[1]` for $C_2$. The white
noise is one number $\nu$, `noise`, in units of the luminance power at
$0.25$ c/px. It is the noise of the green photosites. The red and the
blue photosites have $w_R\,\nu$ and $w_B\,\nu$, the two numbers of
`noise_rb`, as variances. The balance multiplies red and blue, and their
noise with them. With $w_R = w_B = 1$ the noise is the same on every
photosite, and that is the prior as it was through 0.99.14.

`Prior::default` is $\alpha = \alpha_C = 3$, $f_0 = 0.01$, both shares
$0.05$, noise $10^{-4}$, $w_R = w_B = 1$, no lens, no direction. The
search does not start there. It starts from that prior with the lens set
to $0.3$ and with `noise_rb` set to the balance of red and of blue, and
every one of the six numbers is free, and the power of the balance the
noise has is a seventh (§4.4). The default is only the centre the search
moves from, and the prior of a Markesteijn DNG, which is not this
estimator.

### 4.2 One set

Shift a frequency by a multiple of $1/6$ in either axis and it lands on
another bin of the same 6×6 family. The tile makes those thirty-six bins
one observation. Bins of two different families do not mix. For the set
whose base bin is $(u_0, v_0)$, the thirty-six mosaic bins are

$$ (u_0 + a\, W/6,\ v_0 + b\, H/6), \qquad a, b \in \{0,\ldots,5\}, $$

on a transform of size $W \times H$, both multiples of 6.

Under the prior the mosaic spectrum $M$ on that set is zero-mean and
complex-Gaussian with covariance $G$, $36 \times 36$. Number the bins
$i = 6b + a$ with $a, b \in \{0,\ldots,5\}$, so bin $i$ sits at
$(u_0 + a\, W/6,\ v_0 + b\, H/6)$. On the diagonal,

$$ G_{ii} = S_L(f_i) + \nu, $$

where $\nu$ is `noise` and $S_L$ is the luminance power of §4.1 at that
bin.

Noise that is not the same on every colour is not on the diagonal alone.
Its variance is a pattern of the tile, $\nu$ on green, $w_R\,\nu$ on red
and $w_B\,\nu$ on blue, and the transform of that pattern ties the
thirty-six bins as a carrier does. With

$$ s = \frac{w_R + w_B}{2} - 1, \qquad d = \frac{w_R - w_B}{2}, $$

the pattern is $\nu\,\big(1 + (1 - g)\,s - s\,p_g + d\,p_d\big)$ in the
patterns of §2.2. The constant goes on the diagonal,

$$ G_{ii} \mathrel{+}= \nu\,(1 - g)\,s, $$

and for every carrier of $p_g$ with its coefficient $a_g[l][k]$, every
carrier of $p_d$ with $a_d[l][k]$, and every bin $j = 6b + a$ of the set,

$$ G_{i' j} \mathrel{+}= -\nu\, s\, a_g[l][k] \quad\text{and}\quad
   G_{i' j} \mathrel{+}= \nu\, d\, a_d[l][k], \qquad
   i' = 6\,((b + l) \bmod 6) + ((a + k) \bmod 6). $$

$1 - g$ is taken as the sum of $|a_d|^2$ over the carriers of $p_d$,
which is the mean of $p_d^2$. With $w_R = w_B = 1$ nothing is added.

Each chrominance adds the rank of its own copies. The latent bin
$(a, b)$ has chrominance power $S$, the share of §4.1 times the
chrominance power at the same frequency as bin $6b + a$. A carrier whose
coefficient is $a[l][k]$, the DFT of §2.3, shifts that latent bin to the
mosaic bin

$$ i' = 6\,((b + l) \bmod 6) + ((a + k) \bmod 6). $$

For every pair of carriers of that one chrominance,

$$ G_{i' j'} \mathrel{+}= a[l][k]\, \overline{a[l_2][k_2]}\, S, $$

with $j'$ the mosaic bin of the second carrier. $C_1$ and $C_2$ both go
into the same $G$, which is how the chrominance of one kind is taken out
of the copies of the other. $G$ is Hermitian and positive definite for
$\nu > 0$ and positive $w_R$, $w_B$, and it depends on the prior and on
the transform size, not on the picture. It is factored once per prior (`Ready`), by the
lower-triangular Cholesky factor with a positive real diagonal.

### 4.3 The estimate

The most probable chrominance given $M$ and $G$ is the Wiener estimate.
With $y = G^{-1} M$ from the Cholesky factor, the chrominance of one kind
at the latent bin $(a, b)$ is

$$ \hat c = S \sum \overline{a[l][k]}\, y_{i'}, $$

the sum over that kind's carriers, $i'$ and $S$ as in §4.2.

$C_2$ takes one thing more. The luminance is what the colour leaves of
the mosaic (§4.8), so a photosite's noise is luminance unless the colour
takes it. With more noise on red and on blue than on green, the luminance
of a red photosite would have the red one's noise and the luminance of a
green one the green one's: a grain with the tile's pattern in it. That is
the dotted grain of §1.2. A colour that is $+n$ on a red photosite and
$-n$ on a blue one is $C_2$ there, and it puts $n$ into that photosite's
own channel alone. Of a photosite's noise of variance $w\,\nu$, the share
$1 - 1/\sqrt{w}$ is given to $C_2$, and what is left has the variance
$\nu$ on every photosite. The system gives back $1/w$ of the noise for
each unit of its covariance with what is asked for, so the covariance
asked for is

$$ e_R = \nu\,\max(w_R - \sqrt{w_R},\ 0), \qquad
   e_B = \nu\,\max(w_B - \sqrt{w_B},\ 0). $$

A colour with less noise than green gives nothing: to even the grain
there would be to add noise. With $e_s = (e_R + e_B)/2$ and
$e_d = (e_R - e_B)/2$, and with $\Sigma_g$ and $\Sigma_d$ the sums
$\sum \overline{a[l][k]}\, y_{i'}$ over the carriers of $p_g$ and of
$p_d$ for the latent bin $i$,

$$ \hat c_1 = S_1\, \Sigma_g, \qquad
   \hat c_2 = (S_2 + e_s)\, \Sigma_d + e_d\,\big((1 - g)\, y_i - \Sigma_g\big). $$

With $w_R = w_B = 1$ both $e$ are $0$ and this is the estimate above
(`own_noise`). The note's figure for what it brings: 0.6 to 1.3 dB on
Kodak pictures under the noise of ISO 12800 and ISO 51200.

Both
chrominances of a set come back in one transform, packed as
$\hat C_1 + i \hat C_2$, and the conjugate set at $-f$ is filled with
$\overline{\hat C_1} + i \overline{\hat C_2}$, so each picture is real.
The luminance is not taken from this solve. It is the reconstruction of
§4.8, after the bank and the second step have chosen the chrominance.

The transform is an FFT of a window. The forward transform is unnormalised,

$$ M[v, u] = \sum_{x, y} m[y, x]\, \exp\!\big(-2\pi i\, (ux/W + vy/H)\big), $$

and the inverse divides the conjugate sum by $W H$. $G$ is the covariance
of that $M$ as §4.2 builds it, with no further factor of $W H$. The window
is the tile plus a margin, and a sample that falls outside the frame is
the frame's reflect-101 continuation. What is kept is the inner tile. A
tile that meets the edge of the frame is shorter; its window is still the
full transform. The constants that ship, `XParams::default`, are a tile of
960 px and a margin of 48 px. A frame smaller than the tile is one tile,
its side the frame's raised to the next multiple of 6; the margin stays.
Tiles abut; they do not overlap in the
picture that is kept. The note calls the FFT tiling the form the method
was found in. It is the form that ships.

### 4.4 The search for the prior

The prior is the one under which the mosaic's spectrum is most probable,
the overall level left free (Whittle's likelihood). On the sets named
below, the quadratic form $q = \|L^{-1} M\|^2$ and $\log\det G$ are
accumulated. With $n$ the number of complex bins in that sum, every
window counted,

$$ E = -\big( \ln(q/n) + (\log\det G)/n \big), $$

and larger is better. Because of $q/n$, multiplying every power by the
same constant does not change $E$. The search is over the shape.

Sets are visited with the row index outer and the column index inner,
both $0,\ \mathrm{stride},\ 2\cdot\mathrm{stride},\ \ldots$ while they
stay inside the set counts $W/6$ and $H/6$. The set at the origin is
skipped. A row of sets and the row that holds its conjugates are the
same evidence. When both set-counts are multiples of the stride, only
the row with the smaller index is visited and it is counted twice.
Otherwise every strided row is counted once, a row and its conjugate
each. The two rows that are their own conjugates, the index $0$ and half
the row count when that is an integer, are counted once either way.

Nelder–Mead minimises $-E$ and two weak holds, given below. Six
coordinates are free, in this order: $\alpha$, $\alpha_C$, the log of the
$C_1$ share, the log of the $C_2$ share, the log of the noise, and the
lens. $f_0$ stays $0.01$ and is not searched. A direction is not
searched; the bank puts directions on afterwards. The coordinates are
clamped to $\alpha, \alpha_C \in [1, 8]$, each log-share to $[-14, 5]$,
the log-noise to $[-25, 8]$, and the lens to $[0, 4]$. The lens
coordinate is folded by its absolute value before that clamp, so a
negative step is a wider lens.

Where the balance is not $1, 1, 1$ there is a seventh coordinate, the
power $\kappa$ of the balance the noise has, clamped to $[0, 2]$:

$$ w_R = b_R^{\,\kappa}, \qquad w_B = b_B^{\,\kappa}, $$

with $b_R$ and $b_B$ the balance of red and of blue (§3.2). Photon noise
has $\kappa = 1$: a photosite that got half the light and is doubled has
twice the variance at the same level. Noise that does not depend on the
light has $2$. Where what the prior calls noise is the picture's own
finest detail, the mosaic is most probable with $0$, which is one noise
for all. The search starts at $\kappa = 1$. The Kodak benchmark has no
balance and no seventh coordinate.

The initial simplex is the start and one point stepped along each
coordinate, by $0.6$, $0.6$, $1$, $1$, $2$, $0.35$ and $0.5$ in the
order above.

What is minimised is

$$ -E \;+\; 3 \times 10^{-4}\,\big((\ln c_1 + 3.8)^2 + (\ln c_2 + 2.2)^2\big)
   \;+\; 3 \times 10^{-4}\,(\alpha_C - \alpha + 0.7)^2, $$

with $c_1$ and $c_2$ the two shares and every value as it is after its
clamp (`SHARES_USUAL`, `SHARES_HOLD`, `EXPONENTS_USUAL`,
`EXPONENTS_HOLD`). Under heavy noise the mosaic says next to nothing
about the shares or about the colour's exponent. The note records ends a
thousandth apart in $E$ with shares of $0.2$ and of $0.0001$, and on the
dark frame of §1.2 two of the four starts ending with the colour's
exponent at $1.00$ and $1.16$ beside a luminance near $4$, $0.001$ below
the end that was taken. Both laws are $1$ at $0.25$ c/px and the shares
are taken there, so a colour that falls with $f^1$ beside a luminance
that falls with $f^4$ has no slow colour at all. The two holds decide
where the mosaic does not. $-3.8$ and $-2.2$ are near the shares of a
studio frame at ISO 200 ($-3.7$, $-2.1$) and of the medians over 55
frames of 37 cameras ($-3.3$, $-2.0$); $-0.7$ is the median of
$\alpha_C - \alpha$ over the same frames, all of them between $-1.5$ and
$+0.9$. At this weight a share ten times off the usual costs $0.0016$.
Of the 55 frames 45 kept both shares within a factor of $1.4$ under the
hold, and 49 within a factor of $2$.

The wall of the noise was $0$, the luminance's own power at $0.25$ c/px.
The note records that the frames measured from ISO 4000 on have a
log-noise of $0.6$ to $2.0$ and the dark frame of §1.2 has $5.4$, and
that Kodak pictures far out of focus under the noise of ISO 12800 end at
$8$ with the same picture as with $12$ allowed (35.33 and 35.33 dB, 34.31
and 34.30 dB). $8$ is where no camera frame has reached it.

The centroid $c$ is the mean of every vertex but the worst $w$. The
reflection is $2c - w$ and the expansion is $3c - 2w$. The expansion
replaces the worst when it is better than the reflection and the
reflection is better than every vertex; otherwise that reflection does.
When the reflection is only better than the second worst, it still
replaces the worst. Otherwise a contraction is tried, $c + \tfrac12(c - w)$
when the reflection beats the worst and $c + \tfrac12(w - c)$ when it
does not, and it is kept when it beats both. If it does not, every vertex
but the best is moved halfway to the best. A run stops at 400 iterations
or when, after the vertices are ordered, the worst sits within
$2 \times 10^{-6}$ of the best. It was 220. The note's count: of the 48
starts of twelve frames 23 had not settled after 220, 6 after 400 and
none after 700, and the end taken after 400 was the end after 700 on all
twelve.

One start is not enough. The note records that little noise behind no lens
explains a noisy mosaic nearly as well as the noise does, and that a
search from one start ended there on some frames. Four starts are run, and
the end with the least of the sum above is kept: the start itself, plus
$6$ on the log-noise, plus $0.5$ on the lens, and plus both. The note's own figure for why the
worse end is rejected: on a mosaic with heavy noise it measures 0.5 dB
below the other, because a prior that denies the noise lets the colour
take part of it out of the luminance.

The windows are the tiles of §4.3. Along each axis the positions are
$0,\ \mathrm{step},\ 2\cdot\mathrm{step},\ \ldots$; when there are more
than three, only the first, the middle and the last are kept, and
otherwise all of them. The window's origin is that position minus the
margin, so there are at most nine. The stride that ships is 8. The search
sees the mosaic under the sRGB curve, and, when the highlights are kept,
the cut mosaic (§3.3).

### 4.5 The bank

The prior just found is the frame's mean. A line near the sampling limit
stands far above that mean, it is sharper, and red, green and blue do not
hold the same contrast in it, so the mosaic holds colour as fine as the
line. The mean takes that colour for noise, and what is not taken for
colour stays in the luminance as the dots of the tile. The first step
therefore weighs twenty-one priors, built by `convert::bank` around the
one found. The test `the_bank_holds_twenty_one_priors_around_the_one_found`
locks the construction.

| # | What it is |
|---|---|
| 1 | The prior the search returned. |
| 2–5 | The same, with the two chrominance shares multiplied by $1/16$, $1/4$, $4$ and $16$. |
| 6–13 | The share at four times, and a direction $(\cos^2\phi)^8$, which is $\cos^{16}$, at the eight angles $j\pi/8$. |
| 14–21 | A line prior at the same eight angles. |

The line prior is not a scaled copy of the one found. Its luminance
exponent is $1$ (the search never returns an exponent below $1$, and the
code takes the minimum of the found exponent and $1$). Its chrominance
exponent is $0$, so the colour does not fall with frequency. Both shares
are $1/16$. The noise is a sixteenth of the noise found, and the lens is
half the lens found. At $0.25$ c/px the chrominance power is then a
sixteenth of the luminance power. The comment on `bank` records the same
law at two other frequencies: about a fortieth of the luminance at
$0.1$ c/px, and an eighth at the limit.

That comment also records what was measured on two frames of one chart, at
ISO 160 and at ISO 3200, while the line prior was being chosen, and why
the alternatives were dropped. Sixteen times the colour found, falling
with $f^1$, clears the dots at ISO 160 and lets the noise through as
colour along every line at ISO 3200. The colour of the line prior with the
luminance exponent of the prior found is taken up by small print, which
gains about a quarter more colour scatter. As it ships, the unrest along
the finest lines goes from $1.94$ to $0.72$ beside $0.74$ on the blank
paper at ISO 160, and from $5.05$ to $3.15$ beside $3.01$ at ISO 3200; the
scatter stays within $2\,\%$ of what it was at ISO 160 and falls below it
at ISO 3200. Those figures belong to that choice. They are not the Kodak
means of §6.

### 4.6 The local evidence

At each pixel the twenty-one chrominance estimates are mixed by how
probable the mosaic around the pixel is under each prior. Every Gaussian
in this section and in §4.7 is the normalised kernel of radius
$\lceil 3\sigma \rceil$, at least one pixel, applied separably, with
reflect-101 borders. A Gaussian of $\sigma = 6$ px averages the energy.
$\ln\det G$ of one set is the sum of $2\ln L_{ii}$ over its thirty-six
diagonal entries. Per pixel, that sum over every set of the window is
divided by the number of pixels in the FFT window. A conjugate row has the
same determinant, so the rows $v_0 = 0, \ldots, \lfloor H/12 \rfloor$ with
a row that has a distinct conjugate counted twice are the same sum.
The spectrum $Y = G^{-1} M$ is transformed back by the inverse of §4.3,
and the energy at a pixel of the window is the mosaic there times the real
part of that picture. The Gaussian runs on the whole window. The score
that is kept is its inner tile, and an energy below $10^{-30}$ is raised
to that before the logarithm. The score of a prior is that logarithm, plus
$(\ln\det G)$ per pixel, minus a head start. The head start ships at $0$,
so the prior that was found has none. The weight is

$$ w = \exp\!\big(-\tfrac12 \cdot 20 \cdot (s - s_{\min})\big), $$

the $20$ being `Selection::sharp`. A prior whose exponent
$\tfrac12 \cdot 20 \cdot (s - s_{\min})$ exceeds $42$ is left out, which is
below one part in $10^{18}$ of the best weight. The mixed chrominance is
$\sum w \hat C / \sum w$. One prior alone would skip the mix; the bank
never has one.

### 4.7 The second step

The first step's colour is held to the band the prior allows. Where the
colour itself has a hard edge, the rest of it stays in the luminance as
the tile's pattern, dots along the edge. Around such an edge the picture
has two colours, and every pixel lies on the line between them:
$X_k = \mu_k + d_k\, t$, one scalar $t$ for the three channels. The line
is the same in the picture and in any blur of it, so the first step's
channels, blurred until the pattern is gone, give $\mu$ and $d$. On the
line every photosite measures the same $t$ through its own $d_k$.

`Refine::default`, one round:

| Constant | Value | Role |
|---|---|---|
| `pre` | $1$ px | Gaussian that takes the pattern out of the first step's channels before the line is fitted |
| `window` | $2$ px | Gaussian the mean and the covariance are taken in |
| `hold` | $0.15$ | Weight of the first step's own $t$ beside the photosite's |
| `floor` | $0.001$ | Scale below which the colour on the line is noise |
| `power` | $0.5$ | Exponent on the share of the variance that lies on the line |
| `check` | $4$ | Exponent of the roughness test |
| `check_window` | $1$ px | Gaussian the roughness is taken in |

The three channels of the first step are blurred by the Gaussian of
$\sigma =$ `pre`, and the mean $\mu$ and the covariance $s$ are the Gaussian
of $\sigma =$ `window` on those blurred channels and on their products.
$s$ is $3 \times 3$, channels in the order red, green, blue, each entry
the second moment minus the product of the means. If its trace $T$ is at
most $10^{-18}$, the chrominance is left as the first step left it.
Otherwise the largest eigenvector is twelve steps of power iteration,
started on the row of the largest diagonal entry, the later row when
two diagonals are equal. Each step normalises,
multiplies by $s$, and records the Rayleigh quotient of the unit vector
it multiplied. The direction $d$ that is used is the twelfth product,
normalised once more, and $\lambda$ is the Rayleigh quotient recorded at
that step. The sign is the one that start produces. With that $\lambda$,

$$ \text{on the line} = \mathrm{clamp}\!\left( \frac{3\lambda/T - 1}{2},\ 0,\ 1 \right). $$

Write $d_{C_1} = d_G - (d_R + d_B)/2$ and $d_{C_2} = (d_R - d_B)/2$, and
let the colour on the line be $\lambda\,(d_{C_1}^2 + d_{C_2}^2)$. The
window's own colour is $\mathrm{Var}\,C_1 + \mathrm{Var}\,C_2$ of $s$,

$$
\begin{aligned}
\mathrm{Var}\,C_1 &= s_{GG} + (s_{RR} + s_{BB} + 2 s_{RB})/4 - (s_{RG} + s_{GB}), \\
\mathrm{Var}\,C_2 &= (s_{RR} + s_{BB} - 2 s_{RB})/4.
\end{aligned}
$$

The share of that colour which lies on the line is the colour on the line
divided by the window's colour, the divisor at least $10^{-30}$, clamped
to $[0, 1]$. The trust is

$$
\mathrm{trust} = (\text{on the line} \cdot \text{share})^{\mathrm{power}}
\cdot \frac{\text{colour on the line}}{\text{colour on the line} + \mathrm{floor}^2}.
$$

The first step's own $t$ is $d \cdot (X - \mu)$, where $X$ is its three
channels before either blur and $\mu$ is the mean above. The photosite of
colour $c$ is one observation, $d_c\, t \approx m - \mu_c$, of weight $1$,
and the first step's $t$ has weight `hold`:

$$
t = \frac{\mathrm{hold}\, t_{\mathrm{first}} + d_c\,(m - \mu_c)}{\mathrm{hold} + d_c^2 + 10^{-9}}.
$$

The point on the line is $\mu + d\, t$. Its chrominance, by the definitions
of §2.2, replaces the old one in the proportion of the trust. Taking $t$
from the neighbouring photosites instead was tried and was worse: it blurs
where those photosites are few, red against black. The luminance is then
rebuilt by the mosaic equation of §4.8, so the photosite stays exact.

The step is kept where it leaves the luminance smoother. The roughness is
the square of the pixel minus the mean of its four neighbours, the
neighbours read with reflect-101, averaged by the Gaussian of $\sigma = 1$.
With the roughness before the step and after it,

$$ \mathrm{keep} = 1 \big/ \big(1 + (\mathrm{after}/\max(\mathrm{before},\, 10^{-30}))^{4}\big), $$

the chrominance is moved from the first step's toward the step's by
`keep`, and the luminance is rebuilt from the mosaic equation once more.
Where the step roughens the luminance, the weight goes to zero and the
first step stands. The note records that this test holds for one candidate
against the first step, and that it did not hold as a way to choose among
many priors (§1.2).

### 4.8 Back to the channels

Whatever chrominance the bank and the second step have chosen,

$$ \hat L = m - \hat C_1\, p_g - \hat C_2\, p_d. $$

Every photosite is then met exactly, by construction. The three channels,
with $g = 5/9$, are

$$
\begin{aligned}
R &= \hat L - g\, \hat C_1 + \hat C_2, \\
G &= \hat L + (1 - g)\, \hat C_1, \\
B &= \hat L - g\, \hat C_1 - \hat C_2.
\end{aligned}
$$

On a green photosite $G = m$. On a red photosite $R = m$, and on a blue
photosite $B = m$. The other two colours at that pixel are the estimate.
Each of those three channels is then passed through $s^{-1}$. $L$, $C_1$
and $C_2$ are rebuilt from those linear channels by the definitions of
§2.2 (`mapped`), and the linear channels, divided by the balance and
scaled to $0 \ldots 65535$, are what the DNG holds. A measured photosite
comes back: in the curved picture its channel is the curved mosaic, and
the inverse curve undoes that. Where the frame's noise differs between
the colours, the channels between their photosites are lifted before
they are written (§4.10). The measured photosite is not touched by that.

### 4.9 What is slow in the picture

The demultiplexer assumes a luminance and a colour of mean zero, and it
gives back as much of a colour as its prior makes probable. Under a prior
that says the frame has no colour to speak of, the slow colour goes with
the rest, and what is not taken for colour stays in the luminance as the
tile's dots. The photosites measure the slow colour themselves, so it is
taken from them and not from the prior (`separate_held`).

For each colour $c$, with $p_c$ its sampling function of §2.2 and
$\mathcal{G}$ the Gaussian of $\sigma = 24$ px (`SLOW`; the kernel and the
borders are those of §4.6),

$$ \bar m_c = \frac{\mathcal{G} * (m\, p_c)}{\mathcal{G} * p_c}, $$

the mean of that colour's photosites around every pixel, under the curve.
What goes through §4.5 and §4.6 is the rest,

$$ m' = m - \bar m_{c(x, y)}, $$

each photosite less the mean of its own colour. The three means are then
put back as colour,

$$ \hat C_1 = \hat C_1' + \bar m_G - \frac{\bar m_R + \bar m_B}{2}, \qquad
   \hat C_2 = \hat C_2' + \frac{\bar m_R - \bar m_B}{2}, $$

and the luminance is that of §4.8 on the mosaic $m$ itself. The second
step (§4.7) follows on $m$ and on this chrominance. The prior is still
searched on the mosaic and not on the rest.

The means go out whole, luminance and colour. With the colour alone held
the level leaks: a prior with much noise takes a share of the level for
noise, and what red and blue have of that over green goes to $C_2$
(§4.3). The note's figure on a Kodak picture out of focus under the noise
of ISO 12800: red and blue 1.6 and 2.6 % of the luminance too dark.

What the width does, by the note: at 12, 24 and 48 px a grey zone plate
measures 38.8, 47.5 and 52.9 dB and a tinted one 32.4, 32.9 and 32.9 dB.
With nothing held the grey plate measures 89.8 dB, the search finding
that it has no colour, and the tinted one 21.2 dB. The means take what
luminance a picture has at the carriers. Narrower, they take more of the
photosites' noise as well. On the dark frame of §1.2 the hold alone, with
the prior still at its walls, gives back 7.6 of the 8.0 %.

### 4.10 The means in light

The separation runs under the sRGB curve, and a mean under a bent curve
is not the curve's value at the mean. Taken back to light, a value comes
out the darker the less it scatters, by half the second derivative of
the way back times the variance it lacks. A photosite scatters with its
own noise, and its mean in light is the light's. A colour between its
photosites scatters with the grain the separation has left there, which
is less than the noise of a red or a blue photosite. It comes back
darker than its photosites say, red and blue more than green, and the
picture is green, its shadows most. That does not depend on the prior.
The note's figures for the separation as it was through 0.99.14: on a
studio card at ISO 51200 red stands 26 % short of its photosites where
the card has 0.9 % of white and 4 % short at 8 % of white, on the same
card at ISO 12800 9 % and 1.5 %, and at ISO 200 no colour is more than
0.3 % off at any level.

The noise of a high ISO is the light's own, and its variance in light
goes with the light. What a colour lacks of it between its photosites is
then one number $A_c$ for the frame, a variance in light for each unit
of light, and the frame says what it is (`hold_means`). The step is
taken in light, after $s^{-1}$, on the three channels $X_R$, $X_G$,
$X_B$ and on the mosaic in light $s^{-1}(m)$, which is the balanced
mosaic of §3.2.

What a value at the light $\ell$ gains by such a variance is

$$ \gamma(\ell) = \beta\, \rho^2\, \max(\ell, 0), \qquad
   \beta = \frac{\tfrac12\big(s^{-1}(v - h) + s^{-1}(v + h)\big) - \ell}{h^2}, \qquad
   \rho = \frac{2h}{s^{-1}(v + h) - s^{-1}(v - h)}, $$

with $v = s(\ell)$ and $h = 0.02$. $\beta$ is half the second derivative
of the way back and $\rho$ is the slope of the curve, which takes a
variance in light under the curve. Under the sRGB curve, above its
straight foot, a colour is then short by nearly the same light at every
level, and the note finds the frames so: on the dark frame of §1.2 red
is short by 1.5 to $1.9 \times 10^{-4}$ of white from 0.5 to 2.9 % of
white.

The frame is cut into blocks of 48 px, eight tiles, from its origin; a
remainder at the right and at the bottom is not looked at. For a colour
$c$ and a block, with the sums over the block,

- the shortfall is the mean of the mosaic in light over the photosites
  of $c$, less the mean of $X_c$ over all its pixels;
- the gain is the sum of $\gamma(X_c)$ over the pixels that are not
  photosites of $c$, divided by $48^2$;
- the scatter is the variance of the mosaic in light over the photosites
  of $c$, not below $0$, divided by their mean. A block is left out of the
  scatter when that mean is not positive, or when one of those photosites
  reaches $0.9$ (`BURNT`) of the brightest photosite of $c$ in the
  frame: burnt photosites do not scatter.

Blocks whose gain is not positive are dropped. $A_c$ is the number the
blocks are off by the least, each counted as it is and not by its
square: the blocks are ordered by shortfall over gain, and the number is
that quotient of the first block at which the gains summed so far reach
half of their total, a median weighed by the gain. Least squares was
tried. A block with an edge in it counts there by the square of what the
edge puts between the photosites of one colour and all pixels, and the
number came out above the noise itself.

What a colour lacks between its photosites is variance its photosites
have. It cannot be more than they have, and not less than nothing. What
they have is the scatter above where it is least: of the blocks with a
scatter, ordered, the one at a twentieth of their count (`FLATTEST`), or
$0$ where no block has one. $A_c$ is clamped between $0$ and that. Then
at every pixel that is not a photosite of $c$,

$$ X_c \mathrel{+}= A_c\, \gamma(X_c). $$

A photosite's own colour stays as measured.

The step is taken only where the search found the noise to differ
between the colours, $w_R \ne 1$ or $w_B \ne 1$ in the prior found. A
sharp picture without noise lacks variance between its photosites as
well, the detail that is not found there, and that does not go with the
light and is not all over the frame. The note's figure: lifted by it the
Kodak pictures lose 0.02 dB. The Kodak benchmark has no balance, so its
prior has one noise and it is not lifted.

The search finds such a difference in frames with hardly any noise as
well, and that is what the clamp is for. On three such frames the note
records that the blocks say 3.1, 2.6 and $10.4 \times 10^{-4}$ for red
where the red photosites have 0.8, 0.8 and $0.7 \times 10^{-4}$. Under
noise the clamp is not reached: red has 7.2 of $11.0 \times 10^{-4}$ on
the dark frame of §1.2, 95 of 107 on the card at ISO 51200 and 4.6 of
7.0 on a frame at ISO 4000. A number below nothing, green's
$-3.4 \times 10^{-4}$ on that card, becomes nothing.

What is left, by the note: on the card at ISO 51200 red is 7 % short at
0.9 % of white and 0.2 % at 8 % of white, and at ISO 12800 3 % and
0.3 %. A burnt area does not scatter and is lifted with the rest, by
$0.29$ of the number, which is 0.3 % of white at ISO 51200.

---

## 5. The file

The DNG is three 16-bit samples a pixel, the camera's colours, black at
$0$ and white at $65535$, lossless. No tone curve, no profile, no
sharpening, no noise reduction and no lens correction is applied. The
as-shot neutral and the camera's matrices are carried over, and so are the
exposure, the lens, the orientation and the camera's JPEG as the preview.
The file is marked as one this program wrote, and the darkroom recognises
that mark.

Markesteijn is the other reading, not a step of this estimator. The
darkroom writes it into the same DNG when it is asked: RawTherapee's
1-pass, or the 3-pass with a false-colour suppression from $0$ to $5$,
scaled into the same sixteen-bit range. The tag then carries
`markesteijn`, the pass and the suppression. Switching writes the DNG
again from the RAF that is still beside it. A Bayer RAF, including one
from Fuji, never enters this path.

On the machine it was measured on, a 26-megapixel
file takes 43 to 45 seconds and peaks at 7.8 GB on a Ryzen 7 5700U, and
RawTherapee 5.11 itself develops a file of that size with its 3-pass in
about five seconds, file to TIFF. The darkroom plans
300 bytes of that conversion per photosite, which is 7.8 GB at
26 million photosites; the peaks measured were 7.2 to 7.8 GB. Files are
converted one at a time. Those are
capacity figures, not scores. They were measured with 0.99.14. With
0.99.15 a 24-megapixel file that took 40 seconds takes 48 to 49 on that
machine, a fifth more, and its peak is not higher. With 0.99.18 the
arithmetic was laid out for memory (§7). The estimator alone, the RAF
read and the DNG not yet written, then takes 29 seconds for 47 on a
26-megapixel frame and 16 to 29 for 26 to 46 on four frames of 12 to
24 megapixels, with the machine's clock held at 1.8 GHz; the peaks
measured were 3.8 to 7.0 GB, what they were before within the 0.4 GB
that two runs of one file differ by.

---

## 6. Evaluation

The Kodak means in §6.2, and the seven McMaster rows the page draws,
are the ones on the
[comparison page](https://draganito.github.io/mimizan/xtrans/pixel/).
This text does not recompute them. Per-picture scores of the seven methods
the page draws are on the page, for the Kodak set. The McMaster pictures
are not shown, and that part of the page gives their means only.

Mimizan's rows, its pictures on the page and the leads were measured
with the separation of 0.99.15. The other programs were not run again:
their rows are as they were measured, from the same samples. What the
separation of 0.99.14 gave is in §6.4, with what was measured on camera
frames.

### 6.1 Benchmark

Kodak set, 24 pictures. 8-bit sRGB, linearised, sampled through the `FUJI`
tile, quantised to 16 bit with white at $65535$. The same samples go to
this demosaic and, as a CFA DNG, to RawTherapee 5.11. The balance is
$1, 1, 1$. The separation is the path of §3–4: the sRGB curve, the searched
prior, the bank, the second step, then back to linear light. Since
0.99.15 the slow picture is held as well (§4.9). With a balance of
$1, 1, 1$ the noise is one for all three colours and nothing is lifted
(§4.4, §4.10). Nothing is treated as burnt out. CPSNR, and the PSNR of red, green and blue, are in
dB on sRGB-encoded values $0 \ldots 255$, and 16 px of the picture's edge
are left out. The frame of §3.1 already drops a few pixels, and the inset
is what remains of those 16 inside the frame.

The pictures are the Kodak pixels as they stand.

The opponents are Markesteijn's 3-pass, the same 3-pass with false-colour
suppression 3, and the 1-pass (RawTherapee's medium). The same-colour
average is the floor, computed in the bench and not a method anyone ships:
a photosite of a colour is kept, and a missing colour is the
inverse-distance mean of that colour within four pixels. A smooth picture,
measured the same way, stays above 59 dB for every method, so the path has
no tone curve and no offset left in it. The bench's own note on alignment:
on one picture, shifting RawTherapee by a pixel drops it from 31.5 dB to
22.9 dB, and the unshifted place is the one that was measured.

Iridient X-Transformer 4.5 is the other program, with its two X-Trans
processes, v3 More Detailed and v3 Smoother. It reads a RAF and no mosaic
DNG, so the same samples were written into an uncompressed X-T1 RAF. That
camera is 14 bit with black at $1023$: a sample $v$ of the 16-bit mosaic is
stored as $\mathrm{round}(v / 65535 \cdot 15360) + 1023$. The picture sits
on the phase of the camera's tile, with 36 photosites of the same phase
around it, and the rest of the sensor is black. Clarity, capture
sharpening, both noise reductions and the lens corrections were off, and
the DNG was written uncompressed. What X-Transformer writes is a linear
DNG of three channels from black 0 to white 65535, in the camera's own
colour and not balanced. That picture, cut to the same frame, is the
estimate. A smooth picture through this path comes back at 96.3 dB with
v3 More Detailed and 97.1 dB with v3 Smoother, and one whose channels
reach 0 and 1 at 81.0 dB and 82.0 dB. Shifted by a pixel, kodim01 with
v3 More Detailed drops from 31.3 dB to between 19.6 dB and 23.2 dB, over
the eight directions. Six photosites around the picture, grey ones, or
the picture at the middle of the sensor, change kodim01 and kodim13 by at
most 0.001 dB. The program ran under Wine 10 on Linux. The
[RAFs](https://github.com/Draganito/mimizan/releases/tag/xtrans-iridient-raf)
of the Kodak set are published. The licence shipped with 4.5 has no clause
on benchmarks or on publishing results.

Adobe DNG Converter 18.7 for Windows is the third program. It reads the
mosaic DNG itself, the file RawTherapee is given, and with `-l -u` writes
a linear DNG from it: three channels of 16 bit from black 0 to white
65535, the size of the mosaic, uncompressed, with no opcode list. That
picture, cut to the same frame, is the estimate. The converter has no
setting for sharpening or noise reduction. What it writes is its own
demosaic. Enhance, the separate step Lightroom and Camera Raw offer, was
not measured. A smooth picture through this path comes back at 79.9 dB. Shifted by a pixel in any of the eight
directions, each of the 42 pictures scores lower than unshifted. A second
run writes the same samples. A smooth picture whose channels reach 0 and 1
comes back at 27.9 dB: where red and green are exactly 0 and blue is 1,
the converter writes blue as 0.15. With $1/255$ as the lowest value that
picture comes back at 54.5 dB. In the Kodak and McMaster pictures no pixel
with two channels at 0 comes back more than 0.25 under the original.

Capture One 16.9.2 for Windows is the fourth program. It was given the
same X-T1 RAF as X-Transformer, with two changes. The white balance stored
in the file is $1, 1, 1$, so the balance *Shot* multiplies nothing. Every
sample is stored at 0.55 of its value: at full level, above about two
thirds of the range, Capture One changes green by an amount that depends
on the red and the blue of the same place, and at 0.55 a picture stays
under that. In Base Characteristics the ICC profile was *No color
correction*, the curve *Linear Response*, the engine *Capture One 20/21*.
Exposure and the high dynamic range sliders were 0, sharpening 0, the four
noise-reduction sliders 0, film grain 0, and the lens corrections off. The
export was an uncompressed 16-bit TIFF at 100 % with the camera profile
embedded. That TIFF carries its transfer function as a table, and the
table takes its values back to linear light. One factor, 0.5156, the same
for the three channels and for all 42 pictures, takes them to the scale
of the original. It was measured on a smooth picture in the same export,
and is 0.55 times 0.9375.

With every setting at 0 Capture One still writes a grain into the export.
It is one fixed field: the same in red, green and blue, the same in both
smooth pictures and in three exports, with a standard deviation of 204 in
65535 on the values of the file, at every level of the smooth picture. The
field was taken from the smooth picture, as what the file holds less what
the original gives at that place, and subtracted from every picture before
the table. A value Capture One wrote as 0 stays 0. The smooth picture
comes back at 48.4 dB as exported, and at 80.2 dB with the field of an
earlier export subtracted. A second smooth picture, whose channels reach 0
and 1 and which gave nothing to the field, comes back at 43.9 dB as
exported and at 65.2 dB with the field subtracted, and away from 0 and 1
at 48.3 dB and 82.8 dB. The rows of §6.2 and §6.3 are with the field
subtracted. As exported the means are 33.07 dB on the Kodak set and 30.91
dB on McMaster. The grain costs up to 0.8 dB on a Kodak picture and up to
1.5 dB on a McMaster picture. The samples were stored at 0.55 and the
picture is scaled back up, and the grain with it, so as exported the grain
is larger here than in a file at full level. With noise reduction at its
defaults, 50, 50, 50 and 0, the means are 33.40 dB and 31.34 dB. Shifted
by a pixel in any of the eight directions, each of the 42 pictures scores
lower than unshifted.

`leads` is how many of the 24 pictures a method is the highest on. Ahead,
in the sentence under the table, means at or above the 3-pass on every
picture. The two are the same number here and they are not the same
definition.

### 6.2 The Kodak set

[The comparison](https://draganito.github.io/mimizan/xtrans/pixel/):

| Method | CPSNR | R | G | B | leads |
|---|---|---|---|---|---|
| Mimizan | 39.85 | 39.22 | 42.33 | 38.87 | 24/24 |
| Iridient v3 More Detailed | 34.58 | 33.72 | 36.40 | 34.17 | 0/24 |
| 3-pass | 34.17 | 33.58 | 36.60 | 33.52 | 0/24 |
| 1-pass (medium) | 33.78 | 33.20 | 36.05 | 33.18 | 0/24 |
| Adobe DNG Converter 18.7 | 33.49 | 33.59 | 34.41 | 32.68 | 0/24 |
| Iridient v3 Smoother | 33.46 | 32.37 | 35.70 | 33.03 | 0/24 |
| Capture One 16.9.2 | 33.36 | 33.74 | 35.10 | 32.02 | 0/24 |
| 3-pass, false colour suppression 3 | 32.28 | 34.09 | 35.77 | 29.74 | 0/24 |
| same-colour average | 27.81 | 27.14 | 29.55 | 27.18 | 0/24 |

Ahead of the 3-pass on all 24 pictures, by 5.7 dB, and ahead of
Iridient's v3 More Detailed on all 24, by 5.3 dB. v3 More Detailed sits
0.41 dB over the 3-pass and is above it on 13 pictures. v3 Smoother sits
0.71 dB under the 3-pass and is above it on 6. Ahead of Adobe DNG
Converter on all 24, by 6.4 dB. Adobe DNG Converter sits 0.68 dB under the
3-pass and is above it on 5 pictures. Ahead of Capture One on all 24, by
6.5 dB. Capture One sits 0.81 dB under the 3-pass and is above it on 4
pictures. The 1-pass mean sits
0.39 dB under the 3-pass. False-colour suppression 3 lowers the figure, and the blue
most of all, because it takes out colour the original picture has. Green
is this demosaic's best channel. These pictures have no lens of their own:
every difference from the original is the demosaic's.

The comparison page draws Mimizan, both Iridient processes, Adobe DNG
Converter, Capture One, the 3-pass and the 3-pass with suppression 3, and
those seven rows are the means above. The 1-pass and the same-colour
average are part of the same measurement and are not drawn.

### 6.3 McMaster

The same measurement on the 18 McMaster pictures, 500×500, as published
by Zhang, Wu, Buades and Li, Journal of Electronic Imaging 20(2),
023016, 2011. Each picture is linearised, sampled through the `FUJI`
tile and quantised to 16 bit, as it stands: no blur, no extra scale.
The balance is $1, 1, 1$. Nothing is treated as burnt out. CPSNR and
the PSNR of red, green and blue are in dB on sRGB-encoded values
$0 \ldots 255$, and 16 px of the picture's edge are left out, the same
inset as §6.1. The pictures themselves are not in this tree.

The number is the mean over the 18 pictures.

| Method | CPSNR | R | G | B |
|---|---|---|---|---|
| Mimizan | 36.87 | 36.85 | 40.48 | 35.11 |
| Iridient v3 More Detailed | 33.25 | 33.52 | 37.30 | 31.27 |
| Iridient v3 Smoother | 33.13 | 33.04 | 37.53 | 31.33 |
| Adobe DNG Converter 18.7 | 33.00 | 33.32 | 35.10 | 31.71 |
| 3-pass | 32.14 | 30.86 | 37.71 | 31.32 |
| 1-pass (medium) | 31.91 | 30.63 | 37.36 | 31.12 |
| Capture One 16.9.2 | 31.36 | 33.00 | 37.18 | 28.47 |
| 3-pass, false colour suppression 3 | 28.84 | 30.95 | 33.75 | 25.91 |
| same-colour average | 28.18 | 27.52 | 30.06 | 27.76 |

Mimizan is 4.7 dB ahead of the 3-pass on the mean, and 3.6 dB ahead of
Iridient's v3 More Detailed, above both Iridient processes on all 18
pictures. v3 More Detailed sits 1.11 dB over the 3-pass and is above it on
14 pictures, v3 Smoother 0.99 dB over it and above it on 12. Iridient was
measured through the same X-T1 RAF as in §6.1. Mimizan is 3.9 dB ahead
of Adobe DNG Converter and above it on all 18 pictures. Adobe DNG
Converter sits 0.86 dB over the 3-pass and is above it on 10 pictures.
Mimizan is 5.5 dB ahead of Capture One and above it on all 18 pictures.
Capture One sits 0.78 dB under the 3-pass and is above it on 5 pictures.
Blue is its lowest channel, and on mcm01 and mcm16 its blue is 20.7 dB
and 19.6 dB. The 1-pass mean sits
0.23 dB under the 3-pass. False-colour suppression 3 lowers the figure,
and the blue most of all, because it takes out colour the original
picture has. Green is this demosaic's best channel.

The comparison page draws Mimizan, both Iridient processes, Adobe DNG
Converter, Capture One, the 3-pass and the 3-pass with suppression 3. The
1-pass and the same-colour average are part of the same measurement and
are not drawn.

### 6.4 Since 0.99.15

The page and the tables of §6.2 and §6.3 were first measured with the
separation of 0.99.14. The same bench (`xtrans-kodak`), the same samples,
before and after:

| Set | Method | CPSNR | R | G | B |
|---|---|---|---|---|---|
| Kodak | Mimizan, 0.99.15 | 39.85 | 39.22 | 42.33 | 38.87 |
| Kodak | Mimizan, 0.99.14 | 39.81 | 39.19 | 42.30 | 38.82 |
| McMaster | Mimizan, 0.99.15 | 36.87 | 36.85 | 40.48 | 35.11 |
| McMaster | Mimizan, 0.99.14 | 36.82 | 36.79 | 40.44 | 35.08 |

Of the Kodak pictures twelve are higher than they were and twelve lower,
between $-0.30$ dB on kodim01 and $+0.50$ dB on kodim12. Of the McMaster
pictures the lowest is $-0.05$ dB on mcm16 and the highest $+0.27$ dB on
mcm15. With either version Mimizan is the highest on every picture of
both sets. The 3-pass comes back the same to the last digit from one run
to the next. The 3-pass with suppression 3 does not: a picture moves by
up to 0.008 dB between two runs of RawTherapee, and its rows are those of
the first measurement.

The change was not made for these pictures. It was made for camera
frames under noise, and what follows are the note's figures, measured on
the mosaic with no original to compare with. Each colour's mean over a
block of 24 px is taken from its own photosites for the mosaic and from
all pixels for the picture. The colour in the blocks is the sum of
$|C_1| + |C_2|$ of those means over the sum of their luminance. The
colour finer than the blocks is the same sum per pixel, of what $C_1$
and $C_2$ differ by from their block's mean.

| Frame | Measure | 0.99.14 | 0.99.15 | Mosaic |
|---|---|---|---|---|
| X-T2, ISO 12800, dark, most of it out of focus | colour in the blocks | 1.4 % | 7.6 % | 8.0 % |
| X-T2, studio card, ISO 51200 | colour finer than the blocks | 16.6 % | 8.6 % | |
| X-T2, studio card, ISO 51200 | red short of its photosites at 0.9 % of white | 26 % | 7 % | |

The first frame is the one the search stood at its walls on (§1.2). On
the card the colour finer than the blocks is noise that was taken for
colour. A card of the same series at ISO 200 ends with $\kappa = 0$, and
its colour finer than the blocks is 4.4 % before and after.

What it costs and brings where there is an original: the Kodak pictures
behind a lens of $\sigma = 0.75$ px, with noise whose variance goes with
the light as it was measured on an X-T2, and that camera's balance. The
figures are means over the set and were measured before the clamp of
§4.10 was added. The CPSNR is in the note; the colour's error and the
walls are of the same runs. The colour's error is the root mean square
error of $C_1$ and $C_2$ over the mean luminance.

| Picture and noise | CPSNR, 0.99.14 | 0.99.15 | Colour's error, 0.99.14 | 0.99.15 |
|---|---|---|---|---|
| sharp, ISO 12800 | 35.36 | 35.47 | 7.2 % | 6.9 % |
| sharp, ISO 51200 | 26.72 | 26.13 | 19.5 % | 16.0 % |
| sharp and dark, ISO 12800 | 35.05 | 34.75 | 13.2 % | 11.4 % |
| dark and blurred but for a disc, ISO 12800 | 35.61 | 34.91 | 13.0 % | 8.3 % |
| the same at 0.3 of the contrast | 33.38 | 35.12 | 17.7 % | 7.4 % |
| no noise | 53.36 | 53.35 | | |

The CPSNR falls in three of the five rows with noise, by 0.3 to 0.7 dB,
and the colour's error falls in all five. In the fourth row the prior of
0.99.14 stood at a wall on 22 of the 24 pictures, in the fifth on all,
and in the second on 16. With 0.99.15 it is 2, 1 and none.

---

## 7. Implementation notes

- The covariance of a set is factored once per prior (`Ready::set`) and
  applied to every tile. The rows of sets $v_0 = 0, \ldots, \lfloor H/12 \rfloor$
  are solved. The other rows are the conjugates, filled without a second
  factorisation. A pivot that is not positive is replaced by $10^{-300}$
  before the square root, so the factor stays defined.
- Eight tiles are transformed together, and four of them go through one
  set's triangular solve side by side. The count does not change the
  values. A sum of products is not reordered.
- The spectra of the search windows are computed once and reused for every
  vertex of the simplex. The bank recomputes them once and reuses them for
  all twenty-one priors.
- The first step waits for memory more than for arithmetic, so each of its
  buffers is written once and read once. A batch's spectra are laid out by
  sets, the solved half only, and a tile's columns are weighed in strips as
  the inverse transform leaves them. $G^{-1}M$ of two tiles comes back in
  one transform, one in the real part and one in the imaginary. With
  `sharp` at $20$ the weight of §4.6 is the tenth power of a ratio of two
  levels, taken by products, without a logarithm or an exponential at a
  pixel. Those two are the same to rounding, $10^{-12}$ of the mosaic and
  $3 \cdot 10^{-16}$ of a weight where the tests measure them. The rest
  gives the bits it gave, and a selection whose evidence reaches beyond
  the tiles' margin is weighed on whole planes as before.
- `logdet` in the score is $(\ln\det G)$ per pixel of the FFT window, as
  §4.6 states it. The likelihood of §4.4 is a different sum: every
  `stride`-th set, the origin left out, a conjugate row counted twice only
  when both set-counts are multiples of the stride.
- The second step's trust and the roughness weight are ordinary multiplies
  of the chrominance. They do not re-enter the 36×36 solve.
- The three means of §4.9 are six Gaussians of $\sigma = 24$ px on the
  frame, and §4.10 is a few passes over the frame for each colour.
  Neither enters the 36×36 solve. The noise of red and blue does: it is in $G$,
  so it is factored with the rest, once per prior.
- The darkroom writes the DNG once, beside the RAF, and opens the DNG
  after that. A later open does not run this estimator again unless the
  other reading is asked for, which writes the same DNG over again.

---

## 8. Limitations

- This is a demosaic. Three colour values are estimated at every pixel.
  The guarantee of the Bayer paper, that no pixel is a computed value,
  does not apply here and is not claimed. What is claimed is §4.8: the
  photosite that was measured is the channel of its own colour.
- The prior is a model of a picture, a falling spectrum plus noise plus a
  lens. A picture that is not of that kind is weighed toward whichever
  prior in the bank explains it, and the bank is still twenty-one versions
  of the same model. Nothing in the estimator is a measured sum in the
  sense of the Bayer separation.
- The FFT tiling is the shipping form. A release built as one filter per
  carrier was the thing §1 left behind, not a faster writing of this
  solve.
- Of Adobe, the demosaic of DNG Converter was measured. Enhance in
  Lightroom and Camera Raw is another method and was not. Iridient
  X-Transformer, Adobe DNG Converter and Capture One were measured on the
  pictures as they stand only, Iridient and Capture One through an X-T1
  RAF at 14 bit with their sharpening and noise reduction off. Capture
  One's figures are with its fixed grain subtracted (§6.1).
- The Kodak and McMaster figures are re-mosaicked charts. They have no
  lens of their own. No camera chart is in this paper.
- Two cameras were tried as files when this was first written, an X-Pro3
  and an X-E3. For 0.99.15 the search and the separation were run on 49
  files of 35 cameras, 36 of them samples of raw.pixls.us and 13 of
  test charts. A RAF
  that rawler reads and whose tile is an X-Trans tile should convert;
  that has not been a census of Fuji bodies.
- The two holds of §4.4 are habits of the frames they were measured on,
  not a law. A frame whose colour is far from the usual and which is
  noisy enough for the mosaic to say little about it is pulled toward
  the usual.
- $\kappa$ ends at $2$, as high as it is searched, on 14 of those 49
  files and at $0$ on 10. The 14 have a noise below $0.09$, where the
  five frames from ISO 4000 on have $1.8$ to $214$ and end between $1.1$
  and $1.4$. On a frame with hardly any noise, what the prior calls
  noise is partly the picture's finest detail, and $\kappa$ there is not
  a measurement of the sensor.
- The lift of §4.10 is one number for a colour and a frame. It assumes
  the missing variance goes with the light, which is so for photon noise
  and not for detail. The clamp keeps detail from being lifted as noise
  where a frame has a flat twentieth. A frame without one, and with
  hardly any noise, keeps the number its detail gives, up to what its
  photosites differ by there. On the card at ISO 51200 the clamp leaves
  green 1.6 % above its photosites at 0.9 % of white, for 1.3 % without.
- On Kodak pictures under heavy noise, three of the five cases measure
  0.3 to 0.7 dB lower than with 0.99.14 (§6.4). On one camera frame of the 49,
  with a third of its luminance as fine colour, the picture's mean
  colour is 0.4 % of the luminance off the mosaic's, for 0.2 % before.
- Highlights above the ceiling are either cut, or kept without the prior
  having seen them (§3.3). There is no highlight reconstruction beyond
  that.
- The DNG drops the file's black level on purpose (§3.2). A developer that
  expects the noise around black to keep both signs will not find it.
- No noise reduction, no lens correction, no sharpening. Those belong to
  whoever prints the DNG. In this program that is the darkroom of
  [PAPER.md](PAPER.md), which does not separate the file a second time.

---

## References

- D. Alleysson, S. Süsstrunk, J. Hérault, "Linear demosaicing inspired by
  the human visual system", IEEE Trans. Image Processing 14(4), 2005.
  The frequency picture a per-carrier attempt starts from. Not the
  estimator of §4.
- E. Dubois, "Frequency-domain methods for demosaicking of Bayer-sampled
  color images", IEEE Signal Processing Letters 12(12), 2005. The
  observation that a chrominance present twice can be told from a leak
  into one copy. The X-Trans copies are not his.
- P. Whittle, "Estimation and information in stationary time series",
  Arkiv för Matematik 2, 1953. The spectral likelihood of §4.4, with the
  overall level left free as the code states it.
- J. A. Nelder, R. Mead, "A simplex method for function minimization",
  The Computer Journal 7(4), 1965. The search of §4.4.
- IEC 61966-2-1, the sRGB curve of §3.4. The constants in the code are the
  ones written out there.
- RawTherapee 5.11, `rtengine/xtrans_demosaic.cc`, the Markesteijn demosaic
  used as the comparison and as the other reading of §5. GPL-3.0, the same
  terms as this program.
- Iridient X-Transformer 4.5 for Windows, Iridient Digital. The second
  comparison of §6, measured as a program. Its source is not public.
- Adobe DNG Converter 18.7 for Windows, Adobe. The third comparison of
  §6, measured as a program. Its source is not public.
- Capture One 16.9.2 for Windows, Capture One A/S. The fourth comparison
  of §6, measured as a program. Its source is not public.
- The X-T1 RAF the samples were written into is
  [`Fujifilm - X-T1 - 14bit 14bit uncompressed (3:2)`](https://raw.pixls.us/data/Fujifilm/X-T1/20171229_110916.RAF)
  from raw.pixls.us, listed there as CC0.
- D. Bojovic, [PAPER.md](PAPER.md), the Bayer separation. The darkroom that
  prints the DNG.

---

## Appendix A. Reproduction recipe

The path the darkroom writes when Markesteijn is off. The highlights are
kept.

```
input:  X-Trans RAF, 6×6 tile, black levels, white level, as-shot WB
1.  frame := the largest mirror-safe sub-frame of the crop          §3.1
2.  m := (raw − black_at) / (white − black)                         §3.2
3.  balance := as-shot / green, else the frame's grey;  m *= balance
4.  ceiling := min(balance);  cut := min(m, ceiling)                §3.3
5.  curve := sRGB                                                   §3.4
    prior is fit on curve(cut)
    separation sees curve(m) if highlights are kept, else curve(cut)
6.  start := Prior::default with lens 0.3,
             noise_rb := (balance of red, balance of blue)
    prior := fit_prior(seen, tile, XParams::default, start,
                       stride 8, all six free, and the power of the
                       balance in the noise where there is a balance;
                       the two holds; 400 rounds, four starts)      §4.4
7.  bank := the found prior, ×{1/16, 1/4, 4, 16} colour,
            eight directions at 4× colour,
            eight line priors                                       §4.5
8.  means := each colour's photosites under a Gaussian of 24 px     §4.9
    rest := seen − the mean of each photosite's own colour
    (C1, C2) := separate_bank(rest, tile, bank, Selection::default) §4.6
    C1 += mean_G − (mean_R + mean_B)/2;  C2 += (mean_R − mean_B)/2
    L := seen − C1·pg − C2·pd                                       §4.8
9.  refine once, Refine::default, on seen                           §4.7
10. channels := rgb(); each channel := sRGB⁻¹(channel)
    L, C1, C2 := the definitions of §2.2 on those channels          §4.8
11. if the prior's noise_rb is not (1, 1):
    each channel, where it is not its own photosite,
    += A_c · γ(channel), A_c from the blocks of 48 px,
    clamped to 0 … the scatter of the colour's own photosites       §4.10
12. written := clamp(channel / balance × 65535, 0, 65535)
    DNG, 16 bit × 3, lossless, as-shot neutral and matrices in the tags
```

`XParams::default` enters only as the tile of 960 and the margin of 48.
Its per-carrier bands are the abandoned path of §1.2 and are not consulted
when `lmmse` is set, which the bank sets for every prior.

`Selection::default` is $\sigma = 6$, `sharp` $= 20$, `bias` $= 0$.
`Refine::default` is the table of §4.7.

The Kodak benchmark is steps 5–10 with the balance omitted, the ceiling
omitted, and the mosaic already equal to the linear picture quantised to
16 bit. With no balance, `noise_rb` stays $(1, 1)$: the search has its
six coordinates and step 11 is not taken. The page that draws the pixel-sharp condition is
[here](https://draganito.github.io/mimizan/xtrans/pixel/).
