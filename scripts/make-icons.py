"""Draws the app icon and writes every file that uses it.

The icon is a white speaker with two sound waves on a blue rounded tile. Its
shapes are defined once below, on a 256-unit grid, and drawn both as SVG (for
the webview) and with Pillow (for the PNG and ICO files). Run it again after
changing the design, and commit the files it writes:

    python scripts/make-icons.py      (needs Pillow: pip install pillow)

The files are written directly rather than through `npx tauri icon`, so the
small sizes are drawn from the shapes instead of scaled down from one big
PNG, and no Node step is needed. They are the Windows subset of what
`tauri icon` produces; Interlude doesn't build for macOS, Linux or mobile.

Writes:
    web/public/favicon.svg            in-app logo (sidebar header)
    app/icons/icon.ico                the .exe, window, tray, installer and shortcuts
    app/icons/32x32.png, 64x64.png, 128x128.png, 128x128@2x.png, icon.png
"""

import math
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent

BLUE = "#0066B3"
WHITE = "#FFFFFF"

# (x0, y0, x1, y1, corner radius, color) on the 256 grid.
TILE = (0, 0, 256, 256, 56, BLUE)
# The speaker: a square body and a cone flaring out to the right.
BODY = (54, 100, 94, 156, 8, WHITE)
CONE = [(86, 100), (134, 62), (134, 194), (86, 156)]
# Sound waves: arcs around one center, with round caps.
WAVE_CENTER = (134, 128)
WAVE_RADII = (40, 76)
WAVE_SWEEP = 44  # degrees either side of horizontal
WAVE_WIDTH = 20


def wave_ends(r: float) -> list[tuple[float, float]]:
    cx, cy = WAVE_CENTER
    a = math.radians(WAVE_SWEEP)
    return [(cx + r * math.cos(a), cy - r * math.sin(a)), (cx + r * math.cos(a), cy + r * math.sin(a))]


def svg() -> str:
    def rect(x0, y0, x1, y1, r, color):
        return f'<rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" rx="{r}" fill="{color}"/>'

    cone = " ".join(f"{x},{y}" for x, y in CONE)
    waves = ""
    for r in WAVE_RADII:
        (x0, y0), (x1, y1) = wave_ends(r)
        waves += (
            f'<path d="M{x0:.2f},{y0:.2f} A{r},{r} 0 0 1 {x1:.2f},{y1:.2f}" fill="none" '
            f'stroke="{WHITE}" stroke-width="{WAVE_WIDTH}" stroke-linecap="round"/>'
        )
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">'
        + rect(*TILE)
        + rect(*BODY)
        + f'<polygon points="{cone}" fill="{WHITE}" stroke="{WHITE}" stroke-width="8" stroke-linejoin="round"/>'
        + waves
        + "</svg>\n"
    )


def png(size: int) -> Image.Image:
    """Draws the icon at 4x the size and scales it down, for smooth edges."""
    scale = size * 4 / 256
    img = Image.new("RGBA", (size * 4, size * 4), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    def rect(x0, y0, x1, y1, r, color):
        draw.rounded_rectangle(
            [x0 * scale, y0 * scale, x1 * scale - 1, y1 * scale - 1], radius=r * scale, fill=color
        )

    def dot(x, y, d, color):
        r = d * scale / 2
        draw.ellipse([x * scale - r, y * scale - r, x * scale + r, y * scale + r], fill=color)

    rect(*TILE)
    rect(*BODY)
    cone = [(x * scale, y * scale) for x, y in CONE]
    draw.polygon(cone, fill=WHITE)
    # Round the cone's corners like the SVG's stroke-linejoin.
    draw.line(cone + [cone[0]], fill=WHITE, width=round(8 * scale))
    for x, y in CONE:
        dot(x, y, 8, WHITE)

    cx, cy = WAVE_CENTER
    for r in WAVE_RADII:
        outer = r + WAVE_WIDTH / 2
        draw.arc(
            [(cx - outer) * scale, (cy - outer) * scale, (cx + outer) * scale, (cy + outer) * scale],
            start=-WAVE_SWEEP,
            end=WAVE_SWEEP,
            fill=WHITE,
            width=round(WAVE_WIDTH * scale),
        )
        for x, y in wave_ends(r):
            dot(x, y, WAVE_WIDTH, WHITE)

    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    public = ROOT / "web" / "public"
    public.mkdir(parents=True, exist_ok=True)
    (public / "favicon.svg").write_text(svg(), encoding="utf-8", newline="\n")

    icons = ROOT / "app" / "icons"
    icons.mkdir(parents=True, exist_ok=True)
    # Each ICO size drawn on its own, so 16 px and 24 px (the tray) stay crisp.
    ico_sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    frames = [png(s) for s in ico_sizes]
    frames[-1].save(icons / "icon.ico", sizes=[(s, s) for s in ico_sizes], append_images=frames[:-1])
    for name, size in [("32x32", 32), ("64x64", 64), ("128x128", 128), ("128x128@2x", 256), ("icon", 512)]:
        png(size).save(icons / f"{name}.png")
    print("Icons written.")


if __name__ == "__main__":
    main()
