#!/usr/bin/env python3
"""OMA-DownloadManager v10 icon: clean rounded square (deep navy -> teal),
white download arrow into a tray, three segmented arcs around the arrow
suggesting multi-connection / torrent pieces. Geometric only."""
from PIL import Image, ImageDraw
import pathlib
S = 1024
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
grad = Image.new("RGBA", (S, S))
top, bot = (16, 38, 84), (0, 148, 156)
gd = ImageDraw.Draw(grad)
for y in range(S):
    t = y / (S - 1)
    c = tuple(round(top[i] + (bot[i] - top[i]) * t) for i in range(3)) + (255,)
    gd.line([(0, y), (S, y)], fill=c)
mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([28, 28, S - 28, S - 28], radius=220, fill=255)
img.paste(grad, (0, 0), mask)
d = ImageDraw.Draw(img)
W = (255, 255, 255, 255)
# segmented arcs (multi-connection pieces) around the arrow
box = [212, 120, 812, 720]
for start, end, alpha in [(-178, -108, 235), (-72, -2, 190), (18, 62, 120)]:
    d.arc(box, start=start, end=end, fill=(255, 255, 255, alpha), width=42)
# down arrow
d.rounded_rectangle([S // 2 - 78, 240, S // 2 + 78, 560], radius=34, fill=W)
d.polygon([(S // 2 - 205, 505), (S // 2 + 205, 505), (S // 2, 705)], fill=W)
# tray
d.rounded_rectangle([232, 752, 792, 822], radius=35, fill=W)
d.rounded_rectangle([232, 668, 286, 786], radius=27, fill=W)
d.rounded_rectangle([738, 668, 792, 786], radius=27, fill=W)
out = pathlib.Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
out.mkdir(parents=True, exist_ok=True)
for size in (512, 256, 128, 32):
    img.resize((size, size), Image.LANCZOS).save(out / f"{size}x{size}.png")
print("icons written to", out)
