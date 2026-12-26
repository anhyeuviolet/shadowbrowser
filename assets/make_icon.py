"""Builds icon.png and icon.ico from the two masters.

    python assets/make_icon.py                     pack icon-large.png and icon-small.png
    python assets/make_icon.py cut <in> <out>      make a master: remove the white background

The large drawing has clock hands, which turn to mud at 16 pixels, so small sizes use a
simpler drawing.
"""
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

HERE = Path(__file__).parent
MASTER = 768


def cut(src, dst):
    img = Image.open(src).convert("RGB")
    r, g, b = img.split()
    # Everything drawn is saturated, so its weakest channel is far from white.
    pale = ImageChops.darker(ImageChops.darker(r, g), b).point(lambda v: 255 if v > 130 else 0)
    # Only the pale area connected to the corner is background; highlights inside stay.
    ImageDraw.floodfill(pale, (0, 0), 128)
    solid = pale.point(lambda v: 0 if v == 128 else 255).filter(ImageFilter.MinFilter(3))
    img.putalpha(solid)
    img = img.crop(solid.getbbox())
    side = round(max(img.size) * 1.03)
    square = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    square.paste(img, ((side - img.width) // 2, (side - img.height) // 2))
    resize(square, MASTER).save(dst, optimize=True)


def resize(img, n):
    # Premultiplied, so that the colour of removed pixels does not bleed into the edge.
    return img.convert("RGBa").resize((n, n), Image.LANCZOS).convert("RGBA")


def pack():
    large = Image.open(HERE / "icon-large.png").convert("RGBA")
    small = Image.open(HERE / "icon-small.png").convert("RGBA")
    resize(large, 256).save(HERE / "icon.png", optimize=True)
    frames = [resize(small if n <= 32 else large, n) for n in (16, 20, 24, 32, 40, 48, 64, 128, 256)]
    frames[-1].save(
        HERE / "icon.ico", sizes=[f.size for f in frames], append_images=frames[:-1]
    )


if sys.argv[1:2] == ["cut"]:
    cut(sys.argv[2], sys.argv[3])
else:
    pack()
