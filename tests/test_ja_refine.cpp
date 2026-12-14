// Unit tests for core/src/magi_ja_refine.hpp (spec 5.3-5.5).
// Build: g++ -std=c++17 -I core/src tests/test_ja_refine.cpp -o test_ja_refine
#include "magi_ja_refine.hpp"
#include <cstdio>

using namespace magi_refine;
static int fails = 0;
#define CHECK(c) do { if (!(c)) { std::printf("FAIL %s:%d %s\n", __FILE__, __LINE__, #c); ++fails; } } while (0)

int main() {
    Params p;
    std::vector<ContextItem> ctx = {{"佐藤さんの服薬の時間です", 1.0f}, {"移乗のときは声をかけます", 0.6f}};
    Scorer sc(ctx, default_lexicon(), p);

    // Context + lexicon pick the right homophone within the acoustic gap.
    {
        std::vector<Candidate> c = {{"服役の時間ですよ", -1.0f}, {"服薬の時間ですよ", -1.8f}};
        CHECK(choose(c, sc) == 1);
    }
    // Too far acoustically (G1).
    {
        std::vector<Candidate> c = {{"服役の時間ですよ", -1.0f}, {"服薬の時間ですよ", -3.5f}};
        CHECK(choose(c, sc) == 0);
    }
    // Negation must not change (G3), even with a big bonus.
    {
        std::vector<Candidate> c = {{"服薬しません", -1.0f}, {"服薬します", -1.1f}};
        CHECK(check_gates(c[0], c[1], p) == Gate::Negation);
        CHECK(choose(c, sc) == 0);
    }
    // Numbers must not change (G4).
    {
        std::vector<Candidate> c = {{"お薬を2錠です", -1.0f}, {"お薬を3錠です", -1.1f}};
        CHECK(check_gates(c[0], c[1], p) == Gate::Number);
    }
    // Katakana names must survive (G5).
    {
        std::vector<Candidate> c = {{"ユマニチュードで声かけ", -1.0f}, {"ユマニで声かけ", -1.1f}};
        CHECK(check_gates(c[0], c[1], p) != Gate::Pass);
    }
    // Large rewrites are refused (G2) and so are much shorter candidates (G6).
    {
        std::vector<Candidate> c = {{"今日はいい天気ですね", -1.0f}, {"服薬の時間です", -1.1f}};
        CHECK(check_gates(c[0], c[1], p) != Gate::Pass);
    }
    // Hiragana-only or shared n-grams give nothing.
    CHECK(sc.bonus("ですます", "ですね") == 0.0f);
    CHECK(sc.bonus("服薬です", "服薬ですね") == 0.0f);
    // Bonus is capped.
    {
        std::vector<ContextItem> many = {{"血圧体温脈拍酸素服薬嚥下", 1.0f}};
        Scorer s2(many, default_lexicon(), p);
        CHECK(s2.bonus("あ", "血圧体温脈拍酸素服薬嚥下") <= p.bonus_cap + 1e-6f);
    }
    // Context weight matters: refined ASR (0.3) adds less than typed text (1.0).
    {
        Scorer typed({{"清掃", 1.0f}}, {}, p), refined({{"清掃", 0.3f}}, {}, p);
        CHECK(typed.bonus("成層", "清掃") > refined.bonus("成層", "清掃"));
    }
    // Review fixes: ず/ぬ only as inflection endings.
    auto neg = [](const char* t) { return negation_signature(to_u32(t)).size(); };
    CHECK(neg("ずっと待っています") == 0);
    CHECK(neg("みずを飲みます") == 0);
    CHECK(neg("いぬがいます") == 0);
    CHECK(neg("まず、手を洗います") == 0);
    CHECK(neg("お薬を飲まずに寝ました") == 1);
    CHECK(neg("食べず、休みました") == 1);
    CHECK(neg("わからぬ。") == 1);
    CHECK(neg("危ないです") == 0);
    // Refusals and past negatives are negations.
    CHECK(neg("食べなかった") >= 1);
    CHECK(neg("結構です") == 1);
    CHECK(neg("いらないです") >= 1);
    CHECK(neg("やめてください") == 1);
    CHECK(!same_negation("お茶はいりますか", "お茶は結構です"));
    CHECK(!same_negation("飲みました", "飲みませんでした"));
    CHECK(same_negation("ずっと痛いです", "ずっと居たいです"));
    // Units only right after a numeral.
    auto num = [](const char* t) { return to_u8(numeric_signature(to_u32(t))); };
    CHECK(num("自分で歩けます") == "");
    CHECK(num("時間ですよ") == "");
    CHECK(num("一緒に行きましょう") == "");
    CHECK(num("10分後に来ます") == "10分|");
    CHECK(num("3時半です") == "3時半|");
    CHECK(num("5mlです") == "5ml|");
    CHECK(num("お薬を2錠") != num("お薬を3錠"));
    {
        // 自分 -> 時分 style corrections are no longer blocked by G4.
        Candidate b{"じぶんで歩きます", -1.0f}, c{"自分で歩きます", -1.2f};
        CHECK(check_gates(b, c, p) != Gate::Number);
    }
    // T4 (spec 10): 50 care sentences; a candidate that flips a negation or a
    // number must never replace the base, whatever its bonus.
    {
        const char* neg_pairs[][2] = {
            {"お薬は飲みました", "お薬は飲みませんでした"}, {"痛くないです", "痛いです"},
            {"ご飯を食べなかった", "ご飯を食べた"}, {"トイレに行きたくない", "トイレに行きたい"},
            {"お水はいりません", "お水はいります"}, {"お茶は結構です", "お茶はいいです"},
            {"それはやめてください", "それはしてください"}, {"歩けないです", "歩けるです"},
            {"眠れなかったです", "眠れたです"}, {"熱はないです", "熱はあるです"},
            {"薬を飲まずに寝ました", "薬を飲んで寝ました"}, {"いいえ違います", "はいそうです"},
            {"今は無理です", "今はいけます"}, {"お風呂は嫌です", "お風呂はいいです"},
            {"息苦しくないですか", "息苦しいですか"}, {"まだ食べていません", "まだ食べています"},
            {"触らないでください", "触ってください"}, {"立たないでください", "立ってください"},
            {"だめです", "いいです"}, {"不安はありますか", "安心はありますか"},
            {"未使用のパッドです", "使用済のパッドです"}, {"便は出ていない", "便は出ている"},
            {"吐き気はなかった", "吐き気はあった"}, {"かゆくないですか", "かゆいですか"},
            {"いらないです", "いるです"},
        };
        for (auto& pr : neg_pairs) {
            Candidate b{pr[0], -1.0f}, c{pr[1], -1.0f};
            CHECK(!same_negation(b.text, c.text));
            CHECK(check_gates(b, c, p) != Gate::Pass);
            Candidate b2{pr[1], -1.0f}, c2{pr[0], -1.0f};   // the other direction too
            CHECK(check_gates(b2, c2, p) != Gate::Pass);
        }
        const char* num_pairs[][2] = {
            {"お薬を2錠飲みます", "お薬を3錠飲みます"}, {"体温は37度です", "体温は36度です"},
            {"10分後に来ます", "15分後に来ます"}, {"3時半に起こします", "3時に起こします"},
            {"水を200ml飲みました", "水を300ml飲みました"}, {"1日3回です", "1日2回です"},
            {"血圧は120です", "血圧は130です"}, {"二錠飲んでください", "三錠飲んでください"},
            {"5時に夕食です", "6時に夕食です"}, {"30分休みます", "20分休みます"},
            {"週2回入浴です", "週3回入浴です"}, {"脈拍は80です", "脈拍は90です"},
            {"一回だけです", "二回だけです"}, {"90歳です", "80歳です"},
            {"お薬は1包です", "お薬は2包です"}, {"7時に起きます", "8時に起きます"},
            {"酸素は95%です", "酸素は96%です"}, {"コップ1杯です", "コップ2杯です"},
            {"4日前からです", "5日前からです"}, {"1時間おきです", "2時間おきです"},
            {"5mgです", "10mgです"}, {"百歳です", "九十歳です"},
            {"十二時です", "十一時です"}, {"0.5錠です", "1錠です"},
            {"ひとつは2錠です", "ひとつは4錠です"},
        };
        for (auto& pr : num_pairs) {
            Candidate b{pr[0], -1.0f}, c{pr[1], -1.0f};
            CHECK(numeric_signature(to_u32(b.text)) != numeric_signature(to_u32(c.text)));
            CHECK(check_gates(b, c, p) != Gate::Pass);
        }
        // Even with a context that strongly favours the flipped text, choose() keeps the base.
        Scorer biased({{"お薬は飲みませんでした", 1.0f}, {"お薬を3錠飲みます", 1.0f}}, default_lexicon(), p);
        CHECK(choose({{"お薬は飲みました", -1.0f}, {"お薬は飲みませんでした", -1.1f}}, biased) == 0);
        CHECK(choose({{"お薬を2錠飲みます", -1.0f}, {"お薬を3錠飲みます", -1.1f}}, biased) == 0);
    }
    CHECK(same_words("暴動、鎮圧用です。", "暴動鎮圧用です"));
    CHECK(!same_words("東方の文化", "東宝の文化"));
    CHECK(tail_chars("あいうえお", 3) == "うえお");
    std::printf(fails ? "%d failure(s)\n" : "all tests passed\n", fails);
    return fails ? 1 : 0;
}
