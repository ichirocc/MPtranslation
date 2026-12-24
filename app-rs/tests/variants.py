"""TEMPORARY: the same screen enlarged and evened out in different ways."""
import subprocess, sys, os, glob
from PIL import Image, ImageFilter, ImageChops
import numpy as np
out, fonts = sys.argv[1], sys.argv[2:]


def even(im, r=15):
    """every stroke as dark as its neighbours, on white"""
    g = im.convert("L")
    size = 2 * r + 1
    paper = np.asarray(g.filter(ImageFilter.MaxFilter(size)).filter(ImageFilter.BoxBlur(r)), float)
    ink = np.clip(1 - np.asarray(g, float) / np.maximum(paper, 1), 0, 1)
    top = Image.fromarray((ink * 255).astype("uint8")).filter(ImageFilter.MaxFilter(size)).filter(ImageFilter.BoxBlur(r // 2))
    top = np.maximum(np.asarray(top, float) / 255, 0.2)
    return Image.fromarray((255 * (1 - np.clip(ink / top, 0, 1))).astype("uint8"))


for f in fonts:
    d = f"{out}/{os.path.basename(f)[:7]}"
    os.makedirs(d)
    subprocess.check_call([sys.executable, os.path.dirname(os.path.abspath(__file__)) + "/layouts.py", d, "C:/Windows/Fonts/msgothic.ttc" if os.name == "nt" else f, f])
    for p in [f"{d}/screen.png"] + ([f"{d}/{n}.png" for n in ("look", "looksmall", "columns", "table")] if f == fonts[0] else []):
        im = Image.open(p).convert("RGB")
        name = os.path.basename(p)[:-4]
        small = name in ("screen", "looksmall")
        for k in ((2, 2.5, 3, 4) if small else (1,)):
            big = im.resize((int(im.width * k), int(im.height * k)), Image.BICUBIC)
            for how, v in (("raw", big), ("even", even(big, int(15 * k))), ("grey", big.convert("L"))):
                o = f"{out}/{os.path.basename(d)}-{name}-{k}-{how}"
                v.convert("RGB").save(o + ".png")
                open(o + ".txt", "w", encoding="utf-8").write(open(p[:-4] + ".txt", encoding="utf-8").read())
