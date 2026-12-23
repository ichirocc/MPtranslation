"""Measures the rules of crate::rewrite on sentences they change.

  python3 rules.py select <MagiTranslator checkout> <prep_tsv> <out dir> [max per set]
  python3 rules.py score <dir>

`select` writes <rule>-<src><dst>.tsv (src TAB dst TAB source TAB reference) for each rule and
direction: sentences of the Android data with their translation, a random sample of those the
rule changes. Translate each with translate_tsv twice, `rules=none` and `rules=<rule>`, into
<set>_off.tsv and <set>_on.tsv; `score` compares them (chrF++ against the reference, by sentence
too, and the hard issues of the meaning check).
"""
import glob
import os
import random
import re
import subprocess
import sys

JP = re.compile("[\u3040-\u30ff\u4e00-\u9fff]")
DEVA = re.compile("[\u0900-\u097f]")
# rule (its name in translate_tsv), kind of prep_tsv, directions
RULES = [
    ("ja", "phr", [("ja", "ne"), ("ja", "vi")]),
    ("ne", "nereq", [("ne", "ja")]),
    ("nenum", "nenum", [("ne", "ja")]),
    ("vi", "viin", [("vi", "ja")]),
    ("fixed", "fixed", [("ja", "ne"), ("ne", "ja"), ("ja", "vi"), ("vi", "ja")]),
    ("words", "words", [("ja", "ne"), ("ne", "ja"), ("ja", "vi"), ("vi", "ja")]),
]


def pairs(root):
    a = os.path.join(root, "app/src/main/assets/jane")
    d = os.path.join(root, "tools/llama/finetune/data")
    files = [
        os.path.join(a, "phrases_builtin.tsv"),
        os.path.join(a, "phrases_ja_vi.tsv"),
        os.path.join(root, "dictionaries/phrases.tsv"),
        os.path.join(root, "tools/eval/testsets/phrases141.tsv"),
        *(os.path.join(d, n) for n in ("claude_pairs.tsv", "dev.tsv", "staff_talk_ja_ne.tsv", "staff_talk_ja_vi.tsv")),
    ]
    out = {"ne": {}, "vi": {}}
    for path in files:
        with open(path, encoding="utf-8") as f:
            for line in f:
                if line.startswith("#"):
                    continue
                c = [x.strip() for x in line.rstrip("\n").split("\t")]
                ja = next((x for x in c if JP.search(x) and not DEVA.search(x)), None)
                ne = next((x for x in c if DEVA.search(x)), None)
                vi = c[1] if "ja_vi" in os.path.basename(path) and len(c) > 1 else None
                if ja and ne:
                    out["ne"].setdefault(ja, ne)
                if ja and vi and not JP.search(vi):
                    out["vi"].setdefault(ja, vi)
    return out


def select(root, prep, out, most):
    os.makedirs(out, exist_ok=True)
    random.seed(20261223)
    data = pairs(root)
    for rule, kind, ways in RULES:
        for src, dst in ways:
            rows = [(j, o) if src == "ja" else (o, j) for j, o in data[dst if src == "ja" else src].items()]
            lang = f"{src}\t{dst}\t" if kind in ("fixed", "words") else ""
            tmp = os.path.join(out, "prep.tmp")
            with open(tmp, "w", encoding="utf-8") as f:
                f.writelines(f"{kind}\t{lang}{s}\n" for s, _ in rows)
            subprocess.run([prep, tmp, tmp + "2"], check=True)
            with open(tmp + "2", encoding="utf-8") as f:
                got = [line.rstrip("\n").split("\t") for line in f]
            hit = [r for r, g in zip(rows, got) if (g[-1] if lang else g[-1] != g[-2])]
            n = len(hit)
            random.shuffle(hit)
            with open(os.path.join(out, f"{rule}-{src}{dst}.tsv"), "w", encoding="utf-8") as f:
                f.writelines(f"{src}\t{dst}\t{s}\t{r}\n" for s, r in hit[:most])
            print(f"{rule}-{src}{dst}: {n} of {len(rows)} sentences, {min(n, most)} taken")
            os.remove(tmp)
            os.remove(tmp + "2")


def score(d):
    import sacrebleu

    def read(path):
        with open(path, encoding="utf-8") as f:
            return [line.rstrip("\n").split("\t") for line in f]

    print("| rule | n | chrF++ off | on | changed | better | worse | hard off | on |")
    print("|---|---|---|---|---|---|---|---|---|")
    notes = []
    for path in sorted(glob.glob(os.path.join(d, "*_on.tsv"))):
        name = os.path.basename(path)[:-7]
        on, off = read(path), read(os.path.join(d, name + "_off.tsv"))
        assert [r[2] for r in on] == [r[2] for r in off], name
        ref = [[r[3] for r in on]]
        total = [sacrebleu.corpus_chrf([r[4] for r in x], ref, word_order=2).score for x in (off, on)]
        better = worse = changed = 0
        for a, b in zip(off, on):
            if a[4] == b[4]:
                continue
            changed += 1
            x, y = (sacrebleu.sentence_chrf(r[4], [r[3]], word_order=2).score for r in (a, b))
            better += y > x + 1
            worse += y < x - 1
            notes.append((y - x, name, a[2], a[4], b[4], a[3]))
        hard = [sum(1 for r in x if r[5].strip()) for x in (off, on)]
        print(f"| {name} | {len(on)} | {total[0]:.1f} | {total[1]:.1f} | {changed} | {better} | {worse} | {hard[0]} | {hard[1]} |")
    for diff, name, src, a, b, ref in sorted(notes):
        print(f"\n{name} {diff:+.0f} {src}\n  off: {a}\n  on:  {b}\n  ref: {ref}")


if __name__ == "__main__":
    if sys.argv[1] == "select":
        select(sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]) if len(sys.argv) > 5 else 60)
    else:
        score(sys.argv[2])
