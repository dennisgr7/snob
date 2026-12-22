"""Draws Snob's icon from the Plex glyph and the approved squircle.

    python generate.py [the website's public/]

Needs Pillow and fontTools. The "s" and the period are the outlines of
IBM Plex Mono Bold Italic (../fonts, SIL Open Font License 1.1), not a
redrawing. The squircle is the silhouette of the approved 1024 pixel
base, simplified to within a pixel and a half, so a later run does not
need that file. Every raster is this drawing, supersampled and shrunk.

Writes the master SVGs, the Windows .ico, the macOS .icns and Icon
Composer document, the Linux hicolor tree, the tray pictures and the
MCP server's 32 pixel icon; given the website's public/
(dennisgr7/snob-web, whose `pnpm brand` passes it), its favicons.
"""

import io
import struct
import sys
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
# apps/desktop/assets/app -> the repository root.
ROOT = HERE.parents[3]
FONT_PATH = HERE.parent / "fonts" / "IBMPlexMono-BoldItalic.ttf"

# The brand magenta, #be185d, and the mark, white. Measured on the
# approved 1024 pixel base: the tile is that magenta and the mark is white.
TILE = (190, 24, 93, 255)
MARK = (255, 255, 255, 255)
INK = (0, 0, 0, 255)

# How the outlines sit on the 1024 canvas. The "s" ink runs from
# (134, 273) to (592, 770) and the period from (653, 589) to (848, 770),
# which is this scale (pixels per font unit) and these origins. The gap
# is tighter than the wordmark's -0.04em: that is the approved icon.
UNIT = 497 / 540
BASELINE = 273 + 528 * UNIT
ORIGIN_S = 134 - 41 * UNIT
ORIGIN_PERIOD = 653 - 163 * UNIT

# The approved silhouette, walked at half-coverage and simplified to
# 1.5 pixels (Ramer-Douglas-Peucker). A superellipse of one exponent
# does not pass through it.
SQUIRCLE = [
    (328, 0), (695, 0), (770, 3), (827, 9),
    (883, 22), (920, 38), (951, 60), (979, 93),
    (995, 124), (1006, 157), (1014, 196), (1020, 251),
    (1023, 328), (1023, 695), (1021, 756), (1012, 839),
    (1006, 866), (995, 899), (985, 920), (969, 944),
    (951, 963), (930, 979), (899, 995), (866, 1006),
    (827, 1014), (770, 1020), (695, 1023), (328, 1023),
    (269, 1021), (184, 1012), (157, 1006), (124, 995),
    (103, 985), (79, 969), (60, 951), (44, 930),
    (31, 906), (22, 883), (11, 839), (3, 772),
    (0, 695), (0, 328), (2, 267), (9, 196),
    (22, 140), (38, 103), (60, 72), (83, 51),
    (117, 31), (157, 17), (196, 9), (269, 2),
    (327, 1),
]

# The mark's ink on the 1024 canvas, the box the placement above produces.
MARK_BOX = (134, 273, 848, 770)

# Material You's foreground lives in the center 66 of a 108 canvas. The
# approved foreground mock puts the mark in a box 572 by 396, which is
# this scale of the mark about the mark's own center.
ADAPTIVE = 572 / (MARK_BOX[2] - MARK_BOX[0])

# A menu-bar template is the mark alone, centered, this fraction of the
# square wide. macOS tints every opaque pixel.
TEMPLATE_WIDTH = 0.78

CANVAS = 1024
# Drawn this many times larger and shrunk, so a small size keeps an edge.
SUPERSAMPLE = 4

APP_ID = "dev.dennisgr7.snob"
HICOLOR = [16, 24, 32, 48, 64, 128, 256, 512]
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
# OSTypes Apple documents for PNG-encoded icns, including the @2x names
# that share a pixel size with the next size up.
ICNS = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"ic11", 32),
    (b"icp6", 64),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
]


def glyph_path(name: str) -> str:
    """The glyph's outline in font units, y up, as an SVG path."""
    font = TTFont(FONT_PATH)
    glyphs = font.getGlyphSet()
    pen = SVGPathPen(glyphs)
    glyphs[name].draw(pen)
    return pen.getCommands()


def svg(body: str) -> str:
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" '
        'width="1024" height="1024">\n'
        f"{body}</svg>\n"
    )


def placed(path: str, origin: float, fill: str) -> str:
    return (
        f'  <g fill="{fill}" transform="translate({origin:.4f} {BASELINE:.4f}) '
        f'scale({UNIT:.8f} {-UNIT:.8f})">\n'
        f'    <path d="{path}"/>\n'
        "  </g>\n"
    )


