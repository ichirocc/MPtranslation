"""Trial only: a translation drawn back onto the picture of a table, where the Japanese
stood. The cells come from the ruled lines, the old text is covered in the colour of the
paper around it (the ruled lines are kept), the translation is fitted into the cell:
first smaller, then wrapped, and never below a least size (then it is cut with … and the
whole text is shown beside). overlay_demo.py <table picture> <font> <out.png> <lang>"""
import sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

src, FONT, out, lang = sys.argv[1:5]
NE = {"時刻": "समय", "内容": "विवरण", "担当": "जिम्मेवार",
      "朝食後 アムロジピン5mg 1錠": "बिहानको खाना पछि Amlodipine 5mg 1 चक्की",
      "昼食後 マグミット330mg 2錠": "दिउँसोको खाना पछि Magmitt 330mg 2 चक्की",
      "血圧 138/82 脈 76": "रक्तचाप 138/82, नाडी 76",
      "夕食後 ロキソプロフェン60mg": "बेलुकाको खाना पछि Loxoprofen 60mg",
      "眠前 ブロチゾラム0.25mg": "सुत्नु अघि Brotizolam 0.25mg"}
VI = {"時刻": "Giờ", "内容": "Nội dung", "担当": "Phụ trách",
      "朝食後 アムロジピン5mg 1錠": "Sau bữa sáng: Amlodipine 5mg, 1 viên",
      "昼食後 マグミット330mg 2錠": "Sau bữa trưa: Magmitt 330mg, 2 viên",
      "血圧 138/82 脈 76": "Huyết áp 138/82, mạch 76",
      "夕食後 ロキソプロフェン60mg": "Sau bữa tối: Loxoprofen 60mg",
      "眠前 ブロチゾラム0.25mg": "Trước khi ngủ: Brotizolam 0.25mg"}
ROWS = [["時刻", "内容", "担当"], ["7:30", "朝食後 アムロジピン5mg 1錠", "山田"], ["12:00", "昼食後 マグミット330mg 2錠", "佐藤"],
        ["15:00", "血圧 138/82 脈 76", "鈴木"], ["18:00", "夕食後 ロキソプロフェン60mg", "田中"], ["21:00", "眠前 ブロチゾラム0.25mg", "高橋"]]
tr = NE if lang == "ne" else VI

im = Image.open(src).convert("RGB")
a = np.asarray(im).copy()
dark = a.mean(2) < 128
rule = np.zeros_like(dark)
rule[dark.mean(1) > 0.5] = True
rule[:, dark.mean(0) > 0.5] = True
rule &= dark


def bands(idx):
    out, s = [], None
    for i, v in enumerate(idx):
        s = v if s is None else s
        if i + 1 == len(idx) or idx[i + 1] != v + 1:
            out.append((s, v)); s = None
    return out


hb, vb = bands(np.where(dark.mean(1) > 0.5)[0]), bands(np.where(dark.mean(0) > 0.5)[0])
draw_after = []
for r in range(len(hb) - 1):
    for c in range(len(vb) - 1):
        x0, y0, x1, y1 = vb[c][1] + 1, hb[r][1] + 1, vb[c + 1][0], hb[r + 1][0]
        t = tr.get(ROWS[r][c])
        if not t:
            continue  # numbers and names stay as they are
        cell = (dark & ~rule)[y0:y1, x0:x1]
        ys, xs = np.where(cell)
        if not len(ys):
            continue
        # the paper's colour: the median of the cell where there is no ink
        paper = np.median(a[y0:y1, x0:x1][~cell], axis=0)
        bx0, by0, bx1, by1 = x0 + xs.min() - 2, y0 + ys.min() - 2, x0 + xs.max() + 3, y0 + ys.max() + 3
        region = a[by0:by1, bx0:bx1]
        keep = rule[by0:by1, bx0:bx1]
        region[~keep] = paper
        draw_after.append(((x0 + 4, y0 + 2, x1 - 4, y1 - 2), t, ys.max() - ys.min() + 1, c, r == 0))

im = Image.fromarray(a)
d = ImageDraw.Draw(im)


def wrap(t, f, w):
    lines, cur = [], ""
    for word in t.split(" "):
        n = (cur + " " + word).strip()
        if f.getlength(n) <= w or not cur:
            cur = n
        else:
            lines.append(cur); cur = word
    return lines + [cur]


def fitted(box, t, h):
    """the largest size from the source's height down that fits the cell"""
    x0, y0, x1, y1 = box
    w, H = x1 - x0, y1 - y0
    size, least = int(h), max(10, int(h * 0.55))
    while size > least:
        f = ImageFont.truetype(FONT, size)
        ls = wrap(t, f, w)
        if len(ls) * int(size * 1.25) <= H and all(f.getlength(l) <= w for l in ls):
            break
        size -= 1
    return size


# one size for a column of a table (the header apart): sizes that jump look like emphasis
col = {}
for box, t, h, c, head in draw_after:
    k = (c, head)
    col[k] = min(col.get(k, 999), fitted(box, t, h))
for (x0, y0, x1, y1), t, h, c, head in draw_after:
    w, H = x1 - x0, y1 - y0
    size = col[(c, head)]
    least = max(10, int(h * 0.55))
    while True:
        f = ImageFont.truetype(FONT, size)
        lines = wrap(t, f, w)
        lh = int(size * 1.25)
        if (len(lines) * lh <= H and all(f.getlength(l) <= w for l in lines)) or size <= least:
            break
        size -= 1
    if len(lines) * lh > H:  # still too long at the least size: cut, and mark it
        keep = max(1, H // lh)
        lines = lines[:keep]
        lines[-1] = lines[-1].rstrip() + "…"
        d.rectangle([x0 - 3, y0 - 1, x1 + 3, y1 + 1], outline=(230, 120, 0), width=2)
    top = y0 + (H - len(lines) * lh) // 2
    for i, l in enumerate(lines):
        d.text((x0, top + i * lh), l, font=f, fill=(20, 20, 20))
im.save(out)
