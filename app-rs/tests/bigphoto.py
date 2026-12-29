"""Whole pages by hand in a large photograph (3000 x 4000), for `ppocr::tests::reads`.
python tests/bigphoto.py <folder> <font> [<font> ...]; the texts are made up."""
import random
import struct
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROWS = ["12/24 夜勤の申し送り", "朝食後の薬は飲めました。", "昼から37.4℃の熱があります。", "水分を多めにとってください。",
        "夜間はトイレに2回起きました。", "血圧 138/82 脈 76", "右足のむくみが強いです。", "入浴は中止にしました。",
        "家族に電話で伝えました。", "お茶を150ml飲みました。", "便は3日出ていません。", "明日10時に受診します。"]
out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
for n, path in enumerate(sys.argv[2:]):
    for size in (18, 22, 28, 36):
        r = random.Random(size + n)
        im = Image.new("RGB", (3000, 4000), (238, 236, 228))
        d = ImageDraw.Draw(im)
        f = ImageFont.truetype(path, size)
        gap = int(size * 2.1)
        want = []
        for i in range(12):
            y = 160 + i * gap
            d.line([(120, y + int(size * 1.35)), (2880, y + int(size * 1.35))], fill=(160, 185, 215), width=3)
            x, t = 160 + r.randrange(40), ROWS[i]
            for c in t:
                d.text((x, y + r.uniform(-.05, .05) * size), c, font=f, fill=(45, 45, 60))
                x += f.getlength(c) + r.uniform(0, .06) * size
            want.append(t)
        im = im.filter(ImageFilter.GaussianBlur(1.2))
        name = f"hand{n}_{size}"
        im.save(out / f"{name}.png")
        (out / f"{name}.bgra").write_bytes(struct.pack("<II", *im.size) + im.convert("RGBA").tobytes("raw", "BGRA"))
        (out / f"{name}.txt").write_text("0\n" + "\n".join(want), encoding="utf8")
