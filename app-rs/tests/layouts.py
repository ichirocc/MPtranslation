"""Made-up pictures with a layout (no real records) for the test of the Windows reader: a
ruled table, one with lines across only, two columns, a screen, vertical writing, small and
normal print. layouts.py <folder> <font.ttc> <screen font.ttc>; <name>.txt beside each picture: the least
share (%) of characters that must be right and in order, then the text."""
import math
import sys
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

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


def bands():
    """A record screen: coloured bands, white print on a dark one, red print, light blue lines."""
    rows = [["時刻", "項目", "記録"], ["7:30", "検温", "36.8℃ 平熱"], ["9:00", "入浴", "中止 微熱のため"],
            ["12:00", "食事", "主食8割 副食5割"], ["15:00", "水分", "お茶200mL"], ["18:00", "服薬", "夕食後 2錠"]]
    ground = [(60, 90, 140), "white", (255, 236, 130), (205, 235, 205), (250, 205, 215), (190, 215, 245)]
    ink = ["white", (40, 40, 40), (200, 30, 30), (40, 40, 40), (90, 90, 90), (40, 40, 40)]
    f, tall, xs = font(20, ui), 44, (20, 130, 250, 600)
    im, d = page(620, 40 + tall * len(rows), (246, 247, 249))
    for i, r in enumerate(rows):
        y = 20 + i * tall
        d.rectangle([20, y, 600, y + tall], fill=ground[i])
        for x, c in zip(xs, r):
            d.text((x + 12, y + 9), c, font=f, fill=ink[i])
    for i in range(len(rows) + 1):
        d.line([(20, 20 + i * tall), (600, 20 + i * tall)], fill=(160, 190, 225), width=2)
    for x in xs:
        d.line([(x, 20), (x, 20 + tall * len(rows))], fill=(160, 190, 225), width=2)
    return im, rows


