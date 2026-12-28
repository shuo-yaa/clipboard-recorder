# -*- coding: utf-8 -*-
"""生成 app.ico"""
from PIL import Image, ImageDraw

SZ = 256
img = Image.new("RGBA", (SZ, SZ), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

# 背景圆角方块（渐变蓝）
for y in range(SZ):
    t = y / SZ
    r = int(47 + (30 - 47) * t)
    g = int(107 + (80 - 107) * t)
    b = int(255 + (220 - 255) * t)
    d.line([(0, y), (SZ, y)], fill=(r, g, b, 255))

mask = Image.new("L", (SZ, SZ), 0)
ImageDraw.Draw(mask).rounded_rectangle([0, 0, SZ - 1, SZ - 1], radius=56, fill=255)
base = Image.new("RGBA", (SZ, SZ), (0, 0, 0, 0))
base.paste(img, (0, 0), mask)
img = base
d = ImageDraw.Draw(img)

# 剪贴板底板
bx0, by0, bx1, by1 = 62, 66, 194, 208
d.rounded_rectangle([bx0, by0, bx1, by1], radius=18, fill=(255, 255, 255, 240))
# 顶部夹子
d.rounded_rectangle([104, 44, 152, 74], radius=10, fill=(255, 255, 255, 240))
d.rounded_rectangle([114, 52, 142, 66], radius=6, fill=(47, 107, 255, 255))

# 内容行
lines = [(88, 104, 168), (88, 128, 148), (88, 152, 158)]
for i, (x0, y, x1) in enumerate(lines):
    col = [(47, 107, 255, 255), (11, 143, 106, 255), (255, 170, 60, 255)][i]
    d.rounded_rectangle([x0, y, x1, y + 10], radius=5, fill=col)

img.save("app.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
img.save("_icon_preview.png")
print("ok")
