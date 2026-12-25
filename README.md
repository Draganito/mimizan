# Mimizan Lab

I built this so you can develop natural-looking photographs with a digital camera, the same way they were developed in the darkroom.

The name comes from the beach where I had the idea. I’m an analog photographer, and I wrote it first for myself so I could switch to a digital camera and still keep the charm of the lens. I want the photographs to look analog and natural, and to stay real.

![Mimizan Lab in Plate: heather in fog, a photograph by andabata (CC0) from a Canon EOS 7D. The colour print in the middle, the enlarger below with Camera, Standard and the five looks, and Print on the right.](docs/gui-darkroom.png)

You open a RAW file, and I ask you one thing: Monochrome, or Plate. Plate is the colour print.

After that, I give you an enlarger. You set the grade and the exposure time. I took both curves from the Ilford Multigrade data sheet: grade 00 is the soft pass, and grade 5 is the hard pass, because I want the picture to look like the print that enlarger would have made. In colour, you get the same grade and the same time, and two lamps set the tint.

Don’t worry — that’s really just brightness and contrast. Click and drag in the bar to make the image brighter or darker, and scroll with your mouse wheel in the bar to adjust the contrast. It’s all fast and intuitive.

You can crop, straighten, dodge and burn, and spot the dust off a picture. I do all of that in the darkroom too.

In Monochrome you choose the glass in front of the lens, as on the camera: none, or Wratten 8 yellow, 11 yellow-green, 16 orange, 25 red, 58 green or 47 blue.

In Plate I included three taking filters with the enlarger. *Camera* is the manufacturer’s matrix. *Channels* is neutral. *Wratten* stands in for the old filters. On top of *Camera* there are five looks: *Standard*, *Vivid*, *Documentary*, *Album*, and *Bleach*.

If you still shoot film, you can develop your negatives here too. Photograph the negative on a light table and open that file. In the Negative panel, under Development, set *film negative* to *black-and-white* or *colour* and press Apply. I don’t invert it. The paper is exposed through your negative, as under the enlarger, and I measure it and give you a grade and a time to start from. A colour negative loses its orange mask with the balance on the clear film, and Plate prints it in colour. There is no mirror yet, so photograph the negative the right way round.

![A black-and-white film negative printed in Mimizan Lab: a shelter, a Plustek OpticFilm 8100 scan (CC0). Development is set to film negative, the enlarger is Monochrome, and the film strip along the bottom shows the folder.](docs/gui-negative.png)

With *Spotting*, make the ring a little wider than the speck and click, or draw it along a hair. Shift and the mouse wheel size the ring. On a film negative a small click looks for the speck inside the ring. It leaves a neighbouring repair alone, even when the rings overlap. Click the same centre again to work on it further. On a digital picture the brush follows the colour and texture around the mark. The next stroke can change an earlier repair only where you paint over it.

Film spots saved in earlier versions keep their original treatment. Once you add new film spots, use 0.99.37 or later to open that recipe.

In Print you set the size, the dpi, a white border and a black film edge around the picture, and whether the file is sharpened. What comes out is a TIFF with 16 or 8 bit, or a JPEG, with its ICC profile inside.

Your RAW file is never changed. What you set goes into a small file beside it, `<name>.recipe.json`, and the picture opens again as you left it. Every step can be taken back. C copies the enlarger’s look, the filter, the grade, the time and the two lamps, and V pastes it onto another picture. The film strip along the bottom shows the RAW files of a folder. *Help*, or F1, brings up a short guide, and the controls say what they do when the pointer rests on them.

The folder can also be laid out as a contact sheet. Press **G** or *Contact sheet* on the film strip. Press G again to return, or double-click a frame to develop it. At first you see the quick thumbnails from the strip. Turn on *Print previews* to develop the visible frames one at a time, using their recipes and the current edit of the open picture. Select two to four frames and press *Compare* to zoom and move the prints together.

![The contact sheet of a folder: fifteen frames with print previews, picks circled in red, stars under the pictures, and one frame selected.](docs/gui-contact-sheet.png)

