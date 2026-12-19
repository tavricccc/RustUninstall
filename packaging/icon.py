"""Draws the app icon: a monochrome bin on a transparent background.

    python packaging/icon.py      (needs Pillow)
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).parent.parent
ASSETS = ROOT / "crates" / "rustuninstall-app" / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
WINDOW_SIZE = 64
OVERSAMPLE = 8

def draw(size: int) -> Image.Image:
    scale = size * OVERSAMPLE / 16
    image = Image.new("RGBA", (size * OVERSAMPLE,) * 2)
    canvas = ImageDraw.Draw(image)

    def rounded(left, top, right, bottom, radius, color):
        box = [left * scale, top * scale, right * scale - 1, bottom * scale - 1]
        canvas.rounded_rectangle(box, radius=radius * scale, fill=color)

    ink = "#67788E"
    rounded(6, 1, 10, 4, 0.9, ink)
    rounded(1, 3, 15, 5, 1, ink)
    rounded(3, 6, 13, 15, 1.5, ink)
    for x in (6, 9):
        rounded(x, 8, x + 1, 13, 0.5, (0, 0, 0, 0))
    return image.resize((size, size), Image.Resampling.LANCZOS)


ASSETS.mkdir(exist_ok=True)
images = [draw(size) for size in SIZES]
images[-1].save(
    ASSETS / "icon.ico", sizes=[(s, s) for s in SIZES], append_images=images[:-1]
)
(ASSETS / f"icon-{WINDOW_SIZE}.rgba").write_bytes(draw(WINDOW_SIZE).tobytes())
(ROOT / "docs").mkdir(exist_ok=True)
images[-1].save(ROOT / "docs" / "icon.png")
