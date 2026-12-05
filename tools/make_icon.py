"""OxideMC app icon: a pixel-textured block, rusted sides and a frosted top,
lit from the upper left, on a deep teal background. Drawn at 4x and scaled
down for smooth edges."""
import math, random, sys
from PIL import Image, ImageDraw, ImageFilter

S = 4096
OUT = sys.argv[1] if len(sys.argv) > 1 else "OxideMC/Assets.xcassets/AppIcon.appiconset/icon-1024.png"
rnd = random.Random(26)

def lerp(a, b, t): return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))

# --- background: teal gradient + warm glow + floor shadow
bg = Image.new("RGB", (S, S))
d = ImageDraw.Draw(bg)
top, bot = (22, 78, 82), (6, 24, 30)
for y in range(S):
    d.line([(0, y), (S, y)], fill=lerp(top, bot, (y / S) ** 1.2))

glow = Image.new("L", (S, S), 0)
ImageDraw.Draw(glow).ellipse([S*0.18, S*0.16, S*0.82, S*0.80], fill=150)
glow = glow.filter(ImageFilter.GaussianBlur(S * 0.09))
bg = Image.composite(Image.new("RGB", (S, S), (255, 128, 60)), bg, glow.point(lambda v: int(v * 0.55)))

shadow = Image.new("L", (S, S), 0)
ImageDraw.Draw(shadow).ellipse([S*0.22, S*0.80, S*0.78, S*0.90], fill=200)
shadow = shadow.filter(ImageFilter.GaussianBlur(S * 0.03))
bg = Image.composite(Image.new("RGB", (S, S), (2, 10, 12)), bg, shadow)

# --- cube geometry (isometric)
s = 1280
c30, s30 = math.cos(math.radians(30)), math.sin(math.radians(30))
R = (c30 * s, s30 * s)      # along the right edge of the top face
L = (-c30 * s, s30 * s)     # along the left edge
D = (0, s)                  # down a side
P0 = (S / 2, (S - 2 * s) / 2 - 90)

def add(*ps): return (sum(p[0] for p in ps), sum(p[1] for p in ps))
def mul(p, k): return (p[0] * k, p[1] * k)

def face_point(origin, ua, va, u, v):
    return add(origin, mul(ua, u), mul(va, v))

N = 8  # pixels per face edge
img = bg.copy()
dr = ImageDraw.Draw(img)

rust_light = [(214, 110, 52), (199, 98, 44), (226, 124, 62), (186, 88, 38), (208, 104, 46)]
rust_pit = [(150, 62, 26), (128, 52, 22)]
ice = [(226, 240, 248), (204, 228, 242), (240, 248, 252), (186, 216, 236), (214, 234, 246)]
ice_shade = [(168, 200, 222), (150, 186, 214)]

def shade(c, k): return tuple(max(0, min(255, int(v * k))) for v in c)

# frost drip depth (in pixels) for each column of each side face
drip_left = [rnd.choice([0, 1, 1, 1, 2]) for _ in range(N)]
drip_right = [rnd.choice([0, 1, 1, 1, 2]) for _ in range(N)]

def draw_face(origin, ua, va, color_at, light):
    for i in range(N):
        for j in range(N):
            c = shade(color_at(i, j), light)
            pts = [face_point(origin, ua, va, i / N, j / N),
                   face_point(origin, ua, va, (i + 1) / N, j / N),
                   face_point(origin, ua, va, (i + 1) / N, (j + 1) / N),
                   face_point(origin, ua, va, i / N, (j + 1) / N)]
            dr.polygon(pts, fill=c)

def top_color(i, j):
    dist = math.hypot(i + 0.5 - N / 2, j + 0.5 - N / 2)
    if 1.6 < dist < 3.1:
        return rnd.choice([(232, 128, 64), (218, 114, 54), (240, 140, 74)])  # glowing oxide "O"
    if rnd.random() < 0.10: return rnd.choice(ice_shade)
    return rnd.choice(ice)

def side_color(drips):
    def f(i, j):
        if j < drips[i]:
            return rnd.choice(ice) if j < drips[i] - 1 or rnd.random() < 0.7 else rnd.choice(ice_shade)
        if rnd.random() < 0.16: return rnd.choice(rust_pit)
        return rnd.choice(rust_light)
    return f

# top face: P0 → +R and → +L
draw_face(P0, R, L, top_color, 1.04)
# left face: from P0+L, across +R, down +D
draw_face(add(P0, L), R, D, side_color(drip_left), 0.92)
# right face: from P0+L+R ... use origin P0+R+L, across -L to P0+R
draw_face(add(P0, R, L), mul(L, -1), D, side_color(drip_right), 0.68)

# metal plates: a seam across the middle of each side, rivets at plate corners
def seams_and_rivets(origin, ua, va, light):
    seam = shade((70, 28, 12), light)
    dr.line([face_point(origin, ua, va, 0.5, 0), face_point(origin, ua, va, 0.5, 1)], fill=seam, width=26)
    dr.line([face_point(origin, ua, va, 0, 0.5), face_point(origin, ua, va, 1, 0.5)], fill=seam, width=26)
    for u in (0.1, 0.4, 0.6, 0.9):
        for v in (0.4, 0.6, 0.9):
            r = 0.035
            pts = [face_point(origin, ua, va, u - r, v - r), face_point(origin, ua, va, u + r, v - r),
                   face_point(origin, ua, va, u + r, v + r), face_point(origin, ua, va, u - r, v + r)]
            dr.polygon(pts, fill=shade((246, 170, 112), light))
            sh = [face_point(origin, ua, va, u - r, v + r * 0.2), face_point(origin, ua, va, u + r, v + r * 0.2),
                  face_point(origin, ua, va, u + r, v + r), face_point(origin, ua, va, u - r, v + r)]
            dr.polygon(sh, fill=shade((120, 48, 20), light))

seams_and_rivets(add(P0, L), R, D, 0.92)
seams_and_rivets(add(P0, R, L), mul(L, -1), D, 0.68)

# outline + edge highlights
A, B, C, E = P0, add(P0, R), add(P0, R, L), add(P0, L)
F, G, H = add(E, D), add(C, D), add(B, D)
w = 22
dark = (40, 16, 8)
for poly in ([A, B, C, E], [E, C, G, F], [C, B, H, G]):
    dr.line(poly + [poly[0]], fill=dark, width=w, joint="curve")
dr.line([E, C, B], fill=(255, 255, 255), width=10)   # front top edges catch the light
dr.line([C, G], fill=(255, 196, 150), width=8)       # front vertical edge

img = img.resize((1024, 1024), Image.LANCZOS)
img.save(OUT)
print("saved", OUT)
