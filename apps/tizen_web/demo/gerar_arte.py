# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Generates the original demo artwork (posters and channel logos) for the Tarsio demo playlist.

Everything is drawn from scratch with Pillow: abstract, stylised compositions with the title set in
Nunito (SIL OFL 1.1, bundled with the app). No third-party image is downloaded or reused, so the
output is covered by the project licence (see CREDITS.md).

Usage (from apps/tizen_web):  python demo/gerar_arte.py
"""
import math
import random
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent
FONT = ROOT.parent / 'src/assets/fonts/Nunito-wght.ttf'
COVERS = ROOT / 'covers'
LOGOS = ROOT / 'logos'
S = 4  # supersampling factor (drawing is designed on a 480 x 720 grid)
PW, PH = 480, 720  # design grid of the poster (2:3)
OUT_W, OUT_H = 800, 1200  # final poster size


def font(size, weight=800):
    f = ImageFont.truetype(str(FONT), size)
    f.set_variation_by_axes([weight])
    return f


def hexrgb(h):
    h = h.lstrip('#')
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def gradient(w, h, top, bottom):
    t, b = hexrgb(top), hexrgb(bottom)
    col = Image.new('RGB', (1, h))
    col.putdata([tuple(round(t[i] + (b[i] - t[i]) * y / max(1, h - 1)) for i in range(3)) for y in range(h)])
    return col.resize((w, h))


def hills(d, w, h, base, color, amp, freq, phase=0.0):
    pts = [(0, h)]
    for x in range(0, w + 8, 8):
        pts.append((x, base + math.sin(x / w * freq * math.tau + phase) * amp
                    + math.sin(x / w * freq * 2.3 * math.tau + phase * 1.7) * amp * 0.4))
    pts.append((w, h))
    d.polygon(pts, fill=color)


def circle(d, cx, cy, r, fill):
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=fill)


def stars(d, w, h, n, seed, color='#FFFFFF', ymax=0.6):
    rnd = random.Random(seed)
    for _ in range(n):
        x, y, r = rnd.uniform(0, w), rnd.uniform(0, h * ymax), rnd.uniform(1.5, 4.5) * S
        circle(d, x, y, r, color)


def wrap(text, f, maxw, d):
    words, lines, cur = text.split(), [], ''
    for word in words:
        trial = (cur + ' ' + word).strip()
        if d.textlength(trial, font=f) <= maxw or not cur:
            cur = trial
        else:
            lines.append(cur)
            cur = word
    lines.append(cur)
    return lines


def title_block(img, title, subtitle, ink='#FFFFFF', shade=0.55):
    w, h = img.size
    ov = Image.new('RGBA', img.size, (0, 0, 0, 0))
    od = ImageDraw.Draw(ov)
    for y in range(int(h * 0.55), h):
        a = int(255 * shade * (max(0.0, y - h * 0.55) / (h * 0.45)) ** 1.4)
        od.line((0, y, w, y), fill=(0, 0, 0, a))
    img.paste(ov, (0, 0), ov)
    d = ImageDraw.Draw(img)
    size = 76 * S
    f = font(size)
    lines = wrap(title, f, w - 70 * S, d)
    while len(lines) > 3 or max(d.textlength(l, font=f) for l in lines) > w - 60 * S:
        size -= 4 * S
        f = font(size)
        lines = wrap(title, f, w - 70 * S, d)
    lh = int(size * 1.02)
    total = lh * len(lines)
    y = h - 92 * S - total
    for line in lines:
        tw = d.textlength(line, font=f)
        d.text(((w - tw) / 2, y), line, font=f, fill=ink)
        y += lh
    sf = font(21 * S, 700)
    tw = d.textlength(subtitle, font=sf)
    d.text(((w - tw) / 2, h - 62 * S), subtitle, font=sf, fill=ink)
    d.rounded_rectangle((w / 2 - 22 * S, h - 26 * S, w / 2 + 22 * S, h - 20 * S), radius=3 * S, fill=ink)


# --- motifs (each receives an ImageDraw on a W x H canvas) -----------------------------------

def m_meadow(d, w, h):
    circle(d, w * 0.72, h * 0.22, 95 * S, '#FFE98A')
    circle(d, w * 0.72, h * 0.22, 70 * S, '#FFF6C4')
    hills(d, w, h, h * 0.52, '#7BC96F', 26 * S, 1.1)
    hills(d, w, h, h * 0.60, '#4FA85B', 30 * S, 0.9, 1.3)
    hills(d, w, h, h * 0.70, '#2F7F4A', 24 * S, 1.4, 2.1)
    for cx, cy in ((0.28, 0.36), (0.44, 0.33)):
        d.ellipse((w * cx - 26 * S, h * cy - 70 * S, w * cx + 6 * S, h * cy + 20 * S), fill='#F3E9DF')
    circle(d, w * 0.33, h * 0.47, 58 * S, '#F3E9DF')
    circle(d, w * 0.30, h * 0.46, 9 * S, '#2A2A3A')
    circle(d, w * 0.37, h * 0.46, 9 * S, '#2A2A3A')


def m_dragon_peaks(d, w, h):
    circle(d, w * 0.5, h * 0.28, 120 * S, '#FFB27A')
    circle(d, w * 0.5, h * 0.28, 84 * S, '#FFD9A8')
    for i, c in enumerate(('#6C3A6E', '#4A2352', '#2D1438')):
        pts = [(0, h)]
        rnd = random.Random(10 + i)
        x = -30 * S
        while x < w + 40 * S:
            pts.append((x, h * (0.50 + i * 0.09) - rnd.uniform(30, 150) * S))
            x += rnd.uniform(60, 110) * S
            pts.append((x, h * (0.60 + i * 0.09)))
            x += rnd.uniform(20, 60) * S
        pts.append((w, h))
        d.polygon(pts, fill=c)
    wing = [(w * 0.1, h * 0.26), (w * 0.5, h * 0.12), (w * 0.9, h * 0.26), (w * 0.62, h * 0.2), (w * 0.5, h * 0.3), (w * 0.38, h * 0.2)]
    d.polygon(wing, fill='#24122E')
    stars(d, w, h, 40, 3, '#FFE9D0', 0.25)


def m_gears(d, w, h):
    def gear(cx, cy, r, teeth, col, hole):
        for i in range(teeth):
            a = i / teeth * math.tau
            x, y = cx + math.cos(a) * r, cy + math.sin(a) * r
            circle(d, x, y, r * 0.13, col)
        circle(d, cx, cy, r, col)
        circle(d, cx, cy, r * 0.55, hole)
        circle(d, cx, cy, r * 0.2, col)
    gear(w * 0.30, h * 0.30, 130 * S, 14, '#F0A04B', '#1F6F78')
    gear(w * 0.74, h * 0.46, 92 * S, 10, '#2FC3B4', '#1F6F78')
    gear(w * 0.46, h * 0.58, 62 * S, 8, '#F4D58D', '#1F6F78')
    for i in range(7):
        d.line((0, h * 0.72 + i * 18 * S, w, h * 0.66 + i * 18 * S), fill='#16525A', width=3 * S)


def m_city_ring(d, w, h):
    stars(d, w, h, 30, 5, '#BFD7FF', 0.35)
    circle(d, w * 0.5, h * 0.34, 118 * S, '#FF8A3D')
    circle(d, w * 0.5, h * 0.34, 98 * S, '#1B2A41')
    d.ellipse((w * 0.5 - 118 * S, h * 0.34 - 36 * S, w * 0.5 + 118 * S, h * 0.34 + 36 * S), outline='#FFC27A', width=4 * S)
    rnd = random.Random(8)
    x = 0
    while x < w:
        bw = rnd.randint(28, 60) * S
        bh = rnd.randint(120, 320) * S
        d.rectangle((x, h * 0.78 - bh, x + bw, h), fill=rnd.choice(('#101A2C', '#16233B', '#0C1424')))
        for wy in range(int(h * 0.78 - bh + 14 * S), int(h * 0.78), 20 * S):
            for wx in range(int(x + 6 * S), int(x + bw - 8 * S), 12 * S):
                if rnd.random() < 0.35:
                    d.rectangle((wx, wy, wx + 5 * S, wy + 8 * S), fill='#FFC27A')
        x += bw + 4 * S


def m_portal(d, w, h):
    hills(d, w, h, h * 0.62, '#F2C48D', 22 * S, 0.8)
    hills(d, w, h, h * 0.70, '#E0A06E', 26 * S, 1.2, 2.0)
    for i, r in enumerate((150, 118, 88, 58)):
        circle(d, w * 0.5, h * 0.32, r * S, ('#7FD6D0', '#B6EFE8', '#6FB4E8', '#FFFFFF')[i])
    for cx, cy, sc in ((0.2, 0.18, 1.0), (0.82, 0.12, 0.8), (0.14, 0.46, 0.7)):
        for dx, dy, r in ((0, 0, 30), (28, 8, 24), (-28, 8, 22)):
            circle(d, w * cx + dx * S * sc, h * cy + dy * S * sc, r * S * sc, '#FFFFFF')


def m_bloom(d, w, h):
    rnd = random.Random(21)
    for _ in range(9):
        cx, cy, r = rnd.uniform(0.1, 0.9) * w, rnd.uniform(0.12, 0.62) * h, rnd.uniform(34, 70) * S
        col = rnd.choice(('#FF8FB1', '#FFC857', '#FFFFFF', '#C79BFF'))
        for k in range(6):
            a = k / 6 * math.tau
            circle(d, cx + math.cos(a) * r * 0.65, cy + math.sin(a) * r * 0.65, r * 0.5, col)
        circle(d, cx, cy, r * 0.32, '#F59F00')
    hills(d, w, h, h * 0.66, '#5DBB63', 24 * S, 1.0)
    hills(d, w, h, h * 0.76, '#2E8B57', 20 * S, 1.6, 0.9)


def m_snow(d, w, h):
    circle(d, w * 0.25, h * 0.2, 70 * S, '#FFFFFF')
    hills(d, w, h, h * 0.45, '#CFE9FA', 30 * S, 0.7)
    hills(d, w, h, h * 0.55, '#9FD0F0', 36 * S, 1.0, 1.0)
    hills(d, w, h, h * 0.66, '#FFFFFF', 22 * S, 1.3, 2.4)
    rnd = random.Random(2)
    for _ in range(46):
        circle(d, rnd.uniform(0, w), rnd.uniform(0, h * 0.7), rnd.uniform(2, 6) * S, '#FFFFFF')


def m_gothic(d, w, h):
    circle(d, w * 0.5, h * 0.3, 100 * S, '#D8E8D0')
    circle(d, w * 0.58, h * 0.27, 92 * S, '#1D2B25')
    d.rectangle((w * 0.12, h * 0.38, w * 0.88, h), fill='#0B120F')
    d.pieslice((w * 0.28, h * 0.30, w * 0.72, h * 0.62), 180, 360, fill='#0B120F')
    d.rectangle((w * 0.28, h * 0.46, w * 0.72, h), fill='#0B120F')
    d.polygon([(w * 0.5, h * 0.42), (w * 0.44, h * 0.9), (w * 0.56, h * 0.9)], fill='#2E4A3E')
    for x in (0.18, 0.78):
        d.polygon([(w * x, h * 0.38), (w * (x + 0.05), h * 0.24), (w * (x + 0.1), h * 0.38)], fill='#0B120F')


def m_moon(d, w, h):
    stars(d, w, h, 60, 9, '#FFF3C4', 0.7)
    circle(d, w * 0.5, h * 0.36, 150 * S, '#F7E7A1')
    for cx, cy, r in ((0.43, 0.30, 26), (0.58, 0.40, 34), (0.5, 0.27, 12), (0.4, 0.44, 14)):
        circle(d, w * cx, h * cy, r * S, '#E3CF84')
    d.polygon([(w * 0.2, h * 0.7), (w * 0.28, h * 0.58), (w * 0.4, h * 0.7)], fill='#C9573D')
    d.rectangle((w * 0.24, h * 0.64, w * 0.36, h * 0.8), fill='#E2704F')
    d.rectangle((w * 0.24, h * 0.80, w * 0.36, h * 0.82), fill='#8A3A2A')


def m_locomotive(d, w, h):
    circle(d, w * 0.5, h * 0.3, 90 * S, '#F4D9A4')
    d.rectangle((0, h * 0.64, w, h), fill='#4A3524')
    for i in range(0, 40):
        d.rectangle((i * 28 * S, h * 0.66, i * 28 * S + 14 * S, h * 0.70), fill='#2C1E13')
    d.rectangle((0, h * 0.63, w, h * 0.645), fill='#1F150C')
    d.rectangle((w * 0.14, h * 0.36, w * 0.62, h * 0.56), fill='#2F2218')
    d.rectangle((w * 0.60, h * 0.30, w * 0.84, h * 0.56), fill='#3D2C1D')
    d.rectangle((w * 0.68, h * 0.20, w * 0.74, h * 0.32), fill='#2F2218')
    for k, cx in enumerate((0.26, 0.42, 0.70)):
        r = (52, 52, 40)[k] * S
        circle(d, w * cx, h * 0.59, r, '#1F150C')
        circle(d, w * cx, h * 0.59, r * 0.78, '#B8864B')
        for a in range(8):
            ang = a / 8 * math.tau
            d.line((w * cx, h * 0.59, w * cx + math.cos(ang) * r * 0.78, h * 0.59 + math.sin(ang) * r * 0.78), fill='#1F150C', width=3 * S)
    for i in range(3):
        circle(d, w * 0.71 + i * 26 * S, h * 0.14 - i * 20 * S, (22 + i * 8) * S, '#D9C9AE')


def m_deco(d, w, h):
    circle(d, w * 0.5, h * 0.3, 140 * S, '#3A2A12')
    for i in range(14):
        a = i / 14 * math.tau
        d.line((w * 0.5, h * 0.3, w * 0.5 + math.cos(a) * w, h * 0.3 + math.sin(a) * w), fill='#6B4E1B', width=3 * S)
    xs = [0.04, 0.16, 0.3, 0.42, 0.55, 0.68, 0.8, 0.9]
    hs = [0.34, 0.5, 0.28, 0.58, 0.4, 0.52, 0.3, 0.44]
    for x, hh in zip(xs, hs):
        bw = w * 0.1
        top = h * (1 - hh)
        d.rectangle((w * x, top, w * x + bw, h), fill='#120D05')
        d.polygon([(w * x, top), (w * x + bw / 2, top - 40 * S), (w * x + bw, top)], fill='#E0B34A')
        for yy in range(int(top + 20 * S), h, 34 * S):
            d.rectangle((w * x + 8 * S, yy, w * x + bw - 8 * S, yy + 8 * S), fill='#E0B34A')


POSTERS = [
    # file, title, subtitle, top, bottom, motif
    ('big-buck-bunny', 'Big Buck Bunny', 'Open movie · 2008', '#9BE0FF', '#BFF2C0', m_meadow),
    ('sintel', 'Sintel', 'Open movie · 2010', '#2A1B3D', '#7A3E6B', m_dragon_peaks),
    ('elephants-dream', 'Elephants Dream', 'Open movie · 2006', '#0F4C57', '#1F6F78', m_gears),
    ('tears-of-steel', 'Tears of Steel', 'Open movie · 2012', '#0A1428', '#28406B', m_city_ring),
    ('cosmos-laundromat', 'Cosmos Laundromat', 'Open movie · 2015', '#79A9E6', '#F6D8AE', m_portal),
    ('spring', 'Spring', 'Open movie · 2019', '#FDE3EC', '#BFE8C9', m_bloom),
    ('caminandes', 'Caminandes', 'Open mini-series', '#6EC1F2', '#E8F5FF', m_snow),
    ('nosferatu', 'Nosferatu', 'Public domain · 1922', '#0F1A16', '#35574A', m_gothic),
    ('a-trip-to-the-moon', 'A Trip to the Moon', 'Public domain · 1902', '#101C4D', '#3E4F9E', m_moon),
    ('the-general', 'The General', 'Public domain · 1926', '#E9C98F', '#B98A52', m_locomotive),
    ('metropolis', 'Metropolis', 'Public domain · 1927', '#2B2110', '#5E4617', m_deco),
]

LOGO_STYLES = [
    ('news', 'TN', '#1E88E5', '#0D3B73'),
    ('nature', 'N24', '#43A047', '#1B5E20'),
    ('music', 'TM', '#8E24AA', '#4A148C'),
    ('kids', 'TK', '#FB8C00', '#B53D00'),
    ('cinema', 'OC', '#E53935', '#7F1313'),
    ('sports', 'TS', '#00ACC1', '#00566A'),
    ('tech', 'TT', '#5E6BFF', '#1A237E'),
    ('retro', 'RC', '#A1887F', '#4E342E'),
]


def poster(spec):
    name, title, sub, top, bottom, motif = spec
    img = gradient(PW * S, PH * S, top, bottom)
    d = ImageDraw.Draw(img)
    motif(d, PW * S, PH * S)
    title_block(img, title, sub, ink='#10243A' if name == 'caminandes' else '#FFFFFF', shade=0.0 if name == 'caminandes' else 0.62)
    img = img.resize((OUT_W, OUT_H), Image.LANCZOS)
    img.quantize(colors=160, method=Image.MEDIANCUT, dither=Image.FLOYDSTEINBERG).save(COVERS / f'{name}.png', optimize=True)


def logo(spec):
    name, text, a, b = spec
    size = 256
    img = gradient(size * S, size * S, a, b)
    d = ImageDraw.Draw(img)
    f = font(100 * S if len(text) < 3 else 78 * S)
    tw = d.textlength(text, font=f)
    d.text(((size * S - tw) / 2, size * S * 0.30), text, font=f, fill='#FFFFFF')
    sf = font(24 * S, 700)
    label = 'DEMO'
    d.text(((size * S - d.textlength(label, font=sf)) / 2, size * S * 0.74), label, font=sf, fill=(255, 255, 255))
    mask = Image.new('L', img.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size * S, size * S), radius=48 * S, fill=255)
    out = Image.new('RGBA', img.size, (0, 0, 0, 0))
    out.paste(img.convert('RGBA'), (0, 0), mask)
    out = out.resize((size, size), Image.LANCZOS)
    out.quantize(colors=220, method=Image.FASTOCTREE).save(LOGOS / f'{name}.png', optimize=True)


def main():
    COVERS.mkdir(exist_ok=True)
    LOGOS.mkdir(exist_ok=True)
    for spec in POSTERS:
        poster(spec)
    for spec in LOGO_STYLES:
        logo(spec)
    print(f'{len(POSTERS)} posters, {len(LOGO_STYLES)} logos')


if __name__ == '__main__':
    main()
