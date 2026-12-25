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


# ===== a "case history" screen of the same program (made up): selected row on blue, a block of vital-sign
# fields with labels, empty boxes and units, a red note, time boxes split into hour and minute, staff number
# and name, half-width kana inside the note, a note cut off at the bottom of its cell =====
ORA, YEL, GRID, BLUEROW = (235, 120, 50), (250, 225, 110), (120, 130, 170), (60, 140, 235)


def case():
    W, H = 1100, 640
    im = Image.new("RGB", (W, H), (236, 238, 230))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"
    f = lambda s: ImageFont.truetype(path, s)

    def t(xy, s, size=15, fill="black"):
        d.text(xy, s, font=f(size), fill=fill)

    d.rectangle([0, 0, W, 20], fill=ORA)
    t((W // 2 - 70, 2), "日々の暮らしの記録", 15, "white")
    cols = [("記録日", 0, 80), ("実日時", 80, 160), ("生活リズム", 160, 250), ("データ", 250, 420), ("その時の様子", 420, 880),
            ("記録者", 880, 1040), ("日報", 1040, 1100)]
    for name, a, b in cols:
        d.rectangle([a, 20, b, 40], fill=ORA, outline=(150, 70, 30))
        t((a + 6, 22), name, 14, "white")
    rows = [
        ("12/ 3", "06", "45", "起床", [], "朝、自分で靴下を履かれる。足の指に赤みがないか確認し、看護師に伝える。", "black", ("004417", "見本　太郎"), True, 70),
        ("", "09", "30", "健康状態", [("体温", "36.5", "℃"), ("血圧(高/低)", "", ""), ("", "128/76", "mmHg"), ("SpO2", "97", "%"),
                                    ("血糖値", "", "mg/dl"), ("脈拍", "", "回/分")],
         "看護師より左足の小指の皮膚が乾燥していると連絡あり。保湿クリームを塗布し、ｶﾞｰｾﾞで保護する。入浴時に観察していく。", (210, 30, 30),
         ("013350", "例山　花代"), False, 160),
        ("12/ 4", "08", "00", "申し送り", [], "申し送り\n新しい車いすに変わっています。古い車いすは倉庫に戻しています。", "black", ("m.tanaka", "田中　例子"), False, 90),
        ("", "13", "15", "活動", [], "午後の体操に参加される。腕を上げる体操は痛みなくできている。歩く体操は途中で休みながら最後まで参加される。終わったあとお茶を一杯飲まれる。部屋に戻ってからは窓の外を見ながら歌を口ずさんでいる。", "black",
         ("004417", "見本　太郎"), False, 72),   # four lines of text, the cell shows three and a half
        ("12/ 5", "18", "15", "服薬", [], "ﾋﾞﾀﾐﾝ剤を1錠内服する。", "black", ("021904", "試験　一子"), False, 70),
    ]
    y = 40
    truth = ["日々の暮らしの記録", "\t".join(c[0] for c in cols)]
    for date, hh, mm, rhythm, data, note, ink, (sid, sname), selected, h in rows:
        if selected:
            d.rectangle([0, y, W, y + h], fill=BLUEROW)
        for x in [80, 160, 250, 420, 880, 1040]:
            d.line([(x, y), (x, y + h)], fill=GRID)
        d.line([(0, y + h), (W, y + h)], fill=GRID)
        if date:
            t((8, y + 4), date, 14)
        t((120, y + 4), date or "", 14) if False else None
        d.ellipse([84, y + 24, 98, y + 38], fill=(150, 190, 240), outline=(40, 90, 200))
        d.rectangle([102, y + 22, 156, y + 42], fill=(215, 220, 235), outline=GRID)
        t((106, y + 24), hh, 16)
        d.line([(127, y + 24), (127, y + 40)], fill=GRID)
        t((131, y + 24), mm, 16)
        d.rectangle([110, y + 48, 124, y + 62], outline="black", fill="white") if h > 64 else None
        for k, part in enumerate([rhythm[i:i + 5] for i in range(0, len(rhythm), 5)]):
            t((164, y + 4 + k * 18), part, 14)
        for k, (lab, v, unit) in enumerate(data):
            yy = y + 4 + k * 25
            t((254, yy), lab, 13)
            if lab.startswith("血圧"):
                continue
            d.rectangle([330, yy - 1, 372, yy + 18], fill="white", outline=GRID)
            t((334, yy + 1), v, 13)
            t((376, yy + 1), unit, 13)
        d.rectangle([424, y + 4, 432, y + h - 6], fill=YEL)
        # the note, wrapped hard at the cell edge, cut off at the bottom of its cell
        lines = []
        for part in note.split("\n"):
            while part:
                n = 1
                while n < len(part) and f(15).getlength(part[:n + 1]) <= 440:
                    n += 1
                lines.append(part[:n])
                part = part[n:]
        layer = Image.new("RGB", (450, len(lines) * 18 + 4), BLUEROW if selected else (236, 238, 230))
        ld = ImageDraw.Draw(layer)
        ld.fontmode = "1"
        for k, l in enumerate(lines):
            ld.text((0, k * 18), l, font=f(15), fill=ink)
        shown = layer.crop((0, 0, 450, min(layer.height, h - 6)))
        im.paste(shown, (436, y + 3))
        full = [l for k, l in enumerate(lines) if (k + 1) * 18 <= h - 6]
        d.rectangle([884, y + 4, 1036, y + 24], fill="white", outline=GRID)
        t((888, y + 6), sid, 14)
        t((888, y + 30), sname, 14)
        d.rectangle([1062, y + 22, 1078, y + 38], outline=(200, 40, 40))
        cells = [c for c in [date, f"{hh}:{mm}", rhythm] if c]
        for lab, v, unit in data:
            cells += [c for c in (lab, v, unit) if c]
        cells += ["".join(full), sid, sname]
        truth.append("\t".join(cells))
        y += h
    return im, "\n".join(truth)


def photo(im, seed=1):
    """a phone photo of the monitor: seen a little from below, moire, uneven light, blur, JPEG"""
    import io
    rng = np.random.default_rng(seed)
    a = np.asarray(scale(im, 2, Image.NEAREST)).astype(np.float32)
    h, w = a.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w]
    a *= (0.88 + 0.12 * np.sin(xx / 2.3) * np.sin(yy / 2.9))[..., None] * 0.15 + 0.85 + 0.15 * (yy / h)[..., None]
    a += rng.normal(0, 4, a.shape)
    p = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    p = p.transform(p.size, Image.QUAD, (int(w * 0.02), 0, 0, h, w, h, int(w * 0.98), 0), Image.BILINEAR)
    from PIL import ImageFilter
    p = p.filter(ImageFilter.GaussianBlur(0.9))
    b = io.BytesIO()
    p.save(b, "JPEG", quality=80)
    return Image.open(io.BytesIO(b.getvalue())).convert("RGB")


cim, ctruth = case()
for cname, c in {"shot": cim, "zoom150": scale(cim, 1.5, Image.BILINEAR), "photo": photo(cim)}.items():
    for wname, way in {"as_is": lambda p: p, "softrules": lambda p: no_rules(p, True)}.items():
        name = f"case_{cname}__{wname}"
        way(c).save(f"{out}/{name}.png")
        open(f"{out}/{name}.txt", "w", encoding="utf-8").write("0\n" + ctruth)
# the split time boxes of the case screen, read on their own (as the cells above)
for k, (y, want) in enumerate([(40, "06:45"), (40 + 70 + 160 + 90, "13:15")]):
    box = cim.crop((100, y + 20, 158, y + 44))
    for wname, way in cellways.items():
        way(box).save(f"{out}_cells/cell_case__time{k}__{wname}.png")
        open(f"{out}_cells/cell_case__time{k}__{wname}.txt", "w", encoding="utf-8").write(want)
