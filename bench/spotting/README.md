# Spotting: light lost through dust

Research checkpoint, separate from the Rust brush and the shipping application.
The question is whether the original texture is still visible under a speck.
If so, correcting the light loss may do less harm than moving neighbouring
texture into the picture.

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
