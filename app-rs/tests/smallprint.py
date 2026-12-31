"""Small print in a large photograph (4000 x 3000), for `ppocr::tests::reads`: the texts are made up.
python tests/smallprint.py <folder> <font>; NAME.print holds the height of the letters."""
import struct
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROWS = ["12/24 夜勤の申し送り", "朝食後の薬は飲めました。", "昼から37.4℃の熱があります。", "水分を多めにとってください。",
        "夜間はトイレに2回起きました。", "血圧 138/82 脈 76", "右足のむくみが強いです。", "入浴は中止にしました。",
        "家族に電話で伝えました。", "お茶を150ml飲みました。", "便は3日出ていません。", "明日10時に受診します。",
        "食堂まで車椅子で移動しました。", "背中の赤みは昨日より薄いです。", "眠前の薬を8時40分に渡しました。",
        "爪を切り、保湿剤を塗りました。", "昼食は主食5割、副食7割でした。", "体重は前の月より0.6kg減りました。"]
W, H = 4000, 3000
out, font = Path(sys.argv[1]), sys.argv[2]
out.mkdir(parents=True, exist_ok=True)
for size in (9, 11, 14, 18, 28):
    im = Image.new("RGB", (W, H), (236, 233, 225))
    d = ImageDraw.Draw(im)
    f = ImageFont.truetype(font, size)
    want = []
    for i in range(18):
        ts = [ROWS[(i * 5 + k * 7) % 18] for k in range(3)]
        for k, t in enumerate(ts):
            d.text((200 + k * 1250, 300 + i * size * 2), t, font=f, fill=(50, 50, 60))
        want += ts
    im = im.filter(ImageFilter.GaussianBlur(1.0))
    name = out / f"small_{size}"
    name.with_suffix(".bgra").write_bytes(struct.pack("<II", W, H) + im.convert("RGBA").tobytes("raw", "BGRA"))
    name.with_suffix(".txt").write_text("0\n" + "\n".join(want), encoding="utf8")
    name.with_suffix(".print").write_text(str(size))
