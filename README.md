# Mimizan Lab

I built this so you can develop natural-looking photographs with a digital camera, the same way they were developed in the darkroom.

The name comes from the beach where I had the idea. I’m an analog photographer, and I wrote it first for myself so I could switch to a digital camera and still keep the charm of the lens. I want the photographs to look analog and natural, and to stay real.

![Mimizan Lab in the plate process: a cabin on the Swedish coast, a photograph by seume (CC0) from a Sony ILCE-6000. The colour print in the middle, the enlarger below with Monochrome and Plate in its title, and the film strip along the bottom.](docs/gui.jpg)

You open a color file, and I ask you one thing: Monochrome, or Plate. Plate is the color print.

After that, I give you an enlarger. You set the grade and the exposure time. I took the soft curve, grade 00, from the Ilford Multigrade data sheet. Grade 5 is the hard pass, set to the ISO range of that grade, because I want the picture to look like the print that enlarger would have made. In color, you get the same grade and the same time, and two lamps set the tint.

Don’t worry — that’s really just brightness and contrast. Click and drag in the bar to make the image brighter or darker, and scroll with your mouse wheel in the bar to adjust the contrast. It’s all fast and intuitive.

You can crop, straighten, and dodge and burn. I do all of that in the darkroom too.

I included three taking filters with the enlarger. *Camera* is the manufacturer’s matrix. *Channels* is neutral. *Wratten* stands in for the old filters.

With Mimizan, I start by separating the sensor image into sharp luminance and soft color components instead of guessing missing colors at every pixel like conventional software does.

At first, only monochrome came out of this: you simply toss out the separated color components and keep the pure, sharp luminance.

Only later did I stumble across a report on Prokudin-Gorsky and notice the parallels to historical three-color plates—which gave me the idea to turn it into a color image as well, because everything needed for it was already right there: you take that exact same luminance and simply mix the separated color components back in three times with different weightings for red, green, and blue.

Every pixel of the separation is a measured sum of sensor values, not an interpolated colour. The colours are softer than the luminance, which matches how human vision works.

The bands measured for a pixel-sharp picture are the separation I am moving to. The published one is what they replace, and it stays until I have tested these thoroughly. The Kodak pages are that test so far. In luminance the published separation leads behind a lens in the mean, 51.6 dB against 51.5 dB for DCB, and it is ahead of every one of the sixteen on 9 of the 24 pictures. At twice the size it is ahead on all twenty-four. The new bands are behind it on both. On the pixel-sharp pictures they are 0.4 dB behind DCB, ahead of RCD and DHT, and behind LMMSE and AMaZE, ahead of every one of the sixteen on none of the 24. The plate from those bands comes closer on the sharp pictures and remains behind the five. On the eighteen McMaster pictures, as they stand, the new bands are 37.7 dB in luminance against 37.6 dB for the published separation and 38.9 dB for RCD, ahead of every one of the sixteen on none of the eighteen. The plate is 32.4 dB against 32.3 dB, and 34.0 dB for DHT. Those pictures are not shown. The separation has artifacts of its own.

It’s a bit like analog tripack color film, where fine detail is sharper than the color, and like working with negatives and exposure—just extracted completely digitally from the sensor values rather than real film.

The basic principle already existed in theory from researchers like Alleysson, Süsstrunk, Hérault, and Dubois, though it wasn’t really practical for a long time—so for Mimizan I added extra steps like pre-separation white balance, directional filtering, a structure tensor, a coherence ring, and a saturation ceiling to make the whole thing actually usable in practice.

To crack the puzzle, I spent a long time researching and testing with the AI models Fable 5.1 and 5.2.

On a Fuji file I estimate the color. On the Kodak set it leads Markesteijn’s 3-pass in RawTherapee 5.11 on all twenty-four pictures, in each of the three conditions. Adobe, Iridient and Capture One were not in that measurement. When you turn demosaicing on for a Bayer image, I estimate the color there too. Either way, the darkroom stays.