- Search by filename, camera, date or exposure. The amber dot means a recipe is saved. The film filters use the saved development, not a guess from the RAW. **P** circles a pick in red. **1–5** give stars, **0** clears them. These marks stay in Mimizan’s settings, separate from the recipes.
- Shift-click for a range, Ctrl-click (Cmd-click on Mac) to add or remove a frame. Ctrl+A or Cmd+A selects only the current matches. A frame hidden by a filter leaves the selection.
- Select a developed picture, press **C**, select the others and press **V**. The source is skipped, even with *Select all*. Confirm to write the recipes. Each picture keeps its crop, spots, dodging and burning. **Shift+V** lets you choose the settings, including a measured film base for the same film under the same scanning light. In the sheet, Ctrl+Z or Cmd+Z restores the last batch paste in this session, leaving files changed since then alone.
- *Export* writes individual JPEGs or TIFFs, or a single JPEG contact sheet with filenames, in the order you see. Choose a subfolder and an optional prefix. Existing files are skipped.

The common RAW formats open, among them NEF, CR2, CR3, ARW, RAF, RW2, ORF, PEF and DNG.

On a Bayer file, I start by separating the sensor image into sharp luminance and soft colour components. It is the first app that does this, instead of guessing missing colours at every pixel like conventional software does.

At first, only monochrome came out of this: you simply toss out the separated colour components and keep the pure, sharp luminance.

Only later did I stumble across a report on Prokudin-Gorsky and notice the parallels to historical three-colour plates—which gave me the idea to turn it into a colour image as well, because everything needed for it was already right there: you take that exact same luminance and simply mix the separated colour components back in three times with different weightings for red, green, and blue. How the plate is made is written up in [PLATE](docs/PLATE.md).

Every pixel of the separation is a measured sum of sensor values, not an interpolated colour. The colours are softer than the luminance, which matches how human vision works.

It’s a bit like analog tripack colour film, where fine detail is sharper than the colour, and like working with negatives and exposure—just extracted completely digitally from the sensor values rather than real film.

