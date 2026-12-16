#pragma once
// Care and medical glossary for ja <-> ne, ported from MagiTranslator (jane/Glossary.java).
// Terms found in the source are given to PLaMo 3 Translate as a PFML3 glossary block placed
// right before the current input:
//   <|plamo:tag|>glossary<|plamo:index|>SOURCE_TERM<|plamo:item|>TARGET_TERM ...
// Matching follows the Java original:
//  * Japanese: longest term first, a matched span is not reused, and a term followed by a
//    derivational suffix (語人製産風式的) is skipped (日本語 is not 日本).
//  * Nepali: a term starts a word and ends it or is followed by a case marker (काठमाडौंमा);
//    ँ and ं are equal; a term ending in "~" is a verb stem and takes the whole word
//    (सर्कि~ matches सर्कियो, सर्किनुभयो ...).
//  * At most kMaxTerms terms, returned in source order.
// Built-in lists are embedded (magi_glossary_data.inc); a facility can add or override terms
// with glossary_ja_ne.tsv / glossary_ne_ja.tsv next to the models (same format).
#include <algorithm>
#include <cstdint>
#include <fstream>
#include <sstream>
#include <string>
#include <utility>
#include <vector>

#include "magi_glossary_data.inc"

class MagiGlossary {
public:
    struct Term { std::string source, target; };
    static constexpr size_t kMaxTerms = 24;

    void load_builtin() {
        ja_ne_.clear(); ne_ja_.clear();
        parse(kGlossaryJaNe, ja_ne_);
        parse(kGlossaryNeJa, ne_ja_);
        sort_all();
    }

    // Adds the facility's lists; an entry with the same source replaces the built-in one.
    // Missing files are fine. Returns the number of entries read.
    size_t load_user(const std::string& dir) {
        size_t n = 0;
        n += parse_file(dir + "glossary_ja_ne.tsv", ja_ne_);
        n += parse_file(dir + "glossary_ne_ja.tsv", ne_ja_);
        sort_all();
        return n;
    }

    size_t size() const { return ja_ne_.size() + ne_ja_.size(); }

    std::vector<Term> terms_ja_ne(const std::string& ja) const {
        std::vector<Term> out;
        if (ja.empty() || ja_ne_.empty()) return out;
        std::u32string work = to_u32(ja);
        std::vector<std::pair<size_t, size_t>> at;   // (position, index in out)
        for (const Entry& e : ja_ne_) {
            const std::u32string& k = e.key;
            if (k.empty()) continue;
            bool found = false;
            size_t pos = 0;
            while ((pos = work.find(k, pos)) != std::u32string::npos) {
                size_t end = pos + k.size();
                if (end < work.size() && is_compound_suffix(work[end])) { pos += 1; continue; }
                if (!found) { at.push_back({pos, out.size()}); out.push_back({e.source, e.target}); found = true; }
                for (size_t i = pos; i < end; ++i) work[i] = 0;
                pos = end;
            }
        }
        return limit(out, at);
    }

    std::vector<Term> terms_ne_ja(const std::string& ne) const {
        std::vector<Term> out;
        if (ne.empty() || ne_ja_.empty()) return out;
        std::u32string work = to_u32(ne);
        for (char32_t& c : work) if (c == 0x0901) c = 0x0902;   // ँ == ं
        std::vector<std::pair<size_t, size_t>> at;
        for (const Entry& e : ne_ja_) {
            const std::u32string& k = e.key;   // folded, without "~"
            if (k.empty()) continue;
            bool found = false;
            size_t pos = 0;
            while ((pos = work.find(k, pos)) != std::u32string::npos) {
                if (pos > 0 && is_ne_letter(work[pos - 1])) { pos += 1; continue; }
                size_t end = pos + k.size();
                if (e.stem) {
                    while (end < work.size() && is_ne_letter(work[end])) ++end;
                } else if (end < work.size() && is_ne_letter(work[end]) && !case_marker_at(work, end)) {
                    pos += 1; continue;
                }
                if (!found) {
                    // a stem gives the word as written (सर्कियो), like the Java original
                    std::string src = e.stem ? from_u32(to_u32(ne).substr(pos, end - pos)) : e.source;
                    at.push_back({pos, out.size()});
                    out.push_back({src, e.target});
                    found = true;
                }
                for (size_t i = pos; i < end; ++i) work[i] = 0;
                pos = end;
            }
        }
        return limit(out, at);
    }

    static std::u32string to_u32(const std::string& s) {
        std::u32string out;
        out.reserve(s.size());
        for (size_t i = 0; i < s.size();) {
            unsigned char c = static_cast<unsigned char>(s[i]);
            char32_t cp; size_t len;
            if (c < 0x80) { cp = c; len = 1; }
            else if ((c >> 5) == 0x6) { cp = c & 0x1F; len = 2; }
            else if ((c >> 4) == 0xE) { cp = c & 0x0F; len = 3; }
            else if ((c >> 3) == 0x1E) { cp = c & 0x07; len = 4; }
            else { out.push_back(0xFFFD); ++i; continue; }
            if (i + len > s.size()) { out.push_back(0xFFFD); break; }
            bool ok = true;
            for (size_t j = 1; j < len; ++j) {
                unsigned char cc = static_cast<unsigned char>(s[i + j]);
                if ((cc >> 6) != 0x2) { ok = false; break; }
                cp = (cp << 6) | (cc & 0x3F);
            }
            if (!ok) { out.push_back(0xFFFD); ++i; continue; }
            out.push_back(cp);
            i += len;
        }
        return out;
    }

