#pragma once
// Text helpers of the translation path: language-pair checks, phrasebook
// question handling, care-wording fixes and output sanity checks.
// Pure functions (no llama.cpp, no threads), unit-tested in tests/test_text_util.cpp.
#include <cstdint>
#include <string>
#include <vector>

namespace magi_text {

// Supported directions: ja <-> ne and ja <-> vi.
inline bool valid_pair(const std::string& src, const std::string& dst) {
    if (src == "ja") return dst == "ne" || dst == "vi";
    return (src == "ne" || src == "vi") && dst == "ja";
}

inline void replace_all(std::string& s, const std::string& f, const std::string& t) {
    if (f.empty()) return;
    size_t p = 0;
    while ((p = s.find(f, p)) != std::string::npos) { s.replace(p, f.length(), t); p += t.length(); }
}

// Keeps only well-formed UTF-8: stray continuation bytes, truncated or
// overlong sequences, surrogates and code points above U+10FFFF are dropped,
// wherever they occur (a sampled token can split a character at any point).
inline std::string strip_invalid_utf8(const std::string& s) {
    std::string out;
    out.reserve(s.size());
    for (size_t i = 0; i < s.size();) {
        unsigned char c = static_cast<unsigned char>(s[i]);
        size_t n; uint32_t cp, min;
        if (c < 0x80) { out.push_back(static_cast<char>(c)); ++i; continue; }
        if ((c & 0xE0) == 0xC0) { n = 2; cp = c & 0x1F; min = 0x80; }
        else if ((c & 0xF0) == 0xE0) { n = 3; cp = c & 0x0F; min = 0x800; }
        else if ((c & 0xF8) == 0xF0) { n = 4; cp = c & 0x07; min = 0x10000; }
        else { ++i; continue; }
        if (i + n > s.size()) { ++i; continue; }
        bool ok = true;
        for (size_t k = 1; k < n; ++k) {
            unsigned char cc = static_cast<unsigned char>(s[i + k]);
            if ((cc & 0xC0) != 0x80) { ok = false; break; }
            cp = (cp << 6) | (cc & 0x3F);
        }
        if (!ok || cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) { ++i; continue; }
        out.append(s, i, n);
        i += n;
    }
    return out;
}

// Decodes UTF-8 into code points; invalid bytes are skipped.
inline std::vector<uint32_t> code_points(const std::string& s) {
    std::vector<uint32_t> out;
    for (size_t i = 0; i < s.size();) {
        unsigned char c = static_cast<unsigned char>(s[i]);
        uint32_t cp; int n;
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

inline bool is_space_cp(uint32_t c) {
    return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == 0x3000;
}

// True when the text ends with a question mark (ASCII or full width),
// ignoring trailing spaces. "ठिक छ?" asks, "ठिक छ" states.
inline bool ends_with_question(const std::string& s) {
    auto u = code_points(s);
    while (!u.empty() && is_space_cp(u.back())) u.pop_back();
    return !u.empty() && (u.back() == '?' || u.back() == 0xFF1F);
}

// A phrasebook entry may answer a question-marked input only if the entry
// itself is a question (Japanese keys ending in か: 大丈夫ですか).
inline bool phrase_key_is_question(const std::string& key, const std::string& src) {
    if (src != "ja") return false;
    static const std::string ka = "\xE3\x81\x8B";   // か
    return key.size() >= ka.size() && key.compare(key.size() - ka.size(), ka.size(), ka) == 0;
}

// Caregiving wording fixes on model output. Only whole, known forms are
// rewritten, so inflected words are never cut and nothing is doubled.
inline std::string sanitize_care_output(std::string out, const std::string& dst) {
    if (dst == "ne") {
        // "आँखा मिलाउनु" (to match eyes) reads oddly; say "look into the eyes".
        replace_all(out, "आँखा मिलाउनुहोस्", "आँखामा हेर्नुहोस्");
        replace_all(out, "आँखा मिलाएर", "आँखामा हेरेर");
        replace_all(out, "आँखा मिलाउँदै", "आँखामा हेर्दै");
        // "मान्छे" (guy) for the person being cared for -> "व्यक्ति" (person).
        replace_all(out, "हेरचाह पाउने मान्छे", "हेरचाह पाउने व्यक्ति");
        replace_all(out, "सेवा पाउने मान्छे", "सेवा पाउने व्यक्ति");
    } else if (dst == "vi") {
        replace_all(out, "người nhận chăm sóc", "người được chăm sóc");
    }
    return out;
}

// Digit runs (ASCII, full width, Devanagari) as ASCII strings.
inline std::vector<std::string> digit_runs(const std::string& s) {
    std::vector<std::string> runs;
    std::string cur;
    for (uint32_t c : code_points(s)) {
        int d = -1;
        if (c >= '0' && c <= '9') d = static_cast<int>(c - '0');
        else if (c >= 0xFF10 && c <= 0xFF19) d = static_cast<int>(c - 0xFF10);
        else if (c >= 0x0966 && c <= 0x096F) d = static_cast<int>(c - 0x0966);
        if (d >= 0) { cur += static_cast<char>('0' + d); continue; }
        // 1,000 and 1.5 stay one number.
        if ((c == ',' || c == '.') && !cur.empty()) { cur += static_cast<char>(c); continue; }
        if (!cur.empty()) {
            while (!cur.empty() && (cur.back() == ',' || cur.back() == '.')) cur.pop_back();
            std::string n;
            for (char ch : cur) if (ch != ',') n += ch;
            runs.push_back(n);
            cur.clear();
        }
    }
    while (!cur.empty() && (cur.back() == ',' || cur.back() == '.')) cur.pop_back();
    if (!cur.empty()) {
        std::string n;
        for (char ch : cur) if (ch != ',') n += ch;
        runs.push_back(n);
    }
    return runs;
}

// Every number written with digits in the source must appear in the output
// (2錠 -> 2 चक्की). A translation that drops or changes one is flagged.
inline bool numbers_consistent(const std::string& src, const std::string& out) {
    auto a = digit_runs(src), b = digit_runs(out);
    for (const auto& n : a) {
        bool found = false;
        for (auto& m : b) if (m == n) { m.clear(); found = true; break; }
        if (!found) return false;
    }
    return true;
}

// The output is written in the script of the target language.
inline bool script_matches(const std::string& out, const std::string& dst) {
    int ja = 0, ne = 0, latin = 0;
    for (uint32_t c : code_points(out)) {
        if ((c >= 0x3040 && c <= 0x30FF) || (c >= 0x4E00 && c <= 0x9FFF) || (c >= 0x3400 && c <= 0x4DBF)) ++ja;
        else if (c >= 0x0900 && c <= 0x097F) ++ne;
        else if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= 0x00C0 && c <= 0x024F) || (c >= 0x1EA0 && c <= 0x1EF9)) ++latin;
    }
    if (dst == "ja") return ja > 0;
    if (dst == "ne") return ne > 0 && ja == 0;
    if (dst == "vi") return latin > 0 && ne == 0 && ja == 0;
    return true;
}

} // namespace magi_text
