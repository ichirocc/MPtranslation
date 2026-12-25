"""Sentences with the words of a word table (my_words.tsv), and how many of the chosen words
stand in their translation.
  make <my_words.tsv> <out.tsv>      src TAB dst TAB text TAB chosen words, "|" between them
  show <off.tsv> <on.tsv>            what translate_tsv wrote, without and with the table"""
import sys
import unicodedata

PLACE, EVENT, THING = range(3)
KINDS = [PLACE] * 4 + [EVENT] * 4 + [THING] * 4
FRAMES = {
    "ja": [
        ["{}はどこですか？", "田中さんは{}にいます。", "{}を掃除してください。", "{}には入らないでください。"],
        ["{}は10時からです。", "今日は{}がありません。", "{}に出てください。", "{}はもう終わりましたか？"],
        ["{}を持ってきてください。", "{}はどこにありますか？", "{}がありません。", "{}を田中さんに渡しました。"],
    ],
    "ne": [
        ["{} कहाँ छ?", "तनाकाजी {}मा हुनुहुन्छ।", "{} सफा गर्नुहोस्।", "{}मा नजानुहोस्।"],
        ["{} १० बजेदेखि हो।", "आज {} छैन।", "{}मा आउनुहोस्।", "{} सकियो?"],
        ["{} ल्याउनुहोस्।", "{} कहाँ छ?", "{} छैन।", "{} तनाकाजीलाई दिएँ।"],
    ],
    "vi": [
        ["{} ở đâu ạ?", "Ông Tanaka đang ở {}.", "Hãy dọn {}.", "Đừng vào {}."],
        ["{} bắt đầu lúc 10 giờ.", "Hôm nay không có {}.", "Hãy tham gia {}.", "{} đã xong chưa ạ?"],
        ["Hãy mang {} đến đây.", "{} ở đâu ạ?", "Không có {}.", "Em đã đưa {} cho ông Tanaka."],
    ],
}
WAYS = [("ja", "ne"), ("ja", "vi"), ("ne", "ja"), ("vi", "ja")]
COLUMN = {"ja": 0, "ne": 2, "vi": 3}


def make(table, out):
    lines = open(table, encoding="utf-8").read().splitlines()
    rows = [l.split("\t") for l in lines if l and not l.startswith("#")]
    assert len(rows) == len(KINDS)
    with open(out, "w", encoding="utf-8") as f:
        for src, dst in WAYS:
            for row, kind in zip(rows, KINDS):
                for frame in FRAMES[src][kind]:
                    text = frame.format(row[COLUMN[src]])
                    text = text[0].upper() + text[1:]
                    f.write(f"{src}\t{dst}\t{text}\t{row[COLUMN[dst]]}\n")


def show(off, on):
    def read(p):
        return [l.split("\t") for l in open(p, encoding="utf-8").read().splitlines()]

    def there(c):
        t = [unicodedata.normalize("NFC", x).lower() for x in (c[4], c[3])]
        return t[1] in t[0]

    a, b = read(off), read(on)
    for way in WAYS:
        both = [(x, y) for x, y in zip(a, b) if (x[0], x[1]) == way]
        marked = sum("TERM_MISSING" in y[5] for _, y in both)
        print(
            f"TABLESUM {way[0]}>{way[1]} sentences {len(both)} as written:"
            f" off {sum(there(x) for x, _ in both)} on {sum(there(y) for _, y in both)}"
            f" marked {marked}"
        )
    for x, y in zip(a, b):
        print("\t".join(["TABLE", "ok" if there(y) else "--", *y[:4], x[4], y[4], y[5]]))


if __name__ == "__main__":
    {"make": make, "show": show}[sys.argv[1]](*sys.argv[2:])
