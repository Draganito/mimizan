"""Typeset the German or English beginner’s handbook from shared illustrations."""

import argparse
import tomllib

from layout import Book, HERE, L, R, FULL, HALF, RIGHT, INK, WHITE, RUST, GREY, GOLD, TEAL

EDITIONS = {
    "de": ("de-CH", "Mimizan-Lab-Handbuch-DE.pdf"),
    "en": ("en-GB", "Mimizan-Lab-Handbook-EN.pdf"),
}
CHAPTER_PAGES = (3, 4, 5, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18)


def chapter(b, texts, n, section, part=0):
    assert CHAPTER_PAGES[n - 1] + part == b.n + 1
    t = texts[section]
    label = texts["book"]["chapter"]
    b.page(f"{label}   {n:02}", t["title"], t["intro"], texts["contents"]["chapters"][n - 1])
    return t


def cover(b, texts):
    t = texts["book"]
    b.page("", t["title"])
    b.rect(L, 43, 12, 12, GOLD)
    b.text(L + 21, 54, "MIMIZAN LAB", 14, "Bold")
    b.text(R, 54, "DESKTOP     /     0.99.43", 10, "Bold", GREY, "right")
    b.line(L, 71, R, 71, INK)
    b.text(L - 2, 143, t["title"], 53, "Serif")
    b.text(L, 177, t["subtitle"], 20, "Italic")
    b.picture("heath", L, 211, FULL, 444)
    b.caption(L, 672, t["photo"])
    b.line(L, 710, R, 710, INK)
    b.text(L, 741, t["audience"], 21, "Serif")
    b.text(L, 765, t["description"], 11)
    b.text(R, 741, b.language[:2].upper(), 11, "Bold", RUST, "right")
    b.text(R, 765, t["contents_link"], 11, "Bold", TEAL, "right")
    b.link(R - 100, 746, 100, 30, 2)

    t = texts["contents"]
    b.page(t["label"], t["title"], t["intro"])
    for x, name, hint, target in [
        (L, "heath", t["raw"], 4),
        (RIGHT, "shelter", t["film"], 9),
    ]:
        b.picture(name, x, 131, HALF, 113)
        b.text(x, 262, hint, 10, "Bold", TEAL)
        b.link(x, 131, HALF, 140, target)
    chapters = zip(CHAPTER_PAGES, t["chapters"], strict=True)
    for i, (p, title) in enumerate(chapters, 1):
        y = 300 + (i - 1) * 27.8
        b.line(L, y - 18, R, y - 18)
        b.text(L, y, f"{i:02}", 10, "Bold", RUST)
        b.text(L + 36, y, title, 12)
        b.text(R, y, str(p), 11, "Bold", align="right")
        b.link(L, y - 18, FULL, 27, p)
    b.line(L, 673, R, 673)
    b.text(L, 692, t["checklist"], 10, "Bold", TEAL)
    b.text(R, 692, "20", 10, "Bold", TEAL, "right")
    b.link(L, 675, FULL, 25, 20)
    b.note(*t["note"])


def start(b, texts):
    t = chapter(b, texts, 1, "darkroom")
    b.picture("gui-darkroom", L, 128)
    b.arrow(1, 174, 206, 141, 206)
    b.arrow(2, 261, 348, 261, 378)
    b.arrow(3, 418, 181, 447, 181)
    b.caption(L, 461, t["caption"])
    b.steps(491, t["steps"], gap=24)
    b.note(*t["note"])

    t = chapter(b, texts, 2, "opening")
    b.picture("hilfe", L, 133, 181)
    b.steps(151, t["steps"], x=246, w=R - 246, gap=25, stop=407)
    # The same open frame before and after selection on the contact sheet.
    b.picture("vorschau", L, 421, 157, crop=(6, 3, 260, 232))
    b.picture("auswahl", 217, 421, 157, crop=(9, 174, 229, 373))
    b.arrow(1, 151, 457, 123, 432)
    b.arrow(2, 335, 488, 371, 488)
    b.step(1, 438, *t["frame"], x=392, w=R - 392)
    b.step(2, 510, *t["selection"], x=392, w=R - 392)
    b.text(L, 592, t["question"], 19, "Serif")
    b.para(L, 616, t["answer"])
    b.note(*t["note"])


def contact(b, texts):
    t = chapter(b, texts, 3, "contact")
    b.picture("auswahl", L, 132)
    b.arrow(1, 166, 181, 140, 178)
    b.arrow(2, 182, 287, 156, 287)
    b.arrow(3, 290, 175, 265, 201)
    b.caption(L, 337, t["caption"])
    b.steps(369, t["steps"], gap=24, stop=578)
    b.picture("gui-contact-sheet", L, 589, 118, crop=(6, 64, 209, 236))
    b.text(188, 612, t["question"], 16, "Serif")
    b.para(188, 635, t["answer"], R - 188, 10.7, 14.6)
    b.note(*t["note"], warning=True)

    t = chapter(b, texts, 3, "previews", part=1)
    for y, name, title in [(131, "miniaturen", t["quick"]),
                           (284, "vorschau", t["prints"])]:
        b.text(L, y + 7, title, 10, "Bold")
        b.picture(name, L, y + 17)
    b.picture("status", L, 428)
    b.steps(474, t["steps"], gap=23)
    b.note(*t["note"])


