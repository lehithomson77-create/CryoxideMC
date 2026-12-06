"""32x32 pixel-art chrome gear: 8 teeth, big hole, polished-metal bands,
pixel bevel, flat 2D, no shadow. Renders light / dark / tinted / clear."""
import math, sys
from PIL import Image, ImageDraw, ImageFilter, ImageOps

import os
G = int(os.environ.get("GRID", "32"))
K = G / 32

def lerp(a, b, t): return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(len(a)))
def shade(c, k): return tuple(max(0, min(255, int(v * k))) for v in c)

R_OUT, R_ROOT, R_HOLE, TOOTH_W, ROT = 15.0 * K, 11.7 * K, 6.3 * K, 0.56, math.pi / 8

def mask():
    m = [[False] * G for _ in range(G)]
    for j in range(G):
        for i in range(G):
            x, y = i + 0.5 - G / 2, j + 0.5 - G / 2
            r = math.hypot(x, y)
            if r < R_HOLE: continue
            a = math.atan2(y, x) + ROT
            d = abs(((a / (2 * math.pi)) * 8) % 1.0 - 0.5) * 2      # 0 tooth centre .. 1 gap centre
            t = max(0.0, (r - R_ROOT) / (R_OUT - R_ROOT))
            limit = R_OUT if d < TOOTH_W * (1 - 0.15 * t) else R_ROOT  # slightly tapered teeth
            m[j][i] = r <= limit
    return m

# polished chrome: bright and dark bands running diagonally
RAMP = [(0.00, (96, 100, 106)), (0.22, (214, 218, 222)), (0.38, (250, 251, 252)),
        (0.52, (150, 155, 160)), (0.66, (108, 112, 118)), (0.82, (196, 200, 205)), (1.00, (130, 134, 140))]

def chrome(t):
    for (t0, c0), (t1, c1) in zip(RAMP, RAMP[1:]):
        if t <= t1: return lerp(c0, c1, (t - t0) / (t1 - t0))
    return RAMP[-1][1]

# a little rust: two patches and a few specks, in grid coordinates
RUST_PATCHES = [(x * K, y * K, r * K) for x, y, r in [(22.5, 24.0, 5.0), (7.0, 12.5, 3.6), (25.0, 8.5, 2.6), (10.0, 25.0, 2.4), (16.0, 3.5, 2.0)]]
RUST_SPECKS_32 = {(19, 28), (28, 19), (5, 18), (12, 6), (20, 6), (27, 14), (14, 27), (4, 14), (18, 22), (22, 10)}
RUST_SPECKS = {(int(i * K), int(j * K)) for i, j in RUST_SPECKS_32}
RUST_ORANGE, RUST_BROWN = (206, 108, 48), (140, 60, 30)

def rust_amount(i, j):
    v = 0.0
    for x, y, r in RUST_PATCHES:
        v = max(v, 1 - math.hypot(i + 0.5 - x, j + 0.5 - y) / r)
    # ragged edge: a fixed pixel pattern so the patch isn't a perfect circle
    if v <= 0: return 0.0
    jitter = ((i * 7 + j * 13) % 5 - 2) * 0.08
    return v + jitter

def colours(m):
    def f(i, j): return 0 <= i < G and 0 <= j < G and m[j][i]
    col = [[None] * G for _ in range(G)]
    for j in range(G):
        for i in range(G):
            if not m[j][i]: continue
            t = ((j - i * 0.45) / G + 0.30) / 1.1
            c = chrome(max(0.0, min(1.0, t)))
            ra = rust_amount(i, j)
            if ra > 0.45: c = lerp(RUST_ORANGE, RUST_BROWN, min(1.0, (ra - 0.45) * 1.6))
            elif ra > 0.15: c = lerp(c, RUST_ORANGE, 0.55)
            elif (i, j) in RUST_SPECKS: c = lerp(c, RUST_ORANGE, 0.7)
            if not f(i + 1, j) or not f(i, j + 1): c = shade(c, 0.55)          # edge facing down-right
            elif not f(i - 1, j) or not f(i, j - 1): c = lerp(c, (255, 255, 255), 0.55)  # edge facing up-left
            col[j][i] = c
    return col

def gear_layer(size=1024, scale=0.62):
    m = mask(); col = colours(m)
    im = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    cell = round(size * scale / G)
    off = (size - cell * G) // 2
    outline = (34, 36, 40, 255)
    for j in range(G):
        for i in range(G):
            if m[j][i]: continue
            near = any(0 <= i + di < G and 0 <= j + dj < G and m[j + dj][i + di]
                       for di in (-1, 0, 1) for dj in (-1, 0, 1) if di or dj)
            if near:
                x, y = off + i * cell, off + j * cell
                d.rectangle([x, y, x + cell - 1, y + cell - 1], fill=outline)
    for j in range(G):
        for i in range(G):
            if col[j][i]:
                x, y = off + i * cell, off + j * cell
                d.rectangle([x, y, x + cell - 1, y + cell - 1], fill=col[j][i] + (255,))
    return im

def bg(look, size=1024):
    im = Image.new("RGB", (size, size)); d = ImageDraw.Draw(im)
    a, b = ((252, 252, 252), (228, 230, 234)) if look == "light" else ((30, 32, 36), (4, 4, 6))
    for y in range(size): d.line([(0, y), (size, y)], fill=lerp(a, b, y / size))
    return im.convert("RGBA")

def look_image(look):
    g = gear_layer()
    if look == "tinted":
        r, gg, b, a = g.split()
        grey = ImageOps.grayscale(Image.merge("RGB", (r, gg, b)))
        g = Image.merge("RGBA", (grey, grey, grey, a))
    if look == "clear":
        wall = Image.new("RGB", (1024, 1024)); d = ImageDraw.Draw(wall)
        for y in range(1024): d.line([(0, y), (1024, y)], fill=lerp((70, 110, 190), (210, 120, 160), y / 1024))
        base = Image.alpha_composite(wall.convert("RGBA"), Image.new("RGBA", (1024, 1024), (255, 255, 255, 46)))
        r, gg, b, a = g.split()
        lum = ImageOps.grayscale(Image.merge("RGB", (r, gg, b))).point(lambda v: 150 + v // 2)
        return Image.alpha_composite(base, Image.merge("RGBA", (lum, lum, lum, a.point(lambda v: int(v * 0.8))))).convert("RGB")
    return Image.alpha_composite(bg(look), g).convert("RGB")

if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else "."
    looks = {l: look_image(l) for l in ("light", "dark", "tinted", "clear")}
    for l, im in looks.items(): im.save(f"{out}/rusty{G}-{l}.png")
    gear_layer().save(f"{out}/rusty{G}-transparent.png")
    icon, gap, pad = 300, 28, 28
    strip = Image.new("RGB", (pad * 2 + icon * 4 + gap * 3, pad * 2 + icon), (238, 236, 233))
    mk = Image.new("L", (icon, icon), 0)
    ImageDraw.Draw(mk).rounded_rectangle([0, 0, icon - 1, icon - 1], radius=int(icon * 0.2237), fill=255)
    for k, im in enumerate(looks.values()):
        strip.paste(im.resize((icon, icon), Image.NEAREST), (pad + k * (icon + gap), pad), mk)
    strip.save(f"{out}/rusty{G}-looks.png")
    # the bare 32x32 sprite, for reference
    small = gear_layer(size=G, scale=1.0); small.save(f"{out}/rusty{G}-sprite.png")
    print("ok")
