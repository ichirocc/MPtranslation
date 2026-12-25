"""Made-up look-alikes of a care-record table captured from an old business program (no real record, no real
name): a small pixel font without smoothing and with wide letter spacing, rows so tight that the first and the
last line of a cell touch the ruled lines, text wrapped hard at the cell edge (a lone "。" at the start of a
line), a blue title band and a blue header row. Each picture is written as it is and with ways of preparing it
that might read better (prepared here in Python, so the reader of the app is not changed for the trial).
records.py <folder> <font.ttc>; <name>.txt beside each picture: 0, then the text (layouts test format)."""
import sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

out, path = sys.argv[1], sys.argv[2]
SIZE = 16
F = ImageFont.truetype(path, SIZE)
PITCH = SIZE + 3   # line to line: the glyphs of two lines almost touch
SPACE = 2          # wide letter spacing of the old program

TITLE = "日中の様子"
HEAD = ["利用者名", "時間", "内容"]
ROWS = [
    ["見本　花子", "11:00", "入院中の様子。熱は下がっており、食欲も戻ってきている。本人からは早く帰りたいとの話あり。食事量が安定すれば来週退院となる見込み。"],
    ["例田　一郎", "10:00", "娘さまとお孫さまが来て下さる。10分程で帰られる。ご家族が帰られると「買っておいたみかんを冷蔵庫に入れて」と言い紙袋を渡される。「職員の分も取ってあるから持っていって。」と話される。夕方、居室を確認すると棚の上にみかんが残っていたので冷蔵庫に入れた。その事を遅番職員に伝えた"],
    ["", "17:00", "夕食後、職員を呼ばれ「明日の朝、これを娘に渡して。」とテーブルの上の袋を見せられる。「冷蔵庫に入れておきます」と伝えると「いいよ、自分で渡す。」と言われる。"],
]
WIDE = [150, 90, 520]
CHARS = 27  # characters per line in the content column, wrapped hard


def wrap(t, n):
    lines = []
    for part in t.split("\n"):
        while part:
            lines.append(part[:n])
            part = part[n:]
    return lines


def text(d, x, y, s, fill):
    for c in s:
        d.text((x, y), c, font=F, fill=fill)
        x += F.getlength(c) + SPACE


