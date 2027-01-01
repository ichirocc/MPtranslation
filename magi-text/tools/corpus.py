"""The lines for tools/parity.sh: every Japanese, Nepali and Vietnamese text of the repository (the strings of the
Java tests, the training and test sets, the rule tables), once for each entry point that takes such a text."""
import glob
import os
import json
import re
import sys

JA = ("phr", "phrne", "phrvi", "withback", "usual", "near", "declines", "count", "heard", "surname")
NE = ("nenum", "nesaid", "spell", "punct", "nereq", "call", "last", "quote")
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
        yield from (f"{kind}\t{text}" for kind in ("viin", "viam", "visaid", "viread"))
        yield f"own\tvi\tja\t{text}"


# the app's MagiText kinds (Parity.java "app:"): one text, or a text and its translation
APP_JA = ("idioms", "dialect", "norm", "modern", "person", "asks_ja", "fragment")
APP_NE = ("hindi", "pieces_in", "deliberative", "not_without", "first_past")
MSG = re.compile(r"<\|plamo:val\|>(ja|ne|vi)<\|plamo:msg\|>([^<]*)<\|plamo:tag\|>output<\|plamo:key\|>lang<\|plamo:val\|>(ja|ne|vi)")


def pairs():
    """(ja, ne) of the training sets and the checks' own pairs"""
    found = set()
    for path in glob.glob("tools/**/*.jsonl", recursive=True):
        for line in open(path, encoding="utf-8"):
            row = json.loads(line) if line.strip() else {}
            m = MSG.search(str(row.get("prompt", "")))
            target = str(row.get("target", "")).split("<|plamo:tag|>")[0].strip()
            if m and target and "\t" not in target and "\n" not in target and "\t" not in m[2]:
                if (m[1], m[3]) == ("ja", "ne"):
                    found.add((m[2].strip(), target))
                elif (m[1], m[3]) == ("ne", "ja"):
                    found.add((target, m[2].strip()))
    for line in open("magi-text/src/check/java_parity.tsv", encoding="utf-8"):
        f = line.rstrip("\n").split("\t")
        if len(f) >= 3 and f[0] in ("ja-ne", "ne-ja"):
            found.add((f[1], f[2]) if f[0] == "ja-ne" else (f[2], f[1]))
    return sorted(found)


def app_lines(text):
    if re.search("[ぁ-んァ-ヶ一-龥]", text):
        yield from (f"app:{kind}\t{text}" for kind in APP_JA)
    elif re.search("[\u0900-\u097f]", text):
        yield from (f"app:{kind}\t{text}" for kind in APP_NE)


# made-up Vietnamese outputs with "tôi" for the unsaid-subject finish (ViUnsaidSubject)
VI_OUT = ("Đầu tôi hơi đau.", "Tôi bị tức ngực.", "Sau bữa sáng tôi đã nôn.", "Cân nặng của tôi giảm.", "Hãy giúp tôi.", "tôi")
# made-up Vietnamese inputs for the 彼 / 彼女 left out of the Japanese (JaUnsaidPerson)
VI_IN = ("Bà uống thuốc chưa?", "Bà ấy khóc.", "Ông nằm viện rồi.", "Nó bị sốt.")


def pair_lines(ja, ne):
    yield f"app:check_ne\t{ja}\t{ne}"
    yield f"app:check_ja\t{ne}\t{ja}"
    yield f"app:care_ne\t{ja}\t{ne}"
    yield f"app:particles\t{ja}\t{ne}"
    yield f"app:day\t{ja}\t{ne}"
    yield f"app:unsaid\t{VI_OUT[len(ja) % len(VI_OUT)]}\t{ja}"
    yield f"app:unsaid_ja\t{ja}\t{VI_IN[len(ja) % len(VI_IN)]}"
    yield f"app:unsaid_ne\t{ja}\t{ne}"
    yield f"app:pieces\t{ne}\t{ja}"
    yield f"app:pieces_out\t{ne}\t{ja}"
    yield f"app:finish_ja\t{ja}\t{ne}"
    yield f"app:finish_ne\t{ne}\t{ja}"
    yield f"app:tone\t{ja}\t{ne}\tne"
    yield f"app:clarify\t{ja}\t{ja}"
    yield f"app:tense_lost\t{ne}\t{ja}"
    yield f"app:dropped\t{ja}\t{ne}\tja"
    yield f"app:dropped\t{ne}\t{ja}\tne"
    yield f"app:alt_order\t{ne}\t{ne}"
    yield f"app:over\t{ja}\tja"
    yield f"app:over\t{ne}\tne"
    for person in ("ME", "YOU", "NOT_ME"):
        yield f"app:contradicts\t{person}\t{ne}"
        yield f"app:with_subject\t{person}\t{ja}"


