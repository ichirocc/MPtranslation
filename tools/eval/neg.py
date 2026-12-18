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


def ja_asks_not_to(ja):
    return bool(JA_NOT_TO.search(ja))


def ne_asks_not_to(ne):
    if NE_NOT_TO_PHRASE.search(ne):
        return True
    return any(NE_NOT_TO_WORD.match(w) for w in NE_WORD.findall(ne))


def lost(ja, ne):
    return ja_asks_not_to(ja) and not ne_asks_not_to(ne)
