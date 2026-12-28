"""The lines for tools/parity.sh: every Japanese, Nepali and Vietnamese text of the repository (the strings of the
Java tests, the training and test sets, the rule tables), once for each entry point that takes such a text."""
import glob
import json
import re
import sys

JA = ("phr", "phrne", "phrvi", "withback", "usual", "declines", "count", "heard", "surname")
NE = ("nenum", "spell", "punct", "nereq", "call", "last", "quote")
# what was said before, for the rules that need a word of it
EARLIER = "ベッドから車椅子へ移乗します。食事の介助と、入浴と排泄の介助をします。体位交換の時間です。"
# the names a user registered, in every form the setting takes, and terms of the dictionaries
SETTING = "古田=フルタ/フルッタ／ウルタ、伊藤＝イトウ,大月=お薬さん 加藤=カトウ・山田さん、鈴木=スズキ/すず、=ア、佐久間=ッー/ーーー"
TERMS = "松本/松本市/口腔ケア/車椅子/血圧/服薬/入浴介助/入浴/着替え/x"


def texts():
    found = set()

    def add(text):
        for part in re.split(r"[\t\n]", text):
            part = part.strip()
            if 1 < len(part) < 400 and "\r" not in part and "\\" not in part:
                found.add(part)

    def walk(node):
        if isinstance(node, str):
            add(node)
        elif isinstance(node, (dict, list)):
            for n in node.values() if isinstance(node, dict) else node:
                walk(n)

    for path in glob.glob("app/src/test/java/**/*.java", recursive=True):
        for m in re.finditer(r'"((?:[^"\\\n]|\\.)*)"', open(path, encoding="utf-8").read()):
            add(m[1])
    for path in glob.glob("tools/**/*.tsv", recursive=True) + glob.glob("app/src/main/resources/jane/*.tsv"):
        add(open(path, encoding="utf-8", errors="ignore").read())
    for path in glob.glob("tools/**/*.jsonl", recursive=True):
        for line in open(path, encoding="utf-8"):
            if line.strip():
                walk(json.loads(line))
    # every surname, alone, after another kanji and with a given name
    names = {}
    for table in ("surnames", "given_names"):
        rows = open(f"app/src/main/resources/jane/{table}.txt", encoding="utf-8").read().split("\n")
        names[table] = [r.split("=") for r in rows if "=" in r and not r.startswith("#")]
    given = names["given_names"]
    for i, (kanji, kana) in enumerate(names["surnames"]):
        first = given[i % len(given)]
        add(f"{kanji}さんと大{kanji}様、{kanji}{first[0]}さん")
        add(f"{kana}・{first[1]}")
    for kanji, kana in given:
        add(f"{kanji}ちゃんは{kana}です")
    # every reading the recognizer's names are found by: katakana, hiragana, a mark too many, inside another word
    for table in ("name_kanji", "place_kanji"):
        for row in open(f"app/src/main/resources/jane/{table}.tsv", encoding="utf-8").read().split("\n"):
            if "\t" in row and not row.startswith("#"):
                kana, kanji = row.split("\t")[:2]
                hira = "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in kana)
                add(f"{kana}さん、{hira}様と{kana}主任、{kana[:2]}ー{kana[2:]}先生。{kana[:1]}ッ{kana[1:]}くん、お{hira}さん")
                add(f"{kana}へ、{hira}に。{kana}市と{hira}")
                add(f"{kanji}産年をお待たせ、{kanji}産ね")
    for name in ("いどう", "ふるだ", "ウルダ", "カドー", "すすき", "スッズキ", "かどう", "ーー", "お薬"):
        add(f"{name}さんは{name}、{name}先生")
    return sorted(found)


def lines(text):
    if re.search("[ぁ-んァ-ヶ一-龥]", text):
        yield from (f"{kind}\t{text}" for kind in JA)
        yield f"names\t{text}\t{SETTING}\t{TERMS}"
        yield f"context\t{text}\t{EARLIER}"
        for word in set(re.findall("[ァ-ヺー・]{2,}", text)):
            yield f"kana\t{word}"
        for kind in ("own", "terms", "book"):
            yield f"{kind}\tja\tne\t{text}"
        for kind in ("own", "terms", "book"):
            yield f"{kind}\tja\tvi\t{text}"
    elif re.search("[\u0900-\u097f]", text):
        yield from (f"{kind}\t{text}" for kind in NE)
        for kind in ("own", "terms", "book"):
            yield f"{kind}\tne\tja\t{text}"
    elif re.search("[ăâđêôơưĂÂĐÊÔƠƯ\u1ea0-\u1ef9áàéèíìóòúùýãõũĩ]", text):
        yield f"viin\t{text}"
        yield f"own\tvi\tja\t{text}"


with open(sys.argv[1], "w", encoding="utf-8") as out:
    out.writelines(line + "\n" for text in texts() for line in lines(text))