def turn_lines(before, now):
    """Rules that read an earlier turn, or more than one text of this one."""
    (pja, pne), (ja, ne) = before, now
    if len(ne) >= 8 and len(pne) >= 8:
        yield f"app:copied\t{ja}\t{ne}\t{pja}\t{pne}"
        yield f"app:copied\t{ja}\t{pne}\t\t\t{pja}\t{pne}"
    yield f"app:copied_short\t{ja}\t{ne}\t{pja}\t{pne}"
    yield f"app:copied_short\t{ja}\t{pne}\t{pja}\t{pne}"
    yield f"app:chrf\t{ne}\t{pne}"
    yield f"app:chrf\t{ja}\t{ja}"
    yield f"app:score\t{ja}\t{ne}\t{ja}"
    yield f"app:score\t{ja}\t{ne}\t{pja}\t{ne.split()[0]}\t{pne.split()[0]}"
    yield f"app:alt_numbers\t{ja}\t{ne}\tja\tne"
    yield f"app:alt_numbers\t{ne}\t{ja}\tne\tja"
    yield f"app:alt_numbers\t{ja}\t{pne}\tja\tvi"
    yield f"app:alt_i\t{ne}\t{pne}\t{ja}"
    yield f"app:alt_agrees\t{ja}\t{pja}\t{ja}"
    yield f"app:alt_agrees\t{ja}\t{pja}"
    yield f"app:alt_word\t{ja}\tne\t{ja[:2]}\t{ne.split()[0]}"
    yield f"app:alt_word\t{ja}\tne\t{ja[:2]}\t{ja[:2]}"
    yield f"app:alt_word\t{ja}\tne\t{pja[:2]}\t{ne.split()[0]}"
    for kind in ("DECLINE", "CONSENT"):
        yield f"app:flipped\t{kind}\t{ne}\tne"
        yield f"app:flipped\t{kind}\t{ne}\tvi"


MY_WORDS = (("申し送り", "हस्तान्तरण", "bàn giao"), ("レク", "मनोरञ्जन", "giải trí"), ("目", "आँखा", "mắt"),
            ("おはよう", "शुभ प्रभात", "chào buổi sáng"), ("家族会議", "परिवार बैठक", "buổi họp gia đình"))


def my_lines(at, ja, ne):
    """The user's own words (the rows Parity.java and examples/parity.rs give), in and out of the sentence."""
    w, wne, wvi = MY_WORDS[at % len(MY_WORDS)]
    held = f"{ja[:2]}\t{ne.split()[0]}\t1\t{w}\tx\t\t{w[:1]}\ty\t"
    for text in (ja, f"{w}は{ja}", f"{w}{ja}", f"ア{w}ス{ja}"):
        yield f"app:my_first\tt\tja\tne\t{text}\t{held}"
        yield f"app:my_first\tt\tja\tvi\t{text}"
        yield f"app:my_missing\tt\tja\tne\t{text}\t{ne}"
        yield f"app:my_missing\tt\tja\tne\t{text}\t{wne[:-1]} {ne}"
        yield f"app:my_missing\tt\tja\tvi\t{text}\t{wvi.split(' ', 1)[-1]} {ne}"
    yield f"app:my_first\tt\tne\tja\t{wne} {ne}\t{held}"
    yield f"app:my_missing\tt\tne\tja\t{wne} {ne}\t{ja}"
    yield f"app:my_missing\tt\tne\tja\t{wne} {ne}\t{w}{ja}"
    for text in (w, f" {w}。", f"{w}？", ja):
        yield f"app:my_whole\tt\tja\tne\t{text}"
        yield f"app:my_whole\tt\tja\tvi\t{text}"
    yield f"app:my_whole\tt\tne\tja\t{wne}।"
    yield f"app:my_whole\tt\tvi\tja\t{wvi.upper()}!"


