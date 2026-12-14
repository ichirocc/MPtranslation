#pragma once
// Context-based re-ranking of Japanese ASR candidates
// (docs/spec_ja_context_refine.md, sections 4.4 and 5.3-5.5).
//
// Pure functions only: no ONNX, no threads. The ASR engine produces the
// candidates (candidate 0 is always the greedy result); choose() returns the
// index of the candidate to use.
#include <algorithm>
#include <cstdint>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace magi_refine {

struct ContextItem {
    std::string text;
    float weight = 0.6f;   // typed 1.0, translation 0.8, ASR 0.6, refined ASR 0.3
};

struct Candidate {
    std::string text;
    float acoustic = 0.0f; // log probability (tokens + durations)
};

struct Params {
    float lambda = 1.0f;
    float ctx_unit = 0.4f, ctx_cap = 1.2f;
    float lex_unit = 0.6f, lex_cap = 1.2f;
    float bonus_cap = 2.0f;
    float max_acoustic_gap = 2.0f;     // G1
    float max_edit_ratio = 0.2f;       // G2
    int   min_edit_allowance = 2;      // G2
    float min_length_ratio = 0.7f;     // G6
};

// --- UTF-8 helpers ---------------------------------------------------------

inline std::vector<char32_t> to_u32(const std::string& s) {
    std::vector<char32_t> out;
    out.reserve(s.size());
    for (size_t i = 0; i < s.size();) {
        unsigned char c = static_cast<unsigned char>(s[i]);
        char32_t cp; int n;
        if (c < 0x80) { cp = c; n = 1; }
        else if ((c & 0xE0) == 0xC0) { cp = c & 0x1F; n = 2; }
        else if ((c & 0xF0) == 0xE0) { cp = c & 0x0F; n = 3; }
        else if ((c & 0xF8) == 0xF0) { cp = c & 0x07; n = 4; }
        else { ++i; continue; }
        if (i + n > s.size()) break;
        bool ok = true;
        for (int k = 1; k < n; ++k) {
            unsigned char cc = static_cast<unsigned char>(s[i + k]);
            if ((cc & 0xC0) != 0x80) { ok = false; break; }
            cp = (cp << 6) | (cc & 0x3F);
        }
        if (!ok) { ++i; continue; }
        out.push_back(cp);
        i += n;
    }
    return out;
}

inline std::string to_u8(const std::u32string& s) {
    std::string out;
    for (char32_t cp : s) {
        if (cp < 0x80) out += static_cast<char>(cp);
        else if (cp < 0x800) { out += static_cast<char>(0xC0 | (cp >> 6)); out += static_cast<char>(0x80 | (cp & 0x3F)); }
        else if (cp < 0x10000) { out += static_cast<char>(0xE0 | (cp >> 12)); out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F)); out += static_cast<char>(0x80 | (cp & 0x3F)); }
        else { out += static_cast<char>(0xF0 | (cp >> 18)); out += static_cast<char>(0x80 | ((cp >> 12) & 0x3F)); out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F)); out += static_cast<char>(0x80 | (cp & 0x3F)); }
    }
    return out;
}