def picture():
    cells = [[wrap(c, CHARS if k == 2 else 99) for k, c in enumerate(r)] for r in ROWS]
    # the last row of the first resident ends with a lone "。"
    cells[1][2] = wrap(ROWS[1][2], CHARS) + ["。"]
    tall = [PITCH * max(len(c) for c in r) + 2 for r in cells]
    w = sum(WIDE) + 8
    h = 4 + 24 + 22 + sum(tall) + 4
    im = Image.new("RGB", (w, h), (236, 238, 240))
    d = ImageDraw.Draw(im, "RGB")
    d.fontmode = "1"  # no smoothing: a pixel font
    x0, y = 4, 4
    for k in range(24):  # title band: blue gradient
        c = (70 + 4 * k, 130 + 3 * k, 220)
        d.line([(x0, y + k), (x0 + sum(WIDE), y + k)], fill=c)
    text(d, x0 + sum(WIDE) // 2 - 40, y + 3, TITLE, (10, 20, 60))
    y += 24
    x = x0
    for k, (hd, wd) in enumerate(zip(HEAD, WIDE)):
        for j in range(22):
            d.line([(x, y + j), (x + wd, y + j)], fill=(90 + 3 * j, 150 + 2 * j, 230))
        text(d, x + wd // 2 - len(hd) * 9, y + 3, hd, (10, 20, 60))
        x += wd
    y += 22
    tops = [y]
    for r, t in zip(cells, tall):
        x = x0
        for c, wd in zip(r, WIDE):
            for i, l in enumerate(c):
                text(d, x + 3, y + 1 + i * PITCH, l, (0, 0, 0))
            x += wd
        y += t
        tops.append(y)
    # rules: around, between columns, between rows (the second row's name cell spans its two times)
    d.rectangle([x0, 4 + 24, x0 + sum(WIDE), y], outline=(40, 40, 60))
    xs = [x0]
    for wd in WIDE:
        xs.append(xs[-1] + wd)
        d.line([(xs[-1], 28), (xs[-1], y)], fill=(40, 40, 60))
    d.line([(x0, tops[0]), (xs[-1], tops[0])], fill=(40, 40, 60))
    d.line([(x0, tops[1]), (xs[-1], tops[1])], fill=(40, 40, 60))
    d.line([(xs[1], tops[2]), (xs[-1], tops[2])], fill=(40, 40, 60))
    truth = [TITLE, "\t".join(HEAD)]
    for r in ROWS:
        truth.append("\t".join(c for c in r if c) + ("。" if r is ROWS[1] else ""))
    return im, "\n".join(truth), xs, tops


def gray(im):
    return np.asarray(im.convert("L")).astype(np.int16)


def no_rules(im, soft=False):
    """long dark runs, across and down, made the colour of the paper around them; soft: also their blurred edges
    (a capture shown enlarged), found with a lighter threshold and widened by one pixel to each side"""
    a = np.asarray(im).copy()
    g = gray(im)
    dark = g < 128
    h, w = dark.shape
    gone = np.zeros_like(dark)
    for y in range(h):
        run = 0
        for x in range(w + 1):
            if x < w and dark[y, x]:
                run += 1
                continue
            if run > 60:
                gone[y, x - run:x] = True
            run = 0
    for x in range(w):
        run = 0
        for y in range(h + 1):
            if y < h and dark[y, x]:
                run += 1
                continue
            if run > 60:
                gone[y - run:y, x] = True
            run = 0
    if soft:  # the blurred edge: a pixel beside a rule that is clearly darker than the paper
        edge = np.zeros_like(gone)
        edge[1:] |= gone[:-1]
        edge[:-1] |= gone[1:]
        edge[:, 1:] |= gone[:, :-1]
        edge[:, :-1] |= gone[:, 1:]
        gone |= edge & (g < 215)
    a[gone] = (236, 238, 240)
    return Image.fromarray(a)


def flat(im):
    """black print on white: every pixel darker than the middle of its own band of the picture"""
    g = gray(im)
    return Image.fromarray(np.where(g < 110, 0, 255).astype(np.uint8)).convert("RGB")


def spread(im, xs, tops, k=1.0):
    """each cell on its own, a blank line around it and no ruled lines (cells are taken inside their rules)"""
    pad = int(PITCH * k)
    xs = [int(x * k) for x in xs]
    ys = [int(y * k) for y in [4, 28] + tops]
    out = Image.new("RGB", (im.width + 2 * pad * len(xs), im.height + 2 * pad * len(ys)), (255, 255, 255))
    for j in range(len(ys) - 1):
        for i in range(len(xs) - 1):
            cell = im.crop((xs[i] + 2, ys[j] + 2, xs[i + 1] - 1, ys[j + 1] - 1))
            out.paste(cell, (xs[i] + 2 * pad * i + pad, ys[j] + 2 * pad * j + pad))
    return out


def scale(im, k, how):
    return im.resize((int(im.width * k), int(im.height * k)), how)


im, truth, xs, tops = picture()
ways = {
    "as_is": lambda p, k: p,
    "x2": lambda p, k: scale(p, 2, Image.LANCZOS),
    "x3": lambda p, k: scale(p, 3, Image.LANCZOS),
    "norules": lambda p, k: no_rules(p),
    "softrules": lambda p, k: no_rules(p, True),
    "softrules_x2": lambda p, k: scale(no_rules(p, True), 2, Image.LANCZOS),
    "norules_x2": lambda p, k: scale(no_rules(p), 2, Image.LANCZOS),
    "flat_norules_x2": lambda p, k: scale(flat(no_rules(p)), 2, Image.LANCZOS),
    "cells_x2": lambda p, k: scale(spread(p, xs, tops, k), 2, Image.LANCZOS),
    "cells_flat_x2": lambda p, k: scale(flat(spread(p, xs, tops, k)), 2, Image.LANCZOS),
}
captures = {
    "screen": (im, 1.0),  # a capture as it is
    "zoom150": (scale(im, 1.5, Image.BILINEAR), 1.5),  # the capture shown enlarged and captured again
}
for cname, (c, k) in captures.items():
    for wname, way in ways.items():
        if cname == "zoom150" and wname in ("x3",):
            continue
        name = f"rec_{cname}__{wname}"
        way(c, k).save(f"{out}/{name}.png")
        open(f"{out}/{name}.txt", "w", encoding="utf-8").write("0\n" + truth)


# single cells, for reading again on their own: the times (pixel font, wide spacing) and the header row
def crops(c, k):
    ys = [int(y * k) for y in [4, 28] + tops]
    xk = [int(x * k) for x in xs]
    got = {"time1": (xk[1], ys[2], xk[2], ys[3], "11:00"), "time3": (xk[1], ys[4], xk[2], ys[5], "17:00"),
           "head3": (xk[2], ys[1], xk[3], ys[2], "内容"), "head1": (xk[0], ys[1], xk[1], ys[2], "利用者名")}
    return {n: (c.crop((a + 2, b + 2, cc - 1, d - 1)), t) for n, (a, b, cc, d, t) in got.items()}


def pad(p, m=16, ground=None):
    g = ground or p.getpixel((1, 1))
    o = Image.new("RGB", (p.width + 2 * m, p.height + 2 * m), g)
    o.paste(p, (m, m))
    return o


def tighten(p):
    """the extra letter spacing taken out: blank columns between letters made one pixel wide"""
    a = np.asarray(p)
    ink = (gray(p) < 128).any(axis=0)
    keep, blank = [], 0
    for x, i in enumerate(ink):
        blank = 0 if i else blank + 1
        if blank <= 1:
            keep.append(x)
    return Image.fromarray(a[:, keep])


cellways = {
    "pad": lambda p: pad(p),
    "pad_x3n": lambda p: scale(pad(p), 3, Image.NEAREST),
    "pad_x3": lambda p: scale(pad(p), 3, Image.LANCZOS),
    "flat_pad_x3": lambda p: scale(pad(flat(p), ground=(255, 255, 255)), 3, Image.LANCZOS),
    "tight_pad_x3": lambda p: scale(pad(tighten(p)), 3, Image.LANCZOS),
}
import os
os.makedirs(out + "_cells", exist_ok=True)
for cname, (c, k) in captures.items():
    for n, (p, t) in crops(c, k).items():
        for wname, way in cellways.items():
            way(p).save(f"{out}_cells/cell_{cname}__{n}__{wname}.png")
            open(f"{out}_cells/cell_{cname}__{n}__{wname}.txt", "w", encoding="utf-8").write(t)
