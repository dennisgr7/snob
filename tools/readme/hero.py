import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
SHOTS = ROOT / "apps/desktop/tests/approved/windows"
ICON = ROOT / "apps/desktop/assets/app/linux/share/icons/hicolor/512x512/apps/dev.dennisgr7.snob.png"
OUT = ROOT / ".github/readme/hero.webp"

WIDTH, HEIGHT = 2000, 1300
BACKGROUND = (236, 236, 236, 255)


def rounded(image, radius):
    mask = Image.new("L", image.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, *image.size), radius, fill=255)
    out = image.convert("RGBA")
    out.putalpha(ImageChops.multiply(out.getchannel("A"), mask))
    return out


def shadow(size, radius, blur, alpha):
    pad = blur * 3
    layer = Image.new("RGBA", (size[0] + pad * 2, size[1] + pad * 2), (0, 0, 0, 0))
    ImageDraw.Draw(layer).rounded_rectangle(
        (pad, pad, pad + size[0], pad + size[1]), radius, fill=(0, 0, 0, alpha)
    )
    return layer.filter(ImageFilter.GaussianBlur(blur)), pad


def place(canvas, image, at, radius, blur=36, alpha=90, outline=(60, 60, 66, 255)):
    image = rounded(image, radius)
    ImageDraw.Draw(image).rounded_rectangle(
        (0, 0, image.size[0] - 1, image.size[1] - 1), radius, outline=outline, width=2
    )
    cast, pad = shadow(image.size, radius, blur, alpha)
    canvas.alpha_composite(cast, (at[0] - pad, at[1] - pad + blur // 2))
    canvas.alpha_composite(image, at)


def window(name, scale):
    image = Image.open(SHOTS / name).convert("RGBA")
    size = (round(image.size[0] * scale), round(image.size[1] * scale))
    return image.resize(size, Image.LANCZOS)


def main():
    canvas = Image.new("RGBA", (WIDTH, HEIGHT), BACKGROUND)

    place(canvas, window("profile-reels.dark.png", 1.25), (70, 80), radius=18)
    place(canvas, window("automation-flow.dark.png", 0.86), (985, 545), radius=16, alpha=120)

    icon = Image.open(ICON).convert("RGBA").resize((300, 300), Image.LANCZOS)
    cast, pad = shadow(icon.size, 66, 28, 70)
    at = (1590, 170)
    canvas.alpha_composite(cast, (at[0] - pad, at[1] - pad + 14))
    canvas.alpha_composite(icon, at)

    out = Path(sys.argv[1]) if len(sys.argv) > 1 else OUT
    out.parent.mkdir(parents=True, exist_ok=True)
    canvas.convert("RGB").save(out, "WEBP", quality=88, method=6)
    print(out)


if __name__ == "__main__":
    main()
