// Unit tests for core/src/magi_text_util.hpp and the Whisper loop cut.
// Build: g++ -std=c++17 -I core/src tests/test_text_util.cpp -o test_text_util
#include "magi_text_util.hpp"
#include <cstdio>

using namespace magi_text;
static int fails = 0;
#define CHECK(c) do { if (!(c)) { std::printf("FAIL %s:%d %s\n", __FILE__, __LINE__, #c); ++fails; } } while (0)

int main() {
    // Language pairs.
    CHECK(valid_pair("ja", "ne") && valid_pair("ja", "vi") && valid_pair("ne", "ja") && valid_pair("vi", "ja"));
    CHECK(!valid_pair("ne", "vi") && !valid_pair("ja", "ja") && !valid_pair("en", "ja") && !valid_pair("ja", ""));

    // Questions never get a statement from the phrasebook.
    CHECK(ends_with_question("ठिक छ?"));
    CHECK(ends_with_question("không? "));
    CHECK(ends_with_question("はい？"));
    CHECK(!ends_with_question("ठिक छ।"));
    CHECK(phrase_key_is_question("大丈夫ですか", "ja"));
    CHECK(!phrase_key_is_question("はい", "ja"));
    CHECK(!phrase_key_is_question("ठिक छ", "ne"));

    // Care wording: whole forms only, no broken words, nothing doubled.
    CHECK(sanitize_care_output("आँखा मिलाउनुहोस्।", "ne") == "आँखामा हेर्नुहोस्।");
    CHECK(sanitize_care_output("आँखा मिलाएर बोल्नुहोस्।", "ne") == "आँखामा हेरेर बोल्नुहोस्।");
    CHECK(sanitize_care_output("आँखा मिलाउने", "ne") == "आँखा मिलाउने");   // unknown form untouched
    CHECK(sanitize_care_output("हेरचाह पाउने मान्छे", "ne") == "हेरचाह पाउने व्यक्ति");
    CHECK(sanitize_care_output("तलब पाउने मान्छे", "ne") == "तलब पाउने मान्छे");   // not a care recipient
    CHECK(sanitize_care_output("người nhận chăm sóc", "vi") == "người được chăm sóc");

    // Numbers must survive translation.
    CHECK(numbers_consistent("2錠飲んでください", "२ चक्की खानुहोस्।"));
    CHECK(numbers_consistent("3時半です", "It is 3:30"));
    CHECK(numbers_consistent("1,000円", "1000 yên"));
    CHECK(!numbers_consistent("2錠飲んでください", "3 चक्की खानुहोस्।"));
    CHECK(!numbers_consistent("10時に来ます", "म आउँछु।"));
    CHECK(numbers_consistent("こんにちは", "नमस्ते।"));

    // Output script.
    CHECK(script_matches("お水です。", "ja"));
    CHECK(!script_matches("पानी हो।", "ja"));
    CHECK(script_matches("पानी हो।", "ne"));
    CHECK(!script_matches("Nước.", "ne"));
    CHECK(script_matches("Uống nước nhé.", "vi"));
    CHECK(!script_matches("お水", "vi"));

    // Invalid UTF-8 anywhere in a model output is dropped.
    CHECK(strip_invalid_utf8("\x8d\x84\xc3\xbc\xe3\x82\x92") == "\xc3\xbc\xe3\x82\x92");
    CHECK(strip_invalid_utf8("\xe3\x81\x82\xe3\x81") == "\xe3\x81\x82");
    CHECK(strip_invalid_utf8("a\xc0\xaf" "b") == "ab");
    CHECK(strip_invalid_utf8("\xed\xa0\x80x") == "x");
    CHECK(strip_invalid_utf8("\xf0\x9f\x98\x80") == "\xf0\x9f\x98\x80");
    CHECK(strip_invalid_utf8("\xe0\xa4\xa8\xe0\xa4\xae") == "\xe0\xa4\xa8\xe0\xa4\xae");

    if (fails == 0) std::printf("all text util tests passed\n");
    return fails == 0 ? 0 : 1;
}
