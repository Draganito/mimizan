"""A4 book primitives. Coordinates in points, measured from the top left."""

import io
import math
import subprocess
from pathlib import Path

from PIL import Image, ImageOps
from reportlab import rl_config
from reportlab.lib.colors import HexColor
from reportlab.lib.pagesizes import A4
from reportlab.lib.utils import ImageReader
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen.canvas import Canvas

HERE = Path(__file__).resolve().parent
W, H = A4
L, R = 44, W - 44
FULL = R - L
HALF = (FULL - 16) / 2
RIGHT = R - HALF
INK, GREY, RULE = "#1D2224", "#505B5D", "#CBCDC9"
GOLD, RUST, TEAL = "#FFB344", "#93420F", "#11655D"
WHITE = "#FFFFFF"


def fonts():
    for name, family in {
        "Sans": "Inter:style=Regular",
        "Bold": "Inter:style=Bold",
        "Serif": "Liberation Serif:style=Regular",
        "Italic": "Liberation Serif:style=Italic",
    }.items():
        # Fontconfig silently substitutes missing fonts, which changes line breaks.
        match = subprocess.check_output(
            ["fc-match", "-f", "%{family[0]}:style=%{style[0]}\n%{file}", family], text=True
        )
        actual, path = match.splitlines()
        if actual != family:
            raise RuntimeError(f"Install {family} before building (fc-match returned {actual}).")
        pdfmetrics.registerFont(TTFont(name, path))


def width(s, size, face):
    return pdfmetrics.stringWidth(s, face, size)


