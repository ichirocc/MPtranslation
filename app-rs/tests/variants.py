"""TEMPORARY: print of several sizes, enlarged by different factors."""
import sys
from PIL import Image, ImageDraw, ImageFont
LOOK = ["ロキソニン 1日3回 毎食後", "O型 0.5mg 10mL", "カリウム 夕方 タオル", "二回 ニフェジピン 口腔ケア", "長音ー 漢数字一 1回", "140/90 36.8 8:30 0.25"]
CARE = ["記録入力 2号室 体温 36.8℃", "昼食後 マグミット330mg 2錠", "ベッド移乗時に、服の上からでも温かい", "ので、検温を行う。右38.0 左38.2", "食事量 主食8割 副食5割 水分200", "夕方より咳あり 12/24 8:30"]


for f in sys.argv[2:]:
    for n in (8, 10, 12, 14, 16, 18, 20):
        for name, rows in (("look", LOOK), ("care", CARE)):
            font = ImageFont.truetype(f, n)
            im = Image.new("RGB", (int(max(font.getlength(t) for t in rows)) + 3 * n, int(n * 1.7 * 6) + n), "white")
            for i, t in enumerate(rows):
                ImageDraw.Draw(im).text((n, n // 2 + i * n * 1.7), t, font=font, fill="black")
            o = f"{sys.argv[1]}/{f.split('/')[-1][:7]}-{name}-{n:02}"
            im.save(o + ".png")
            open(o + ".txt", "w", encoding="utf-8").write("0\n" + "\n".join(rows))