    static std::string from_u32(const std::u32string& s) {
        std::string out;
        for (char32_t cp : s) {
            if (cp < 0x80) out += static_cast<char>(cp);
            else if (cp < 0x800) { out += static_cast<char>(0xC0 | (cp >> 6)); out += static_cast<char>(0x80 | (cp & 0x3F)); }
            else if (cp < 0x10000) { out += static_cast<char>(0xE0 | (cp >> 12)); out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F)); out += static_cast<char>(0x80 | (cp & 0x3F)); }
            else { out += static_cast<char>(0xF0 | (cp >> 18)); out += static_cast<char>(0x80 | ((cp >> 12) & 0x3F)); out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F)); out += static_cast<char>(0x80 | (cp & 0x3F)); }
        }
        return out;
    }

private:
    struct Entry { std::string source, target; std::u32string key; bool stem = false; };
    std::vector<Entry> ja_ne_, ne_ja_;

    // Devanagari letters and signs (U+0900-0963, 0966-097F), as in the Java pattern
    static bool is_ne_letter(char32_t c) { return (c >= 0x0900 && c <= 0x0963) || (c >= 0x0966 && c <= 0x097F); }
    static bool is_ne_sign(char32_t c) { return c >= 0x093E && c <= 0x094D; }
    static bool is_compound_suffix(char32_t c) {
        static const char32_t s[] = {U'語', U'人', U'製', U'産', U'風', U'式', U'的'};
        return std::find(std::begin(s), std::end(s), c) != std::end(s);
    }
    // मा|बाट|को|का|की|ले|लाई|सँग|तिर|देखि|सम्म|हरू|भन्दा|मै, not followed by a vowel sign/virama
    static bool case_marker_at(const std::u32string& w, size_t i) {
        static const std::u32string markers[] = {
            U"मा", U"बाट", U"को", U"का", U"की", U"ले", U"लाई", U"संग", U"तिर", U"देखि", U"सम्म", U"हरू", U"भन्दा", U"मै"};
        for (const auto& m : markers) {
            if (w.compare(i, m.size(), m) != 0) continue;
            size_t e = i + m.size();
            if (e < w.size() && is_ne_sign(w[e])) continue;
            return true;
        }
        return false;
    }

    static std::string trim(const std::string& s) {
        size_t a = 0, b = s.size();
        while (a < b && (s[a] == ' ' || s[a] == '\t' || s[a] == '\r' || s[a] == '\n')) ++a;
        while (b > a && (s[b - 1] == ' ' || s[b - 1] == '\t' || s[b - 1] == '\r' || s[b - 1] == '\n')) --b;
        // UTF-8 BOM
        if (b - a >= 3 && s.compare(a, 3, "\xEF\xBB\xBF") == 0) a += 3;
        return s.substr(a, b - a);
    }

    static size_t parse(const std::string& text, std::vector<Entry>& into) {
        std::istringstream in(text);
        std::string line;
        size_t n = 0;
        while (std::getline(in, line)) {
            std::string l = trim(line);
            if (l.empty() || l[0] == '#') continue;
            size_t tab = l.find('\t');
            if (tab == std::string::npos) continue;
            std::string src = trim(l.substr(0, tab));
            std::string tgt = l.substr(tab + 1);
            size_t tab2 = tgt.find('\t');
            if (tab2 != std::string::npos) tgt = tgt.substr(0, tab2);
            tgt = trim(tgt);
            if (src.empty() || tgt.empty() || tgt.find("<|") != std::string::npos || src.find("<|") != std::string::npos) continue;
            Entry e;
            e.stem = src.size() > 1 && src.back() == '~';
            e.source = e.stem ? src.substr(0, src.size() - 1) : src;
            e.target = tgt;
            e.key = to_u32(e.source);
            for (char32_t& c : e.key) if (c == 0x0901) c = 0x0902;
            auto same = std::find_if(into.begin(), into.end(), [&](const Entry& x) { return x.key == e.key && x.stem == e.stem; });
            if (same != into.end()) *same = e; else into.push_back(e);
            ++n;
        }
        return n;
    }

    static size_t parse_file(const std::string& path, std::vector<Entry>& into) {
        std::ifstream f(path, std::ios::binary);
        if (!f) return 0;
        std::ostringstream ss;
        ss << f.rdbuf();
        return parse(ss.str(), into);
    }

    void sort_all() {
        auto longer = [](const Entry& a, const Entry& b) { return a.key.size() > b.key.size(); };
        std::stable_sort(ja_ne_.begin(), ja_ne_.end(), longer);
        std::stable_sort(ne_ja_.begin(), ne_ja_.end(), longer);
    }

    static std::vector<Term> limit(const std::vector<Term>& found, std::vector<std::pair<size_t, size_t>> at) {
        if (at.size() > kMaxTerms) at.resize(kMaxTerms);   // longest terms were found first
        std::sort(at.begin(), at.end());
        std::vector<Term> out;
        for (auto& a : at) out.push_back(found[a.second]);
        return out;
    }
};
