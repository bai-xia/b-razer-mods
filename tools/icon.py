"""把 panel/ui/img 里的 app.svg、app-small.svg、app-24.svg 转成 app.png 和 app.ico。改了图标才需要运行。

python tools/icon.py        依赖：pip install pillow resvg-py
"""
import io
from pathlib import Path

import resvg_py
from PIL import Image

IMG = Path(__file__).parent.parent / "panel/ui/img"


def draw(size):
    svg = IMG / ("app.svg" if size > 32 else "app-24.svg" if size == 24 else "app-small.svg")
    png = resvg_py.svg_to_bytes(svg_string=svg.read_text("utf-8"), width=size, height=size)
    return Image.open(io.BytesIO(bytes(png))).convert("RGBA")


sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [draw(n) for n in sizes]
images[-1].save(IMG / "app.png", optimize=True)
images[-1].save(IMG / "app.ico", sizes=[(n, n) for n in sizes], append_images=images[:-1])