def master_svg(squircle: str, s_path: str, period: str) -> str:
    body = f'  <path fill="#be185d" d="{squircle}"/>\n'
    body += placed(s_path, ORIGIN_S, "#ffffff")
    body += placed(period, ORIGIN_PERIOD, "#ffffff")
    return svg(body)


def monogram_svg(s_path: str, period: str, fill: str) -> str:
    return svg(placed(s_path, ORIGIN_S, fill) + placed(period, ORIGIN_PERIOD, fill))


def squircle_path() -> str:
    parts = [f"M{SQUIRCLE[0][0]} {SQUIRCLE[0][1]}"]
    parts.extend(f"L{x} {y}" for x, y in SQUIRCLE[1:])
    return "".join(parts) + "Z"


def _extra(placement: str) -> float:
    if placement == "template":
        return TEMPLATE_WIDTH * CANVAS / (MARK_BOX[2] - MARK_BOX[0])
    if placement == "adaptive":
        return ADAPTIVE
    return 1.0


def _anchor(origin: float, baseline: float, placement: str, extra: float) -> tuple[float, float]:
    """Where the glyph's origin goes, in canvas pixels.

    The font scales about the point it is drawn at, so a placement that
    changes the mark's size moves that point: about the mark's center for
    the adaptive foreground, and from there onto the canvas center for a
    menu-bar template.
    """
    if extra == 1.0:
        return (origin, baseline)
    cx = (MARK_BOX[0] + MARK_BOX[2]) / 2
    cy = (MARK_BOX[1] + MARK_BOX[3]) / 2
    if placement == "template":
        return (
            CANVAS / 2 + (origin - cx) * extra,
            CANVAS / 2 + (baseline - cy) * extra,
        )
    return (cx + (origin - cx) * extra, cy + (baseline - cy) * extra)


def render(size: int, *, tile: bool, color, placement: str = "icon") -> Image.Image:
    """One size of the icon. `placement` is icon, template or adaptive."""
    big = size * SUPERSAMPLE
    factor = big / CANVAS
    extra = _extra(placement)
    font = ImageFont.truetype(str(FONT_PATH), 1000 * UNIT * factor * extra)
    ink = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    draw = ImageDraw.Draw(ink)
    for origin, letter in ((ORIGIN_S, "s"), (ORIGIN_PERIOD, ".")):
        x, y = _anchor(origin, BASELINE, placement, extra)
        draw.text((x * factor, y * factor), letter, font=font, fill=color, anchor="ls")

    if not tile:
        return ink.resize((size, size), Image.Resampling.LANCZOS)
    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).polygon([(x * factor, y * factor) for x, y in SQUIRCLE], fill=255)
    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    plate = Image.new("RGBA", (big, big), TILE)
    plate.putalpha(mask)
    image.alpha_composite(plate)
    image.alpha_composite(ink)
    return image.resize((size, size), Image.Resampling.LANCZOS)


def png_bytes(image: Image.Image) -> bytes:
    buf = io.BytesIO()
    image.save(buf, "PNG", optimize=True)
    return buf.getvalue()


def write_png(path: Path, image: Image.Image) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(png_bytes(image))


def ico(images: list[Image.Image]) -> bytes:
    """An .ico of PNG frames (Vista and later). 256 is stored as 0."""
    out = struct.pack("<HHH", 0, 1, len(images))
    frames: list[bytes] = []
    offset = 6 + 16 * len(images)
    for image in images:
        data = png_bytes(image)
        width = image.width % 256
        out += struct.pack("<BBBBHHII", width, width, 0, 0, 1, 32, len(data), offset)
        frames.append(data)
        offset += len(data)
    return out + b"".join(frames)


def icns(frames: dict[int, Image.Image]) -> bytes:
    body = b""
    for kind, size in ICNS:
        data = png_bytes(frames[size])
        body += kind + struct.pack(">I", 8 + len(data)) + data
    return b"icns" + struct.pack(">I", 8 + len(body)) + body


def icon_document(monogram: str) -> None:
    """An Icon Composer document. macOS 26 applies the glass; this file
    does not bake it. `actool` (Xcode, not this tree) compiles it."""
    document = HERE / "macos" / "snob.icon"
    assets = document / "Assets"
    assets.mkdir(parents=True, exist_ok=True)
    (assets / "monogram.svg").write_text(monogram)
    # #be185d and a deeper rose for a dark dock. Clear and Tinted are the
    # system's; a tinted fill here would be ignored for the background.
    (document / "icon.json").write_text(
        """{
  "fill-specializations": [
    { "value": { "solid": "extended-srgb:0.74510,0.09412,0.36471,1.00000" } },
    { "appearance": "dark", "value": { "solid": "extended-srgb:0.43137,0.07059,0.20392,1.00000" } }
  ],
  "groups": [
    {
      "name": "Mark",
      "layers": [
        {
          "name": "Monogram",
          "image-name": "monogram.svg",
          "glass": true,
          "fill-specializations": [
            { "value": { "solid": "extended-srgb:1.00000,1.00000,1.00000,1.00000" } },
            { "appearance": "dark", "value": { "solid": "extended-srgb:1.00000,1.00000,1.00000,1.00000" } },
            { "appearance": "tinted", "value": "automatic" }
          ]
        }
      ],
      "shadow": { "kind": "neutral", "opacity": 0.3 },
      "specular": true,
      "translucency": { "enabled": true, "value": 0.15 }
    }
  ],
  "supported-platforms": { "squares": ["iOS", "macOS"] },
  "features": ["refractivity", "specular-location"]
}
"""
    )


