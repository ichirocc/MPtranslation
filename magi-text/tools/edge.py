"""More lines for parity.sh: the lines of corpus.py again with characters that Java, Android and Rust read differently
(UTF-16 pairs, joiners, decomposed accents, digits and spaces outside ASCII). edge.py in.tsv edge.tsv"""
import random
import sys
import unicodedata

random.seed(7)
rows = [line.rstrip("\n").split("\t") for line in open(sys.argv[1], encoding="utf-8")]
single = [r for r in rows if len(r) == 2 and r[0] != "kana"]
more = [r for r in rows if len(r) > 2]
chosen = random.sample(single, min(12000, len(single))) + random.sample(more, min(6000, len(more)))
EXTRA = ["😀", "👨\u200d👩\u200d👧", "🇯🇵", "👍🏽", "𠮷", "葛\U000E0100", "❤\ufe0f", "\u00a0", "\u3000", "１２", "ｶﾀｶﾅ", "\u200b"]
DIGITS = {"ne": "०१२३४५६७८९", "wide": "０１２３４５６７８９"}


def variants(t):
    e = random.choice(EXTRA)
    yield e + t
    yield t + e
    i = random.randrange(1, max(2, len(t)))
    yield t[:i] + e + t[i:]
    nfd = unicodedata.normalize("NFD", t)
    if nfd != t:
        yield nfd
    if any(c.isascii() and c.isdigit() for c in t):
        for d in DIGITS.values():
            yield "".join(d[int(c)] if c.isascii() and c.isdigit() else c for c in t)
    if " " in t:
        yield t.replace(" ", "\u00a0")
        yield t.replace(" ", "\u3000")
    joints = [k for k, c in enumerate(t) if c == "\u094d"]
    if joints:
        k = random.choice(joints) + 1
        yield t[:k] + "\u200c" + t[k:]
        yield t[:k] + "\u200d" + t[k:]


seen = set()
with open(sys.argv[2], "w", encoding="utf-8") as out:
    for r in chosen:
        at = 4 if r[0].startswith("app:my_") else 3 if r[0] in ("own", "terms", "book") else 2 if r[0] in ("app:contradicts", "app:with_subject", "app:flipped") else 1
        for v in variants(r[at]):
            line = "\t".join(r[:at] + [v] + r[at + 1:])
            if "\n" not in v and "\t" not in v and line not in seen:
                seen.add(line)
                out.write(line + "\n")
