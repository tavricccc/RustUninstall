"""Draws the app icon: three app tiles and a remove mark.

    python packaging/icon.py      (needs Pillow)
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).parent.parent
ASSETS = ROOT / "crates" / "rustuninstall-app" / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
WINDOW_SIZE = 64
OVERSAMPLE = 8

# Tiles on a 16 x 16 grid as (left, top, right, bottom, color), so small sizes stay crisp.
TILES = [
    (1, 1, 8, 8, "#3B6FD4"),
    (9, 1, 15, 8, "#7FA6EC"),
    (1, 9, 8, 15, "#6FB886"),
    (9, 11, 15, 13, "#D9A93F"),
]


def draw(size: int) -> Image.Image:
    scale = size * OVERSAMPLE / 16
    image = Image.new("RGBA", (size * OVERSAMPLE,) * 2)
    canvas = ImageDraw.Draw(image)
    for left, top, right, bottom, color in TILES:
        box = [left * scale, top * scale, right * scale - 1, bottom * scale - 1]
        canvas.rounded_rectangle(box, radius=0.9 * scale, fill=color)
    return image.resize((size, size), Image.Resampling.LANCZOS)


ASSETS.mkdir(exist_ok=True)
images = [draw(size) for size in SIZES]
images[-1].save(
    ASSETS / "icon.ico", sizes=[(s, s) for s in SIZES], append_images=images[:-1]
)
(ASSETS / f"icon-{WINDOW_SIZE}.rgba").write_bytes(draw(WINDOW_SIZE).tobytes())
(ROOT / "docs").mkdir(exist_ok=True)
images[-1].save(ROOT / "docs" / "icon.png")