def shaded(im):
    """The same as a photo: a shadow over the lower right half, a little out of focus."""
    im = im.resize((im.width * 3 // 2, im.height * 3 // 2), Image.BICUBIC)
    w, h = im.size
    s = Image.new("L", im.size, 235)
    ImageDraw.Draw(s).polygon([(w * 0.7, 0), (w, 0), (w, h), (w * 0.2, h)], fill=110)
    s = s.filter(ImageFilter.GaussianBlur(25))
    return ImageChops.multiply(im, Image.merge("RGB", (s, s, s))).filter(ImageFilter.GaussianBlur(0.7))


def notebook():
    """Ruled paper written by hand: every line climbs or falls by itself, the letters too."""
    rows = ["12/24 申し送り", "朝食後の薬は飲めました。", "昼から37.4℃の熱あり。", "水分を多めにとってください。", "夜間はトイレ2回。"]
    f, gap = font(34, ui), 72
    im, d = page(640, gap * (len(rows) + 1), (252, 252, 246))
    for i in range(1, len(rows) + 1):
        d.line([(0, i * gap + 10), (640, i * gap + 10)], fill=(150, 180, 220), width=2)
    for i, (t, slant) in enumerate(zip(rows, (3, -2.5, 4, -3, 2))):
        line = Image.new("L", (600, 160), 0)
        x = 10
        for k, ch in enumerate(t):
            one = Image.new("L", (60, 60), 0)
            ImageDraw.Draw(one).text((10, 8), ch, font=f, fill=255)
            one, all = one.rotate((k * 7 % 9) - 4, Image.BICUBIC), Image.new("L", line.size, 0)
            all.paste(one, (int(x), 50))
            line = ImageChops.lighter(line, all)
            x += f.getlength(ch) + 3
        line = line.rotate(slant, Image.BICUBIC, center=(200, 80))
        im.paste((40, 40, 60), (20, i * gap - 45), line)
    return im, rows


LOOK = ["ロキソニン 1日3回 毎食後", "O型 0.5mg 10mL", "カリウム 夕方 タオル", "二回 ニフェジピン 口腔ケア", "長音ー 漢数字一 1回", "140/90 36.8 8:30 0.25"]
flat = [[c.replace("\n", " ") for c in r] for r in ROWS]
save("table", table(True), 88, flat)
save("form", table(False), 80, [c for c in flat])
save("columns", *(lambda im, t: (im, 95, t))(*columns()))
save("screen", *(lambda im, t: (im, 80, t))(*screen()))
save("vertical", *(lambda im, t: (im, 93, t))(*vertical()))
save("look", lines(LOOK, 28), 88, LOOK)
save("looksmall", lines(LOOK, 13), 85, LOOK)
im, rows = bands()
save("bands", im, 85, rows)


def aside(im, bend=0):
    """The screen photographed from the side: rows and columns run together; or curled paper."""
    k = 1.6
    im = im.resize((int(im.width * k), int(im.height * k)), Image.BICUBIC)
    m = 60
    big = Image.new("RGB", (im.width + 2 * m, im.height + 2 * m), (70, 72, 78))
    big.paste(im, (m, m))
    w, h = big.size
    if bend:
        # narrow strips moved down by a curve
        out = Image.new("RGB", big.size, (70, 72, 78))
        for x in range(0, w, 4):
            out.paste(big.crop((x, 0, x + 4, h)), (x, int(bend * math.sin(math.pi * x / w))))
        return out.filter(ImageFilter.GaussianBlur(0.7))
    # an upright place seen at (x, y): eight numbers of a projective transform
    a, b, c, d = 0.04, 0.10, 0.00016, 0.00022
    see = (1, a, -a * h / 2, b, 1, -b * w / 2, c, d)
    z = 1 + c * w / 2 + d * h / 2
    see = [v * z if i < 6 else v for i, v in enumerate(see)]
    return big.transform(big.size, Image.PERSPECTIVE, see, Image.BICUBIC, fillcolor=(70, 72, 78)).filter(ImageFilter.GaussianBlur(0.7))
save("shaded", shaded(im), 80, rows)
save("aside", aside(im), 80, rows)
save("curled", aside(im, 22), 80, rows)
im, rows = notebook()
save("notebook", im, 75, rows)

# captures of an old care-record program (tests/records.py)
import records
records.setup(path)
im, truth, _, _ = records.picture()
save("record", im, 92, [truth])
save("record_150", records.scale(im, 1.5), 92, [truth])
im, truth = records.case()
save("case_history", im, 45, [truth])
im, truth = records.cut()
save("record_cut", im, 90, [truth])
save("record_cut_150", records.scale(im, 1.5), 90, [truth])
for space in (1, 3):
    im, truth = records.cut(records.PART, False, space)
    save(f"record_part{space}", im, 90, [truth])
    save(f"record_part{space}_150", records.scale(im, 1.5), 92, [truth])
# parts of a table cut out small: one cell without its rules, and a strip of one row
im, truth = records.cell_alone()
save("cell_alone", im, 80, [truth])
# small and pale
im, truth = records.cell_alone(14, (225, 130, 130))
save("cell_alone_pale", im, 60, [truth])
im, truth = records.strip()
save("strip", im, 70, [truth])
# its first line without its top
save("strip_cut", im.crop((0, 7, im.width, im.height)), 50, [truth])
# a long cell with marked lines
im, truth = records.long()
save("record_long", im, 90, [truth])
save("record_long_150", records.scale(im, 1.5), 90, [truth])
# letters further apart than the lines: a part of the first and all of the second are taken for vertical writing
im, truth = records.cut(records.PART, False, 5, 12, 13)
save("record_part_upright", im, 55, [truth])
im, truth = records.cut(records.PART, False, 7, 16, 18)
save("record_upright", records.scale(im, 1.25), 83, [truth])



def struck():
    """Words crossed out as people do: what stands is the rest, and what was written instead."""
    size = 28
    rows = [("朝食後 アムロジピン", "5mg", "2.5mg 1錠", "double"), ("血圧 ", "188/82", "138/82 脈76", "red"),
            ("お茶を", "200ml", "100ml 飲まれた", "double"), ("入浴は", "できます", "中止です", "black"),
            ("夜間はトイレに二回", "", "起きました", "")]
    im, d = page(640, 330)
    want = []
    for i, (a, gone, b, how) in enumerate(rows):
        x, y = 30, 24 + i * 58
        f = font(size)
        d.text((x, y), a, font=f, fill="black")
        x += f.getlength(a)
        d.text((x, y), gone, font=f, fill="black")
        w = f.getlength(gone)
        if how == "double":
            for k in (0.4, 0.66):
                d.line([(x - 4, y + k * size), (x + w + 3, y + k * size + 1)], fill=(40, 40, 60), width=2)
        elif how == "red":
            d.line([(x - 4, y + 0.52 * size), (x + w + 3, y + 0.5 * size)], fill=(215, 30, 40), width=3)
        elif how == "black":
            d.rectangle([x, y - 2, x + w, y + size + 2], fill=(25, 25, 30))
        d.text((x + w + (12 if gone else 0), y), b, font=f, fill="black")
        want.append(a + b)
    return im, want


def tilted(im, degrees):
    return im.rotate(degrees, Image.BICUBIC, expand=True, fillcolor="white")


save("struck", *(lambda im, t: (im, 70, t))(*struck()))
for name, turn in (("tilted_table", 3), ("tilted_table_down", -4)):
    save(name, tilted(table(True), turn), 50, flat)
im, truth = records.cut()
save("tilted_record", tilted(im, 2.5), 50, [truth])

# the whole screen, its tables in parts of it
im, truth = records.desk()
save("record_desk", im, 78, [truth])
save("record_desk_150", records.scale(im, 1.5), 78, [truth])
# the same program at its full size: two tables with thin lines, a coloured row, boxes in the cells
im, truth = records.program()
save("program", im, 40, [truth])
save("program_150", records.scale(im, 1.5), 40, [truth])
# one more: rows parted by very pale lines, bevelled buttons, names in half-width kana
im, truth = records.pale()
save("pale", im, 40, [truth])
save("pale_150", records.scale(im, 1.5), 40, [truth])

# a sheet of questions with boxes to tick, buttons that touch, close lines; as an old program is enlarged by Windows
import forms
im, must = forms.questions(path)
for name, im in (("questions", im), ("questions_140", im.resize((1920, 1079), Image.BILINEAR))):
    save(name, im, 0, must)
    open(f"{out}/{name}.must", "w", encoding="utf-8").write(f"{20}\n" + "\n".join(must))
