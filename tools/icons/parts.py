"""Draws the shape icons in assets/icons/parts, in the line style of the Tabler
cube that stands for a block. Needs Pillow:

    python3 tools/icons/parts.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parents[2] / "assets" / "icons" / "parts"
COLOR = (160, 178, 204)  # src/class_icons.rs PART
SIZE, SCALE = 72, 8  # drawn on a grid of 24, as Tabler's are
UNIT = SIZE * SCALE / 24
WIDTH = 1.9 * UNIT


def picture(name, draw):
    mask = Image.new("L", (SIZE * SCALE, SIZE * SCALE))
    draw(ImageDraw.Draw(mask))
    out = Image.new("RGBA", (SIZE, SIZE), COLOR + (0,))
    out.putalpha(mask.resize((SIZE, SIZE), Image.LANCZOS))
    out.save(OUT / f"{name}.png", optimize=True)


def lines(d, *paths):
    for path in paths:
        pts = [(x * UNIT, y * UNIT) for x, y in path]
        d.line(pts, fill=255, width=round(WIDTH), joint="curve")
        for x, y in pts:  # round ends
            r = WIDTH / 2
            d.ellipse((x - r, y - r, x + r, y + r), fill=255)


def arc(d, x0, y0, x1, y1, start=0, end=360):
    h = WIDTH / 2
    box = (x0 * UNIT - h, y0 * UNIT - h, x1 * UNIT + h, y1 * UNIT + h)
    d.arc(box, start, end, fill=255, width=round(WIDTH))


def wedge(d):
    # A ramp: low at the left, a tall face at the right
    lines(d, [(3, 16.5), (12, 21), (21, 16.5), (21, 7.5), (12, 3), (3, 16.5)],
          [(12, 21), (21, 7.5)])


def corner_wedge(d):
    # Three slopes that meet over one corner
    lines(d, [(3, 16), (12, 21), (21, 16), (12, 3), (3, 16)], [(12, 3), (12, 21)])


def truss(d):
    lines(d, [(7, 3), (7, 21)], [(17, 3), (17, 21)], [(7, 3), (17, 9), (7, 15), (17, 21)],
          [(7, 3), (17, 3)], [(7, 21), (17, 21)])


def sphere(d):
    arc(d, 3, 3, 21, 21)
    arc(d, 3, 8.5, 21, 15.5, 0, 180)


def cylinder(d):
    arc(d, 5, 3, 19, 8.6)
    lines(d, [(5, 5.8), (5, 18.2)], [(19, 5.8), (19, 18.2)])
    arc(d, 5, 15.4, 19, 21, 0, 180)


for name, draw in [("WedgePart", wedge), ("CornerWedgePart", corner_wedge), ("TrussPart", truss),
                   ("Sphere", sphere), ("Cylinder", cylinder)]:
    picture(name, draw)
