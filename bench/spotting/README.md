# Spotting: light lost through dust

Historical research checkpoints for the spotting brush.
The question is whether the original texture is still visible under a speck.
If so, correcting the light loss may do less harm than moving neighbouring
texture into the picture.

## Native 28C brush

The [Rust implementation](../../crates/mimizan-core/src/spot/lab28.rs) is
used for new single clicks with a radius of 7–21 sensor pixels. The earlier
experiments below are snapshots, not runtime components. From the repo root:

```sh
cargo test --release --locked -p mimizan-core --lib spot::lab28
cargo run --release --locked -p mimizan-core --example spot_quality
```

The tests include fixed network outputs, transmission fits, contour alignment,
the final grain pass, and full repairs on four generated inputs. They also
check recipe round trips, unchanged samples outside the brush, repeated
clicks and undo. `spot_quality` measures the whole brush, including sizes
outside the model range. It compares against synthetic undamaged samples,
not against competing tools.

At integration, `spot_quality --detail` reduced linear RGB RMSE on
damaged pixels in 294 of 300 cases. The 120 small clicks used the
conventional methods. For the 180 clicks using 28C, 174 improved and
139 at least halved the error. All six losses were `Wire Shadow`: a
translucent shadow crossing a fine dark line, on colour film and digital
colour, with each of three noise seeds. The model can soften a real line
as if it were part of the defect. These are repeated synthetic motifs,
not independent photographs or a comparison with an earlier release.

The four frozen models are stored next to `lab28/net.rs`. `net/export.py`
documents the original checkpoint hashes and conversion to little-endian
weights. It requires the separate research checkpoints and Python tooling
only to regenerate the files. The application and the tests use the
embedded data directly. `reference.bin` contains test outputs only.

## Run the small checks

From this directory, with Python 3, NumPy and SciPy (tested with NumPy 2.5.5
and SciPy 1.18.1):

```sh
python3 -B -m unittest -v test_dust
```

`dust.correct(raw, radius)` expects an odd square crop of linear RGB samples
(`float64`, range 0–1) **before** negative inversion. The click is at the
centre. Supply at least 1.56 radii of context on every side. The return value
is a new crop and the name of the selected method.

- `subtle` is an explicit choice for faint, translucent dust. A common gain
  preserves channel ratios. An uncertain fit still applies a small correction,
  so this is neither a detector nor a treatment for an opaque mark.
- `correct(raw, radius, "dual", base=repair)` compares a surface estimate
  with evidence from local gradients for small marks. `repair` is the result
  of the normal brush on the same input, never the clean reference. For
  radii above 21 pixels only the weak surface fit is considered. The small
  crop experiment includes a 16-bit sRGB round trip.

Always replay from the **original** samples. Feeding a corrected image into
the next fit compounds the gain. These checks do not simulate undo, overlapping
recipes or the application UI.

## Measurement checkpoint

Against the Rust brush at `fb7a8a1`, on 1,836 simulated marks on RAW crops,
the conservative selection reduced core error 227 times, increased it 16
times and kept the current repair 1,593 times. The manual faint-dust mode
reduced error relative to the damaged input on 457 of 459 selected faint
shadows. A separate offset and size test was less forgiving: 426 of 468
improved in the core, 394 across the surrounding area.

Core error is RMS against the unmarked image on damaged pixels within the
brush, in sRGB before inversion. Counts refer to locations, not independent
photographs. Digital colour and monochrome versions share the same captures.
The fixtures here are synthetic checks, not the full photographic corpus.
The results do not establish that grain, edges or the most difficult repairs
are always better. Neither experimental method is enabled in Mimizan.

## Image-anchored repairs: Lab 25

The [frozen research checkpoint](lab25/) includes the original
[experiment](lab25/mimizan_labor_25.zip) and [blind comparison](lab25/mimizan_25_blindtest.zip).
These are the exact archives used to report the experiment, not release
assets. Neither the models nor the Python dependencies are used by Mimizan.
For the blind test, open the three PNGs at native size (400% crops) and
record your choices before looking at the answer key.

From `bench/spotting`, check both archives with just Python 3:

```sh
python3 lab25/checkpoint.py
```

For a CPU replay, use a separate Python environment. Install the versions
in the archived `requirements.txt` (NumPy 2.5.5, SciPy 1.18.1, PyTorch
2.16.0), then run:

```sh
python3 lab25/checkpoint.py --replay
```

The replay reconstructs both 25A and 25B on 14 selected 16-bit RGB crops.
It checks the target, unchanged pixels outside the brush, error against
the manual retouch, and saved output (tolerance 3/65535 per channel).
The two Rust inputs are recorded, not rebuilt. The archive also preserves
the selection, model weights, measurements, feedback test, comparison
sheets, and notes in `LIESMICH.txt`. `methodik/` records the original lab
procedures; it depends on external corpora and tools. This is **not** a
copy of the training data or a full rerun of the photographic benchmark.

On 165 new locations from 15 previously used scans, moving the click by
one pixel reduced median change from 3.086 (24B) to 0.427 (25B), but the
median error on marked pixels rose from 8.993 to 9.401. Across 730
locations, 25B had 36 regressions over five levels against v0.99.38,
versus 25 for 24B. Values are RMS in 0–255 sRGB levels. The additional
870 simulated marks cover colour negatives, silver film, and digital
colour and monochrome. None of these Lab 25 candidates shipped as the brush.

Photographic samples and comparison sheets: Daniela Ivanova, [FILM-R
(2023)](https://doi.org/10.6084/m9.figshare.21803304.v2), scans by
d@analog.cafe (Dmitri Tcherbadji), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
Changes: cropping, retouching, difference views and enlargement. These are
positive scans with a manual retouch as reference, not physically cleaned
rescans. See `quellen_digital.csv` for the digital simulation sources.

## Candidate selection: Lab 26

The [follow-up experiment](lab26/mimizan_labor_26.zip) reuses the Lab 25
inputs. Archive SHA-256:
`4c68012bc877e33b026334769f7b07c9ea64454ace76cbe3d8b38666d0d3dd19`.
Extract the two lab archives into different directories. Run
`python3 pruefen.py /path/to/unpacked/lab25/proben.npz` from the extracted
Lab 26 directory with NumPy and SciPy. This checks six methods per sample
against the recorded scores, including repeatability and brush boundaries.

On the same 345 locations from series 24 and 25, picking a repair by local
texture strength switched away from 24B 31 times: seven improvements and
24 regressions on marked pixels. Separating tone and detail reduced large
regressions after a one-pixel offset from 16 to four in 1,380 trials, but
increased median texture mismatch from 22.78% to 26.18%. This is an
exploratory negative result, not independent validation or an app change.
The FILM-R credit and licence above also apply to the Lab 26 comparison sheet.
