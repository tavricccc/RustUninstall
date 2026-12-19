"""Draws the RustUninstall app icon: a calm minimalist blue tile with a crisp eject/remove mark.

    python packaging/icon.py      (needs Pillow)
"""

from pathlib import Path

from PIL import Image, ImageDraw

ASSETS = Path(__file__).parent.parent / "crates" / "rustuninstall-app" / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
WINDOW_SIZE = 64
OVERSAMPLE = 8


def draw(size: int) -> Image.Image:
    s = size * OVERSAMPLE
    u = s / 16.0
    image = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(image)

    # Calm blue rounded square matching the Winc-inspired palette.
    d.rounded_rectangle([1 * u, 1 * u, 15 * u, 15 * u], radius=3.2 * u, fill="#3768C8")

    # Subtle inner top highlight band.
    d.rounded_rectangle([2.4 * u, 2.4 * u, 13.6 * u, 6.0 * u], radius=1.2 * u, fill="#5584DF")

    # Crisp white minimalist package-clean / remove bar & diagonal mark.
    w = max(1, int(round(1.35 * u)))
    # Top clean tray line
    d.rounded_rectangle([4.2 * u, 11.4 * u, 11.8 * u, 12.8 * u], radius=0.6 * u, fill="#FCFCFD")
    # Minimalist X inside the main body
    d.line([(5.6 * u, 5.2 * u), (10.4 * u, 9.6 * u)], fill="#FCFCFD", width=w)
    d.line([(10.4 * u, 5.2 * u), (5.6 * u, 9.6 * u)], fill="#FCFCFD", width=w)

    return image.resize((size, size), Image.Resampling.LANCZOS)


ASSETS.mkdir(parents=True, exist_ok=True)
images = [draw(size) for size in SIZES]
images[-1].save(
    ASSETS / "icon.ico", sizes=[(s, s) for s in SIZES], append_images=images[:-1]
)
(ASSETS / f"icon-{WINDOW_SIZE}.rgba").write_bytes(draw(WINDOW_SIZE).tobytes())
