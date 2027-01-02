# Mimizan Lab

**A digital darkroom for RAW photographs and film negatives.**

The name comes from the beach where I had the idea. I’m an analog photographer, and I wrote Mimizan Lab for myself. I wanted to switch to a digital camera, keep the character of the lens and still make a print the way I would in the darkroom.

[Download for Linux, Windows or macOS](#get-it) · [Film negatives](#developing-film-negatives) · [Contact sheet](#the-contact-sheet) · [How it works](#how-it-works)

**[From RAW to Print](docs/Mimizan-Lab-Handbook-EN.pdf)** — Illustrated beginner’s handbook (English · PDF, 20 pages)<br>
**[Vom RAW zum Abzug](docs/Mimizan-Lab-Handbuch-DE.pdf)** — Bebildertes Handbuch für Einsteiger (Deutsch · PDF, 20 Seiten)

In Mimizan Lab 0.99.51, after a zoom, after a window that sits on the edge of the picture, or after a spot, the first Dodge & burn stroke is as quick as the next. Grade, exposure, Dodge & burn and spotting stay as quick with **Correct distortion** on as with it off. The switch still starts off. The negative stays on the sensor grid.

Since 0.99.50, grade, exposure, Dodge & burn and spotting stay as quick with **Correct distortion** on as with it off. After a pan of the 1:1 window, the first stroke is as quick as the next.

Since 0.99.49, **Correct distortion** uses the current lens database. It starts off. The negative stays on the sensor grid.

Since 0.99.47, a Bayer file opens on the default bands. Under **Negative → Development** you can turn on **Reduce colour noise**. It starts off, and the luminance stays. The graphics-card preview sits beside the preview.

Since 0.99.46, the darkroom preview is faster when you change grade, exposure or Dodge & burn. Under **Negative**, beside the preview, you can also turn on **Darkroom preview on the graphics card**. It starts off, and the TIFF stays the same.

Since 0.99.45, you can **crop freely** or choose **6×4.5** for medium format. You can also set the strength of **Dodge & burn** with a slider or type an EV value, without a mouse wheel.

Since 0.99.44, **the contact sheet replaces the film strip**. Press **G** to open it. This also works in [0.99.43](https://github.com/Draganito/mimizan/releases/tag/v0.99.43), where the strip is still visible.

> [!NOTE]
> **Mimizan Lab now has all the tools I wanted in my darkroom.** From here on, I’m concentrating on making them faster and more reliable, and on fixing bugs.
>
> If you find a bug, please [tell me in GitHub Issues](https://github.com/Draganito/mimizan/issues). Include your Mimizan Lab version, operating system, the steps to reproduce it, what you expected and what happened.
>
> After an update, it can also help to [try fresh settings](#trying-fresh-settings). **Rename the files rather than deleting them.**

![Heather in the morning mist in Mimizan Lab. The colour print sits above the enlarger, with a detail at actual size on the right. Photograph by andabata (CC0), Canon EOS 7D.](docs/gui-darkroom.png)

## The digital darkroom

Drag a RAW file into the window to open it in the darkroom. To start with a whole roll, drop the folder instead. You’ll see the [contact sheet](#the-contact-sheet). Double-click the photograph you want to print.

Choose **Monochrome** for a black-and-white print or **Plate** for colour. Then I give you an enlarger.

Drag in the bar to make the print lighter or darker. Turn the mouse wheel over it to change the contrast. If you’ve printed in a darkroom, you’ll know those two controls as exposure time and paper grade.

I took the two curves from the Ilford Multigrade data sheet. Grade 00 is the soft exposure and grade 5 is the hard one. In colour you work with the same grade and time, and two lamps set the tint.

- **Monochrome.** Choose the glass you would have put in front of the lens: none, or Wratten 8 yellow, 11 yellow-green, 16 orange, 25 red, 58 green or 47 blue.
- **Plate.** *Camera* uses the camera’s colour matrix, *Channels* gives you the balanced channels directly, and *Wratten* models the old red, green and blue filters. *Camera* has five additional looks: *Standard*, *Vivid*, *Documentary*, *Album* and *Bleach*.

Your RAW file stays untouched. Mimizan saves your settings beside it in `<name>.recipe.json`, so the picture opens as you left it. You can undo your edits. Press **F1** for the short guide, or rest the pointer on a control to see what it does.

Supported RAW formats include NEF, CR2, CR3, ARW, RAF, RW2, ORF, PEF and DNG.

### Darkroom preview on the graphics card

In **Negative**, beside the preview, tick **Darkroom preview on the graphics card**. It takes effect immediately for grade, exposure and Dodge & burn, in both Monochrome and Plate. It starts off at every launch, is independent of X-Trans and is never written to the recipe.

The line below the switch shows what rendered the preview and how long it took, including transfers. Compare the same edits at the same zoom, skipping the first frame while the card starts. Try the whole picture and a close-up. The CPU still prepares the paper curves and brush masks, counts the full-resolution histograms and renders the print loupe and TIFF.

The preview checks a calibration strip at startup and samples each result against the CPU. A difference of one 8-bit display level is allowed. If the card fails, times out or misses that check, the CPU takes over. Turn the option off and on to try again. Older curves, large windows (over eight million pixels) and the new strips exposed by panning use the CPU.

If you see a difference in the picture or a fallback, please [tell me](https://github.com/Draganito/mimizan/issues) with the version in the title bar, operating system, graphics card, zoom, the times with the switch off and on, and the status shown under the switch.

## Developing film negatives

I don’t simply invert the scan. I expose the paper through your negative, just as I would under the enlarger. Where the film lets more light through, the paper gets darker.

1. Open a RAW scan of the negative, or photograph it on a light table and open the RAW file. Keep a strip of clear film in the frame if you can. There’s no mirror control yet, so check which way round the film is.
2. In **Negative → Development**, set **Film negative** to *black-and-white* or *colour*.
3. Press **Apply**. Mimizan measures the negative and gives you a grade and an exposure time to start from.

For a colour negative, Mimizan balances on the clear film to remove the orange mask. The film base is estimated automatically. To measure it yourself, choose *base*, click the clear edge or the gap between frames, then press **Apply** again. Choose **Plate** to print in colour.

![A black-and-white film negative printed in Mimizan Lab: a shelter, a Plustek OpticFilm 8100 scan (CC0). Development is set to film negative and the enlarger is Monochrome.](docs/gui-negative.png)

## Finishing the print

Whether you started with film or a digital photograph, you can crop, straighten, dodge and burn, and spot dust off the print. I do all of that in the darkroom too.

In *Crop*, choose **6×4.5** (4:3) under *Sheet* for a medium-format negative, or **Free** to fit the exposed area exactly. Switching to *Free* keeps the frame you have. Drag an edge or corner to trim it, drag inside to move it, then press **Enter** to apply.

In *Dodge & burn*, choose **Dodge** to lighten (−) or **Burn** to darken (+). Drag the slider with the mouse or pen, or click the EV number and type a value. You can change the strength in *Shape* or between strokes in *Paint*. Strokes already on the print stay as they were.

With *Spotting*, hold **Shift** and turn the mouse wheel to make the ring a little wider than the speck, including its fringe. Click once, or draw along a hair.

New clicks from **14 to 42 pixels across** (including the default 24) use the 28C brush on film and digital photographs, in colour and black and white. It estimates the defect from the original, matches the surrounding texture and protects neighbouring repairs. It only writes inside the ring. Drawn strokes and other sizes use the existing tools. Everything runs locally.

Clicking the same pixel again does not build up a correction. To change the size, adjust the ring and click the same pixel: the new size replaces the old one. Drawing a stroke starts a new sequence of clicks. Hold **Alt** and click a repair to remove it.

The brush looks for nearby texture and follows lines visible on both sides of the repair. It can match grain and colour, but it can’t recover unique detail hidden by the dust.

Export waits for the last stroke. If a repair fails, Mimizan stops before writing the print. Choose *Retry* in Spotting or undo the stroke, then export again.

Existing recipes do not switch to 28C when you reopen them. To redo an old spot with the new brush, remove it and click again. Once you save a new click, open that recipe with a version that supports 28C. Older versions, including 0.99.38, cannot read the new click marker.

In *Print*, set the size and resolution, choose the width of the white border and black film edge, and decide whether to sharpen the print. Export an 8-bit or 16-bit TIFF for the lab, or a JPEG. Both formats include the ICC profile.

## The contact sheet

Click *Contact sheet* at the top left or press **G**. Click *Darkroom* or press **G** again to return to your print. **B** works like **G**.

- **One click selects.** An orange outline marks each selected frame. Use the arrow keys to move the selection. The *OPEN* label stays on the photograph in the darkroom.
- **Double-click to develop.** You can also select a single frame and press **Enter**. While *Opening…* is visible, the previous print is still on screen. In the darkroom, **←** and **→** open neighbouring files in folder order.

Click a folder above the pictures to open it, or choose *Up one level* to go back to its parent. Click *Folders* to fold the row away. On Windows, click the drive letter or *Drives* to switch drives. On macOS, use *Open* to grant access to another folder. Folders are never selected or printed with the pictures. While a folder is being read, you can’t open a picture from the previous listing. If the read fails, you can use the previous folder again.

At first you see quick thumbnails. Turn on *Print previews* to see small prints of the visible frames, one at a time. Mimizan uses their saved recipes and your current edits for the open picture. The switch changes only the screen, not the export.

The counter at the bottom is for the frames on screen. *Previews ready* means they are done. Scroll to see more; recent prints stay in memory so you can scroll back without starting over. *Stop* returns to the quick thumbnails. If a preview fails, hover over the frame for the reason and use *Retry* to try the failed frames again.

For these previews and the JPEG contact sheet, Mimizan groups sensor samples by colour before making the print, when there is enough resolution. This saves developing every pixel of the roll. The small prints can differ slightly in colour and fine detail from a full development. A tight crop, a small original or a picture with spotting uses the full development when needed. Use *Compare* to inspect detail: it and individual JPEG and TIFF exports still use the selected development method.

![Fifteen print previews. Three favourites are circled in red. The orange outline and OPEN label on 09 Shelter show it is both selected and open in the darkroom.](docs/gui-contact-sheet.png)

- **Find.** Search by filename, camera, date or exposure. An amber dot means a recipe is saved. Film filters use the saved development settings rather than guessing from the RAW file.
- **Mark.** Press **P** to circle a pick in red, **1–5** to give stars and **0** to clear them. Mimizan keeps these marks in its settings, separate from the recipes.
- **Select.** Shift-click for a range, or Ctrl-click (Cmd-click on Mac) to add or remove a frame. **Ctrl+A** or **Cmd+A** selects only the current matches. While a filter is being checked, *pending* frames return to your selection only if they match. They aren’t printed, marked or edited while pending. *Clear* also clears pending selections.
- **Export.** Save the selection as individual JPEGs or TIFFs, or choose *Contact sheet · JPEG* for one sheet with filenames, in the order you see. The sheet is 2480 pixels wide at 300 dpi. With six frames across, each print fits in 374 × 374 pixels. Choose a subfolder and an optional prefix. Existing files are skipped.

### Comparing prints

To check focus on the same detail in several exposures, select **two to four** frames on the contact sheet and click *Compare*. Scroll to zoom and drag to move all the prints together. Double-click or choose *Fit* to see each print in full. Press **Esc** to return to the sheet.

![Four prints in Compare: two views of the heath in colour and two black-and-white film scans.](docs/gui-compare-prints.jpg)

### Printing a whole roll

When you have one print the way you want it, press **C** to copy the look, filter, grade, time and lamp settings. Press **V** to paste them onto another picture, or select several frames in the contact sheet and press **V**. Confirm to write the recipes. The source is skipped even with *Select all*, and each frame keeps its own crop, spotting, dodging and burning.

Use **Shift+V** to choose which settings to copy. For the same film under the same scanning light, you can also carry over a measured film base. In the contact sheet, **Ctrl+Z** or **Cmd+Z** undoes the last batch paste in this session, leaving files changed since then alone.

An original Fuji RAF and its confirmed Mimizan DNG share one recipe. You can paste a look before conversion and undo it afterwards. If you stop an undo partway through, use the same command again to continue with the remaining frames.

## Medium Reality

Noise and hot pixels belong to the sensor. Fringing and distortion belong to the lens. I leave them alone in the darkroom for the same reason I leave the grain in a film photograph. I want to see what that particular combination of lens and medium gave me.

From 0.99.47, Mimizan can take colour noise out of a Bayer file. The work sits in the middle of the separation: the mosaic is already split into luminance and the two colour carriers, and those carriers are not yet mixed back into the plate. Colour that sits at this file’s noise floor is reduced. Colour above that floor stays. The luminance stays, with its grain and its sharpness. Under **Negative → Development**, **Reduce colour noise** starts off.

On a high-ISO file the colour blotches in quiet areas fall by about half. Fine colour in the subject stays. The grain of the luminance stays as the sensor wrote it. A hot pixel can be taken out by hand with the spotting brush.

From 0.99.48, **Correct distortion** under **Negative → Development** reads the picture through the lens. Coefficients in the file come first; an X-Trans DNG reads them from the RAF beside it. When neither carries any, the lens database beside the program is used. The negative stays on the sensor grid. The switch starts off.

From 0.99.49, that lens database is the Lensfun snapshot of 27 December 2026.

From 0.99.50, with **Correct distortion** on, grade, exposure, Dodge & burn and spotting stay as quick as with it off.

From 0.99.51, after a zoom, after a window that sits on the edge of the picture, or after a spot, the first Dodge & burn stroke is as quick as the next.

I kept the enlarger small on purpose. There you have the grade, the time, the tint, and the work of your hands. Those can make a stronger print out of a weak negative, but they can’t conjure up a photograph that was never taken. I want the thinking done when you release the shutter.

I made Mimizan for natural-looking photographs, from the first contact sheet to a large fine-art print. If I had to match a product colour to an exact swatch, I’d use a different tool.

## How it works

### Bayer and the three-colour plate

At first, Mimizan only made black-and-white photographs. I wanted to know what would happen if I could take the luminance straight from the Bayer mosaic without first reconstructing a full RGB image. I separated the sensor readings into sharp luminance and two softer colour components, and kept just the luminance.

Then I read about Prokudin-Gorsky and his three-colour plates. He photographed the same scene through three different filters. I realised I already had what I needed to make all three exposures from one RAW file. I could mix the colour components back into the same luminance three times, with different weights for red, green and blue.

That’s why the [three-colour plate](docs/PLATE.md) and the monochrome negative share the same fine detail. Each pixel of each plate is a weighted sum of readings from the sensor.

The separation builds on the work of [Alleysson, Süsstrunk and Hérault](https://infoscience.epfl.ch/entities/publication/2dca8552-e057-4a34-9100-0407fcde70ae) and Éric Dubois. My implementation combines white balance before separation with directional filtering, a structure tensor, a coherence ring and a saturation ceiling.

### X-Trans

Fujifilm’s X-Trans pattern repeats every 6 × 6 pixels instead of Bayer’s 2 × 2. I start with the same idea of separating luminance and colour, but here I estimate colours the sensor didn’t measure. This part is a demosaicer. The darkroom that follows is the same.

The first time you open an X-Trans RAF, the conversion can take a while. Mimizan writes a lossless 16-bit DNG beside the original RAF and opens that DNG on subsequent visits.

The contact sheet shows a recognised pair once, under the DNG name. Hover over it to see the name of the original RAF, or search for either filename. The RAF stays on disk. A DNG from another program, or a pair Mimizan cannot identify, stays separate.

> **Dear Fujifilm,** if you ever want to give the camera a day off, my X-Trans demosaicer is available for [commercial licensing](#licensing). 😉

## Measurements and research

**Bayer.** The [pixel comparisons](https://draganito.github.io/mimizan/bayer/pixel/) use sixteen demosaicers run outside Mimizan, plus Adobe DNG Converter. You can also inspect false colour on a [grey spoke disc](https://draganito.github.io/mimizan/disc/). The [Bayer paper](docs/PAPER.md) explains the separation, the tests and their limits.

**X-Trans.** I sampled 24 Kodak reference images through a simulated X-Trans mosaic and compared each reconstruction with its original. Mimizan had the highest colour peak signal-to-noise ratio (CPSNR) on all 24 images in this test. The **average** margins were 5.7 dB over RawTherapee’s three-pass Markesteijn, 5.3 dB over Iridient X-Transformer’s *v3 More Detailed*, 6.4 dB over Adobe DNG Converter and 6.5 dB over Capture One.

You can [inspect each image](https://draganito.github.io/mimizan/xtrans/pixel/) or read the [X-Trans paper](docs/PAPER-XTRANS.md) for the method and results. These figures measure how closely the reconstruction matches the reference, not which print you’ll prefer.

## Get it

The [GitHub releases](https://github.com/Draganito/mimizan/releases) include the darkroom and `mimizan`, a command-line tool for developing, printing and running measurements. Start with `mimizan --help`.

For comparison, the GitHub builds include AMaZE, RCD, LMMSE, DCB and DHT for Bayer, and Markesteijn for X-Trans. Both store editions use Mimizan’s own methods and omit these six alternatives.

### Debian and Ubuntu

[mimizan_0.99.51-1_amd64.deb](https://github.com/Draganito/mimizan/releases/download/v0.99.51/mimizan_0.99.51-1_amd64.deb)

```bash
sudo apt install ./mimizan_0.99.51-1_amd64.deb
```

For Ubuntu 22.04 or later and Debian 12 or later (64-bit Intel and AMD).

### Other Linux, 64-bit Intel and AMD

[mimizan-0.99.51-x86_64-linux.tar.gz](https://github.com/Draganito/mimizan/releases/download/v0.99.51/mimizan-0.99.51-x86_64-linux.tar.gz)

Unpack it and start `mimizan-gui`. Leave `cameras` and `look` next to the program.

### Windows, 64-bit Intel and AMD

[mimizan-0.99.51-x86_64-windows.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.51/mimizan-0.99.51-x86_64-windows.zip)

Windows 10 or later. Unzip it and start `mimizan-gui.exe`. Leave `cameras` and `look` next to the program. SmartScreen may ask for confirmation because the download is unsigned. A signed build is available in the [Microsoft Store](https://apps.microsoft.com/detail/9ph4p5qb18z5).

### macOS, Apple silicon

[mimizan-0.99.51-aarch64-macos.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.51/mimizan-0.99.51-aarch64-macos.zip)

macOS 12 or later. Unzip the archive and open `Mimizan Lab.app`. The GitHub download is unsigned. If macOS blocks it, check that you downloaded the correct release before following [Apple’s instructions for opening an app from an unidentified developer](https://support.apple.com/guide/mac-help/mh40616/mac). If macOS reports the app as damaged, download a fresh copy or use the signed Mac App Store edition.

The Mac App Store edition also omits the command-line tool. There are no in-app purchases. Apple reviews each update, so the store version can be older than the GitHub release.

On the phone, [Mimizan Lab Mobile](https://github.com/Draganito/mimizan-lab-mobile) uses the same paper curves.

## Build it

With a stable Rust toolchain:

```bash
cargo run --release -p mimizan-gui
```

## Trying fresh settings

This check is optional. Close Mimizan Lab first. Try one file at a time and choose a backup name that isn’t already in use.

- **One photograph:** Add `.bak` to the name of its `<name>.recipe.json` file beside the RAW. This file holds your edits, including cropping and spotting. Leave the RAW and any DNG alone.
- **The whole program:** Rename `gui.json` to `gui.json.bak` to try the default preferences. The usual locations are `%APPDATA%\mimizan\gui.json` on Windows and `~/.config/mimizan/gui.json` on Linux and macOS. Store editions may keep the file inside the app’s own container.

Reopen Mimizan Lab and try again. To restore your settings, close the program, move aside any new file it created and give the backup its original name. Even if the problem goes away, please mention which file made the difference in your [bug report](https://github.com/Draganito/mimizan/issues).

## Contributing

I build Mimizan Lab myself. Bug reports are welcome, but I don’t take pull requests, patches or code from issues. The code is GPL, so you’re free to change your own copy as you like.

## Licensing

Mimizan Lab is free software under the GPL-3.0-or-later license.

I developed and implemented both the Mimizan Bayer separation method and the Mimizan X-Trans demosaicing algorithm. Their scientific foundations and my contributions are documented in the [Bayer paper](docs/PAPER.md#11-what-is-taken-and-what-is-built-here) and the [X-Trans paper](docs/PAPER-XTRANS.md#11-what-is-taken-and-what-is-built-here).

Both implementations are also available under a separate commercial license for integration into proprietary software and hardware products.

For commercial licensing enquiries, contact Dragan Bojovic at bojovicd at proton dot me.

## Privacy

Mimizan Lab runs on your computer. It does not send photographs, settings, or anything else anywhere.