The Kodak set is the check. For Fuji: the original, RawTherapee’s Markesteijn, and Mimizan, same pixels and the measured numbers. [Behind a lens](https://draganito.github.io/mimizan/xtrans/), [pixel-sharp](https://draganito.github.io/mimizan/xtrans/pixel/), and [twice the size](https://draganito.github.io/mimizan/xtrans/x2/). For Bayer the same three conditions, luminance and the three-colour plate, against AMaZE, RCD, LMMSE and DCB in RawTherapee 5.11 and DHT in LibRaw. Beside the original is the separation I am testing as the new standard, the bands measured for a pixel-sharp picture, and next to that the published one it is there to replace. Luminance: [behind a lens](https://draganito.github.io/mimizan/bayer/), [pixel-sharp](https://draganito.github.io/mimizan/bayer/pixel/), [twice the size](https://draganito.github.io/mimizan/bayer/x2/). The plate: [behind a lens](https://draganito.github.io/mimizan/bayer/plate/), [pixel-sharp](https://draganito.github.io/mimizan/bayer/plate/pixel/), [twice the size](https://draganito.github.io/mimizan/bayer/plate/x2/).

Behind all of this is a philosophy I call **Medium Reality**. Noise and hot pixels belong to the sensor—they are real physical artifacts, so I don’t remove them. Lens fringing and geometric distortions belong to the optics—they are part of the character of that specific lens, so I leave them untouched. I treat the digital sensor just like analog film to keep the output honest and authentic. Mimizan is a developer, not an editor or image manipulator. If a bright hot pixel ever bothers you in a specific shot, simply export the TIFF and retouch it by hand in GIMP or another pixel editor—just like spotting dust on a darkroom print.

I kept the enlarger small on purpose. There you have the grade, the time, the tint, and the work of your hands. Those can make a stronger print out of a weak negative, but they can’t conjure up a photograph that was never taken. I want the thinking done when you release the shutter.

The whole program is my personal interpretation of how to develop RAW photographs on a computer. I’m taking a different path at every step, and you can see it in the image. Working this way is relaxing and inspiring, and it brings me back to what matters most: the photograph itself and what I want to express with it.

I made it for photographers who want pictures that look natural, and for analog photographers who want to shoot digitally and feel right at home. For artists, for people who print large, and for anyone who publishes photographs. What I hand you at the end is a TIFF that a fine-art lab can take as is—sharpened or left soft, depending on what the lab asks for. Mimizan Lab can feed the Epson SureColor P20570, the 64-inch fine-art printer, a TIFF at the full resolution it prints, and even larger.

I made it for photographs that should look naturally analog. A product shot, or a color that has to match an exact swatch, is outside what I built.

## Get it

I publish the builds on the [releases page](https://github.com/Draganito/mimizan/releases).

**Debian and Ubuntu**  
[mimizan_0.99.10-1_amd64.deb](https://github.com/Draganito/mimizan/releases/download/v0.99.10/mimizan_0.99.10-1_amd64.deb)

```bash
sudo apt install ./mimizan_0.99.10-1_amd64.deb
```

**Windows, 64-bit Intel and AMD**  
[mimizan-0.99.10-x86_64-windows.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.10/mimizan-0.99.10-x86_64-windows.zip)  

Unzip it and start `mimizan-gui.exe`. Leave `cameras` and `look` next to the program. An unsigned download asks SmartScreen for confirmation. A signed build is on the [Microsoft Store](https://apps.microsoft.com/detail/9ph4p5qb18z5). It is this program without the loupe.

**Apple silicon**  
[mimizan-0.99.10-aarch64-macos.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.10/mimizan-0.99.10-aarch64-macos.zip)  

Unzip it and open `Mimizan Lab.app`. The first launch is a right-click and Open. If macOS says the app is damaged, it is blocking the unsigned download. Open a terminal next to the unzipped app and run:

```bash
xattr -cr "Mimizan Lab.app" && codesign --force --deep -s - "Mimizan Lab.app"
```

A signed build of the window, without the command and without the loupe, is on TestFlight. It is not on the Mac App Store yet. That build alone has a purchase. The same paper is on the phone: [Mimizan Lab Mobile](https://github.com/Draganito/mimizan-lab-mobile).

A short handbook for the desktop app: [docs/HANDBOOK.md](docs/HANDBOOK.md).

The method, the measurements and the command are in [the longer account](docs/README-archive.md).

The Kodak comparison for Fuji is [behind a lens](https://draganito.github.io/mimizan/xtrans/), [pixel-sharp](https://draganito.github.io/mimizan/xtrans/pixel/), and [twice the size](https://draganito.github.io/mimizan/xtrans/x2/). For Bayer, luminance is [behind a lens](https://draganito.github.io/mimizan/bayer/), [pixel-sharp](https://draganito.github.io/mimizan/bayer/pixel/), and [twice the size](https://draganito.github.io/mimizan/bayer/x2/); the plate is [behind a lens](https://draganito.github.io/mimizan/bayer/plate/), [pixel-sharp](https://draganito.github.io/mimizan/bayer/plate/pixel/), and [twice the size](https://draganito.github.io/mimizan/bayer/plate/x2/).

Free software, GPL-3.0-or-later. Both separations rest on published theory. On a Bayer sensor I added the steps beyond that theory, among them the white balance before the separation, the coherence of the two copies, and the structure tensor. On Fuji X-Trans most of the method is my own work. For a product that cannot follow the GPL, write to me for a separate license for that work: bojovicd at proton dot me.

## Privacy

Mimizan Lab runs on your computer. It does not send photographs, settings, or anything else anywhere.
