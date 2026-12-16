// Unit tests for core/src/magi_glossary.hpp (care glossary ported from MagiTranslator).
// Build: g++ -std=c++17 -I core/src tests/test_glossary.cpp -o test_glossary
#include "magi_glossary.hpp"
#include <cstdio>
#include <fstream>

static int fails = 0;
#define CHECK(c) do { if (!(c)) { std::printf("FAIL %s:%d %s\n", __FILE__, __LINE__, #c); ++fails; } } while (0)

static bool has(const std::vector<MagiGlossary::Term>& v, const std::string& src, const std::string& tgt) {
    for (const auto& t : v) if (t.source == src && t.target == tgt) return true;
    return false;
}

int main() {
    MagiGlossary g;
    g.load_builtin();
    CHECK(g.size() > 250);

    // Japanese: longest first, a span is used once, results in source order.
    auto t = g.terms_ja_ne("車椅子への移乗を手伝います。");
    CHECK(t.size() == 2);
    CHECK(t.size() == 2 && t[0].source == "車椅子" && t[1].source == "移乗");
    CHECK(has(g.terms_ja_ne("おむつを替えます"), "おむつ", "डायपर"));
    CHECK(g.terms_ja_ne("今日はいい天気です。").empty());
    CHECK(g.terms_ja_ne("").empty());

    // Nepali: a word start, a case marker may follow, ँ == ं, stems take the conjugation.
    CHECK(has(g.terms_ne_ja("उहाँलाई बेडसोर छ।"), "बेडसोर", "褥瘡"));
    CHECK(has(g.terms_ne_ja("बेडसोरमा मलम लगाउनुहोस्।"), "बेडसोर", "褥瘡"));   // case marker
    CHECK(!has(g.terms_ne_ja("अबेडसोर"), "बेडसोर", "褥瘡"));                     // not a word start
    CHECK(!has(g.terms_ne_ja("बेडसोरी"), "बेडसोर", "褥瘡"));                      // longer word
    CHECK(has(g.terms_ne_ja("हजुरआमा पानी पिउँदा सर्कियो।"), "सर्कियो", "むせる"));   // stem: word as written
    CHECK(has(g.terms_ne_ja("उहाँ सर्किनुभयो।"), "सर्किनुभयो", "むせる"));
    CHECK(g.terms_ne_ja("आज मौसम राम्रो छ।").empty());

    // Limit and order.
    std::string many;
    for (int i = 0; i < 40; ++i) many += "車椅子、おむつ、移乗、";
    CHECK(g.terms_ja_ne(many).size() <= MagiGlossary::kMaxTerms);

    // Facility list overrides a built-in entry and adds new ones; markup is refused.
    const char* dir = "glossary_test_tmp_";
    {
        std::ofstream f(std::string(dir) + "glossary_ja_ne.tsv", std::ios::binary);
        f << "\xEF\xBB\xBF# facility\n車椅子\tव्हीलचेयर\nナースコール\tनर्स कल\n悪い\t<|plamo:tag|>\n";
    }
    CHECK(g.load_user(dir) == 2);
    CHECK(has(g.terms_ja_ne("車椅子を押します"), "車椅子", "व्हीलचेयर"));
    CHECK(has(g.terms_ja_ne("ナースコールを押してください"), "ナースコール", "नर्स कल"));
    CHECK(g.terms_ja_ne("悪いです").empty());
    std::remove((std::string(dir) + "glossary_ja_ne.tsv").c_str());

    // Invalid UTF-8 does not crash.
    CHECK(g.terms_ja_ne(std::string("\xE8\xBB", 2)).empty());

    if (fails) { std::printf("%d failure(s)\n", fails); return 1; }
    std::printf("glossary tests passed\n");
    return 0;
}
