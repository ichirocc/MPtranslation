"""Pictures of Japanese notes for the test of the Windows reader (app-windows.yml): straight,
turned, tilted, with the turn only in the photo's EXIF, and like a photo of paper.
pictures.py <folder> <font.ttc>; a name is <note>_<how>.<ext>."""
import io, random, sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont

out, font = sys.argv[1], sys.argv[2]
NOTES = {
    "care": ["申し送り", "昼食後に薬を飲ませてください。", "血圧は140/90でした。", "夜は2回トイレに起きました。"],
    "sign": ["土足厳禁", "関係者以外立入禁止"],
    "list": ["持ち物", "・タオル 2枚", "・歯ブラシ", "・着替え 3日分"],
    "kana": ["ここにすわって まってください", "トイレ"],
    "long": ["本日の入浴は中止になりました。体調の悪い方は、", "早めに職員へお知らせください。明日の朝食は", "7時30分からです。食後に体温を測ります。"],
}


def page(lines, size=40):
    f = ImageFont.truetype(font, size)
    w = max(int(f.getlength(l)) for l in lines) + 2 * size
    h = int(size * 1.9 * len(lines)) + size
    im = Image.new("RGB", (w, h), "white")
    d = ImageDraw.Draw(im)
    for i, l in enumerate(lines):
        d.text((size, size * 0.8 + i * size * 1.9), l, font=f, fill="black")
    return im


def turned(im, clockwise, ground="white"):
    return im.rotate(-clockwise, expand=True, fillcolor=ground, resample=Image.BICUBIC)


def photo(im, rnd):
    """grey paper on a table, soft and grainy"""
    im = im.resize((im.width * 2, im.height * 2), Image.BICUBIC)
    table = Image.new("RGB", (im.width + 500, im.height + 500), (120, 95, 70))
    paper = Image.blend(im, Image.new("RGB", im.size, (170, 165, 150)), 0.35)
    table.paste(paper, (250, 250))
    table = table.filter(ImageFilter.GaussianBlur(1.6))
    noise = Image.effect_noise(table.size, 22).convert("RGB")
    return Image.blend(table, noise, 0.12)


rnd = random.Random(1)
for name, lines in NOTES.items():
    im = page(lines)
    for a in (0, 90, 180, 270, 12, 335, 168, 100, 290):
        turned(im, a).save(f"{out}/{name}_t{a:03}.png")
    ph = photo(im, rnd)
    for a in (0, 180, 95, 265):
        turned(ph, a, (120, 95, 70)).save(f"{out}/{name}_p{a:03}.jpg", quality=85)
    # the pixels lie turned, the EXIF says how to turn them back
    for tag, a in ((6, 270), (3, 180), (8, 90)):
        ex = Image.Exif()
        ex[274] = tag
        turned(ph, a).save(f"{out}/{name}_e{tag}.jpg", quality=85, exif=ex)
