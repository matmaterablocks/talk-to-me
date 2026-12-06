"""Draws talktome.ico (only needed if you want to change the icon; install.ps1 ships the finished file)."""
from pathlib import Path

from PIL import Image, ImageDraw

S = 1024
MIC_COLOR = "#ff6a3d"  # keep in step with PILL_COLOR in talktome.py


def lighten(hexcol: str, k: float = 0.45) -> str:
    r, g, b = (int(hexcol[i:i + 2], 16) for i in (1, 3, 5))
    return "#%02x%02x%02x" % tuple(int(c + (255 - c) * k) for c in (r, g, b))


def draw(small: bool) -> Image.Image:
    """Mic on a dark rounded tile. Small sizes get a bigger mic and thicker stand."""
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    m = 0 if small else 40
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = y / S
        gd.line((0, y, S, y), fill=(int(58 - 30 * t), int(60 - 31 * t), int(70 - 36 * t), 255))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle((m, m, S - 1 - m, S - 1 - m), radius=220, fill=255)
    img.paste(grad, (0, 0), mask)

    w = 84 if small else 56          # stand thickness
    cx, half = S // 2, 160 if small else 138
    top, bottom = (110, 600) if small else (180, 590)
    r = half + (115 if small else 100)  # stand radius
    cy = bottom - half
    d.arc((cx - r, cy - r, cx + r, cy + r), 0, 180, fill="white", width=w)
    for x in (cx - r + w // 2, cx + r - w // 2):  # round the ends of the arc
        d.ellipse((x - w // 2, cy - w // 2, x + w // 2, cy + w // 2), fill="white")
    base = cy + r + (100 if small else 90)
    d.line((cx, cy + r - w // 2, cx, base), fill="white", width=w)
    d.rounded_rectangle((cx - 170, base - w // 2, cx + 170, base + w // 2), radius=w // 2, fill="white")
    d.rounded_rectangle((cx - half, top, cx + half, bottom), radius=half, fill=MIC_COLOR)
    if not small:
        d.rounded_rectangle((cx - 84, top + 70, cx - 44, top + 230), radius=20, fill=lighten(MIC_COLOR))  # highlight
    return img


if __name__ == "__main__":
    here = Path(__file__).resolve().parent
    sizes = [256, 128, 64, 48, 40, 32, 24, 20, 16]
    frames = [draw(n <= 32).resize((n, n), Image.LANCZOS) for n in sizes]
    frames[0].save(here / "talktome.ico", sizes=[(n, n) for n in sizes], append_images=frames[1:])
    sheet = Image.new("RGB", (900, 300), "#f2f2f2")
    sheet.paste("#202020", (450, 0, 900, 300))
    for x0 in (0, 450):
        x = x0 + 12
        for f in (frames[0], frames[3], frames[5], frames[8]):
            sheet.paste(f, (x, (300 - f.height) // 2), f)
            x += f.width + 16
    sheet.save(here / "app-icon-preview.png")
