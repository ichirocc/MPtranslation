"""Scores of ocr_dump's results against truth.json: how many characters are right in
reading order, and how many rows (or cells) came out whole. score.py <folder>"""
import json, re, sys
from collections import defaultdict

d = sys.argv[1]
which = sys.argv[2] if len(sys.argv) > 2 else "results.jsonl"
truth = json.load(open(f"{d}/truth.json", encoding="utf-8"))
res = [json.loads(l) for l in open(f"{d}/{which}", encoding="utf-8")]
for r in res:  # PP-OCR: each box is a line of one word (four corners -> its upright box)
    if "boxes" in r:
        ls = []
        for q, t, sc in r["boxes"]:
            xs, ys = [p[0] for p in q], [p[1] for p in q]
            ls.append({"words": [[t, min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys)]], "score": sc})
        r["result"] = {"lines": ls}


def norm(t):
    t = re.sub(r"\s", "", t)
    return t.replace("﹁", "「").replace("﹂", "」")


def dist(a, b):
    p = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        q = [i]
        for j, y in enumerate(b, 1):
            q.append(min(p[j] + 1, q[j - 1] + 1, p[j - 1] + (x != y)))
        p = q
    return p[-1]


def boxes(r):
    """lines as (text, x, y, w, h) as paste::line_of joins them"""
    out = []
    for l in r["lines"]:
        ws = l["words"]
        t, x, y, w, h = ws[0]
        x1, y1 = x + w, y + h
        for a, b in zip(ws, ws[1:]):
            lat = lambda s: s and s.isascii() and not s.isspace()
            if lat(a[0][-1:]) and lat(b[0][:1]) and b[1] - (a[1] + a[3]) > 0.2 * max(a[4], b[4]):
                t += " "
            t += b[0]
            x, y, x1, y1 = min(x, b[1]), min(y, b[2]), max(x1, b[1] + b[3]), max(y1, b[2] + b[4])
        out.append((t, x, y, x1 - x, y1 - y))
    return out


def text_of(ls):
    """paste::text_of (main 72d485d)"""
    if not ls:
        return ""
    right = max(l[1] + l[3] for l in ls)
    out = ""
    for i, l in enumerate(ls):
        if i:
            a = ls[i - 1]
            ended = a[0].rstrip().endswith(tuple("。！？!?：:」）)"))
            big = max(a[4], l[4])
            item = l[0][:1] in "・•●○◎■□◆◇▼▲★☆※-－*＊【「『（("
            wrapped = (not ended and not item and a[1] + a[3] > right - 2.5 * a[4] and l[2] > a[2]
                       and l[2] - (a[2] + a[4]) < 1.2 * big and abs(a[4] - l[4]) < 0.4 * big
                       and l[1] < a[1] + 3 * a[4])
            out += "" if wrapped else "\n"
        out += l[0].strip()
    return out


def vertical_of(ls):
    """tall lines (vertical writing): tiers from the top, in each the lines from the right"""
    tiers = []
    for l in sorted(ls, key=lambda l: l[2]):
        for t in tiers:
            if l[2] < t["y1"] - 0.3 * l[4]:
                t["l"].append(l); t["y1"] = max(t["y1"], l[2] + l[4]); break
        else:
            tiers.append({"y1": l[2] + l[4], "l": [l]})
    return "\n".join(x[0] for t in tiers for x in sorted(t["l"], key=lambda l: -l[1]))


def rows_of(ls):
    """lines that share their height are one row, read left to right, cells by tab"""
    if ls and sum(l[4] > 2 * l[3] for l in ls) > len(ls) / 2:
        return vertical_of(ls)
    rows = []
    for l in sorted(ls, key=lambda l: l[2] + l[4] / 2):
        c = l[2] + l[4] / 2
        for r in rows:
            if r["y0"] <= c <= r["y1"]:
                r["l"].append(l)
                break
        else:
            rows.append({"y0": l[2], "y1": l[2] + l[4], "l": [l]})
    return "\n".join("\t".join(x[0] for x in sorted(r["l"], key=lambda l: l[1])) for r in rows)


def columns_of(ls):
    """blocks split where no line crosses a vertical gap, each block read top to bottom"""
    xs = sorted(ls, key=lambda l: l[1])
    blocks, cur, edge = [], [], -1
    for l in xs:
        if cur and l[1] > edge + 0.8 * l[4]:
            blocks.append(cur); cur = []
        cur.append(l); edge = max(edge, l[1] + l[3]) if cur[:-1] else l[1] + l[3]
    blocks.append(cur)
    return "\n".join(text_of(sorted(b, key=lambda l: l[2])) for b in blocks)


def score(text, rows):
    want = "".join(norm("".join(r)) for r in rows)
    got = norm(text)
    acc = 1 - dist(got, want) / len(want)
    lines = [norm(l) for l in text.split("\n")]
    whole = sum(any(norm("".join(r)) == l or ("\t".join(r) and norm("".join(r)) in l) for l in lines) for r in rows)
    return acc, whole


by = defaultdict(dict)
for r in res:
    name, way = r["file"][:-4].split("__")
    by[name][way] = r
for name, ways in by.items():
    rows = truth[name]
    print(f"== {name} ({len(rows)} rows)")
    cells = {w: v for w, v in ways.items() if w.startswith("cell_")}
    for way, r in sorted(ways.items()):
        if way.startswith("cell_"):
            continue
        if "error" in r["result"]:
            print(f"  {way:12} ERROR {r['result']['error']}"); continue
        ls = boxes(r["result"])
        for how, t in (("text_of", text_of(ls)), ("rows", rows_of(ls)), ("columns", columns_of(ls))):
            acc, whole = score(t, rows)
            print(f"  {way:12} {how:8} chars {acc:6.1%}  whole rows {whole}/{len(rows)}  {r['ms']}ms")
        print("     ", text_of(ls).replace("\n", " | ")[:160])
    if cells:
        grid = defaultdict(dict)
        ms = 0
        for w, r in cells.items():
            _, rr, cc = w.split("_")
            grid[int(rr[1:])][int(cc[1:])] = text_of(boxes(r["result"])).replace("\n", " ")
            ms += r["ms"]
        t = "\n".join("\t".join(grid[i][j] for j in sorted(grid[i])) for i in sorted(grid))
        acc, whole = score(t, rows)
        print(f"  {'cells':12} {'grid':8} chars {acc:6.1%}  whole rows {whole}/{len(rows)}  {ms}ms")
        print("     ", t.replace("\n", " | ").replace("\t", " ¦ ")[:200])
