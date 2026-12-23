# Mimizan Lab

I built this so you can develop natural-looking photographs with a digital camera, the same way they were developed in the darkroom.

The name comes from the beach where I had the idea. I’m an analog photographer, and I wrote it first for myself so I could switch to a digital camera and still keep the charm of the lens. I want the photographs to look analog and natural, and to stay real.

![Mimizan Lab in the plate process: a cabin on the Swedish coast, a photograph by seume (CC0) from a Sony ILCE-6000. The colour print in the middle, the enlarger below with Monochrome and Plate in its title, and the film strip along the bottom.](docs/gui.jpg)

You open a color file, and I ask you one thing: Monochrome, or Plate. Plate is the color print.

After that, I give you an enlarger. You set the grade and the exposure time. I took both curves from the Ilford Multigrade data sheet: grade 00 is the soft pass, and grade 5 is the hard pass, because I want the picture to look like the print that enlarger would have made. In color, you get the same grade and the same time, and two lamps set the tint.

Don’t worry — that’s really just brightness and contrast. Click and drag in the bar to make the image brighter or darker, and scroll with your mouse wheel in the bar to adjust the contrast. It’s all fast and intuitive.

You can crop, straighten, dodge and burn, and spot the dust off a negative. I do all of that in the darkroom too.

I included three taking filters with the enlarger. *Camera* is the manufacturer’s matrix. *Channels* is neutral. *Wratten* stands in for the old filters. On top of *Camera* there are five looks: *Standard*, *Vivid*, *Documentary*, *Album*, and *Bleach*.

If you still shoot film, you can develop your negatives here too. Photograph the negative on a light table and open that file. In the Negative panel, under Development, set *film negative* to *black-and-white* or *colour* and press Apply. I don’t invert it. The paper is exposed through your negative, as under the enlarger, and I measure it and give you a grade and a time to start from. A color negative loses its orange mask with the balance on the clear film, and Plate prints it in color. There is no mirror yet, so photograph the negative the right way round. Dust and hairs that lay on the film come off with *Spotting*: set the ring on a speck and click, or draw it along a hair, and the film around it closes the place. Shift and the mouse wheel size the ring.

With Mimizan Bayer, I start by separating the sensor image into sharp luminance and soft color components. It is the first app that does this, instead of guessing missing colors at every pixel like conventional software does.

At first, only monochrome came out of this: you simply toss out the separated color components and keep the pure, sharp luminance.

Only later did I stumble across a report on Prokudin-Gorsky and notice the parallels to historical three-color plates—which gave me the idea to turn it into a color image as well, because everything needed for it was already right there: you take that exact same luminance and simply mix the separated color components back in three times with different weightings for red, green, and blue.

Every pixel of the separation is a measured sum of sensor values, not an interpolated colour. The colours are softer than the luminance, which matches how human vision works.

It’s a bit like analog tripack color film, where fine detail is sharper than the color, and like working with negatives and exposure—just extracted completely digitally from the sensor values rather than real film.

