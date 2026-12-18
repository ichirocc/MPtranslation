"""The request-not-to check of core-rs/src/neg_request.rs, for the scores (keep the
two in step)."""
import re

JA_NOT_TO = re.compile(
    r"ないで(?:ください|下さい|くれ|ほしい|欲しい|もらえ|いただけ|頂け|おいて|ね|よ|[。！!]|$)"
    r"|(?<!なく)(?:ては|では|ちゃ|じゃ)(?:いけ|だめ|ダメ|駄目)"
)
NE_NOT_TO_WORD = re.compile(
    "^न[\u0915-\u0939\u0905-\u0914].*(?:नुहोस्|नुहोला|नुस्|नू|नु|ऊ|ओ|ोस्|नुपर्छ|नुपर्दछ|ने)$"
)
NE_NOT_TO_PHRASE = re.compile(
    "न[\u0915-\u0939][\u0900-\u0963]* है|हुँदैन|हुन्न|पाइँदैन|पाइन्न|मिल्दैन|मनाही|निषेध"
)
NE_WORD = re.compile("[\u0900-\u0963\u0966-\u097f]+")
NE_DO_REQUEST = re.compile("^गर(?:्नुहोस्|्नुहोला|्नुस्|्नू|्नु)?$")
# a few words of check/ne.rs NOT_NEGATION (the Rust code asks the meaning check)
NOT_NEGATION = ("नमस्ते", "नमस्कार", "नयाँ", "नजिक", "नर्स", "नम्बर", "नरम", "नतिजा", "नक्सा")


def ja_asks_not_to(ja):
    return bool(JA_NOT_TO.search(ja))


def ne_asks_not_to(ne):
    if NE_NOT_TO_PHRASE.search(ne):
        return True
    words = NE_WORD.findall(ne)
    if any(NE_NOT_TO_WORD.match(w) for w in words):
        return True
    return any(
        a.startswith("न") and len(a) >= 3 and not a.startswith(NOT_NEGATION) and NE_DO_REQUEST.match(b)
        for a, b in zip(words, words[1:])
    )


def lost(ja, ne):
    return ja_asks_not_to(ja) and not ne_asks_not_to(ne)
