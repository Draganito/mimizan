# Mimizan Lab

I made this so you can develop naturally looking photographs, the way they were developed in the darkroom, with a digital camera.

The name is the beach where I had the idea. I am an analog photographer, and I wrote it first for myself, so I could move to a digital camera and still keep the charm of the lens. I want the photographs to look analog and natural, and to stay real.

![Mimizan Lab in the plate process: a cabin on the Swedish coast, a photograph by seume (CC0) from a Sony ILCE-6000. The colour print in the middle, the enlarger below with Monochrome and Plate in its title, and the film strip along the bottom.](docs/gui.jpg)

You open a colour file, and I ask you one thing. Monochrome, or Plate. Plate is the colour print.

After that I give you an enlarger. You set the grade and the exposure time. I took the soft curve and the hard curve, grade 00 and grade 5, from the Ilford Multigrade data sheets, because I want the picture to be the print that enlarger would have made. In colour the same grade and the same time are there, and two lamps set the tint.

You can crop, straighten, and dodge and burn. I do those in the darkroom too.

I put three taking filters with the enlarger. *Camera* is the manufacturer's matrix. *Channels* is neutral. *Wratten* stands in for the old filters.

I read a Bayer file by frequency separation, and this is the first application that prints that way. The colour is lifted off and the measured light is kept, so the grey holds what the lens drew and nothing guessed, and the drawing stays finer. On a Fuji file I estimate the colour, and the tests so far suggest this may be the best Fuji RAW demosaicer. I do the same when you turn a demosaic on, because you would rather take the classic path. The darkroom stays.

I kept the enlarger small on purpose. At it you have the grade, the time, the tint, and the work of your hands. Those can make a stronger print of a weak negative. They cannot conjure a photograph that was never taken. I want the thinking done when you release the shutter.

I made it for photographers who want pictures that look natural, and for analog photographers who want to shoot digitally and find their way quickly. For artists, for people who print large, and for anyone who publishes a photograph. What I hand you at the end is a TIFF a fine-art lab can take as it is, sharpened or left soft, as that lab asks. Mimizan Lab can hand the Epson SureColor P20570, the 64-inch fine-art printer, a TIFF at the full resolution it prints, and a larger one.

I made it for photographs that should look naturally analog. A product shot, or a colour that has to match a sample, is outside what I built.

## Get it

I publish the builds on the [releases page](https://github.com/Draganito/mimizan/releases).

Debian and Ubuntu: [mimizan_0.99.9-1_amd64.deb](https://github.com/Draganito/mimizan/releases/download/v0.99.9/mimizan_0.99.9-1_amd64.deb). Install the downloaded file:

```bash
sudo apt install ./mimizan_0.99.9-1_amd64.deb
```

Windows, 64-bit Intel and AMD: [mimizan-0.99.9-x86_64-windows.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.9/mimizan-0.99.9-x86_64-windows.zip). Unzip it and start `mimizan-gui.exe`. Leave `cameras` and `look` next to the program. An unsigned download asks SmartScreen for confirmation. The same program is on the [Microsoft Store](https://apps.microsoft.com/detail/9ph4p5qb18z5), signed.

Apple silicon: [mimizan-0.99.9-aarch64-macos.zip](https://github.com/Draganito/mimizan/releases/download/v0.99.9/mimizan-0.99.9-aarch64-macos.zip). Unzip it and open `Mimizan Lab.app`. The first launch is a right-click and Open. If macOS says the app is damaged, it is blocking the unsigned download. Open a terminal next to the unzipped app and run:

```bash
xattr -cr "Mimizan Lab.app" && codesign --force --deep -s - "Mimizan Lab.app"
```

A signed build of the window is uploaded to App Store Connect. The same paper is on the phone: [Mimizan Lab Mobile](https://github.com/Draganito/mimizan-lab-mobile).

A short handbook for the window: [docs/HANDBOOK.md](docs/HANDBOOK.md).

The method, the measurements and the command are in [the longer account](docs/README-archive.md).

Free software, GPL-3.0-or-later.

## Privacy

Mimizan Lab runs on your computer. It does not send photographs, settings, or anything else anywhere.
