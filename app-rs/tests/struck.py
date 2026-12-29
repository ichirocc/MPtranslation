"""Made-up pictures with words crossed out, and ones where nothing is, with the places of the
letters as a reader gives them: struck.py <folder> <font.ttc>. NAME.bgra (width, height, pixels),
NAME.tsv (line, x, y, w, h, letter), NAME.want (the letters that were crossed out)."""
import random
import struct
import sys
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

out, path = sys.argv[1], sys.argv[2]
TEXT = ["朝食後アムロジピン5mg1錠", "夕食後ロキソニン60mg2錠", "血圧138/82脈拍76", "入浴は中止してください",
        "水分をお茶200ml飲まれた", "一二三病棟の田中一二様", "ニコニコ体操コーナー三回", "日曜日目薬を一日二回",
        "王田里重量書類最重要事項", "夜間はトイレ誘導をする"]


def draw(size, how, seed, ground="white", blur=0.0):
    rnd = random.Random(seed)
    font = ImageFont.truetype(path, size)
    pitch = int(size * 1.8)
    im = Image.new("RGB", (size * 17, pitch * len(TEXT) + size), ground)
    d = ImageDraw.Draw(im)
    words, want = [], []
    for i, t in enumerate(TEXT):
        x, y = size, size // 2 + i * pitch
        at = []
        for c in t:
            w = font.getlength(c)
            d.text((x, y), c, font=font, fill=(35, 35, 40))
            at.append((x, w, c))
            words.append((i, x, y + size * 0.05, w, size * 0.95, c))
            x += w
        a = rnd.randrange(0, len(t) - 4)
        b = a + rnd.randrange(3, 5)
        x0, x1 = at[a][0] - size * 0.1, at[b][0] + at[b][1] + size * 0.05
        wide = max(1, size // 16)
        lean = lambda: rnd.uniform(-0.05, 0.05) * size
        mid = y + size * 0.52
        ink, marked = (40, 40, 60), True
        if how in ("double", "pale"):
            ink = ink if how == "double" else (70, 90, 170)
            for k in (-0.13, 0.13):
                d.line([(x0, mid + k * size + lean()), (x1, mid + k * size + lean())], fill=ink, width=wide)
        elif how == "red":
            d.line([(x0, mid + lean()), (x1, mid + lean())], fill=(215, 30, 40), width=wide + 1)
        elif how == "single":
            d.line([(x0, mid + lean()), (x1, mid + lean())], fill=ink, width=wide)
        elif how == "black":
            d.rectangle([x0, y, x1, y + size], fill=(25, 25, 30))
        else:
            marked = False
            if how == "under":
                d.line([(x0, y + size * 1.08), (x1, y + size * 1.08)], fill=(215, 30, 40), width=wide + 1)
            elif how == "marker":
                over = Image.new("RGB", im.size, "white")
                ImageDraw.Draw(over).rectangle([x0, y, x1, y + size], fill=(255, 170, 200) if i % 2 else (255, 245, 120))
                im = ImageChops.multiply(im, over)
                d = ImageDraw.Draw(im)
            elif how == "ruled":
                for r in (y - size * 0.3, y + size * 1.3):
                    d.line([(size * 0.3, r), (size * 16.5, r)], fill="black", width=2)
            elif how == "notebook":
                d.line([(0, y + size * 0.95), (size * 17, y + size * 0.95)], fill=(150, 170, 210), width=wide)
        if marked:
            want.append("".join(c for _, _, c in at[a:b + 1]))
    if blur:
        im = im.filter(ImageFilter.GaussianBlur(blur))
    return im, words, want


for how in ("double", "pale", "red", "single", "black", "plain", "under", "marker", "ruled", "notebook"):
    for size in (16, 24, 40):
        for seed, ground, blur in ((1, "white", 0), (2, (238, 230, 205), size / 40)):
            im, words, want = draw(size, how, seed, ground, blur=blur)
            name = f"{out}/{how}_{size}_{seed}"
            im.convert("RGB").save(name + ".png")
            b = im.convert("RGBA").tobytes("raw", "BGRA")
            open(name + ".bgra", "wb").write(struct.pack("<II", *im.size) + b)
            open(name + ".tsv", "w", encoding="utf-8").write("\n".join("\t".join(map(str, w)) for w in words))
            open(name + ".want", "w", encoding="utf-8").write("\n".join(want))
