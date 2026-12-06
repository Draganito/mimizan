# The three-colour plate

Colour pictures without demosaicing, on Prokudin-Gorsky's principle.

## What Prokudin-Gorsky did

Miethe's additive three-colour process (Berlin 1902, camera by Bermpohl),
which Prokudin-Gorsky learned in 1902 and used for the Russian survey of
1909–1915. One 9×24 cm glass plate, three 8×9 cm fields, exposed one after
the other through a blue, a green and a red filter (blue at the top of the
plate, green, red at the bottom); three to four seconds for the three in
1904, 1/10, 1/10 and 1/4 s in bright sun, the red exposure longer because
the ethyl-red sensitised plates were weakest there. The ratio of the three
exposures is the white balance. The filters cut the spectrum into
400–500, 500–600 and 600–700 nm. The negative plate was contact-copied
onto one positive plate, so the three positives share one exposure and
one development and the relation of their densities is kept. The three
positives were projected through three lenses and the same three filters,
and the light added up on the screen; the lamps and the register of the
side lenses were the only controls. The Library of Congress today scans
the plate, cuts it into three frames, registers red and blue on green and
puts the frames straight into the RGB channels, without a colour matrix.

Colour film did the same thing simultaneously (three sensitised layers)
and subtractively (dye couplers, cyan, magenta, yellow), and added a
colour matrix in the emulsion (the orange mask: coloured couplers that
correct the dyes' unwanted absorptions). Each layer has its own curve;
where the three are not parallel the colour turns with the density
(crossover). The red layer, at the bottom of the pack, resolves least:
colour is softer than drawing in every film.

## The plate in Mimizan

The three exposures are three mixes of one separation. From §2.2 of the
paper, with weights `w` on the balanced channels,

    out = L̂ + (w_G − w_R − w_B)·Ĉ1' + 2·(w_R − w_B)·Ĉ2'

so pure red (1,0,0) gives `R̂ = L̂ − Ĉ1' + 2Ĉ2'`, pure green `Ĝ = L̂ + Ĉ1'`,
pure blue `B̂ = L̂ − Ĉ1' − 2Ĉ2'`. Every plate is the same full-resolution
luminance with a different band-limited chrominance added; every pixel of
every plate is a weighted sum of photosites the sensor measured. The three
plates are in register by construction. The drawing of the colour print
is, pixel for pixel, the drawing of the monochrome negative.

The taking filters (`crates/mimizan-core/src/plate.rs`) are three weight
triples, each summing to one so grey gives three equal plates:

- `camera` (default): the rows of the inverse of the normalised
  `xyz_to_cam · rgb_to_xyz`, i.e. the camera's D65 colour matrix towards
  the output primaries, as a RAW converter applies it. Colorimetric; the
  weights are negative off the diagonal. For the Z f towards Adobe RGB:
  red `+1.010 +0.263 −0.273`, green `−0.156 +1.552 −0.396`,
  blue `−0.023 −0.302 +1.325`. The matrix is read from rawler's
  per-illuminant table (D65 first); the file's own single matrix was
  empty for the Z f.
- `wratten`: Wratten 25, 58 and 47 from `mix.rs` in front of the
  panchromatic emulsion, crosstalk included (red passes 8 % of green,
  blue 25 %). The emulsion is the camera file's calibrated response, or
  the native 0.25 / 0.50 / 0.25 without one; the mix of the monochrome
  negative does not reach the plate (0.15.2; before, the mix stood behind
  the glass).
  The softer palette of the historical glass. For the Z f: red
  `0.820 0.180 0`, green `0.033 0.905 0.062`, blue `0.012 0.264 0.725`.
- `channels`: the balanced channels as they are, what the Library of
  Congress does. The fake-Bayer bench uses it, since the truth there is the
  picture itself and there is no camera.

The white balance before the separation stays what it was: it is the ratio
of the three exposure times. It also sets where each channel clips. A
burnt-out photosite reads its multiplier: green 1, red and blue 1.6 to
2.3 on a daylight file. A burnt-out neutral therefore leaves the sensor as
`(k_R, 1, k_B)`, a strong magenta no scene had, and the camera matrix,
with its negative coefficients, sends the green plate below paper white
while red and blue go over it. Up to 0.15.5 that printed as pink
highlights. From 0.15.6 to 0.18.14 a gate removed the chrominance where
a green photosite was burnt out; a neutral highlight was right, but a sky
that burnt out one channel after the other lost all its colour at the
first burnt-out green, with a hard edge.

Now the separation has a colour ceiling: the lowest balanced level at
which a photosite of any colour counts as saturated, about 0.98 on a
daylight file, where green clips first. What a photosite reads above it counts as
light and not as colour. The luminance is estimated from the mosaic as it
is; the chrominance is the estimate of the mosaic held to the ceiling. A
burnt-out neutral is held to one level in all three channels and has no
colour: the three plates are the luminance there, a neutral, and go
towards paper white together, like the shoulder of a slide. A channel that is still measured
below the ceiling keeps its distance to the burnt-out ones, so a sunset
keeps its yellow until blue burns out too. A channel that goes over the
ceiling alone is held there and its excess is light in all three plates:
a burnt-out red stays red and pales towards white with the exposure.
Nothing is reconstructed, and the luminance, and with it the native
negative, does not see the ceiling (PAPER §5.5).

That luminance goes on above 1, the level at which green is full, as
long as red or blue still measures, and the negative keeps it (PAPER
§6.1). A burn over a burnt-out sky therefore brings it down with its
gradation in all three plates alike: as a neutral, with colour only
where a channel was still below the ceiling.

**The file.** One 16-bit linear grey TIFF with the three frames stacked,
blue at the top, green, red at the bottom, in the sensor orientation; the
negative's JSON carries a `plate` object with the frame order, the frame
height, the filter set and its three weight triples. Any viewer shows it
as what it is, a three-frame plate; the existing print path prints it as
a contact copy. The mask sidecar is one frame, the same for all three.
Where a frame stands above 1 the samples of all three are divided by the
highest value, and the JSON names it as `range` (PAPER §6.1).

**The print.** `print` recognises the `plate` object, splits the frames
and runs the one pass three times with the same layout, the same crop,
the same paper and the same two exposures. Grey therefore stays grey at
every density (no crossover, by construction, which film never had), and
saturated colours run towards white in the shoulder and darker in the toe,
the slide look. The three positives become the three channels of an
RGB TIFF (16 bit, or 8 with `--bits 8`) or JPEG whose primaries are the
projection filters: sRGB by default (the standard: a gallery and a print
service show the file as it is), or Adobe RGB (1998) on request, whose
transfer curve is exactly the gamma 2.2 of the paper's encoding and whose
gamut holds the saturated primaries better. The embedded profile is a
matrix/TRC profile with the D50-adapted colorants. The sRGB file is
written on the sRGB curve, each value as the sRGB encoding of the light
it stands for, under the profile `sRGB IEC61966-2.1`; the Adobe RGB
file keeps the gamma 2.2 under a profile named `compatible with Adobe
RGB (1998)`. The window shows a plate in sRGB in the file's samples
(`print::file_sample`, the rule the writer uses), so the screen and the
exported file are one picture down to the deep shadows, where the two
curves part by up to 3 L*; its histogram and clip marks stay on the
print's values. `--lamp R,B` adds stops of exposure to the red and
blue positive, the lamps of the projector; it is the only colour control.

```bash
mimizan negative photo.nef -o photo_plate.tif --plate            # camera filters
mimizan negative photo.nef -o photo_plate.tif --plate wratten
mimizan print photo_plate.tif -o photo_colour.tif --paper 0,0 --size 30x40cm
mimizan print photo_plate.tif -o photo_colour.tif --paper 0,-0.5 --lamp 0.1,-0.1
```

Without `--plate` nothing changes: the same file and the same recipe give
the same bytes as 0.12.0. The plate came in 0.13.0; 0.14.0 made it the second process of the desktop; 0.15.0 removed the last computed pixel (§5 of the paper).

**The desktop.** The plate is the second process of the darkroom, beside
the monochrome negative: *Monochrome · Plate* centred in the Enlarger's title, or the key
P. The choice is the darkroom's, not the file's: the strip shows the folder
as slides, the Enlarger shows the taking filters and the primaries where
the monochrome mix stands (the Wratten set keeps the mix beside it, since
it follows it), the two lamps follow the paper's two exposures as sliders
in stops, the Print window names the RGB file and its profile, and the next
file opens in the same process. It is a re-mix, not a re-development: the
separation stays, the picture turns to colour at once, in the fitted view,
at 100 % and in the print box, all through the same table as the grey. The
print histogram stays the monochrome mix's, the plate's luminance, with the
three channels drawn as outlines over it. The plate and the lamps are part
of the development the history undoes, and the recipe beside the RAW
carries them (`plate`: filters, primaries, lamps) and the mix (`mix`), so
a file comes back in the process it was left in; `negative --recipe` and
`print --recipe` read the same file.

## Out of the darkroom

Since 0.16 the plate can leave as a linear DNG instead of a print
(*Negative…* in the Print window, `mimizan negative --dng`). It is the
channels plate with the white balance undone, three samples per pixel
under `LinearRaw`, the camera's matrix and as-shot neutral in the tags:
a RAW of that camera with the demosaicing already done by the
separation. Lightroom, darktable or RawTherapee open it and apply their
own profile, white balance and tone. The taking filters, the projector
lamps and the paper are not in it; they are the print's.

## Measured

`mimizan bench plate`: the Kodak set as fake Bayer mosaics, the plate with
`channels` filters against the demosaiced RGB of libraw and RawTherapee
5.11. CPSNR on sRGB-encoded values, border 16 px, 24 pictures. Report and
JSON in `out/plate/`.

Three conditions, as in the monochrome bench: the pictures pixel-sharp
(`bench plate`), behind a lens (`--blur 0.75`, a Gaussian of σ 0.75 px
before sampling, the sharpest real lens on a real sensor), and at twice
the size (`--scale 2`, the picture upsampled 2× before sampling, a 48 MP
sensor seen from the distance of 12 MP). Mean CPSNR and R/G/B PSNR in dB;
the leads column counts pictures won, the removed rows among the
contenders. The tables show a selection of the sixteen demosaicers; every
one of them is in the report. Among all sixteen, without the removed rows,
the plate is thirteenth of seventeen pixel-sharp, sixth behind a lens and
first at twice the size. The rows marked *removed* are the
plate with the nonlinear last-octave step of 0.11–0.14; 0.15 took that
step out (every pixel is a measured sum again), and the rows stay so the
decision can be read against the numbers it was made on.

Pixel-sharp (the synthetic case no camera produces):

| Method | CPSNR | R | G | B | leads |
|---|---|---|---|---|---|
| LMMSE (RawTherapee) | 39.42 | 39.14 | 42.29 | 38.27 | 23/24 |
| plate + reconstruct (removed) | 38.31 | 38.51 | 40.86 | 36.71 | 1/24 |
| AMaZE (RawTherapee) | 36.49 | 36.04 | 39.93 | 35.42 | 0/24 |
| DCB (RawTherapee) | 35.87 | 35.69 | 38.70 | 34.90 | 0/24 |
| DHT (libraw) | 35.35 | 34.78 | 37.13 | 34.75 | 0/24 |
| **plate** | 33.46 | 33.57 | 36.57 | 31.70 | 0/24 |
| VNG (libraw) | 33.26 | 32.94 | 36.60 | 31.77 | 0/24 |

Behind a lens (σ 0.75 px):

| Method | CPSNR | R | G | B | leads |
|---|---|---|---|---|---|
| plate + reconstruct (removed) | 46.51 | 47.96 | 52.63 | 43.75 | 7/24 |
| RCD (RawTherapee) | 46.19 | 45.91 | 50.05 | 45.18 | 6/24 |
| LMMSE (RawTherapee) | 46.16 | 44.99 | 49.27 | 45.95 | 8/24 |
| DCB (RawTherapee) | 46.03 | 46.18 | 51.55 | 44.61 | 3/24 |
| AMaZE (RawTherapee) | 45.61 | 45.55 | 49.64 | 44.51 | 0/24 |
| DHT (libraw) | 45.01 | 43.65 | 47.34 | 45.46 | 0/24 |
| **plate** | 44.98 | 47.16 | 51.83 | 41.92 | 0/24 |
| AHD (libraw) | 41.90 | 44.58 | 48.43 | 38.74 | 0/24 |

Twice the size (scale 2):

| Method | CPSNR | R | G | B | leads |
|---|---|---|---|---|---|
| plate + reconstruct (removed) | 47.53 | 48.15 | 52.96 | 45.20 | 19/24 |
| **plate** | 47.24 | 48.37 | 53.09 | 44.62 | 4/24 |
| RCD (RawTherapee) | 45.42 | 45.32 | 49.21 | 44.16 | 0/24 |
| DCB (RawTherapee) | 45.22 | 45.42 | 49.73 | 43.78 | 0/24 |
| LMMSE (RawTherapee) | 44.75 | 44.09 | 47.65 | 44.04 | 1/24 |
| AMaZE (RawTherapee) | 44.51 | 44.45 | 47.74 | 43.46 | 0/24 |
| AHD (libraw) | 42.43 | 44.06 | 47.89 | 39.65 | 0/24 |

The comparison pages also draw the plate mixed from the bands measured for a pixel-sharp picture, beside the original. Those bands are the separation being tested as the one that replaces the plate in the tables. The published plate stays until that test is done. On the same three conditions that plate is 34.81 (R 35.91, G 39.27, B 32.27), 43.72 (R 46.39, G 49.62, B 40.58) and 45.20 (R 46.30, G 49.62, B 42.78) dB. The picture to its right is the plate in the tables above, unchanged. Those bands gain 1.35 dB on the pixel-sharp pictures and give ground behind a lens and at twice the size. The numbers are the test so far.

Reading: on the synthetic pixel-sharp pictures the band limit of the
chrominance costs the plate 6 dB against the best demosaicer; the removed
step recovered all but 1.1 dB of it, by computing pixels. Once the
picture has passed a lens the gap is 1.2 dB: RCD, LMMSE and DCB stand
within 0.2 dB of one another at the top, AMaZE and DHT are ahead of the
plate as well (by 0.6 and 0.03 dB), the other eleven are behind it; with
the removed step the plate stood 0.3 dB above the three. At the sampling of a
real high-resolution sensor the plate leads by 1.8 dB. The step was worth
close to 5 dB where no camera goes, 1.5 dB behind the sharpest lens and
0.3 dB at twice the size: that is what a measured sum at every pixel costs
the plate in CPSNR. Against the sixteen
demosaicers alone, without the removed rows, the plate is ahead of every
one of them on 0 of the 24 pixel-sharp pictures, on 3 behind a lens and on
22 at twice the size; the other pictures go to LMMSE (23) and DHT (1)
pixel-sharp, to LMMSE (10), RCD (6) and DCB (5) behind a lens, to RCD and
LMMSE (one each) at twice the size (`bench plate` of 0.18.14, the same
means as above).
The green channel of the plate is its best, 3–5 dB above its red, and
behind a lens and at twice the size it is above every demosaicer's green,
by 0.3 and 3.4 dB (on the pixel-sharp pictures LMMSE's green is 5.7 dB
ahead): it is
the luminance plus Ĉ1' only, not interpolated. The blue trails, as it does
in every method: one photosite in four, and the sRGB encoding weights its
errors most.

## Where it stands

- The colour is on the carriers and band-limited to about 0.25 c/px: the
  colour resolves half as fine as the drawing. On a print that is the red
  layer of a film; on a pixel-sharp chart it costs decibels against the
  edge-directed demosaicers, which reconstruct colour at the pixel.
- The Ĉ1 leak on diagonal colour alternation at 3–4 px period (the colour
  zone plates of the studio scene) is false colour here, where the
  negative showed grey beads. Same cause; the removed nonlinear step
  reduced it, the plate shows it.
- The chrominance carries low-frequency colour noise (19–21 % σ for the
  red filter on the Z f, paper §5.1): colour mottle like dye clouds. No
  noise reduction, as a matter of principle; not yet measured for the plate.
- The window, the paper and the method are those of the monochrome
  darkroom; the plate adds two lamps and nothing else. There is no
  saturation, no hue, no per-channel curve, by design.
