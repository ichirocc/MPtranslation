"""Made-up pictures with a layout (no real records) for the test of the Windows reader: a
ruled table, one with lines across only, two columns, a screen, vertical writing, small and
normal print. layouts.py <folder> <font.ttc> <screen font.ttc>; <name>.txt beside each picture: the least
share (%) of characters that must be right and in order, then the text."""
import sys
from PIL import Image, ImageDraw, ImageFont

out, path = sys.argv[1], sys.argv[2]
ui = sys.argv[3] if len(sys.argv) > 3 else path
font = lambda size, p=path: ImageFont.truetype(p, size)


def save(name, im, least, rows):
    im.save(f"{out}/{name}.png")
    text = "\n".join("\t".join(r) if isinstance(r, list) else r for r in rows)
    open(f"{out}/{name}.txt", "w", encoding="utf-8").write(f"{least}\n{text}")


def page(w, h, ground="white"):
    im = Image.new("RGB", (w, h), ground)
    return im, ImageDraw.Draw(im)


ROWS = [["時刻", "内容", "担当"], ["7:30", "朝食後 アムロジピン5mg 1錠", "山田"],
        ["12:00", "昼食後 マグミット330mg 2錠", "佐藤"], ["15:00", "血圧 138/82 脈 76", "鈴木"],
        ["18:00", "夕食後\nロキソプロフェン60mg\n痛む時のみ", "田中"], ["21:00", "眠前 ブロチゾラム0.25mg", "高橋"]]


def table(down):
    f, line = font(26), 47
    wide = [92, 364, 78]
    tall = [line * max(c.count("\n") + 1 for c in r) for r in ROWS]
    im, d = page(sum(wide) + 41, sum(tall) + 41)
    y = 20
    for r, h in zip(ROWS, tall):
        x = 20
        d.line([(20, y), (20 + sum(wide), y)], fill="black", width=2)
        for c, w in zip(r, wide):
            top = y + (h - line * (c.count("\n") + 1)) // 2
            for k, l in enumerate(c.split("\n")):
                d.text((x + 13, top + 9 + k * line), l, font=f, fill="black")
            x += w
        y += h
    d.line([(20, y), (20 + sum(wide), y)], fill="black", width=2)
    if down:
        for x in (20, 112, 476, 554):
            d.line([(x, 20), (x, y)], fill="black", width=2)
    return im


def lines(texts, size, x=0, y=0, pitch=1.7, d=None):
    if d is None:
        im, d = page(int(max(font(size).getlength(t) for t in texts)) + 2 * size, int(size * pitch * len(texts)) + size)
    for i, t in enumerate(texts):
        d.text((x or size, (y or size // 2) + i * size * pitch), t, font=font(size), fill="black")
    return d._image


def columns():
    im, d = page(760, 400)
    left = ["入浴は中止です。", "体調の悪い方は", "職員へ伝えて", "ください。"]
    right = ["明日の朝食は", "7時30分から", "です。食後に", "体温を測ります。", "水分を多めに。"]
    lines(left, 26, 30, 30, 62 / 26, d)
    lines(right, 22, 400, 52, 47 / 22, d)
    return im, left + right


def screen():
    im, d = page(560, 250, (245, 246, 248))
    d.rectangle([0, 0, 560, 30], fill=(40, 70, 130))
    d.text((10, 7), "記録入力 - 2号室", font=font(14, ui), fill="white")
    rows = [["体温", "36.8℃"], ["SpO2", "97%"], ["入浴", "中止"], ["食事量", "主食8割 副食5割"], ["備考", "夕方より咳あり"]]
    for i, (k, v) in enumerate(rows):
        y = 44 + i * 36
        if i == 2:
            d.rectangle([6, y - 5, 554, y + 22], fill=(255, 243, 190))
        d.text((16, y), k, font=font(14, ui), fill=(110, 110, 110))
        d.text((140, y), v, font=font(14, ui), fill=(20, 20, 20))
    d.text((16, 228), "最終更新 12/24 8:30", font=font(12, ui), fill=(150, 150, 150))
    return im, ["記録入力 - 2号室"] + rows + ["最終更新 12/24 8:30"]


def vertical():
    tiers = [["市内の介護施設で", "二十四日、冬の感", "染症に備える研修", "が開かれた。職員", "約四十人が参加し", "手洗いと換気の手", "順を確かめた。"],
             ["施設長は「利用者", "の体調の変化に早", "く気づくことが大", "切だ」と話した。", "次回は一月十日に", "開く予定という。"]]
    im, d = page(366, 516)
    for t, tier in enumerate(tiers):
        top = 20 + t * 238
        if t:
            d.line([(10, top - 10), (356, top - 10)], fill="black", width=2)
        else:
            d.rectangle([20, top, 88, top + 119], fill=(150, 150, 150))  # a photo
        for c, l in enumerate(tier):
            for k, ch in enumerate(l):
                d.text((302 - 34 * c, top + 26 * k), {"「": "﹁", "」": "﹂"}.get(ch, ch), font=font(24), fill="black")
    return im, ["".join(tiers[0]), "".join(tiers[1])]


LOOK = ["ロキソニン 1日3回 毎食後", "O型 0.5mg 10mL", "カリウム 夕方 タオル", "二回 ニフェジピン 口腔ケア", "長音ー 漢数字一 1回", "140/90 36.8 8:30 0.25"]
flat = [[c.replace("\n", " ") for c in r] for r in ROWS]
save("table", table(True), 88, flat)
save("form", table(False), 80, [c for c in flat])
save("columns", *(lambda im, t: (im, 95, t))(*columns()))
save("screen", *(lambda im, t: (im, 80, t))(*screen()))
save("vertical", *(lambda im, t: (im, 93, t))(*vertical()))
save("look", lines(LOOK, 28), 88, LOOK)
save("looksmall", lines(LOOK, 13), 85, LOOK)