inline bool is_kanji(char32_t c) {
    return (c >= 0x4E00 && c <= 0x9FFF) || (c >= 0x3400 && c <= 0x4DBF) ||
           (c >= 0xF900 && c <= 0xFAFF) || c == 0x3005; // 々
}
inline bool is_katakana(char32_t c) { return (c >= 0x30A1 && c <= 0x30FA) || c == 0x30FC; } // includes ー
inline bool is_hiragana(char32_t c) { return c >= 0x3041 && c <= 0x3096; }
inline bool is_word_char(char32_t c) {
    return is_kanji(c) || is_katakana(c) || is_hiragana(c) ||
           (c >= '0' && c <= '9') || (c >= 0xFF10 && c <= 0xFF19) ||
           (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z');
}

// Keep at most max_chars code points, dropping the start (spec 4.2).
inline std::string tail_chars(const std::string& s, size_t max_chars) {
    auto u = to_u32(s);
    if (u.size() <= max_chars) return s;
    return to_u8(std::u32string(u.end() - static_cast<std::ptrdiff_t>(max_chars), u.end()));
}

// --- n-grams ---------------------------------------------------------------

// 2..4 code point n-grams made only of word characters and containing at
// least one kanji or katakana (spec 5.3: hiragana-only or symbol n-grams such
// as "です" or "、" are never counted).
inline void content_ngrams(const std::vector<char32_t>& u, std::unordered_set<std::u32string>& out) {
    for (size_t i = 0; i < u.size(); ++i) {
        bool strong = false;
        for (size_t n = 1; n <= 4 && i + n <= u.size(); ++n) {
            char32_t c = u[i + n - 1];
            if (!is_word_char(c)) break;
            if (is_kanji(c) || is_katakana(c)) strong = true;
            if (n >= 2 && strong) out.insert(std::u32string(u.begin() + static_cast<std::ptrdiff_t>(i), u.begin() + static_cast<std::ptrdiff_t>(i + n)));
        }
    }
}

// --- bonus (spec 5.3) --------------------------------------------------------

class Scorer {
public:
    Scorer(const std::vector<ContextItem>& ctx, const std::vector<std::string>& lexicon, Params p = {})
        : p_(p) {
        for (const auto& c : ctx) {
            std::unordered_set<std::u32string> g;
            content_ngrams(to_u32(c.text), g);
            for (const auto& x : g) {
                auto it = ctx_weight_.find(x);
                if (it == ctx_weight_.end() || it->second < c.weight) ctx_weight_[x] = c.weight;
            }
        }
        for (const auto& w : lexicon) {
            auto u = to_u32(w);
            if (u.size() >= 2) lex_.push_back(std::u32string(u.begin(), u.end()));
        }
    }

    // Bonus for what the candidate has and the base (greedy) candidate lacks.
    float bonus(const std::string& base, const std::string& cand) const {
        if (cand == base) return 0.0f;
        auto bu = to_u32(base), cu = to_u32(cand);
        std::unordered_set<std::u32string> bg, cg;
        content_ngrams(bu, bg);
        content_ngrams(cu, cg);
        // Context: count each matching new n-gram once, but an n-gram inside a
        // longer matching one adds nothing extra (longest match wins).
        std::vector<std::pair<std::u32string, float>> hits;
        for (const auto& g : cg) {
            if (bg.count(g)) continue;
            auto it = ctx_weight_.find(g);
            if (it != ctx_weight_.end()) hits.push_back({g, it->second});
        }
        std::sort(hits.begin(), hits.end(), [](const auto& a, const auto& b) { return a.first.size() > b.first.size(); });
        std::vector<std::u32string> taken;
        float ctx = 0.0f;
        for (const auto& h : hits) {
            bool inside = false;
            for (const auto& t : taken) if (t.find(h.first) != std::u32string::npos) { inside = true; break; }
            if (inside) continue;
            taken.push_back(h.first);
            ctx += p_.ctx_unit * h.second;
        }
        ctx = std::min(ctx, p_.ctx_cap);

        std::u32string b32(bu.begin(), bu.end()), c32(cu.begin(), cu.end());
        float lex = 0.0f;
        for (const auto& w : lex_) {
            if (count_sub(c32, w) > count_sub(b32, w)) lex += p_.lex_unit;
        }
        lex = std::min(lex, p_.lex_cap);
        return std::min(ctx + lex, p_.bonus_cap);
    }

    const Params& params() const { return p_; }

private:
    static size_t count_sub(const std::u32string& s, const std::u32string& w) {
        size_t n = 0;
        for (size_t p = s.find(w); p != std::u32string::npos; p = s.find(w, p + w.size())) ++n;
        return n;
    }
    Params p_;
    std::unordered_map<std::u32string, float> ctx_weight_;
    std::vector<std::u32string> lex_;
};

// --- safety gates (spec 5.4) -------------------------------------------------

inline size_t edit_distance(const std::vector<char32_t>& a, const std::vector<char32_t>& b) {
    std::vector<size_t> prev(b.size() + 1), cur(b.size() + 1);
    for (size_t j = 0; j <= b.size(); ++j) prev[j] = j;
    for (size_t i = 1; i <= a.size(); ++i) {
        cur[0] = i;
        for (size_t j = 1; j <= b.size(); ++j)
            cur[j] = std::min({prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] == b[j - 1] ? 0 : 1)});
        std::swap(prev, cur);
    }
    return prev[b.size()];
}