The basic principle already existed in theory from researchers like [Alleysson, Süsstrunk, Hérault](https://infoscience.epfl.ch/entities/publication/2dca8552-e057-4a34-9100-0407fcde70ae), and Dubois, though it wasn’t really practical for a long time—so for Mimizan I added extra steps like pre-separation white balance, directional filtering, a structure tensor, a coherence ring, and a saturation ceiling to make the whole thing actually usable in practice.

On Fuji the same picture is the reason. On each tile a luminance and two colours are tied together, and the program pulls them apart. The filter from that theory is the Bayer path. Here the tile is solved under a prior the mosaic itself chooses, so a colour the sensor did not measure is estimated. Other demosaicers fill those colours in from their neighbours. The darkroom stays.

Five demosaicers are in the program for a Bayer file, AMaZE, RCD, LMMSE, DCB and DHT, so you can set a file beside the separation. They are not the measurement. They are in the downloads below, and Markesteijn for a Fuji file with them. The two store builds come without the six.

The measurements are on the [Fuji page](https://draganito.github.io/mimizan/xtrans/pixel/), the [Bayer page](https://draganito.github.io/mimizan/bayer/pixel/), and in the papers: [Bayer](docs/PAPER.md), [X-Trans](docs/PAPER-XTRANS.md). The Bayer pages count sixteen demosaicers from outside the program, and Adobe DNG Converter. The five inside it were not used. A grey spoke disc, for looking at false colour in the Bayer separation, is on its [own page](https://draganito.github.io/mimizan/disc/). On Fuji the comparison is Markesteijn, in RawTherapee, Iridient X-Transformer, Adobe DNG Converter and Capture One.

Behind all of this is a philosophy I call **Medium Reality**. Noise and hot pixels belong to the sensor—they are real physical artifacts, so I don’t remove them. Lens fringing and geometric distortions belong to the optics—they are part of the character of that specific lens, so I leave them untouched. I treat the digital sensor just like analog film to keep the output honest and authentic. Mimizan is a developer, not an editor or image manipulator. If a bright hot pixel ever bothers you in a specific shot, take it off by hand with the *Spotting* brush—just like spotting dust on a darkroom print.

I kept the enlarger small on purpose. There you have the grade, the time, the tint, and the work of your hands. Those can make a stronger print out of a weak negative, but they can’t conjure up a photograph that was never taken. I want the thinking done when you release the shutter.

The whole program is my personal interpretation of how to develop RAW photographs on a computer. I’m taking a different path at every step, and you can see it in the image. Working this way is relaxing and inspiring, and it brings me back to what matters most: the photograph itself and what I want to express with it.

I made it for photographers who want pictures that look natural, and for analog photographers who want to shoot digitally and feel right at home. For artists, for people who print large, and for anyone who publishes photographs. What I hand you at the end is a TIFF that a fine-art lab can take as is—sharpened or left soft, depending on what the lab asks for. Mimizan Lab can feed the Epson SureColor P20570, the 64-inch fine-art printer, a TIFF at the full resolution it prints, and even larger.

I made it for photographs that should look naturally analog. A product shot, or a color that has to match an exact swatch, is outside what I built.

## Get it

I publish the builds on the [releases page](https://github.com/Draganito/mimizan/releases).

**Debian and Ubuntu**  
[mimizan_0.99.35-1_amd64.deb](https://github.com/Draganito/mimizan/releases/download/v0.99.35/mimizan_0.99.35-1_amd64.deb)

```bash
sudo apt install ./mimizan_0.99.35-1_amd64.deb
```

**Windows, 64-bit Intel and AMD**  
[mimizan-0.99.35-x86_64-windows.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.35/mimizan-0.99.35-x86_64-windows.zip)  

Unzip it and start `mimizan-gui.exe`. Leave `cameras` and `look` next to the program. An unsigned download asks SmartScreen for confirmation. A signed build is on the [Microsoft Store](https://apps.microsoft.com/detail/9ph4p5qb18z5). It is this program without the loupe and without those six demosaicers.

**Apple silicon**  
[mimizan-0.99.35-aarch64-macos.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.35/mimizan-0.99.35-aarch64-macos.zip)  

Unzip it and open `Mimizan Lab.app`. The first launch is a right-click and Open. If macOS says the app is damaged, it is blocking the unsigned download. Open a terminal next to the unzipped app and run:

```bash
xattr -cr "Mimizan Lab.app" && codesign --force --deep -s - "Mimizan Lab.app"
```

A signed build of the window, without the command, without the loupe and without those six demosaicers, is on the Mac App Store. It asks for nothing. The same paper is on the phone: [Mimizan Lab Mobile](https://github.com/Draganito/mimizan-lab-mobile).

Free software, GPL-3.0-or-later. The Bayer separation rests on published theory, and I added the steps beyond it, among them the white balance before the separation, the coherence of the two copies, and the structure tensor. On Fuji that theory is the reason the tile can be split. The solve, and most of the method, is my own work. For a product that cannot follow the GPL, write to me for a separate license for that work: bojovicd at proton dot me.

## Privacy

Mimizan Lab runs on your computer. It does not send photographs, settings, or anything else anywhere.