def enlarger(b, texts):
    t = chapter(b, texts, 4, "mono")
    b.pair(132, "heath", "grau", t["left"], t["right"], 162)
    b.picture("filter", L, 343)
    b.arrow(1, 248, 324, 272, 350)
    b.arrow(2, 109, 435, 128, 396)
    b.arrow(3, 407, 324, 391, 368)
    b.steps(469, t["steps"], gap=23)
    b.note(*t["note"])

    t = chapter(b, texts, 5, "colour")
    b.pair(132, "dark", "heath", t["left"], t["right"], 162)
    b.picture("farbe", L, 344)
    b.arrow(1, 345, 326, 323, 351)
    b.arrow(2, 117, 462, 143, 399)
    b.arrow(3, 461, 462, 435, 431)
    b.steps(497, t["steps"], gap=22)
    b.note(*t["note"])


def film(b, texts):
    t = chapter(b, texts, 6, "film")
    b.pair(132, "scan", "shelter", t["left"], t["right"], 170)
    b.text(L, 356, t["heading"], 21, "Serif")
    b.steps(388, t["steps"], gap=23)
    b.note(*t["note"], warning=True)

    t = chapter(b, texts, 6, "negative", part=1)
    b.picture("gui-negative", L, 132, FULL, crop=(240, 45, 782, 392))
    b.caption(L, 472, t["caption"])
    b.picture("gui-negative", L, 517, 193, crop=(15, 393, 204, 492))
    b.arrow(1, 70, 495, 89, 565)
    b.arrow(2, 157, 650, 199, 578)
    b.arrow(3, 64, 650, 68, 616)
    b.steps(506, t["steps"], x=255, w=R - 255, gap=18)
    b.note(*t["note"], warning=True)


def tools(b, texts):
    t = chapter(b, texts, 7, "crop")
    b.picture("rahmen", L, 135)
    b.picture("ausschnitt", L, 174, FULL)
    b.arrow(1, 415, 201, 445, 162)
    b.arrow(2, 125, 206, 158, 226)
    b.picture("anwenden", 349, 506, 202)
    b.arrow(3, 443, 474, 480, 504)
    b.caption(L, 519, t["caption"])
    b.steps(554, t["steps"], gap=17)
    b.note(*t["note"])

    t = chapter(b, texts, 8, "dodge")
    b.picture("pinsel", L, 132)
    b.picture("hand", L, 186, 297)
    b.arrow(1, 136, 208, 187, 239)
    b.arrow(2, 86, 321, 177, 301)
    b.arrow(3, 245, 399, 204, 379)
    b.steps(203, t["controls"], x=361, w=190, gap=24, stop=465)
    b.text(L, 479, t["heading"], 19, "Serif")
    b.steps(511, t["steps"], gap=20)
    b.note(*t["note"])

    t = chapter(b, texts, 9, "spotting")
    b.picture("retusche", L, 145, 300)
    b.para(L, 203, t["instructions"], 301)
    b.picture("ring", 376, 132, 175)
    b.caption(376, 257, t["ring"], 175)
    b.pair(289, "shelter-detail", "spot-detail", t["left"], t["right"], 144)
    b.caption(L, 467, t["caption"])
    b.steps(499, t["steps"], gap=22)
    b.note(*t["note"], warning=True)


def printing(b, texts):
    t = chapter(b, texts, 10, "printing")
    b.picture("gui-darkroom", L, 133, 221, crop=(814, 54, 1014, 415))
    b.arrow(1, 284, 181, 223, 201)
    b.arrow(2, 284, 249, 203, 232)
    b.arrow(3, 284, 421, 255, 421)
    b.steps(149, t["steps"], x=306, w=R - 306, gap=29, stop=566)
    b.caption(L, 549, t["caption"], 221)
    b.text(L, 622, t["question"], 19, "Serif")
    b.para(L, 647, t["answer"])
    b.note(*t["note"], warning=True)

    t = chapter(b, texts, 11, "export")
    b.picture("gui-darkroom", L, 132, 247, crop=(817, 59, 1012, 101))
    b.picture("gui-darkroom", 305, 132, 246, crop=(817, 574, 1012, 617))
    b.caption(L, 202, t["left"], HALF)
    b.caption(305, 202, t["right"], HALF)
    b.text(L, 245, t["heading"], 21, "Serif")
    for i, (kind, use, reason) in enumerate(t["formats"]):
        y = 281 + 80 * i
        b.line(L, y - 17, R, y - 17)
        b.text(L, y + 3, kind, 13, "Bold", RUST)
        b.step(None, y, use, reason, 182, R - 182)
    b.line(L, 505, R, 505)
    b.steps(535, t["steps"], gap=19)
    b.note(*t["note"])


