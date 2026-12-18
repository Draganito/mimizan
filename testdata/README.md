# testdata

Not in git (size). Expected files for the real-sample checks:

- `NikonZF.nef`, `NikonZF_2.nef` — Nikon Z f, lossless 14-bit NEF, RGGB, 6064x4040
  (studio scene, daylight and low-light setup).
- `nikon_zf_01.nef`, `nikon_zf_27.nef` — Nikon Z f field shots (tree, 35 mm f/5.6;
  architecture, 28 mm f/11). Any Z f NEF does for `bench kodak --raw`.
- `MonoRef.dng`, `MonoRef_2.dng` — the monochrome reference camera (full-frame
  sensor without colour filter array), 12-bit LinearRaw DNG, 5984x4000,
  WhiteLevel 3750; same two setups.
- `MonoRef_sooc.jpg` — the reference camera's own out-of-camera JPEG of
  `MonoRef.dng` (look fit).

- `kodak/kodim01.png` … `kodim24.png` — Kodak PhotoCD test pictures (768×512, 8-bit sRGB,
  free for unrestricted use; <https://r0k.us/graphics/kodak/>) for `mimizan bench kodak`.

For the examples `mosaic_satz`, `mosaic_ort` and `mosaic_weich` of `mimizan-core`:

- `mcmaster/mcm01.png` … `mcm18.png` — the McMaster pictures (500×500, 8-bit sRGB), `1.tif` … `18.tif` of
  <https://github.com/cszn/FFDNet/tree/master/testsets/McMaster> written as PNG.
- `urban100/urb001.png` … `urb100.png` — Urban100 (Huang, Singh and Ahuja 2015), `img_001.png` … `img_100.png`
  of `Urban100_HR.tar.gz` at <https://huggingface.co/datasets/eugenesiow/Urban100>.
- `nikon/*.NEF` — any Bayer NEF for `mosaic_weich -- --raw`. The run of 18 December 2026 used eight files of
  <https://raw.pixls.us/data/Nikon/> (CC0): `Z f/DSC_0040`, `Z 5/DSC_0517`, `Z 6/DSC_0750`, `Z 6_2/CZP_0299`,
  `Z 7/3-Nikon-Z7-RAW-14bit-lossless-compressed-L`, `Z 7_2/Z72_0027`,
  `Z 8/Nikon_Z8_raw_14_bit_lossless_compression` and `Z 9/Nikon_-_NIKON_Z_9_-_14bit_compressed_(Lossless)`.

- `shift/NAME.ppm`, `NAME.pgm`, `NAME.still.pgm` — a pixel-shift series as `bench/pixel-shift/assemble.py` writes
  it, for `mosaic_lokal -- --shift testdata/shift/NAME`. The run of 18 December 2026 used nine series of
  <https://raw.pixls.us/data/> (CC0): `Sony/ILCE-7RM3/DSC03791` to `DSC03794` (four ARW, one series),
  `Pentax/K-3 Mark III/IMGP9855` and `IMGP9856`, `Pentax/K-70/IMGP0771`, and
  `Pentax/K-1 Mark II/_IMG2390`, `_IMG2393`, `_K1I9782`, `_K1I9783`, `_K1I9784`. `Pentax/K-1/IMGP8552`,
  `IMGP8555` and `Pentax/K-1 Mark II/_K1I9781` are refused: their frames are not in register.
- `shift/ps200_001` … `ps200_109` — the 109 series of PixelShift200 (Qian, Wang, Gu, Dong, Heidrich, Ghanem and
  Ren, ICCP 2022; CC BY 4.0; Sony A7R III), `PixelShift200_RawFiles/ARW/pixelshift_N_1.ARW` to `_4.ARW` of
  <https://huggingface.co/datasets/guochengqian/PixelShift200>, fetched and put together by
  `sh bench/pixel-shift/pixelshift200.sh testdata/shift` (37 GB of ARW, 42 GB put together). What is asked of
  them was written down before the first was judged: all 109 go through `assemble.py` as it stands, and the
  ones it refuses are left out and named; every other one is judged with the cuts of all the collections and
  none has a part in a cut; the row that counts is `exposure`, and of `ring`, `open` and `soft` for the whole
  exposure and of `128 px` and `two` it is asked on how many series they fall below today's set, and their
  mean, median and lowest gain; the same once more over the series with at least half of their cells still.
  Series that show one scene are not sorted out beforehand. None was refused. The rows `greens`,
  `reds, blues` and `apart` were added after the first 18 had been seen on `exposure`: the truth of
  `exposure` holds the first frame, which is the mosaic, and `apart` is the row whose truth does not. What
  came of it is in the header of `crates/mimizan-core/examples/mosaic_lokal.rs`.

Synthetic scenes are generated with `mimizan synth` and need no files here.
