"""Scores translate_tsv outputs: python3 score.py <dir> > table.md

Reads <dir>/<set>_<mode>.tsv (columns: ja, ne, source, reference, translation,
hard issues, ms, steps). For each set and mode: chrF++ (one reference), the
translations with a hard issue, those with a lost negation (the meaning check),
the requests not to do something that the translation lost (neg.py), and how
often a translation with examples was made again without them. Lists every
request lost with examples but kept without, and the reverse.
"""
import glob
import os
import sys

import sacrebleu

from neg import ja_asks_not_to, lost


def read(path):
    out = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            c = line.rstrip("\n").split("\t")
            if len(c) >= 8:
                out.append(c)
    return out


def main():
    d = sys.argv[1]
    runs = {}
    for path in sorted(glob.glob(os.path.join(d, "*_*.tsv"))):
        name = os.path.basename(path)[:-4]
        s, mode = name.rsplit("_", 1)
        runs.setdefault(s, {})[mode] = read(path)
    print("| set | mode | n | chrF++ | hard | negation lost | request lost (of requests) | examples dropped | ms/sentence |")
    print("|---|---|---|---|---|---|---|---|---|")
    for s, modes in runs.items():
        for mode, rows in sorted(modes.items()):
            hyp = [r[4] for r in rows]
            ref = [r[3] for r in rows]
            chrf = sacrebleu.corpus_chrf(hyp, [ref], word_order=2).score
            hard = sum(1 for r in rows if r[5].strip())
            neg = sum(1 for r in rows if "NEGATION_LOST" in r[5])
            req = sum(1 for r in rows if ja_asks_not_to(r[2]))
            req_lost = sum(1 for r in rows if lost(r[2], r[4]))
            dropped = sum(1 for r in rows if "examples-dropped" in r[7])
            ms = sum(int(r[6]) for r in rows if r[6].isdigit()) / max(1, len(rows))
            print(
                f"| {s} | {mode} | {len(rows)} | {chrf:.1f} | {hard} | {neg} | "
                f"{req_lost} ({req}) | {dropped} | {ms:.0f} |"
            )
    for s, modes in runs.items():
        for mode, rows in sorted(modes.items()):
            hard_rows = [r for r in rows if r[5].strip()]
            if hard_rows:
                print(f"\n### {s} ({mode}): every hard issue ({len(hard_rows)})\n")
                for r in hard_rows:
                    print(f"- {r[2]}\n  - {r[4]} ({r[5]}; {r[7]})\n  - reference: {r[3]}")
    for s, modes in runs.items():
        for mode, rows in sorted(modes.items()):
            lost_rows = [r for r in rows if lost(r[2], r[4])]
            if lost_rows:
                print(f"\n### {s} ({mode}): every request lost ({len(lost_rows)})\n")
                for r in lost_rows:
                    print(f"- {r[2]}\n  - {r[4]} ({r[7]})\n  - reference: {r[3]}")
    for s, modes in runs.items():
        if "ex" not in modes or "noex" not in modes:
            continue
        noex = {r[2]: r for r in modes["noex"]}
        for label, want in (("lost with examples only", True), ("lost without examples only", False)):
            diff = [
                (r, noex[r[2]])
                for r in modes["ex"]
                if r[2] in noex and lost(r[2], r[4]) == want and lost(r[2], noex[r[2]][4]) != want
            ]
            if diff:
                print(f"\n### {s}: request {label} ({len(diff)})\n")
                for e, n in diff:
                    print(f"- {e[2]}\n  - with: {e[4]} ({e[7]})\n  - without: {n[4]}")


if __name__ == "__main__":
    main()
