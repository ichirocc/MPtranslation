"""Test sets for ja -> ne, from a checkout of the Android app's repository.

  python3 prepare.py <MagiTranslator checkout> <out dir>

Writes translate_tsv inputs (ja TAB ne TAB source TAB reference):
  daily.tsv    the 120 ja -> ne sentences of tools/llama/finetune/data/dev.tsv
  care.tsv     the 80 ja>ne lines of the staff talk (staff_talk_ja_ne.tsv)
  negreq.tsv   every Japanese request not to do something (〜ないでください ...) in
               the Android data with its Nepali, one per sentence; for counting
               the requests lost, not for chrF (many are in the phrase book, which
               gives them as examples only when the wording differs)
"""
import os
import re
import sys

from neg import ja_asks_not_to

DEVA = re.compile("[\u0900-\u097f]")
JP = re.compile("[\u3040-\u30ff\u4e00-\u9fff]")


def rows(path):
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            yield line.rstrip("\n").split("\t")


def pair(cols):
    ja = next((c for c in cols if JP.search(c) and not DEVA.search(c)), None)
    ne = next((c for c in cols if DEVA.search(c)), None)
    return ja, ne


def write(path, pairs):
    with open(path, "w", encoding="utf-8") as f:
        for ja, ne in pairs:
            f.write(f"ja\tne\t{ja}\t{ne}\n")
    print(f"{os.path.basename(path)}: {len(pairs)} sentences")


def main():
    m, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    data = os.path.join(m, "tools/llama/finetune/data")

    daily = [(c[1], c[2]) for c in rows(os.path.join(data, "dev.tsv")) if c[0] == "ja"]
    write(os.path.join(out, "daily.tsv"), daily)

    care = [
        (c[0], c[1])
        for c in rows(os.path.join(data, "staff_talk_ja_ne.tsv"))
        if len(c) >= 3 and c[2] == "ja>ne"
    ]
    write(os.path.join(out, "care.tsv"), care)

    sources = [
        os.path.join(data, "dev.tsv"),
        os.path.join(data, "staff_talk_ja_ne.tsv"),
        os.path.join(data, "claude_pairs.tsv"),
        os.path.join(m, "app/src/main/assets/jane/phrases_builtin.tsv"),
        os.path.join(m, "dictionaries/phrases.tsv"),
    ]
    seen, neg = set(), []
    for path in sources:
        for cols in rows(path):
            ja, ne = pair(cols)
            if ja and ne and ja not in seen and ja_asks_not_to(ja):
                seen.add(ja)
                neg.append((ja, ne))
    write(os.path.join(out, "negreq.tsv"), neg)


if __name__ == "__main__":
    main()
