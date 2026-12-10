"""Paints the textures examples/hero.html draws: the quest panel's frame and button (hero-*.png) and the MOBA ability
bar's frame, slot frame, icon sheet, portrait and ring (moba-*.png). They're drawn at 2x, as the README's picture is
rendered at scale 2. Needs Pillow and NumPy.

    python scripts/hero-art.py examples
"""
import math
import random
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

out = sys.argv[1] if len(sys.argv) > 1 else "examples"
random.seed(7)

def noise(img, amt, box=None):
    px = img.load(); w, h = img.size
    for y in range(h):
        for x in range(w):
            r, g, b, a = px[x, y]
            if a == 0: continue
            n = random.randint(-amt, amt)
            px[x, y] = (max(0, min(255, r + n)), max(0, min(255, g + n)), max(0, min(255, b + n)), a)

def lerp(c0, c1, t): return tuple(int(c0[i] + (c1[i] - c0[i]) * t) for i in range(len(c0)))

# The frame: an outline, a gold band beveled light at top-left and dark at bottom-right, studs at the corners, and
# a deep plum middle with a grain.
S = 96; B = 30  # size, slice
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
d.rounded_rectangle([0, 0, S - 1, S - 1], radius=14, fill=(20, 20, 20, 255))
# Gold band, beveled: lit top-left, shaded bottom-right.
for i in range(18):
    t = i / 17
    d.rounded_rectangle([3 + i * 0, 3, S - 4, S - 4], radius=12, fill=None)
d.rounded_rectangle([4, 4, S - 5, S - 5], radius=11, fill=(200, 140, 30, 255))
px = img.load()
for y in range(S):
    for x in range(S):
        r, g, b, a = px[x, y]
        if (r, g, b) != (200, 140, 30): continue
        px[x, y] = (232, 172, 52, 255)
# Bevel lines.
d.rounded_rectangle([5, 5, S - 6, S - 6], radius=10, outline=(255, 240, 180, 255), width=2)
d.rounded_rectangle([18, 18, S - 19, S - 19], radius=8, outline=(150, 98, 20, 255), width=2)
d.rounded_rectangle([22, 22, S - 23, S - 23], radius=6, fill=(20, 20, 20, 255))
d.rounded_rectangle([24, 24, S - 25, S - 25], radius=5, fill=(64, 30, 74, 255))
# Middle: plum, lighter toward the top.
for y in range(25, S - 25):
    for x in range(25, S - 25):
        if px[x, y][:3] != (64, 30, 74): continue
        px[x, y] = (66, 32, 78, 255)
# Inner lip highlight.
d.line([26, 25, S - 27, 25], fill=(140, 90, 160, 255), width=2)
# Studs at the corners.
for cx, cy in [(12, 12), (S - 13, 12), (12, S - 13), (S - 13, S - 13)]:
    d.ellipse([cx - 7, cy - 7, cx + 7, cy + 7], fill=(20, 20, 20, 255))
    d.ellipse([cx - 5, cy - 5, cx + 5, cy + 5], fill=(31, 197, 142, 255))
    d.ellipse([cx - 3, cy - 3, cx - 1, cy - 1], fill=(170, 255, 220, 255))
noise(img, 10)
img.save(out + "/hero-frame.png")

# The button: a chunky green gem, lit on top, with a dark lip below.
W, H = 64, 56
btn = Image.new("RGBA", (W, H), (0, 0, 0, 0))
d = ImageDraw.Draw(btn)
d.rounded_rectangle([0, 0, W - 1, H - 1], radius=16, fill=(20, 20, 20, 255))
d.rounded_rectangle([4, 4, W - 5, H - 11], radius=12, fill=(18, 140, 98, 255))
p = btn.load()
for y in range(4, H - 10):
    for x in range(4, W - 4):
        if p[x, y][:3] != (18, 140, 98): continue
        t = (y - 4) / (H - 15)
        p[x, y] = lerp((120, 236, 184, 255), (24, 168, 116, 255), min(1, t * 1.6))
d.rounded_rectangle([10, 8, W - 11, 16], radius=4, fill=(200, 255, 230, 255))
noise(btn, 6)
btn.save(out + "/hero-button.png")


# The MOBA ability bar, supersampled 4x.
rng = np.random.default_rng(11)
SS = 4


