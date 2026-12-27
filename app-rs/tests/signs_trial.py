"""Trial: ways to show one sign of a table to the reader. signs_trial.py make <dir> <font>... | score <dump> """
import json, sys, unicodedata, collections, os
from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps

SIGNS = ["休", "Pｼ", "Dﾃ", "A4", "Aｱ", "Pﾅ", "Cｵ", "Cｱ", "B4", "有", "Cｳ", "B1", "夜", "早", "明", "Aﾃ", "10", "7"]
PRINTS = (20, 26, 32, 40, 52)
WAYS = ("raw", "level", "sharp")
ANCHORS = {"kin": ("勤務は", "です"), "kako": ("勤務「", "」です"), "gap": ("勤務は ", " です"), "same": ("勤務は", "です"),
           "three": None, "latin": ("A4 ", " B4")}


def cell(font, size, photo, s):
    f = ImageFont.truetype(font, size)
    im = Image.new("L", (size * 12, size * 8), 255)
    ImageDraw.Draw(im).text((size * 5, size * 3), s, font=f, fill=0)
    if photo:
        im = im.rotate(1.2, Image.BICUBIC, fillcolor=255).filter(ImageFilter.GaussianBlur(size / 26)).rotate(-1.2, Image.BILINEAR, fillcolor=255)
    b = ImageOps.invert(im).point(lambda p: 255 if p > 85 else 0).getbbox()
    m = 2 + size // 12
    return im.crop((b[0] - m, b[1] - m, b[2] + m, b[3] + m)), b[3] - b[1]


def words(font, t, k, size=None):
    """black print whose kanji are about `k` high; size: drawn that small and made larger."""
    px = round(k * 1.12)
    f = ImageFont.truetype(font, size or px)
    im = Image.new("L", (int(f.getlength(t)) + 12, (size or px) * 2), 255)
    ImageDraw.Draw(im).text((6 if t[0] != " " else 0, (size or px) // 2), t, font=f, fill=0)
    if size:
        im = im.resize((im.width * px // size, im.height * px // size), Image.BILINEAR)
    return im


def make(out, fonts):
    n = 0
    for a, font in enumerate(fonts):
        for size in (12, 14, 18, 22, 32):
            for photo in (0, 1):
                for i, s in enumerate(SIGNS):
                    c, _ = cell(font, size, photo, s)
                    letter = size * 0.88
                    for p in PRINTS:
                        k = p / letter
                        big = c.resize((max(1, round(c.width * k)), max(1, round(c.height * k))), Image.BILINEAR)
                        for way in WAYS:
                            b = big
                            if way == "level":
                                b = big.point(lambda v: max(0, min(255, (v - 70) * 255 // 130)))
                            if way == "sharp":
                                b = big.filter(ImageFilter.UnsharpMask(max(1, k), 200, 0))
                            for an, t in ANCHORS.items():
                                if t is None:
                                    parts = [b, b, b]
                                else:
                                    parts = [words(fonts[0], w, p, size if an == "same" else None) for w in t]
                                    parts.insert(1, b)
                                h = max(x.height for x in parts) + 24
                                im = Image.new("L", (sum(x.width for x in parts) + 24, h), 255)
                                x = 12
                                for j, q in enumerate(parts):
                                    if j == 1:
                                        at = (x, x + q.width)
                                    im.paste(q, (x, (h - q.height) // 2))
                                    x += q.width
                                im.save(f"{out}/{a}_{size}_{photo}_{i:02}_{p}_{way}_{an}_{at[0]}_{at[1]}.png", compress_level=1)
                                n += 1
    print(n)


def score(dump):
    raw = []
    good = collections.Counter(); n = collections.Counter(); wrong = collections.defaultdict(collections.Counter)
    by = collections.Counter(); total = collections.Counter()
    for l in open(dump, encoding="utf-8"):
        if not l.startswith("{"):
            continue
        d = json.loads(l)
        a, size, photo, i, p, way, an, x0, x1 = d["file"][:-4].split("_")
        ws = [w for q in d["result"]["lines"] for w in q["words"]]
        got = "".join(w[0] for w in sorted(ws, key=lambda w: w[1]) if int(x0) <= w[1] + w[3] / 2 < int(x1))
        want = unicodedata.normalize("NFKC", SIGNS[int(i)])
        got = got.replace(" ", "")
        ok = got == want or want == "B1" and got in ("BI", "Bl", "B１")
        v = (an, way, p)
        good[v] += ok; n[v] += 1
        raw.append(f"{d['file'][:-4]}\t{got}\t" + "|".join(q["text"] for q in d["result"]["lines"]))
        c = (size, photo)
        by[v, c] += ok; total[v, c] += 1
        if not ok:
            wrong[v][f"{want}>{got or '-'}"] += 1
    import base64, gzip
    z = base64.b64encode(gzip.compress("\n".join(raw).encode())).decode()
    for k in range(0, len(z), 8000):
        print("RAW", z[k:k + 8000])
    cs = sorted({c for _, c in total})
    print("VAR", "columns", cs)
    best = sorted(n, key=lambda v: -good[v])
    for v in best:
        print("VAR", v, f"{100 * good[v] / n[v]:.0f}%", [round(100 * by[v, c] / total[v, c]) for c in cs])
    for v in best[:8]:
        print("VAR", v, wrong[v].most_common(60))


if __name__ == "__main__":
    if sys.argv[1] == "make":
        make(sys.argv[2], sys.argv[3:])
    else:
        score(sys.argv[2])