def desktop_entry() -> str:
    return (
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Version=1.5\n"
        "Name=snob\n"
        "Comment=A native Instagram client\n"
        "Exec=snob-desktop\n"
        f"Icon={APP_ID}\n"
        "Terminal=false\n"
        "Categories=Network;\n"
        f"StartupWMClass={APP_ID}\n"
    )


def hicolor(frames: dict[int, Image.Image], color_svg: str, symbolic: str) -> None:
    root = HERE / "linux" / "share"
    apps = root / "applications"
    apps.mkdir(parents=True, exist_ok=True)
    (apps / f"{APP_ID}.desktop").write_text(desktop_entry())
    icons = root / "icons" / "hicolor"
    for size, image in frames.items():
        if size not in HICOLOR:
            continue
        write_png(icons / f"{size}x{size}" / "apps" / f"{APP_ID}.png", image)
    scalable = icons / "scalable" / "apps"
    scalable.mkdir(parents=True, exist_ok=True)
    (scalable / f"{APP_ID}.svg").write_text(color_svg)
    symbolic_dir = icons / "symbolic" / "apps"
    symbolic_dir.mkdir(parents=True, exist_ok=True)
    (symbolic_dir / f"{APP_ID}-symbolic.svg").write_text(symbolic)


def check(image: Image.Image) -> None:
    """The 1024 drawing's white ink lands on the approved box."""
    pixels = image.load()
    width, height = image.size
    box = [width, height, 0, 0]
    for y in range(height):
        for x in range(width):
            red, green, blue, alpha = pixels[x, y]
            if alpha > 200 and red > 230 and green > 230 and blue > 230:
                box[0] = min(box[0], x)
                box[1] = min(box[1], y)
                box[2] = max(box[2], x)
                box[3] = max(box[3], y)
    for got, want in zip(box, MARK_BOX, strict=True):
        if abs(got - want) > 2:
            raise SystemExit(f"the mark landed on {tuple(box)}, not {MARK_BOX}")


def main() -> None:
    s_path = glyph_path("s")
    period = glyph_path("period")
    curve = squircle_path()
    color = master_svg(curve, s_path, period)
    mono = monogram_svg(s_path, period, "#ffffff")
    (HERE / "snob.svg").write_text(color)
    (HERE / "monogram.svg").write_text(mono)

    master = render(CANVAS, tile=True, color=MARK)
    check(master)
    frames = {CANVAS: master}
    for size in sorted(set(ICO_SIZES + HICOLOR + [180, 32, 48, 512])):
        if size not in frames:
            frames[size] = render(size, tile=True, color=MARK)

    (HERE / "snob.ico").write_bytes(ico([frames[size] for size in ICO_SIZES]))
    (HERE / "snob.icns").write_bytes(icns(frames))
    icon_document(mono)

    if len(sys.argv) > 1:
        public = Path(sys.argv[1])
        write_png(public / "favicon-32.png", frames[32])
        write_png(public / "apple-touch-icon.png", frames[180])
        (public / "favicon.svg").write_text(color)
        (public / "favicon.ico").write_bytes(ico([frames[16], frames[32], frames[48]]))

    write_png(ROOT / "crates" / "snob-mcp" / "src" / "icon-32.png", frames[32])

    tray = HERE.parent / "tray"
    write_png(tray / "color-64.png", frames[64])
    write_png(tray / "color-32.png", frames[32])
    write_png(tray / "template-64.png", render(64, tile=False, color=INK, placement="template"))
    write_png(tray / "template-32.png", render(32, tile=False, color=INK, placement="template"))

    hicolor(frames, color, monogram_svg(s_path, period, "#000000"))

    android = HERE / "android"
    background = Image.new("RGBA", (CANVAS, CANVAS), TILE)
    write_png(android / "background.png", background)
    write_png(android / "foreground.png", render(CANVAS, tile=False, color=MARK, placement="adaptive"))
    write_png(android / "monochrome.png", render(CANVAS, tile=False, color=MARK, placement="adaptive"))

    print("wrote the icon")


if __name__ == "__main__":
    sys.exit(main() or 0)