def down(a):
    """A float RGBA array at SS times the size, premultiplied, to an 8-bit image."""
    h, w = a.shape[0] // SS, a.shape[1] // SS
    a = a.reshape(h, SS, w, SS, 4).mean(axis=(1, 3))
    rgb = np.where(a[..., 3:4] > 0, a[..., :3] / np.maximum(a[..., 3:4], 1e-6), 0)
    return Image.fromarray(np.clip(np.dstack([rgb, a[..., 3:4]]) * 255 + 0.5, 0, 255).astype(np.uint8), "RGBA")


def hexc(s):
    s = s.lstrip("#")
    return np.array([int(s[i:i + 2], 16) / 255 for i in (0, 2, 4)])


def mix(a, b, t):
    t = np.clip(t, 0, 1)[..., None]
    return a * (1 - t) + b * t


def chamfer_field(size, c):
    """Distance in from the edge of a size-square with corners cut c, and the inward normal's y (for lighting)."""
    n = size * SS
    y, x = np.mgrid[0:n, 0:n] / SS + 0.5 / SS
    s = size
    planes = [x, y, s - x, s - y,
              (x + y - c) / math.sqrt(2), (s - x + y - c) / math.sqrt(2),
              (x + s - y - c) / math.sqrt(2), (2 * s - x - y - c) / math.sqrt(2)]
    # Light from the top-left: each plane's brightness.
    light = [0.35, 0.55, -0.35, -0.55, 0.65, 0.0, 0.0, -0.65]
    stack = np.stack(planes)
    k = stack.argmin(axis=0)
    d = stack.min(axis=0)
    lit = np.array(light)[k]
    return d, lit, x, y


def grain(shape, amt):
    return (rng.random(shape) - 0.5) * amt


def metal(d, lit, lo, hi, d0, d1):
    """A gold band from d0 to d1, light falling across it, lit by its side."""
    t = (d - d0) / (d1 - d0)
    base = mix(hexc("#ffe39a"), hexc("#a8701e"), t * 0.9 + 0.1)
    # A ridge: brightest a third of the way in.
    ridge = np.exp(-((t - 0.3) / 0.18) ** 2) * 0.25
    return np.clip(base * (1 + lit[..., None] * 0.35) + ridge[..., None], 0, 1)


def frame(size, c, bands, center, path, inner_shadow=0):
    d, lit, x, y = chamfer_field(size, c)
    rgb = np.zeros(d.shape + (3,))
    a = (d > 0).astype(float)
    for d0, d1, kind in bands:
        m = (d >= d0) & (d < d1)
        if kind == "metal":
            rgb[m] = metal(d, lit, None, None, d0, d1)[m]
        elif kind == "clear":
            a[m] = 0
        else:
            col = hexc(kind) * (1 + lit[..., None] * 0.15)
            rgb[m] = np.clip(col, 0, 1)[m]
    last = bands[-1][1]
    m = d >= last
    if center is None:
        a[m] = 0
        if inner_shadow:
            # A shadow cast in over the icon below, fading from the frame.
            s = (d >= last) & (d < last + inner_shadow)
            a[s] = (1 - (d[s] - last) / inner_shadow) ** 1.6 * 0.75
            rgb[s] = 0
    else:
        g = grain(d.shape, 0.05)
        col = mix(hexc(center[0]), hexc(center[1]), (y / size))
        sh = np.clip(1 - (d - last) / 10, 0, 1) ** 2 * 0.6
        rgb[m] = (col * (1 - sh[..., None]) + g[..., None])[m]
    rgb = np.clip(rgb + grain(d.shape, 0.035)[..., None] * (d > 0)[..., None], 0, 1)
    arr = np.dstack([rgb * a[..., None], a])
    return arr


# The bar's frame: 128 px, corners cut 22, slice 44.
f = frame(128, 22, [(0, 2, "#07090d"), (2, 3.2, "#fff2c2"), (3.2, 12, "metal"), (12, 14, "#140e06"),
                    (14, 15.5, "#46d6dc"), (15.5, 17, "#05080d")], ("#16243a", "#0a111c"), None)
img = down(f)
d = ImageDraw.Draw(img)
# Gems on the cut corners: teal stones in dark settings.
for cx, cy in [(15, 15), (112, 15), (15, 112), (112, 112)]:
    d.polygon([(cx, cy - 8), (cx + 8, cy), (cx, cy + 8), (cx - 8, cy)], fill=(20, 14, 6, 255))
    d.polygon([(cx, cy - 6), (cx + 6, cy), (cx, cy + 6), (cx - 6, cy)], fill=(38, 180, 190, 255))
    d.polygon([(cx, cy - 6), (cx + 6, cy), (cx, cy)], fill=(140, 245, 250, 255))
    d.polygon([(cx - 6, cy), (cx, cy + 6), (cx, cy)], fill=(14, 96, 110, 255))
