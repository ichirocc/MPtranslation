"""Do the everyday-word hints (hint_words.tsv) help this model?

  python3 hints.py make <hint_words.tsv> <first line's Japanese> <out.tsv>
  python3 hints.py show <off.tsv> <on.tsv>

`make` writes sentences for the rows from the given one to the end: hints_ja.txt for Japanese
(those with one of the row's words), a plain sentence round the word for Nepali and Vietnamese.
Translate them with translate_tsv twice, with and without the rule `words`; `show` prints both
and counts how often the word the hint asks for is there.
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def cell(row, i):
    return [w for w in (row[i] if i < len(row) else "-").split("|") if w and w != "-"]


def make(table, first, out):
    with open(table, encoding="utf-8") as f:
        rows = [line.rstrip("\n").split("\t") for line in f if not line.startswith("#")]
    at = next(i for i, r in enumerate(rows) if first in r[0].split("|"))
    with open(os.path.join(HERE, "hints_ja.txt"), encoding="utf-8") as f:
        said = [line.strip() for line in f if line.strip()]
    n = 0
    with open(out, "w", encoding="utf-8") as f:
        for r in rows[at:]:
            for s in (s for s in said if any(w in s for w in cell(r, 0))):
                for dst, i in (("ne", 1), ("vi", 2)):
                    for want in cell(r, i)[:1]:
                        f.write(f"ja\t{dst}\t{s}\t{want}\n")
                        n += 1
            for src, i, form in (("ne", 4, "उहाँलाई {} छ।"), ("vi", 5, "Bác ấy bị {}.")):
                for w in cell(r, i)[:1]:
                    f.write(f"{src}\tja\t{form.format(w)}\t{r[3]}\n")
                    n += 1
    print(n, "sentences")


def show(off, on):
    def read(p):
        with open(p, encoding="utf-8") as f:
            return [line.rstrip("\n").split("\t") for line in f]

    count = {}
    for a, b in zip(read(off), read(on)):
        way, want = f"{a[0]}>{a[1]}", a[3]
        there = [want.split(" (")[0].lower() in x[4].lower() for x in (a, b)]
        c = count.setdefault(way, [0, 0, 0, 0])
        c[0] += 1
        c[1] += there[0]
        c[2] += there[1]
        c[3] += a[4] != b[4]
        mark = "".join("o" if t else "-" for t in there)
        print("\t".join(["HINT", way, mark, a[2], want, a[4], "=" if a[4] == b[4] else b[4], b[5]]))
    for way, (n, x, y, d) in count.items():
        print(f"SUM {way}: {n} sentences, the word is there {x} -> {y}, {d} translations differ")


if __name__ == "__main__":
    {"make": make, "show": show}[sys.argv[1]](*sys.argv[2:])
