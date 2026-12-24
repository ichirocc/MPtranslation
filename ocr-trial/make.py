"""Made-up pictures for a trial of the Windows reader (no real records): tables with ruled
lines, ruled forms, cells of uneven height, two columns of uneven lines, a screen capture,
characters that look alike. Each picture also in the ways it could be prepared before
reading. make.py <out folder> <font> [<ui font>]; writes truth.json beside the pictures."""
import json, os, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageOps

out, FONT = sys.argv[1], sys.argv[2]
UI = sys.argv[3] if len(sys.argv) > 3 and os.path.exists(sys.argv[3]) else FONT
os.makedirs(out, exist_ok=True)
truth = {}

ROWS = [
    ["時刻", "内容", "担当"],
    ["7:30", "朝食後 アムロジピン5mg 1錠", "山田"],
    ["12:00", "昼食後 マグミット330mg 2錠", "佐藤"],
    ["15:00", "血圧 138/82 脈 76", "鈴木"],
    ["18:00", "夕食後 ロキソプロフェン60mg", "田中"],
    ["21:00", "眠前 ブロチゾラム0.25mg", "高橋"],
]


def font(size, ui=False):
    return ImageFont.truetype(UI if ui else FONT, size)


def table(rows, size=26, vlines=True, hlines=True, uneven=False):
    f = font(size)
    widths = [max(int(f.getlength(l)) for r in rows for l in r[c].split("\n")) + size for c in range(len(rows[0]))]
    heights = [int(size * 1.8) * max(len(c.split("\n")) for c in r) for r in rows]
    W, H = sum(widths) + 41, sum(heights) + 41
    im = Image.new("RGB", (W, H), "white")
    d = ImageDraw.Draw(im)
    y = 20
    for r, h in zip(rows, heights):
        x = 20
        for c, w in zip(r, widths):
            n = len(c.split("\n"))
            # uneven: a one-line cell beside a taller one is centred in it
            top = y + (h - n * int(size * 1.8)) // 2 if uneven else y
            for k, l in enumerate(c.split("\n")):
                d.text((x + size // 2, top + int(size * 0.35) + k * int(size * 1.8)), l, font=f, fill="black")
            x += w
        y += h
    ys = [20] + list(np.cumsum(heights) + 20)
    xs = [20] + list(np.cumsum(widths) + 20)
    if hlines:
        for yy in ys:
            d.line([(20, yy), (xs[-1], yy)], fill="black", width=2)
    if vlines:
        for xx in xs:
            d.line([(xx, 20), (xx, ys[-1])], fill="black", width=2)
    return im


def lines_page(lines, size=28, ground="white", ink="black"):
    f = font(size)
    W = max(int(f.getlength(l)) for l in lines) + 2 * size
    im = Image.new("RGB", (W, int(size * 1.7 * len(lines)) + size), ground)
    d = ImageDraw.Draw(im)
    for i, l in enumerate(lines):
        d.text((size, size // 2 + i * size * 1.7), l, font=f, fill=ink)
    return im


def two_columns():
    left = ["入浴は中止です。", "体調の悪い方は", "職員へ伝えて", "ください。"]
    right = ["明日の朝食は", "7時30分から", "です。食後に", "体温を測ります。", "水分を多めに。"]
    fl, fr = font(26), font(22)
    im = Image.new("RGB", (760, 400), "white")
    d = ImageDraw.Draw(im)
    for i, l in enumerate(left):
        d.text((30, 30 + i * 62), l, font=fl, fill="black")
    for i, l in enumerate(right):
        d.text((400, 52 + i * 47), l, font=fr, fill="black")
    return im, [[l] for l in left] + [[l] for l in right]


def screen():
    """like a capture of a care-record screen at 100%: small text, coloured bands"""
    f, fs = font(14, True), font(12, True)
    im = Image.new("RGB", (560, 250), (245, 246, 248))
    d = ImageDraw.Draw(im)
    d.rectangle([0, 0, 560, 30], fill=(40, 70, 130))
    d.text((10, 7), "記録入力 - 2号室", font=f, fill="white")
    rows = [["体温", "36.8℃"], ["SpO2", "97%"], ["入浴", "中止"], ["食事量", "主食8割 副食5割"], ["備考", "夕方より咳あり"]]
    for i, (k, v) in enumerate(rows):
        y = 44 + i * 36
        if i == 2:
            d.rectangle([6, y - 5, 554, y + 22], fill=(255, 243, 190))
        d.text((16, y), k, font=f, fill=(110, 110, 110))
        d.text((140, y), v, font=f, fill=(20, 20, 20))
    d.text((16, 228), "最終更新 12/24 8:30", font=fs, fill=(150, 150, 150))
    return im, [["記録入力 - 2号室"]] + [[k, v] for k, v in rows] + [["最終更新 12/24 8:30"]]


LOOK = ["ロキソニン 1日3回 毎食後", "O型 0.5mg 10mL", "カリウム 夕方 タオル", "二回 ニフェジピン 口腔ケア",
        "長音ー 漢数字一 1回", "140/90 36.8 8:30 0.25"]


def scale(im, k):
    return im.resize((int(im.width * k), int(im.height * k)), Image.BICUBIC)


def ruling(im):
    """rows and columns that are ruled lines (mostly dark across)"""
    g = np.asarray(im.convert("L")) < 128
    return np.where(g.mean(1) > 0.5)[0], np.where(g.mean(0) > 0.5)[0], g


def no_lines(im):
    rr, cc, g = ruling(im)
    a = np.asarray(im.convert("RGB")).copy()
    for r in rr:
        a[r, g[r]] = 255
    for c in cc:
        a[g[:, c], c] = 255
    return Image.fromarray(a)


def bands(idx):
    out, start = [], None
    for i, v in enumerate(idx):
        if start is None:
            start = v
        if i + 1 == len(idx) or idx[i + 1] != v + 1:
            out.append((start, v))
            start = None
    return out


def cells(im):
    rr, cc, _ = ruling(im)
    hb, vb = bands(rr), bands(cc)
    res = []
    for r in range(len(hb) - 1):
        for c in range(len(vb) - 1):
            box = (vb[c][1] + 3, hb[r][1] + 3, vb[c + 1][0] - 2, hb[r + 1][0] - 2)
            crop = im.crop(box)
            pad = Image.new("RGB", (crop.width + 40, crop.height + 40), "white")
            pad.paste(crop, (20, 20))
            res.append((r, c, scale(pad, 2)))
    return res


def save(name, im, rows, ways):
    truth[name] = rows
    for way, pic in ways.items():
        pic.save(f"{out}/{name}__{way}.png")


def table_ways(im, grid=True):
    w = {"raw": im, "x2": scale(im, 2), "nolines": no_lines(im), "nolines_x2": scale(no_lines(im), 2)}
    if grid:
        for r, c, p in cells(im):
            w[f"cell_r{r}_c{c}"] = p
    return w


save("table", t := table(ROWS), ROWS, table_ways(t))
save("form", t := table(ROWS, vlines=False), ROWS, table_ways(t, grid=False))
UNEVEN = [r[:] for r in ROWS]
UNEVEN[1][1] = "朝食後\nアムロジピン5mg 1錠"
UNEVEN[4][1] = "夕食後\nロキソプロフェン60mg\n痛む時のみ"
save("uneven", t := table(UNEVEN, uneven=True), UNEVEN, table_ways(t))
im, rows = two_columns()
save("columns", im, rows, {"raw": im, "x2": scale(im, 2),
                           "split_l": im.crop((0, 0, 380, im.height)), "split_r": im.crop((380, 0, im.width, im.height))})
im, rows = screen()
save("screen", im, rows, {"raw": im, "x2": scale(im, 2), "x3": scale(im, 3),
                          "gray_x2": scale(ImageOps.autocontrast(im.convert("L"), cutoff=1).convert("RGB"), 2)})
im = lines_page(LOOK)
save("look", im, [[l] for l in LOOK], {"raw": im, "x2": scale(im, 2), "x3": scale(im, 3)})
im = lines_page(LOOK, size=13)
save("looksmall", im, [[l] for l in LOOK], {"raw": im, "x2": scale(im, 2), "x3": scale(im, 3)})
# a made-up newspaper column: vertical lines, two tiers, a picture in the first tier
ART1 = ["市内の介護施設で", "二十四日、冬の感", "染症に備える研修", "が開かれた。職員", "約四十人が参加し", "手洗いと換気の手", "順を確かめた。"]
ART2 = ["施設長は「利用者", "の体調の変化に早", "く気づくことが大", "切だ」と話した。", "次回は一月十日に", "開く予定という。"]


def vertical(tiers, size=24, gap=10, pic_cols=2):
    f = font(size)
    pitch, colw = size + 2, size + gap
    hmax = max(len(l) for t in tiers for l in t)
    W = colw * max(len(t) for t in tiers) + 60 + pic_cols * colw
    tierh = hmax * pitch + 30
    im = Image.new("RGB", (W, tierh * len(tiers) + 40), "white")
    d = ImageDraw.Draw(im)
    rows = []
    for ti, lines in enumerate(tiers):
        top = 20 + ti * tierh
        if ti:
            d.line([(10, top - 10), (W - 10, top - 10)], fill="black", width=2)
        x = W - 30 - colw
        for ci, l in enumerate(lines):
            short = ti == 0 and ci >= len(lines) - pic_cols  # beside the picture
            for k, ch in enumerate(l):
                ch = {"「": "﹁", "」": "﹂"}.get(ch, ch)  # the vertical forms
                d.text((x, top + k * pitch), ch, font=f, fill="black")
            rows.append([l])
            x -= colw
        if ti == 0:
            d.rectangle([20, top, 20 + pic_cols * colw, top + tierh // 2], fill=(150, 150, 150))
    return im, rows


def restack(im):
    """vertical lines cut out character by character and laid side by side, column by
    column from the right, tier by tier from the top: a horizontal page for the reader"""
    g = np.asarray(im.convert("L")) < 110
    rule = np.where(g.mean(1) > 0.5)[0]
    rb = bands(rule)
    lines = []
    for y0, y1 in zip([0] + [b[1] + 1 for b in rb], [b[0] for b in rb] + [g.shape[0]]):
        t = g[y0:y1]
        cols = bands(np.where(t.any(0))[0])
        for x0, x1 in reversed(cols):
            if x1 - x0 < 8:
                continue
            s = t[:, x0:x1 + 1]
            ink = np.where(s.any(1))[0]
            if not len(ink):
                continue
            w = x1 - x0 + 1
            runs = bands(ink)
            # characters: ink grouped while it stays within one character's height
            chars, a = [], runs[0][0]
            b = runs[0][1]
            for r in runs[1:]:
                if r[1] - a < w * 1.05:
                    b = r[1]
                else:
                    chars.append((a, b)); a, b = r
            chars.append((a, b))
            lines.append([im.crop((x0, y0 + c0, x1 + 1, y0 + c1 + 1)) for c0, c1 in chars])
    lines = [l for l in lines if len(l) > 1]  # the grey picture is one block
    size = max(c.width for l in lines for c in l)
    W = max(len(l) for l in lines) * (size + 4) + 40
    page = Image.new("RGB", (W, len(lines) * int(size * 1.8) + 40), "white")
    for i, l in enumerate(lines):
        x = 20
        for c in l:
            page.paste(c, (x, 20 + i * int(size * 1.8) + (size - c.height) // 2)); x += size + 4
    return page


im, rows = vertical([ART1, ART2])
st = restack(im)
save("paper", im, rows, {"raw": im, "x2": scale(im, 2), "restack": st, "restack_x2": scale(st, 2)})
# a page of a notebook written by hand: fonts that look handwritten, each character a
# little turned, larger or smaller, off the line (real handwriting is harder than this)
HAND = ["12/24 申し送り", "朝食後の薬は飲めました。", "昼から37.4℃の熱あり。", "水分を多めにとってください。", "夜間はトイレ2回。"]


def notebook(lines, path, size=34, seed=3):
    rnd = np.random.default_rng(seed)
    f = ImageFont.truetype(path, size)
    gap = int(size * 1.9)
    im = Image.new("RGB", (int(size * 17), gap * (len(lines) + 1)), (252, 252, 246))
    d = ImageDraw.Draw(im)
    for i in range(1, len(lines) + 1):
        d.line([(0, i * gap + 6), (im.width, i * gap + 6)], fill=(150, 180, 220), width=2)
    for i, l in enumerate(lines):
        x, y = size * 0.6, i * gap + gap * 0.35 + rnd.normal(0, 2)
        for ch in l:
            k = size * rnd.uniform(0.9, 1.1)
            g = Image.new("L", (int(k * 1.6), int(k * 1.6)), 0)
            ImageDraw.Draw(g).text((k * 0.3, k * 0.2), ch, font=ImageFont.truetype(path, int(k)), fill=255)
            g = g.rotate(rnd.normal(0, 4), resample=Image.BICUBIC)
            im.paste((40, 40, 60), (int(x), int(y + rnd.normal(0, 1.5))), g)
            x += f.getlength(ch) * rnd.uniform(0.95, 1.1)
            y += rnd.normal(0, 0.6)
    return im


for i, path in enumerate(os.environ.get("HANDFONTS", "").split(";")):
    if path and os.path.exists(path):
        im = notebook(HAND, path)
        save(f"hand{i}", im, [[l] for l in HAND], {"raw": im, "x2": scale(im, 2)})
json.dump(truth, open(f"{out}/truth.json", "w", encoding="utf-8"), ensure_ascii=False, indent=1)
print(len(os.listdir(out)), "files")
