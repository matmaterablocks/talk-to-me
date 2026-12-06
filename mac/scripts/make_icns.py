"""Draws mac/packaging/AppIcon.icns from the same artwork as the Windows icon (make_icon.py), sized to Apple's
icon grid (the tile is 824 of 1024 pixels, centred). Run after changing make_icon.py:  python mac/scripts/make_icns.py"""
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from make_icon import draw  # noqa: E402

art = draw(False)  # 1024 px with a 40 px margin
bbox = art.getbbox()
tile = art.crop(bbox).resize((824, 824), Image.LANCZOS)
icon = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
icon.paste(tile, (100, 100), tile)
out = ROOT / "mac" / "packaging" / "AppIcon.icns"
icon.save(out, sizes=[(16, 16), (32, 32), (64, 64), (128, 128), (256, 256), (512, 512), (1024, 1024)])
icon.resize((256, 256), Image.LANCZOS).save(ROOT / "mac" / "packaging" / "AppIcon-preview.png")
print("wrote", out)