inline bool is_sentence_punct(char32_t c) {
    return c == U'、' || c == U'。' || c == U'！' || c == U'？' || c == U'!' || c == U'?' ||
           c == U',' || c == U'.' || c == U'…' || c == U' ' || c == U'　' || c == U'」';
}
// Hiragana of the a-row and e-row (the stems negative ず/ぬ attach to:
// 飲まず, 知らぬ, 食べず, せぬ).
inline bool is_a_or_e_row(char32_t c) {
    static const std::u32string k = U"あかがさざただなはばぱまやらわえけげせぜてでねへべぺめれ";
    return k.find(c) != std::u32string::npos;
}
inline bool starts_at(const std::vector<char32_t>& u, size_t i, const std::u32string& w) {
    if (i + w.size() > u.size()) return false;
    for (size_t k = 0; k < w.size(); ++k) if (u[i + k] != w[k]) return false;
    return true;
}

// G3: negation and refusal expressions. Returns one entry per occurrence;
// two texts must produce the same list (order-free) to pass.
// ず and ぬ count only as inflection endings (飲まずに, 知らぬ。), so ずっと,
// みず or いぬ do not match. ない after 危/少/切 (危ない, 少ない) is an adjective.
inline std::vector<std::u32string> negation_signature(const std::vector<char32_t>& u) {
    static const std::vector<std::u32string> kWords = {
        U"ない", U"なかっ", U"なく", U"なけれ", U"ません", U"ねえ",
        U"いいえ", U"だめ", U"ダメ", U"駄目", U"無理",
        U"いらな", U"要らな", U"いりませ", U"要りませ",
        U"結構です", U"けっこうです", U"結構でございます",
        U"やめて", U"止めて", U"辞めて", U"やめろ", U"やめな", U"止めな",
        U"いやだ", U"いやです", U"嫌", U"違",
        U"無", U"不", U"未",
    };
    std::vector<std::u32string> sig;
    for (size_t i = 0; i < u.size(); ++i) {
        for (const auto& w : kWords) {
            if (!starts_at(u, i, w)) continue;
            if (w == U"ない" && i > 0 && (u[i - 1] == U'危' || u[i - 1] == U'少' || u[i - 1] == U'切')) continue;
            sig.push_back(w);
        }
        char32_t c = u[i];
        if (c == U'ず' || c == U'ぬ') {
            char32_t prev = i > 0 ? u[i - 1] : 0;
            bool end = (i + 1 == u.size()) || is_sentence_punct(u[i + 1]);
            bool next_ok = end;
            if (c == U'ず') next_ok = next_ok || starts_at(u, i + 1, U"に") || starts_at(u, i + 1, U"とも");
            else next_ok = next_ok || starts_at(u, i + 1, U"まま") || starts_at(u, i + 1, U"よう") || starts_at(u, i + 1, U"うち");
            bool prev_ok = is_a_or_e_row(prev) || (c == U'ず' && is_kanji(prev));
            // まず (first of all) is an adverb unless it follows a kanji stem (飲まず).
            if (c == U'ず' && prev == U'ま' && !(i >= 2 && is_kanji(u[i - 2]))) prev_ok = false;
            if (next_ok && prev_ok) sig.push_back(std::u32string(1, c));
        }
    }
    std::sort(sig.begin(), sig.end());
    return sig;
}

inline bool same_negation(const std::string& a, const std::string& b) {
    return negation_signature(to_u32(a)) == negation_signature(to_u32(b));
}

// G4: numerals, and units only right after a numeral (2錠, 10分, 3時半, 5ml),
// in order. 分 in 自分 or 時 in 時間 is not a unit.
inline bool is_numeral(char32_t c) {
    static const std::u32string k = U"0123456789０１２３４５６７８９〇零一二三四五六七八九十百千万半.．";
    return k.find(c) != std::u32string::npos;
}
inline std::u32string numeric_signature(const std::vector<char32_t>& u) {
    static const std::u32string kUnit = U"度回錠時分秒個杯包枚本日週月年歳％%つ";
    std::u32string sig;
    for (size_t i = 0; i < u.size(); ++i) {
        if (!is_numeral(u[i])) continue;
        // A lone 一/十/万/半/. inside a word (一緒, 十分, 半分の量 is kept) is common;
        // count kanji numerals only next to another numeral or before a unit.
        size_t j = i;
        while (j < u.size() && is_numeral(u[j])) ++j;
        size_t k = j;
        std::u32string unit;
        if (k < u.size() && kUnit.find(u[k]) != std::u32string::npos) {
            unit += u[k]; ++k;
            if (k < u.size() && u[k] == U'半') { unit += u[k]; ++k; }   // 3時半, 1分半
        }
        else {
            while (k < u.size() && ((u[k] >= 'a' && u[k] <= 'z') || (u[k] >= 'A' && u[k] <= 'Z'))) { unit += u[k]; ++k; }
        }
        bool ascii = false;
        for (size_t t = i; t < j; ++t) if ((u[t] >= '0' && u[t] <= '9') || (u[t] >= 0xFF10 && u[t] <= 0xFF19)) ascii = true;
        if (ascii || j - i >= 2 || !unit.empty()) {
            sig.append(u.begin() + static_cast<std::ptrdiff_t>(i), u.begin() + static_cast<std::ptrdiff_t>(j));
            sig += unit;
            sig += U'|';
        }
        i = k > i ? k - 1 : i;
    }
    return sig;
}

