# Mimizan Lab — Handbook

A darkroom for the digital negative. You open a colour RAW. The program
makes a monochrome negative from it and prints that negative the way a
split-grade enlarger does: one soft light, one hard light. Or three
plates in colour, the same paper.

No account. No network. The pictures stay on your computer.

## Get it

**Computer**

- [Linux (Debian/Ubuntu)](https://github.com/Draganito/mimizan/releases/download/v0.99.10/mimizan_0.99.10-1_amd64.deb) — open the file, or `sudo apt install ./mimizan_0.99.10-1_amd64.deb`
- [Windows](https://github.com/Draganito/mimizan/releases/download/v0.99.10/mimizan-0.99.10-x86_64-windows.zip) — unzip it and start `mimizan-gui.exe`. `mimizan-compare.exe` is in the same folder; the Store package has no loupe. Leave `cameras` and `look` next to the programs. Or the [Microsoft Store](https://apps.microsoft.com/detail/9ph4p5qb18z5).
- [Mac, Apple silicon](https://github.com/Draganito/mimizan/releases/download/v0.99.10/mimizan-0.99.10-aarch64-macos.zip) — unzip it. `mimizan-compare` sits next to `Mimizan Lab.app`. macOS blocks the unsigned download and says the app is damaged. Open a Terminal next to the app and run:

```bash
xattr -cr "Mimizan Lab.app" mimizan-compare && codesign --force --deep -s - "Mimizan Lab.app" && codesign --force -s - mimizan-compare
```

Then open the app (right-click, Open). The TestFlight build is signed and does not need this.

**Phone**

- Android: install the [APK](https://github.com/Draganito/mimizan-lab-mobile/releases). It needs Android 13 and a camera that offers RAW.
- iPhone: TestFlight, the app *Mimizan Lab*.

## On the computer

Drop a RAW file or a folder on the window. Or open one. NEF, CR2, CR3,
ARW, DNG, RAF, and the usual Bayer formats. On Windows, the drive letter
in the film strip opens the other drives.

![The window: the picture in the middle, Negative on the left, Enlarger below, Print on the right](gui.jpg)

Three panels around the picture. The keys 1, 2 and 3 show or hide
them: Negative, Enlarger, Print.

**Negative** (left) is the file. Leave the white balance on *as shot*
most of the time. *AMaZE demosaic*, *RCD demosaic*, *LMMSE demosaic*,
*DCB demosaic* and *DHT demosaic* are there so a Bayer file can be set
beside the frequency separation, and if you would rather take a demosaicer's
path. One of them on, the picture is three colour values a pixel and the RAW
stays the file. Leave all five off and the file stays the measured
separation, every pixel a sum of photosites. The window opens it on the
bands measured for a pixel-sharp picture. Those are the ones being tested
as the standard, in place of the published separation. Turn *Pixel-sharp
separation* off and the file is the published one. It stays until the test
is done. The command without a flag stays on the published separation.
*Apply* develops again when you have changed something. What you chose stays with this file, in its recipe;
the next file opens with its own. The five demosaic checkboxes are the
program's, and they are remembered. One of them is on at a time. A Fuji
X-Trans RAF writes a linear DNG beside it the first time it opens, and after
that the DNG is what opens. The demosaic is this program's own. *Markesteijn
demosaic* is the other reading: 1-pass or 3-pass, and on the 3-pass a
false-colour suppression from 0 to 5, where 0 is none. Switching writes that
same DNG again, and the view stays.

**Enlarger** (below) is the paper.

1. Centred in the title: *Monochrome* or *Plate*. P switches too, with
   the window closed.
2. The filter row: Native, Pan, Y8, YG11, O16, R25, G58, B47. Click
   one, or draw the mouse along the row. In the plate: Camera, Wratten,
   Channels.
3. The paper strip under it: a grey wedge, printed as the paper stands.
   Drag it and both lights move together, the exposure time, like one
   more second under the enlarger, or one less.
4. The wheel over the strip is the grade. Up is harder, down is softer.
   The mid-grey of the print stays where it is. The wheel stops at
   grade 00 and at grade 5. Until three such moves, the strip carries
   "Scroll to change the grade, drag to change the exposure time." in
   the amber of its frame. A new install shows it; after that it stays gone.
5. Double click: the base print. Double click again: back where you were.

The line under the strip names the grade the pair equals. The pair
itself, *soft* (filter 00) and *hard* (filter 5) in stops, is in the
recipe file next to the RAW. Zero on both is about grade 2; the frame
is amber whenever you are away from it.

**Print** (right) is the sheet.

- The size is the sheet in the printer. Type one side, the other follows.
  With *free* on you type both: a paper a print service offers, such as
  30 × 40 cm, with the picture centred on it.
- The white border and the black film edge sit inside the sheet. *at the
  trim* beside them says the black edge is at the sheet's edge, where a
  print service cuts about 2 mm off every side; a white border outside it
  keeps it whole.
- *Export*, at the foot, writes the sheet, the same as the preview: a
  TIFF of 16 or 8 bits, or an 8-bit JPEG, and the button names which.
  The file line at the top chooses it, and beside it grey
  or RGB for a monochrome print; the program remembers both. Most print
  services want 8 bits and RGB.
  A sheet of more than 4 GiB (a colour print past 715 megapixels) is
  written as a BigTIFF, which a classic TIFF cannot hold; not every
  older program opens one.

Crop: *Crop* at the top, pick a format (4×5, 5×7, square…), *Apply crop*.
Straighten: with *Crop* open, *Straighten*, then draw a line along
something that should be level or upright; the picture turns and the
frame shrinks to what fits. Or type the degrees; 0°, or the × beside
the number, undoes it. *Apply crop* or Enter keeps both; *Cancel* or
Escape keeps neither.
90° turns the picture.

Dodge and burn: *Dodge & burn* at the top. The brush is yours, not the
picture's: set it once, lock it, and paint every negative with it.
*Hand* is an ellipse with a soft edge, *Card* a straight edge with a
soft shadow. *Shape* shows the tip in the middle of the picture, and
nothing in the picture changes while you shape it: the dots size it,
the ring turns it, the square is the penumbra, the number is the stops
(drag up and down, hundredths; Shift slows it), and the row beneath
it is the light, *both*, *soft* or *hard*; leave it on *both* unless
you want the split-grade burn. Enter or *Paint* locks it and keeps it.
Locked, the tip follows the pointer: drag the hand along the picture,
or push the card from where you press to where you let go (the side it
ends up on had the light all along). +1 is twice the time where the
pass went through (darker), −1 half (lighter); passing twice adds.
Alt shows the strokes; *Clear strokes* at the top takes them away. Escape
opens the brush again, and a second Escape puts the tool down. Orange
burns, blue dodges.

A sky that came out too light: burn it in. The negative keeps what the
sensor still measured above its full green, so the sky comes down with
its clouds, not as one grey patch. Where the sensor was full in every
colour, around the sun, there is nothing behind it; that stays one
tone, and in the plate it stays without colour.

Scroll zooms. A double click switches between the whole picture and 1:1.
The recipe sits as a small file next to the RAW and comes back when you
open it again.

C copies the enlarger's look of the open picture: the filter, and on the
plate the red and blue lamps, the grade and the exposure. It is remembered
until the program closes, and nothing is written for it. The line at the
top says *Look copied.* V pastes that look onto the open picture, and the
line says *Look pasted.* With nothing remembered it says *No look copied.*
and the picture stays. The crop,
the straighten and the dodging stay, and so do the print's primaries. The
recipe is written when you save, as always; leaving without saving leaves
the file as it was. Undo takes the paste back. A monochrome sensor takes
the grade and the exposure, and has no filter. C and V are those keys
alone. In a text field they type.

**Colour (Plate).** *Plate* at the top. Three plates, the same paper,
two lamps, red and blue, as two bars under the strip, R and B at their
left edge, zero at the mark in the middle. Click or drag, wheel for a
twelfth, double click for zero and back. Green is the
reference. The taking filters are Camera, Wratten or Channels, three
palettes: Camera is vivid and deep, Channels calm and natural, Wratten
the quietest. The
export is an RGB TIFF or JPEG, sRGB by default; the primaries are in
*Print*, on the file line.

## On the phone

The same paper. The finder is different: on Android, and on an iPhone
with Apple Log (15 Pro and later Pro), it is already the print; on the
other iPhones and the iPad it is the camera picture, and there the
paper is set in the developer, on the picture: no grade and no strip
under a finder that would not answer, and a shot is *Developer* or
*Raw*. On the Pro iPhones the shutter takes about a second: the camera has to leave the log
stream for the RAW and come back, and the finder holds its last frame
meanwhile.

<p align="center">
  <img src="handbook/finder.png" alt="The finder on the phone" width="270">
  <img src="handbook/developer.png" alt="The developer on the phone" width="270">
</p>

1. **The shutter.** A RAW lands on the roll. *JPEG* writes a picture at
   once, where the finder is the paper. *Developer* opens the
   development. *Raw* only keeps the frame.
2. **Development.** *Mono* or *Color*, the phone's word for the plate.
   Under them the same two rows as on the computer: the filter row, and
   the paper strip. Drag the strip: lighter or darker. Pinch it: harder;
   spread it: softer. A double tap is the base print again, and a
   second one brings the pair back. Behind the strip sit the same
   *soft* and *hard* as on the computer; the print is the same. In
   *Color* the two lamps sit under the strip, red left and blue right:
   drag one, and a double tap is zero and back.
3. **Export** writes a JPEG, a TIFF, or the linear negative for the
   desktop.

A tap sets focus and metering; hold to clear it. Flash: Off / Auto /
On. The roll at the bottom right lists every frame. Delete it there,
not in the gallery.

**Too dark?** Sand, snow and a bright window make every camera print
dark. Nothing is lost: the frame is on the roll, open it and drag the
strip to the right. That is the whole correction, and it is exact. Where
the finder is the paper (Android, the Pro iPhones with Apple Log) the
same strip sits under the finder: drag it before the shot and you see
the print you will get. It
stays where you leave it, and turns amber to say so; a double tap puts
it back, and the strip is white again.

## In short

| You want | You do |
| --- | --- |
| Open a picture | Drop a RAW on the window |
| Lighter / darker | Drag the paper strip |
| Back to the base print | Double-click the strip; on the phone, double-tap |
| The filter | Click it in the row over the strip; on the phone, tap it |
| Phone prints too dark | Open it from the roll, strip to the right |
| Darker or lighter before the shot (Android, Pro iPhone) | Drag the strip under the finder |
| More contrast | Wheel up over the strip; on the phone, pinch it |
| Less contrast | Wheel down; on the phone, spread it |
| A burnt-out sky darker | *Dodge & burn*, a burn over it |
| Crop | *Crop* → format → *Apply crop* |
| Straighten a tilted horizon | *Crop* → *Straighten* → draw a line along it → *Apply crop* |
| Save | *Export* on the computer or on the phone |
| Colour | *Plate*; on the phone, *Color* |

Nothing else is in the program. No curve, no local mask, no account.
If the picture holds on this paper, it is a picture.