class Book:
    def __init__(self, pdf, language, labels):
        rl_config.useA85 = False  # Keep JPEG data binary instead of expanding it to ASCII.
        fonts()
        self.language = language
        self.labels = labels
        self.c = Canvas(str(pdf), pagesize=A4, invariant=True, pageCompression=True, lang=language)
        self.c.setTitle(f'Mimizan Lab | {labels["title"]}')
        self.c.setAuthor("Mimizan Lab")
        self.c.setSubject(f'{labels["audience"]} · {labels["edition"]}')
        self.c.showOutline()
        self.n = 0
        self.used = set()

    def rect(self, x, y, w, h, color):
        self.c.setFillColor(HexColor(color))
        self.c.rect(x, H - y - h, w, h, fill=1, stroke=0)

    def line(self, x, y, end, bottom, color=RULE, weight=.65):
        self.c.setLineWidth(weight)
        self.c.setStrokeColor(HexColor(color))
        self.c.line(x, H - y, end, H - bottom)

    def text(self, x, y, s, size=11, face="Sans", color=INK, align="left"):
        w = width(s, size, face)
        x -= {"left": 0, "right": w, "center": w / 2}[align]
        assert 0 <= x and x + w <= W and 0 < y < H, (self.n, s)
        self.c.setFillColor(HexColor(color))
        self.c.setFont(face, size)
        self.c.drawString(x, H - y, s)

    def para(self, x, y, s, w=FULL, size=11, leading=15.4, face="Sans", color=INK):
        row = ""
        for word in s.split(" "):
            more = f"{row} {word}" if row else word
            if width(more, size, face) > w:
                assert row and width(word, size, face) <= w, word
                self.text(x, y, row, size, face, color)
                y += leading
                row = word
            else:
                row = more
        self.text(x, y, row, size, face, color)
        return y

    def link(self, x, y, w, h, target):
        area = (x, H - y - h, x + w, H - y)
        if isinstance(target, int):
            self.c.linkRect("", f"p{target}", area, relative=0, thickness=0)
        else:
            self.c.linkURL(target, area, thickness=0)

    def page(self, label, title, intro="", chapter=None):
        if self.n:
            self.c.showPage()
        self.n += 1
        key = f"p{self.n}"
        self.c.bookmarkPage(key)
        self.c.addOutlineEntry(f"{label}  {title}" if chapter else title, key)
        if self.n == 1:
            return
        self.rect(L, 31, 8, 8, GOLD)
        self.text(L + 15, 39, self.labels["header"], 9, "Bold")
        self.text(R, 39, label, 9, "Bold", RUST, "right")
        self.line(L, 49, R, 49)
        self.text(L, 85, title, 31, "Serif")
        assert width(title, 31, "Serif") <= FULL
        if intro:
            assert self.para(L, 108, intro, size=13.5, leading=16, face="Italic", color=GREY) <= 124
        self.line(L, 793, R, 793)
        self.text(L, 811, self.labels["contents" if self.n > 2 else "cover"], 9, "Bold", TEAL)
        self.link(L, 795, 55, 22, 2 if self.n > 2 else 1)
        self.text(W / 2, 811, chapter or self.labels["title"], 9, "Sans", GREY, "center")
        self.text(R, 811, f"{self.n:02}", 10, "Bold", align="right")

    def picture(self, name, x, y, w=FULL, h=None, crop=None):
        # The repository's full-window screenshots use a logical 1024 × 640 grid.
        if name.startswith("gui-"):
            src = HERE.parent / f"{name}.png"
        else:
            src, = (HERE / "bilder").glob(f"{name}.*")
            self.used.add(src)
        with Image.open(src) as raw:
            im = raw.convert("RGB")
        if crop:
            im = im.crop(tuple(round(a * im.width / 1024) for a in crop))
        if h:
            im = ImageOps.fit(im, (im.width, round(im.width * h / w)), Image.Resampling.LANCZOS)
        else:
            h = im.height * w / im.width
        if im.width < 100:
            # Enlarge the tiny, identical scan details before the PDF viewer samples them.
            im = im.resize((im.width * 16, im.height * 16), Image.Resampling.BICUBIC)
        photo = name in {"heath", "shelter", "scan", "dark", "grau", "ausschnitt", "hand"}
        scale = 3.5 if photo else 4.25
        im.thumbnail((round(w * scale), round(h * scale)), Image.Resampling.LANCZOS)
        if src.suffix == ".jpg" or (name.startswith("gui-") and im.height > 420):
            jpg = io.BytesIO()
            im.save(jpg, "JPEG", quality=86 if photo else 92, subsampling=0, optimize=True)
            jpg.seek(0)
            image = ImageReader(jpg)
        else:
            image = ImageReader(im)
        self.c.drawImage(image, x, H - y - h, w, h)
        return y + h

    def badge(self, n, x, y, photo=False):
        self.c.setLineWidth(1.3)
        self.c.setStrokeColor(HexColor(INK))
        self.c.setFillColor(HexColor(GOLD))
        self.c.circle(x, H - y, 10, fill=1, stroke=int(photo))
        self.text(x, y + 3.5, str(n), 10, "Bold", align="center")

    def arrow(self, n, x, y, tx, ty):
        a = math.atan2(ty - y, tx - x)
        for color, stroke in ((INK, 3.6), (GOLD, 1.65)):
            self.line(x, y, tx, ty, color, stroke)
            for angle in (a - .52, a + .52):
                self.line(tx, ty, tx - 6 * math.cos(angle), ty - 6 * math.sin(angle), color, stroke)
        self.badge(n, x, y, True)

    def step(self, n, y, title, detail, x=L, w=FULL):
        if n:
            self.badge(n, x + 10, y - 4)
            x, w = x + 29, w - 29
        assert width(title, 11.5, "Bold") <= w, title
        self.text(x, y, title, 11.5, "Bold")
        return self.para(x, y + 18, detail, w)

    def steps(self, y, rows, stop=688, gap=29, x=L, w=FULL):
        for i, (title, detail) in enumerate(rows, 1):
            y = self.step(i, y, title, detail, x, w) + gap
        assert y - gap <= stop, (self.n, "steps end at", y - gap, "limit", stop)

    def note(self, label, detail, warning=False):
        color, background = (RUST, "#FFF2DC") if warning else (TEAL, "#EAF4F0")
        self.rect(L, 704, FULL, 73, background)
        self.rect(L, 704, 3, 73, color)
        self.text(L + 15, 724, label.upper(), 9, "Bold", color)
        end = self.para(L + 15, 742, detail, FULL - 28, 10.4, 13.2)
        assert end < 770, (self.n, label)

    def caption(self, x, y, s, w=FULL):
        return self.para(x, y, s, w, 9, 12.5, color=GREY)

    def pair(self, y, a, b, label_a, label_b, h):
        for x, image, label in ((L, a, label_a), (RIGHT, b, label_b)):
            self.picture(image, x, y, HALF, h)
            self.caption(x, y + h + 15, label, HALF)

    def save(self):
        assert self.used == set((HERE / "bilder").glob("*")), "Unused image in bilder/"
        self.c.save()