img.save(out + "/moba-frame.png")

# An ability's frame: 96 px, corners cut 10, slice 20; no middle, so the icon shows, shadowed by the frame.
s = frame(96, 10, [(0, 2, "#05070b"), (2, 3, "#fff2c2"), (3, 9, "metal"), (9, 11, "#120c05"),
                   (11, 12, "#d8b56a")], None, None, inner_shadow=9)
down(s).save(out + "/moba-slot.png")


# Icons, 80 px each on one sheet.
def field(n=80):
    N = n * SS
    y, x = np.mgrid[0:N, 0:N] / SS + 0.5 / SS
    return x, y


def glow_layer(draw_fn, n, blur, color, strength=1.0):
    im = Image.new("L", (n * SS, n * SS), 0)
    draw_fn(ImageDraw.Draw(im), SS)
    sharp = np.asarray(im, float) / 255
    soft = np.asarray(im.filter(ImageFilter.GaussianBlur(blur * SS)), float) / 255
    return sharp, soft


def icon(bg0, bg1, shapes):
    n = 80
    x, y = field(n)
    r = np.hypot(x - 40, y - 40) / 56
    rgb = mix(hexc(bg0), hexc(bg1), r)
    rgb = rgb * (1 - np.clip(r - 0.55, 0, 1)[..., None] * 0.9)
    for draw_fn, blur, core, halo, k in shapes:
        sharp, soft = glow_layer(draw_fn, n, blur, None)
        rgb = rgb + hexc(halo) * (soft * k)[..., None]
        rgb = mix(rgb, hexc(core), sharp)
    rgb = np.clip(rgb + grain(x.shape, 0.06)[..., None], 0, 1)
    return np.dstack([rgb, np.ones(x.shape)])


def poly(points):
    return lambda d, k: d.polygon([(px * k, py * k) for px, py in points], fill=255)


def flame(d, k):
    # A body and three tongues licking up, the middle tallest.
    d.ellipse([26 * k, 36 * k, 54 * k, 66 * k], fill=255)
    for bx, tip, lean in [(31, 22, -5), (40, 10, 2), (49, 20, 6)]:
        d.polygon([((bx - 8) * k, 50 * k), ((bx + lean) * k, tip * k), ((bx + 8) * k, 50 * k)], fill=255)


def flame_core(d, k):
    d.ellipse([33 * k, 46 * k, 47 * k, 62 * k], fill=255)
    d.polygon([(34 * k, 52 * k), (40 * k, 30 * k), (46 * k, 52 * k)], fill=255)


def shield(d, k):
    d.polygon([(p[0] * k, p[1] * k) for p in [(40, 12), (62, 20), (60, 44), (40, 68), (20, 44), (18, 20)]], fill=255)


def shield_face(d, k):
    d.polygon([(p[0] * k, p[1] * k) for p in [(40, 18), (40, 60), (25, 42), (24, 24)]], fill=255)


def vortex(d, k):
    for i in range(3):
        a0 = i * 120
        d.arc([(16 + i * 4) * k, (16 + i * 4) * k, (64 - i * 4) * k, (64 - i * 4) * k], a0, a0 + 200, fill=255,
              width=int(5 * k))


def dot(cx, cy, r):
    return lambda d, k: d.ellipse([(cx - r) * k, (cy - r) * k, (cx + r) * k, (cy + r) * k], fill=255)


def star(cx, cy, r0, r1, n, rot=0):
    pts = []
    for i in range(n * 2):
        a = rot + i * math.pi / n
        rr = r1 if i % 2 == 0 else r0
        pts.append((cx + rr * math.sin(a), cy - rr * math.cos(a)))
    return poly(pts)


def cross(d, k):
    d.rectangle([34 * k, 18 * k, 46 * k, 62 * k], fill=255)
    d.rectangle([18 * k, 34 * k, 62 * k, 46 * k], fill=255)


