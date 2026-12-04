"""Draws the app's icon and the tray's pictures: the website's "s." mark.

    python generate.py            # writes snob.ico here and ../tray/color-64.png

Needs Pillow. The "s" is IBM Plex Mono Bold Italic from ../fonts, the
period a round dot, both in the website's dark-theme colors. Every size is
drawn on its own at 16 times the size and shrunk, so a 16 pixel icon is
laid out for 16 pixels, not scaled down from a large one.
"""
import io
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
FONT = HERE.parent / "fonts" / "IBMPlexMono-BoldItalic.ttf"
TILE, LETTER, DOT, RING = "#0b0d10", "#f4f5f7", "#f472b6", "#3b414b"
APP_SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SS = 16


def mark(size: int) -> Image.Image:
    big = size * SS
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    # Small sizes: a tighter corner and a bigger mark, since there are few pixels.
    radius = big * (0.2 if size >= 32 else 0.22)
    # The ring keeps the tile's edge on a dark taskbar; below 32 pixels it
    # would eat the mark, and the white letter carries the icon alone.
    edge = big * 0.035 if size >= 32 else 0
    d.rounded_rectangle((0, 0, big - 1, big - 1), radius, fill=RING if edge else TILE)
    if edge:
        d.rounded_rectangle((edge, edge, big - 1 - edge, big - 1 - edge), radius - edge, fill=TILE)

    scale = 0.98 if size <= 24 else 0.82 if size <= 32 else 0.7 if size <= 48 else 0.62
    font = ImageFont.truetype(str(FONT), round(big * scale))
    l, t, r, b = font.getbbox("s", anchor="ls")
    gw, gh = r - l, b - t
    dot = big * (0.2 if size <= 24 else 0.17 if size <= 32 else 0.15)
    gap = big * 0.035
    total = gw + gap + dot
    x0 = (big - total) / 2
    base = (big + gh) / 2
    d.text((x0 - l, base), "s", font=font, fill=LETTER, anchor="ls")
    dx = x0 + gw + gap
    d.ellipse((dx, base - dot, dx + dot, base), fill=DOT)
    return img.resize((size, size), Image.LANCZOS)


def ico(images: list[Image.Image]) -> bytes:
    """An .ico of PNG frames (Vista and later), 256 pixels written as 0."""
    out = struct.pack("<HHH", 0, 1, len(images))
    frames, offset = [], 6 + 16 * len(images)
    for im in images:
        buf = io.BytesIO()
        im.save(buf, "PNG", optimize=True)
        data = buf.getvalue()
        w = im.width % 256
        out += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(data), offset)
        frames.append(data)
        offset += len(data)
    return out + b"".join(frames)


def main() -> None:
    (HERE / "snob.ico").write_bytes(ico([mark(s) for s in APP_SIZES]))
    tray = HERE.parent / "tray"
    mark(64).save(tray / "color-64.png", optimize=True)


if __name__ == "__main__":
    sys.exit(main())