// G5: katakana words of 3+ characters in the base must survive.
inline bool keeps_katakana_names(const std::vector<char32_t>& base, const std::string& cand) {
    std::u32string cur;
    auto cand32 = to_u32(cand);
    std::u32string c32(cand32.begin(), cand32.end());
    auto check = [&]() {
        if (cur.size() >= 3 && c32.find(cur) == std::u32string::npos) return false;
        return true;
    };
    for (char32_t c : base) {
        if (is_katakana(c)) cur += c;
        else { if (!check()) return false; cur.clear(); }
    }
    return check();
}

enum class Gate { Pass, Acoustic, Edit, Negation, Number, Name, Length };

inline Gate check_gates(const Candidate& base, const Candidate& cand, const Params& p) {
    if (cand.acoustic < base.acoustic - p.max_acoustic_gap) return Gate::Acoustic;
    auto bu = to_u32(base.text), cu = to_u32(cand.text);
    if (cu.empty() || static_cast<float>(cu.size()) < p.min_length_ratio * static_cast<float>(bu.size())) return Gate::Length;
    size_t allow = std::max<size_t>(static_cast<size_t>(p.min_edit_allowance),
                                    static_cast<size_t>(p.max_edit_ratio * static_cast<float>(bu.size())));
    if (edit_distance(bu, cu) > allow) return Gate::Edit;
    if (!same_negation(base.text, cand.text)) return Gate::Negation;
    if (numeric_signature(bu) != numeric_signature(cu)) return Gate::Number;
    if (!keeps_katakana_names(bu, cand.text)) return Gate::Name;
    return Gate::Pass;
}

// True when two texts differ only in punctuation or spacing; such a change
// is not shown as a correction (UI label) and keeps the normal context weight.
inline bool same_words(const std::string& a, const std::string& b) {
    auto keep = [](const std::string& t) {
        std::u32string o;
        for (char32_t c : to_u32(t)) if (is_word_char(c) || (c >= 0x4E00 && c <= 0x9FFF)) o += c;
        return o;
    };
    return keep(a) == keep(b);
}

// Index of the candidate to use; 0 (the greedy result) unless another one
// passes every gate and scores higher with its context bonus.
inline size_t choose(const std::vector<Candidate>& cands, const Scorer& sc) {
    if (cands.empty()) return 0;
    const auto& p = sc.params();
    size_t best = 0;
    float best_total = cands[0].acoustic;
    for (size_t i = 1; i < cands.size(); ++i) {
        if (cands[i].text == cands[0].text) continue;
        if (check_gates(cands[0], cands[i], p) != Gate::Pass) continue;
        float total = cands[i].acoustic + p.lambda * sc.bonus(cands[0].text, cands[i].text);
        if (total > best_total) { best_total = total; best = i; }
    }
    return best;
}

// Built-in caregiving lexicon (spec 5.5); care_lexicon_ja.txt adds to it.
inline std::vector<std::string> default_lexicon() {
    return {
        "ユマニチュード", "介護", "体温", "血圧", "服薬", "リハビリ", "水分", "車椅子", "トイレ",
        "食事", "排泄", "清拭", "移乗", "嚥下", "褥瘡", "認知症", "大丈夫", "痛み", "痛い", "お水", "お薬",
        "お風呂", "入浴", "おむつ", "パッド", "体位変換", "口腔ケア", "脈拍", "酸素", "点滴", "歩行器",
    };
}

} // namespace magi_refine