NE_DIGITS = str.maketrans("०१२३४५६७८९", "0123456789")
NUMBER = re.compile(r"[0-9०-९]+")


def zero_lines(ne):
    """A number of the Nepali with a zero more or less asked back, as the validator reports the slip."""
    for n in {m.group().translate(NE_DIGITS) for m in NUMBER.finditer(ne)}:
        for lost in (n + "0", n + "000", n[:-1] if n.endswith("0") and len(n) > 1 else n + "00000", n, str(int(n) + 1)):
            for setting in ("1", ""):
                yield f"app:zeros\t{ne}\t{setting}\tlost\t1\t{lost}\tadded\t1\t{n}"
        yield f"app:zeros\t{ne}\t1\tlost\t\t{n}0\tadded\t1\t{n}"
        yield f"app:zeros\t{ne}\t1\tlost\t1\t{n}0"
        yield f"app:zeros\t{ne}\t1\tlost\t1\t{n}0\tadded\t1\t{n}\tadded\t1\t7"


with open(sys.argv[1], "w", encoding="utf-8") as out:
    out.writelines(line + "\n" for text in texts() for line in lines(text))
    out.writelines(line + "\n" for text in texts() for line in app_lines(text))
    out.writelines(line + "\n" for ja, ne in pairs() for line in pair_lines(ja, ne))
    both = [p for p in pairs() if p[0].strip() and p[1].strip()]
    out.writelines(line + "\n" for before, now in zip(both, both[1:]) for line in turn_lines(before, now))
    out.writelines(line + "\n" for at, (ja, ne) in enumerate(both) for line in my_lines(at, ja, ne))
    out.writelines(line + "\n" for _, ne in both for line in zero_lines(ne))


def flow_lines(tables):
    """Sentences for the whole way to the model (Parity.java's flow): the pairs, magi-text/tools/sentences/<src>-<tgt>.tsv
    (a sentence a line, # for a note) and tables of src, tgt, sentence given by hand (those that may not be in the repository)."""
    for ja, ne in both:
        yield f"flow\tja\tne\t{ja}"
        yield f"flow\tja\tvi\t{ja}"
        yield f"flow\tne\tja\t{ne}"
    for path in sorted(glob.glob("magi-text/tools/sentences/*-*.tsv")):
        src, tgt = os.path.basename(path)[:-4].split("-")
        for line in open(path, encoding="utf-8"):
            text = line.rstrip("\n").split("\t")[-1].strip()
            if text and not line.startswith("#"):
                yield f"flow\t{src}\t{tgt}\t{text}"
    for path in tables:
        for line in open(path, encoding="utf-8"):
            f = line.rstrip("\n").split("\t")
            if len(f) >= 3 and f[2].strip() and not line.startswith("#"):
                yield f"flow\t{f[0]}\t{f[1]}\t{f[2]}"


def neg_lines():
    """NegRequest.repair: the pairs that the rule's own test rows hold (few other pairs reach it), and all the others."""
    for line in open("magi-text/src/rewrite/java_parity.tsv", encoding="utf-8"):
        f = line.rstrip("\n").split("\t")
        if f[0] == "neg" and len(f) == 4:
            yield f"neg\t{f[1]}\t{f[2]}"
    for ja, ne in both:
        yield f"neg\t{ja}\t{ne}"


with open(sys.argv[1], "a", encoding="utf-8") as out:
    out.writelines(line + "\n" for line in sorted(set(neg_lines())))

# corpus.py out.tsv [flow.tsv [table ...]]
if len(sys.argv) > 2:
    with open(sys.argv[2], "w", encoding="utf-8") as out:
        out.writelines(line + "\n" for line in sorted(set(flow_lines(sys.argv[3:]))))
