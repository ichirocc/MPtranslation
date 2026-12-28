"""Compares plamo_ids outputs: python3 compare.py <name>=<file> <name>=<file> ...

For each pair: how many sentences have the same text, and the ones that differ. Then the
speed of each run.
"""
import itertools
import sys


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return [line.rstrip("\n").split("\t") for line in f]


def main():
    runs = {}
    for a in sys.argv[1:]:
        name, path = a.split("=", 1)
        runs[name] = read(path)
    if len({len(r) for r in runs.values()}) != 1:
        sys.exit("the runs have different numbers of sentences: "
                 + ", ".join(f"{n} {len(r)}" for n, r in runs.items()))
    for (a, x), (b, y) in itertools.combinations(runs.items(), 2):
        differ = [(p, q) for p, q in zip(x, y) if p[3] != q[3]]
        print(f"SAME\t{a} / {b}\t{len(x) - len(differ)} of {len(x)}")
        for p, q in differ:
            print(f"DIFF\t{a} / {b}\t{p[0]}>{p[1]}\t{p[2]}\t{p[3]}\t{q[3]}")
    for name, r in runs.items():
        read_tokens, read_ms, tokens, ms = (sum(int(c[i]) for c in r) for i in (4, 5, 6, 7))
        print(f"SPEED\t{name}\tprompt {read_ms / max(read_tokens, 1):.2f} ms a token"
              f"\twritten {ms / max(tokens, 1):.2f} ms a token")


if __name__ == "__main__":
    main()