The basic principle already existed in theory from researchers like [Alleysson, Süsstrunk, Hérault](https://infoscience.epfl.ch/entities/publication/2dca8552-e057-4a34-9100-0407fcde70ae), and Dubois, though it wasn’t really practical for a long time—so for Mimizan Lab I added extra steps like pre-separation white balance, directional filtering, a structure tensor, a coherence ring, and a saturation ceiling to make the whole thing actually usable in practice.

Fuji’s X-Trans sensor has a tile of six by six where Bayer has two by two, and the same view of the mosaic is where I start there. On each tile a luminance and two colours are tied together, and I pull them apart. On a Bayer file a filter from that theory does it. On X-Trans I solve the tile under a prior the mosaic itself chooses, so a colour the sensor did not measure is estimated: this one is a demosaicer. Other demosaicers fill those colours in from their neighbours. The darkroom after it is the same.

An X-Trans RAF takes a while the first time you open it. I write what I solved as a DNG beside the RAF, and from then on that DNG is the file that opens.

Five demosaicers of others are in the program for a Bayer file, AMaZE, RCD, LMMSE, DCB and DHT, so you can set a file beside the separation. They are not the measurement. They are in the downloads below, and Markesteijn for an X-Trans file with them. The two store builds come without the six.

The downloads carry two more programs. `mimizan-compare` is the loupe: one file, my path in the left pane and another demosaicer in the right. `mimizan` is the command: the negative and the print from a terminal, and the measurements. `mimizan --help` lists it.

The measurements are on the [X-Trans page](https://draganito.github.io/mimizan/xtrans/pixel/), the [Bayer page](https://draganito.github.io/mimizan/bayer/pixel/), and in the papers: [Bayer](docs/PAPER.md), [X-Trans](docs/PAPER-XTRANS.md). The Bayer pages count sixteen demosaicers from outside the program, and Adobe DNG Converter. The five inside it were not used. A grey spoke disc, for looking at false colour in the Bayer separation, is on its [own page](https://draganito.github.io/mimizan/disc/). On X-Trans the comparison is on the 24 Kodak pictures. My demosaicer leads on every one of them: Markesteijn in RawTherapee by 5.7 dB, Iridient X-Transformer by 5.3 dB, Adobe DNG Converter by 6.4 dB and Capture One by 6.5 dB.

Behind all of this is a philosophy I call **Medium Reality**. Noise and hot pixels belong to the sensor—they are real physical artifacts, so I don’t remove them. Lens fringing and geometric distortions belong to the optics—they are part of the character of that specific lens, so I leave them untouched. I treat the digital sensor just like analog film to keep the output honest and authentic. Mimizan Lab is a developer, not an editor or image manipulator.

I kept the enlarger small on purpose. There you have the grade, the time, the tint, and the work of your hands. Those can make a stronger print out of a weak negative, but they can’t conjure up a photograph that was never taken. I want the thinking done when you release the shutter.

The whole program is my personal interpretation of how to develop RAW photographs on a computer. I’m taking a different path at every step, and you can see it in the image. Working this way is relaxing and inspiring, and it brings me back to what matters most: the photograph itself and what I want to express with it.

I made it for photographers who want pictures that look natural, and for analog photographers who want to shoot digitally and feel right at home. For artists, for people who print large, and for anyone who publishes photographs. What I hand you at the end is a TIFF that a fine-art lab can take as is—sharpened or left soft, depending on what the lab asks for. Mimizan Lab can feed the Epson SureColor P20570, the 64-inch fine-art printer, a TIFF at the full resolution it prints, and even larger.

I made it for photographs that should look naturally analog. A product shot, or a colour that has to match an exact swatch, is outside what I built.

## Get it

I publish the builds on the [releases page](https://github.com/Draganito/mimizan/releases).

**Debian and Ubuntu**  
[mimizan_0.99.38-1_amd64.deb](https://github.com/Draganito/mimizan/releases/download/v0.99.38/mimizan_0.99.38-1_amd64.deb)

```bash
sudo apt install ./mimizan_0.99.38-1_amd64.deb
```

It is built on Ubuntu 22.04 and wants that, Debian 12, or anything newer.

**Other Linux, 64-bit Intel and AMD**  
[mimizan-0.99.38-x86_64-linux.tar.gz](https://github.com/Draganito/mimizan/releases/download/v0.99.38/mimizan-0.99.38-x86_64-linux.tar.gz)

Unpack it and start `mimizan-gui`. Leave `cameras` and `look` next to the program.

**Windows, 64-bit Intel and AMD**  
[mimizan-0.99.38-x86_64-windows.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.38/mimizan-0.99.38-x86_64-windows.zip)

Windows 10 or later. Unzip it and start `mimizan-gui.exe`. Leave `cameras` and `look` next to the program. An unsigned download asks SmartScreen for confirmation. A signed build is on the [Microsoft Store](https://apps.microsoft.com/detail/9ph4p5qb18z5). It is this program without the loupe and without those six demosaicers.

**Apple silicon**  
[mimizan-0.99.38-aarch64-macos.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.38/mimizan-0.99.38-aarch64-macos.zip)

macOS 12 or later. Unzip it and open `Mimizan Lab.app`. The first launch is a right-click and Open. If macOS says the app is damaged, it is blocking the unsigned download. Open a terminal next to the unzipped app and run:

```bash
xattr -cr "Mimizan Lab.app" && codesign --force --deep -s - "Mimizan Lab.app"
```

A signed build of the window, without the command, without the loupe and without those six demosaicers, is on the Mac App Store. There is nothing to buy inside it. Apple reviews every update, so the version there can be older than this download. The same paper is on the phone: [Mimizan Lab Mobile](https://github.com/Draganito/mimizan-lab-mobile).

## Build it

With a stable Rust toolchain:

```bash
cargo run --release -p mimizan-gui
```

## Ideas

Mimizan Lab is one person’s vision, and I build it alone. So I don’t take pull requests, patches or code from issues. Please don’t take that personally. Ideas are welcome, and I read every one of them. If one fits the darkroom, I build it myself, in my own way. If it doesn’t, I leave it out, and that says nothing against the idea. The code is GPL, so you are free to change your own copy as you like.

## License

Free software, GPL-3.0-or-later. The Bayer separation rests on published theory, and the steps I added beyond it are named above. On X-Trans that theory is the reason the tile can be split. The solve, and most of the method, is my own work. For a product that cannot follow the GPL, write to me for a separate license for that work: bojovicd at proton dot me.

## Privacy

Mimizan Lab runs on your computer. It does not send photographs, settings, or anything else anywhere.