icons = [
    icon("#5a1206", "#120302", [(flame, 6, "#ff7a1a", "#ff3c00", 1.4), (flame_core, 3, "#fff2a8", "#ffd23a", 1.0)]),
    icon("#0e3f7a", "#040a18", [(shield, 5, "#6fc3ff", "#2a8bff", 1.3), (shield_face, 2, "#d8f1ff", "#ffffff", 0.4)]),
    icon("#3a0f66", "#0a0316", [(vortex, 4, "#d7a6ff", "#9b3bff", 1.6), (dot(40, 40, 5), 4, "#ffffff", "#e0b8ff", 1.2)]),
    icon("#6b3a04", "#140802", [(star(40, 40, 9, 30, 8), 6, "#ffd36a", "#ff9a1a", 1.5),
                                (star(40, 40, 5, 14, 4, math.pi / 4), 3, "#fffbe6", "#fff0b0", 1.0)]),
    icon("#5a4a06", "#141002", [(star(40, 40, 6, 24, 6), 5, "#fff27a", "#ffd21a", 1.4), (dot(40, 40, 6), 3, "#ffffff", "#ffffff", 0.8)]),
    icon("#0a4a3a", "#02100c", [(cross, 5, "#6ff0c0", "#1fd890", 1.4)]),
]
sheet = Image.new("RGBA", (80 * len(icons), 80))
for i, a in enumerate(icons):
    sheet.paste(down(a), (80 * i, 0))
sheet.save(out + "/moba-icons.png")

# The portrait: a hooded figure, eyes lit, against a teal glow; 128 px.
n = 128
x, y = field(n)
r = np.hypot(x - 64, y - 54) / 80
rgb = mix(hexc("#2fb7c9"), hexc("#06131f"), r * 1.1)
hood = Image.new("L", (n * SS, n * SS), 0)
dh = ImageDraw.Draw(hood)
k = SS
dh.polygon([(p[0] * k, p[1] * k) for p in [(64, 20), (90, 44), (98, 90), (112, 128), (16, 128), (30, 90), (38, 44)]], fill=255)
dh.ellipse([40 * k, 22 * k, 88 * k, 80 * k], fill=255)
hs = np.asarray(hood, float) / 255
rim = np.asarray(hood.filter(ImageFilter.GaussianBlur(3 * SS)), float) / 255
edge = np.clip(hs - rim, 0, 1) * 2.2
rgb = mix(rgb, hexc("#0b0f18"), hs)
rgb = rgb + hexc("#7ff3ff") * edge[..., None] * (x < 64)[..., None] * 0.9
rgb = rgb + hexc("#ff9a3a") * edge[..., None] * (x >= 64)[..., None] * 0.5
face = Image.new("L", (n * SS, n * SS), 0)
ImageDraw.Draw(face).ellipse([48 * k, 44 * k, 80 * k, 82 * k], fill=255)
fs = np.asarray(face.filter(ImageFilter.GaussianBlur(4 * SS)), float) / 255
rgb = mix(rgb, hexc("#020306"), fs * 0.9)
for ex in (56, 72):
    e = Image.new("L", (n * SS, n * SS), 0)
    ImageDraw.Draw(e).ellipse([(ex - 4) * k, 58 * k, (ex + 4) * k, 62 * k], fill=255)
    sharp = np.asarray(e, float) / 255
    soft = np.asarray(e.filter(ImageFilter.GaussianBlur(5 * SS)), float) / 255
    rgb = rgb + hexc("#ff8a1a") * soft[..., None] * 1.6
    rgb = mix(rgb, hexc("#fff0c0"), sharp)
rgb = np.clip(rgb + grain(x.shape, 0.05)[..., None], 0, 1)
down(np.dstack([rgb, np.ones(x.shape)])).save(out + "/moba-face.png")

# Its ring: gold, beveled, with a plate for the level at the bottom; 160 px, the portrait's 128 inside.
n = 160
x, y = field(n)
rr = np.hypot(x - 80, y - 80)
ring = (rr >= 62) & (rr < 78)
t = (rr - 62) / 16
ang_lit = -((x - 80) + (y - 80)) / np.maximum(rr, 1e-3) * 0.3
base = mix(hexc("#ffe39a"), hexc("#8a5a14"), np.abs(t - 0.35) * 1.6)
rgb = np.clip(base * (1 + ang_lit[..., None]), 0, 1)
a = ring.astype(float)
dark = ((rr >= 60) & (rr < 62)) | ((rr >= 78) & (rr < 80))
rgb[dark] = hexc("#07090d")
a[dark] = 1
# The plate.
plate = (np.abs(x - 80) + np.abs(y - 146) * 1.6 < 22)
plate_rim = (np.abs(x - 80) + np.abs(y - 146) * 1.6 < 26) & ~plate
rgb[plate_rim] = hexc("#e9c070")
a[plate_rim] = 1
rgb[plate] = hexc("#0b121d")
a[plate] = 1
rgb = np.clip(rgb + grain(x.shape, 0.04)[..., None], 0, 1)
down(np.dstack([rgb * a[..., None], a])).save(out + "/moba-ring.png")
