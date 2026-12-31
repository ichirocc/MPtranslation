"""A made-up month of shifts whose signs are half-width kana (Dﾃ, Pｼ).
shifts.py <folder> <font>...; <name>.txt beside each picture: the least percent, the text"""
import random, sys, unicodedata
from PIL import Image, ImageDraw, ImageFilter, ImageFont

SIGNS = ["休", "Pｼ", "Dﾃ", "A4", "Aｱ", "Pﾅ", "Cｵ", "Cｱ", "B4", "有", "Cｳ", "B1"]
HEAD, NOTE = "1月の勤務表", "変更は主任に伝えてください。"
NAMES = ["山田", "佐藤", "鈴木", "田中", "高橋", "伊藤", "渡辺", "中村"]


def rows_of(days, people, seed):
    r = random.Random(seed)
    names = [NAMES[i % len(NAMES)] for i in range(people)]
    return [["氏名"] + [str(d + 1) for d in range(days)]] + [[n] + [r.choice(SIGNS) for _ in range(days)] for n in names]


def table(font, size, rows):
    """With a heading above and a note below."""
    f = ImageFont.truetype(font, size)
    first, w, h = int(size * 3.2), int(size * 2.1), int(size * 1.8)
    top = int(size * 2.6)
    im = Image.new("RGB", (first + w * (len(rows[0]) - 1) + 40, h * len(rows) + 2 * top), "white")
    d = ImageDraw.Draw(im)
    d.text((20, size * 0.8), HEAD, font=f, fill="black")
    d.text((20, top + h * len(rows) + size * 0.8), NOTE, font=f, fill="black")
    for y, row in enumerate(rows):
        for x, c in enumerate(row):
            l = 20 + (first + w * (x - 1) if x else 0)
            cw = w if x else first
            d.rectangle([l, top + y * h, l + cw, top + (y + 1) * h], outline="black",
                        fill=(255, 235, 190) if c == "休" else "white")
            d.text((l + (cw - f.getlength(c)) / 2, top + y * h + size * 0.35), c, font=f, fill="black")
    return im


def cases(fonts):
    for n, font in enumerate(fonts):
        # 32 and a month of 20 people (16) were measured too: docs/picture-translation.md 2c
        for size, how, least in ((12, "", 50), (12, "_photo", 40), (14, "_photo", 70), (14, "", 85), (18, "", 95), (18, "_photo", 90), (18, "_90", 95), (24, "_photo", 90)):
            yield f"shift{n}_{size}{how}", font, size, rows_of(14, 8, 10 * n + size), how, least


if __name__ == "__main__":
    out, fonts = sys.argv[1], sys.argv[2:]
    for name, font, size, rows, how, least in cases(fonts):
        im = table(font, size, rows)
        if how == "_photo":
            im = im.rotate(1.2, Image.BICUBIC, True, fillcolor=(120, 115, 110)).filter(ImageFilter.GaussianBlur(size / 26))
        elif how:
            im = im.rotate(int(how[1:]), expand=True)
        im.save(f"{out}/{name}.png")
        text = "\n".join([HEAD] + ["\t".join(r) for r in rows] + [NOTE])
        open(f"{out}/{name}.txt", "w", encoding="utf-8").write(f"{least}\n" + unicodedata.normalize("NFKC", text))