def batch(b, texts):
    t = chapter(b, texts, 12, "batch")
    b.picture("serie", L, 141, 278)
    b.text(341, 155, t["confirm"], 17, "Serif")
    b.para(341, 177, t["example"], R - 341)
    b.steps(280, t["steps"], gap=22, stop=487)
    b.picture("export", L, 514, 273)
    b.text(338, 533, t["individual"], 17, "Serif")
    b.para(338, 555, t["instructions"], R - 338, 10.7, 14.7)
    b.caption(L, 679, t["caption"])
    b.note(*t["note"], warning=True)


def shortcuts(b, texts):
    t = chapter(b, texts, 13, "shortcuts")
    groups = [
        (t["darkroom"], t["darkroom_keys"]),
        (t["tools"], t["tools_keys"]),
        (t["contact"], t["contact_keys"]),
    ]
    y = 150
    for title, rows in groups:
        b.text(L, y, title, 18, "Serif")
        y += 28
        for key, detail in rows:
            b.line(L, y - 15, R, y - 15)
            b.text(L, y, key, 10.2, "Bold", RUST)
            b.text(203, y, detail, 10.3)
            y += 21.5
        y += 22
    b.note(*t["note"])


def help_pages(b, texts):
    t = chapter(b, texts, 14, "help")
    b.picture("gui-darkroom", L, 138, 354, crop=(3, 0, 246, 42))
    b.text(416, 161, t["question"], 16, "Serif")
    b.caption(416, 181, t["caption"], 132)
    items = t["items"]
    y = 245
    for title, detail in items:
        b.line(L, y - 17, R, y - 17)
        y = b.step(None, y, title, detail) + 34
    assert y - 34 < 690
    b.note(*t["note"], warning=True)

    t = chapter(b, texts, 14, "settings", part=1)
    b.text(L, 154, t["photo"], 20, "Serif")
    b.steps(189, t["steps"], gap=25, stop=305)
    b.rect(L, 320, FULL, 55, "#F4F2EC")
    b.text(L + 14, 342, t["original"], 10, "Bold", GREY)
    b.text(L + 14, 361, t["backup"], 10, "Bold", RUST)
    b.text(161, 342, "01 Heath.recipe.json")
    b.text(161, 361, "01 Heath.recipe.json.bak", 11, "Bold")
    b.step(3, 404, *t["reopen"])
    b.text(L, 481, t["app"], 20, "Serif")
    b.para(L, 507, t["instructions"])
    for y, os, path in [(568, "Windows", r"%APPDATA%\mimizan\gui.json"),
                        (588, t["platforms"], "~/.config/mimizan/gui.json")]:
        b.text(L, y, os, 10, "Bold")
        b.text(177, y, path, 10.7)
    b.caption(L, 607, t["caption"])
    b.text(L, 645, t["report"], 12, "Bold", TEAL)
    b.link(L, 629, 212, 21, "https://github.com/Draganito/mimizan/issues")
    b.para(L, 664, t["details"], size=10.6)
    b.note(*t["note"], warning=True)


def checklist(b, texts):
    t = texts["checklist"]
    b.page(t["label"], t["title"], t["intro"])
    page_label = texts["book"]["page"]
    b.picture("shelter", L, 135, FULL, 242)
    pages = (10, 7, 11, 13, 14, 15, 4)
    for j, (label, p) in enumerate(zip(t["items"], pages, strict=True)):
        y = 416 + 33 * j
        b.rect(L, y - 10, 11, 11, GREY)
        b.rect(L + 1, y - 9, 9, 9, WHITE)
        b.text(L + 26, y, label, 11)
        b.text(R, y, f"{page_label} {p}", 10, "Bold", TEAL, "right")
        b.link(L, y - 17, FULL, 28, p)
    b.line(L, 648, R, 648)
    b.text(L, 681, "Mimizan Lab", 20, "Serif")
    b.text(L, 704, t["credit"], 10, "Bold")
    b.caption(L, 726, t["sources"])
    b.text(L, 774, "github.com/Draganito/mimizan", 10, "Bold", TEAL)
    b.link(L, 758, 195, 23, "https://github.com/Draganito/mimizan")


def build(edition):
    language, filename = EDITIONS[edition]
    with (HERE / f"{edition}.toml").open("rb") as source:
        texts = tomllib.load(source)
    b = Book(HERE.parent / filename, language, texts["book"])
    cover(b, texts)
    start(b, texts)
    contact(b, texts)
    enlarger(b, texts)
    film(b, texts)
    tools(b, texts)
    printing(b, texts)
    batch(b, texts)
    shortcuts(b, texts)
    help_pages(b, texts)
    checklist(b, texts)
    b.save()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("edition", nargs="?", choices=EDITIONS, default="de")
    build(parser.parse_args().edition)
