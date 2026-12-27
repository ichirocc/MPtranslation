"""A made-up month of shifts whose signs are half-width kana (Dﾃ, Pｼ): the table, and each sign by itself.
shifts.py <folder for the tables> <folder for the signs> <font>..."""
import random, sys, unicodedata
from PIL import Image, ImageDraw, ImageFilter, ImageFont

SIGNS = ["休", "Pｼ", "Dﾃ", "A4", "Aｱ", "Pﾅ", "Cｵ", "Cｱ", "B4", "有", "Cｳ", "B1"]
NAMES = ["山田", "佐藤", "鈴木", "田中", "高橋", "伊藤", "渡辺", "中村"]


def table(font, size, days, seed):
    r = random.Random(seed)
    f = ImageFont.truetype(font, size)
    rows = [["氏名"] + [str(d + 1) for d in range(days)]]
    rows += [[n] + [r.choice(SIGNS) for _ in range(days)] for n in NAMES]
    first, w, h = int(size * 3.2), int(size * 2.1), int(size * 1.8)
    im = Image.new("RGB", (first + w * days + 40, h * len(rows) + 40), "white")
    d = ImageDraw.Draw(im)
    for y, row in enumerate(rows):
        for x, c in enumerate(row):
            l = 20 + (first + w * (x - 1) if x else 0)
            cw = w if x else first
            d.rectangle([l, 20 + y * h, l + cw, 20 + (y + 1) * h], outline="black",
                        fill=(255, 235, 190) if c == "休" else "white")
            d.text((l + (cw - f.getlength(c)) / 2, 20 + y * h + size * 0.35), c, font=f, fill="black")
    return im, rows


if __name__ == "__main__":
    tables, signs, fonts = sys.argv[1], sys.argv[2], sys.argv[3:]
    for n, font in enumerate(fonts):
        for size in (14, 20, 32):
            im, rows = table(font, size, 14, 10 * n + size)
            for photo in (0, 1):
                name = f"shift{n}_{size}" + ("_photo" if photo else "")
                pic = im
                if photo:
                    pic = im.rotate(1.2, Image.BICUBIC, True, fillcolor=(120, 115, 110)).filter(ImageFilter.GaussianBlur(size / 26))
                pic.save(f"{tables}/{name}.png")
                open(f"{tables}/{name}.txt", "w", encoding="utf-8").write(unicodedata.normalize("NFKC", "0\n" + "\n".join("\t".join(r) for r in rows)))
        for i, s in enumerate(SIGNS):
            for way in ("one", "three", "text"):
                f = ImageFont.truetype(font, 48)
                t = {"one": s, "three": f"{s} {s} {s}", "text": f"勤務は{s}です"}[way]
                im = Image.new("L", (int(f.getlength(t)) + 60, 110), 255)
                ImageDraw.Draw(im).text((30, 30), t, font=f, fill=0)
                im.convert("RGB").save(f"{signs}/s{n}_{i:02}_{way}.png")
