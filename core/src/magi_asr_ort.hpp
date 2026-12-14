#pragma once
#include "magi_fbank.hpp"
#include <onnxruntime_cxx_api.h>
#include <algorithm>
#include <atomic>
#include <cctype>
#include <cmath>
#include <cstdint>
#include <fstream>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>
#ifdef _WIN32
#include <windows.h>
#endif

class MagiAsrEngine {
public:
    bool init(const std::string& parakeet_enc, const std::string& parakeet_dec,
              const std::string& parakeet_vocab, const std::string& whisper_enc,
              const std::string& whisper_dec, const std::string& whisper_vocab, int threads) {
        std::lock_guard<std::mutex> lk(mtx_);
        abort_.store(false);
        unload_whisper();
        unload_parakeet();
        threads_ = std::clamp(threads, 1, 4);
        opts_ = Ort::SessionOptions{};
        env_ = std::make_unique<Ort::Env>(ORT_LOGGING_LEVEL_WARNING, "MagiASR");
        opts_.SetIntraOpNumThreads(threads_);
        opts_.SetInterOpNumThreads(1);
        opts_.SetExecutionMode(ExecutionMode::ORT_SEQUENTIAL);
        opts_.SetGraphOptimizationLevel(GraphOptimizationLevel::ORT_ENABLE_ALL);
        opts_.DisableCpuMemArena();
        opts_.AddConfigEntry("session.set_denormal_as_zero", "1");

        parakeet_enc_path_ = parakeet_enc; parakeet_dec_path_ = parakeet_dec;
        whisper_enc_path_ = whisper_enc;   whisper_dec_path_ = whisper_dec;
        whisper_unsupported_ = false;
        load_vocab(parakeet_vocab, parakeet_vocab_);
        load_vocab(whisper_vocab, whisper_vocab_);

        parakeet_blank_id_ = parakeet_vocab_.empty() ? 0 : static_cast<int>(parakeet_vocab_.size()) - 1;
        for (size_t i = 0; i < parakeet_vocab_.size(); ++i) {
            if (parakeet_vocab_[i] == "<blk>" || parakeet_vocab_[i] == "<blank>") {
                parakeet_blank_id_ = static_cast<int>(i);
                break;
            }
        }

        whisper_is_gpt2_bpe_ = false;
        whisper_token_to_id_.clear();
        for (size_t i = 0; i < whisper_vocab_.size(); ++i) {
            const auto& tok = whisper_vocab_[i];
            if (!tok.empty()) whisper_token_to_id_[tok] = static_cast<int64_t>(i);
            if (tok.find("\xC4\xA0") != std::string::npos) whisper_is_gpt2_bpe_ = true;
        }
        whisper_is_base64_ = (!whisper_is_gpt2_bpe_ && whisper_vocab_.size() > 220 && whisper_vocab_[220] == "IA==");
        init_gpt2_byte_decoder();

        if (parakeet_vocab_.empty() || !load_parakeet()) return false;
        if (!whisper_enc_path_.empty() && !whisper_dec_path_.empty() && !whisper_vocab_.empty()) {
            load_whisper();
        }
        return true;
    }

    void request_abort() { abort_.store(true); }
    void clear_abort()   { abort_.store(false); }

    bool has_whisper() const { return whisper_enc_sess_ && whisper_dec_sess_ && !whisper_vocab_.empty(); }
    bool whisper_unsupported() const { return whisper_unsupported_; }

    static void trim_incomplete_utf8(std::string& s) {
        while (!s.empty()) {
            uint8_t b = static_cast<uint8_t>(s.back());
            if ((b & 0x80) == 0) break;
            if ((b & 0xC0) == 0xC0) { s.pop_back(); break; }
            size_t len = 1;
            while (len < s.size() && (static_cast<uint8_t>(s[s.size() - 1 - len]) & 0xC0) == 0x80) ++len;
            if (len >= s.size()) { s.clear(); break; }
            uint8_t lead = static_cast<uint8_t>(s[s.size() - 1 - len]);
            size_t expected = ((lead & 0xE0) == 0xC0) ? 2 : (((lead & 0xF0) == 0xE0) ? 3 : (((lead & 0xF8) == 0xF0) ? 4 : 1));
            if (len + 1 == expected) break;
            s.resize(s.size() - 1 - len);
            break;
        }
    }

    std::string transcribe(const std::vector<float>& pcm16k, const std::string& lang,
                           bool ja_refine = false,
                           const std::vector<std::string>& context_hints = {},
                           bool* refined_applied = nullptr) {
        if (refined_applied) *refined_applied = false;
        if (abort_.load()) return "";
        std::lock_guard<std::mutex> lk(mtx_);
        if (abort_.load() || magi_audio::is_silent_pcm(pcm16k)) return "";
        if (lang == "ja") {
            if ((!parakeet_enc_sess_ || !parakeet_dec_sess_) && !load_parakeet()) return "";
            try {
                return run_parakeet(pcm16k, ja_refine, context_hints, refined_applied);
            } catch (const Ort::Exception&) {
                return "";
            } catch (...) {
                return "";
            }
        } else {
            if (whisper_enc_sess_ && whisper_dec_sess_ && !whisper_vocab_.empty()) {
                try {
                    return run_whisper(pcm16k, lang);
                } catch (const Ort::Exception&) {
                    return "";
                } catch (...) {
                    return "";
                }
            }
            return "";
        }
    }

private:
    // ORT takes wide paths on Windows and UTF-8 paths elsewhere.
    using OrtPath = std::basic_string<ORTCHAR_T>;
    static OrtPath ort_path(const std::string& s) {
#ifdef _WIN32
        return utf8_to_wide(s);
#else
        return s;
#endif
    }

    static std::wstring utf8_to_wide(const std::string& s) {
        if (s.empty()) return L"";
#ifdef _WIN32
        int len = MultiByteToWideChar(CP_UTF8, 0, s.c_str(), static_cast<int>(s.size()), nullptr, 0);
        if (len <= 0) return L"";
        std::wstring w(static_cast<size_t>(len), L'\0');
        MultiByteToWideChar(CP_UTF8, 0, s.c_str(), static_cast<int>(s.size()), &w[0], len);
        return w;
#else
        return std::wstring(s.begin(), s.end());
#endif
    }

    static std::string decode_base64(const std::string& in) {
        static const int T[256] = {
            -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
            -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,62,-1,-1,-1,63,52,53,54,55,56,57,58,59,60,61,-1,-1,-1,-1,-1,-1,
            -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,-1,-1,-1,-1,-1,
            -1,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,-1,-1,-1,-1,-1
        };
        std::string out;
        int val = 0, valb = -8;
        for (unsigned char c : in) {
            if (c >= 128 || T[c] == -1) { if (c == '=') break; return in; }
            val = (val << 6) + T[c];
            valb += 6;
            if (valb >= 0) { out.push_back(static_cast<char>((val >> valb) & 0xFF)); valb -= 8; }
        }
        return out;
    }

    void init_gpt2_byte_decoder() {
        gpt2_u2b_.clear();
        std::vector<int> bs;
        for (int b = 33; b <= 126; ++b) bs.push_back(b);
        for (int b = 161; b <= 172; ++b) bs.push_back(b);
        for (int b = 174; b <= 255; ++b) bs.push_back(b);
        std::vector<int> cs = bs;
        int n = 0;
        for (int b = 0; b < 256; ++b) {
            if (std::find(bs.begin(), bs.end(), b) == bs.end()) {
                bs.push_back(b);
                cs.push_back(256 + n);
                ++n;
            }
        }
        for (size_t i = 0; i < bs.size(); ++i) gpt2_u2b_[cs[i]] = static_cast<uint8_t>(bs[i]);
    }

    static void append_utf8_cp(std::string& out, uint32_t cp) {
        if (cp < 0x80) out.push_back(static_cast<char>(cp));
        else if (cp < 0x800) {
            out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
        } else if (cp < 0x10000) {
            out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
            out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
        } else if (cp <= 0x10FFFF) {
            out.push_back(static_cast<char>(0xF0 | (cp >> 18)));
            out.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3F)));
            out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
        }
    }

    std::string decode_gpt2_bpe(const std::string& raw) const {
        std::string out;
        size_t i = 0;
        while (i < raw.size()) {
            uint32_t cp = 0;
            uint8_t c = static_cast<uint8_t>(raw[i]);
            if (c < 0x80) { cp = c; i += 1; }
            else if ((c & 0xE0) == 0xC0 && i + 1 < raw.size() && (static_cast<uint8_t>(raw[i + 1]) & 0xC0) == 0x80) {
                cp = ((c & 0x1F) << 6) | (static_cast<uint8_t>(raw[i + 1]) & 0x3F); i += 2;
            } else if ((c & 0xF0) == 0xE0 && i + 2 < raw.size() && (static_cast<uint8_t>(raw[i + 1]) & 0xC0) == 0x80 && (static_cast<uint8_t>(raw[i + 2]) & 0xC0) == 0x80) {
                cp = ((c & 0x0F) << 12) | ((static_cast<uint8_t>(raw[i + 1]) & 0x3F) << 6) | (static_cast<uint8_t>(raw[i + 2]) & 0x3F); i += 3;
            } else if ((c & 0xF8) == 0xF0 && i + 3 < raw.size() && (static_cast<uint8_t>(raw[i + 1]) & 0xC0) == 0x80 && (static_cast<uint8_t>(raw[i + 2]) & 0xC0) == 0x80 && (static_cast<uint8_t>(raw[i + 3]) & 0xC0) == 0x80) {
                cp = ((c & 0x07) << 18) | ((static_cast<uint8_t>(raw[i + 1]) & 0x3F) << 12) | ((static_cast<uint8_t>(raw[i + 2]) & 0x3F) << 6) | (static_cast<uint8_t>(raw[i + 3]) & 0x3F); i += 4;
            } else { ++i; continue; }

            auto it = gpt2_u2b_.find(static_cast<int>(cp));
            if (it != gpt2_u2b_.end()) out.push_back(static_cast<char>(it->second));
            else append_utf8_cp(out, cp);
        }
        return out;
    }

    bool load_parakeet() {
        if (parakeet_enc_path_.empty() || parakeet_dec_path_.empty()) return false;
        try {
            parakeet_enc_sess_ = std::make_unique<Ort::Session>(*env_, ort_path(parakeet_enc_path_).c_str(), opts_);
            parakeet_dec_sess_ = std::make_unique<Ort::Session>(*env_, ort_path(parakeet_dec_path_).c_str(), opts_);
            return true;
        } catch (...) { unload_parakeet(); return false; }
    }
    void unload_parakeet() { parakeet_dec_sess_.reset(); parakeet_enc_sess_.reset(); }

    bool load_whisper() {
        if (whisper_enc_path_.empty() || whisper_dec_path_.empty()) return false;
        try {
            whisper_enc_sess_ = std::make_unique<Ort::Session>(*env_, ort_path(whisper_enc_path_).c_str(), opts_);
            whisper_dec_sess_ = std::make_unique<Ort::Session>(*env_, ort_path(whisper_dec_path_).c_str(), opts_);
            if (whisper_dec_sess_->GetInputCount() != 2) {
                whisper_unsupported_ = true;
                unload_whisper();
                return false;
            }
            auto t0 = whisper_dec_sess_->GetInputTypeInfo(0).GetTensorTypeAndShapeInfo().GetElementType();
            auto t1 = whisper_dec_sess_->GetInputTypeInfo(1).GetTensorTypeAndShapeInfo().GetElementType();
            bool valid_pair = ((t0 == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64 || t0 == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT32) && t1 == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT) ||
                              ((t1 == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64 || t1 == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT32) && t0 == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT);
            if (!valid_pair) {
                whisper_unsupported_ = true;
                unload_whisper();
                return false;
            }
            return true;
        } catch (...) {
            whisper_unsupported_ = true;
            unload_whisper();
            return false;
        }
    }
    void unload_whisper() { whisper_dec_sess_.reset(); whisper_enc_sess_.reset(); }

    static bool is_digits(const std::string& s) {
        if (s.empty()) return false;
        for (unsigned char c : s) if (!std::isdigit(c)) return false;
        return true;
    }

    void load_vocab(const std::string& path, std::vector<std::string>& dst) {
        dst.clear();
        if (path.empty()) return;
#ifdef _WIN32
        std::ifstream ifs(utf8_to_wide(path));
#else
        std::ifstream ifs(path);
#endif
        std::string line;
        while (std::getline(ifs, line)) {
            if (!line.empty() && line.back() == '\r') line.pop_back();
            if (line.empty()) continue;
            auto sp = line.rfind(' ');
            if (sp != std::string::npos && is_digits(line.substr(sp + 1))) {
                size_t id = static_cast<size_t>(std::stoul(line.substr(sp + 1)));
                if (id < 200000) {
                    if (id >= dst.size()) dst.resize(id + 1);
                    dst[id] = line.substr(0, sp);
                }
            } else {
                dst.push_back(line);
            }
        }
    }

    int64_t lookup_whisper_tok(const char* name, int64_t fallback) const {
        auto it = whisper_token_to_id_.find(name);
        return (it != whisper_token_to_id_.end()) ? it->second : fallback;
    }

    static std::string detokenize_sp(const std::vector<int>& ids, const std::vector<std::string>& vocab) {
        std::string out;
        for (int id : ids) {
            if (id < 0 || static_cast<size_t>(id) >= vocab.size()) continue;
            const std::string& tok = vocab[id];
            if (tok == "<blk>" || tok == "<blank>" || tok == "<unk>" || tok == "<pad>" || tok == "<s>" || tok == "</s>") continue;
            for (size_t i = 0; i < tok.size();) {
                if (i + 2 < tok.size() &&
                    static_cast<unsigned char>(tok[i]) == 0xE2 &&
                    static_cast<unsigned char>(tok[i + 1]) == 0x96 &&
                    static_cast<unsigned char>(tok[i + 2]) == 0x81) {
                    if (!out.empty()) out.push_back(' ');
                    i += 3;
                } else {
                    out.push_back(tok[i++]);
                }
            }
        }
        while (!out.empty() && out.back() == ' ') out.pop_back();
        return out;
    }

    std::string detokenize_whisper(const std::vector<int>& ids) const {
        std::string out;
        if (whisper_is_base64_) {
            for (int id : ids) {
                if (id < 0 || static_cast<size_t>(id) >= whisper_vocab_.size()) continue;
                const std::string& tok = whisper_vocab_[id];
                if (tok.size() >= 4 && tok.rfind("<|", 0) == 0 && tok.substr(tok.size() - 2) == "|>") continue;
                out += decode_base64(tok);
            }
        } else if (whisper_is_gpt2_bpe_) {
            std::string raw;
            for (int id : ids) {
                if (id < 0 || static_cast<size_t>(id) >= whisper_vocab_.size()) continue;
                const std::string& tok = whisper_vocab_[id];
                if (tok.size() >= 4 && tok.rfind("<|", 0) == 0 && tok.substr(tok.size() - 2) == "|>") continue;
                raw += tok;
            }
            out = decode_gpt2_bpe(raw);
        } else {
            out = detokenize_sp(ids, whisper_vocab_);
        }
        trim_incomplete_utf8(out);
        while (!out.empty() && out.front() == ' ') out.erase(out.begin());
        while (!out.empty() && out.back() == ' ') out.pop_back();
        return out;
    }

    static bool contains_ci(const std::string& hay, const char* needle) {
        std::string h = hay;
        for (char& c : h) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
        return h.find(needle) != std::string::npos;
    }

    // Score a Japanese candidate against recent 3-minute context and caregiving lexicon.
    static float score_ja_context_bonus(const std::string& cand, const std::vector<std::string>& context_hints) {
        if (cand.empty()) return 0.0f;
        float bonus = 0.0f;
        static const char* kCareTerms[] = {
            "\xE3\x83\xA6\xE3\x83\x9E\xE3\x83\x8B\xE3\x83\x81\xE3\x83\xA5\xE3\x83\xBC\xE3\x83\x89", // ユマニチュード
            "\xE4\xBB\x8B\xE8\xAD\xB7",             // 介護
            "\xE4\xBD\x93\xE6\xB8\xA9",             // 体温
            "\xE8\xA1\x80\xE5\x9C\xA7",             // 血圧
            "\xE6\x9C\x8D\xE8\x96\xAC",             // 服薬
            "\xE3\x83\xAA\xE3\x83\x8F\xE3\x83\x93\xE3\x83\xAA", // リハビリ
            "\xE6\xB0\xB4\xE5\x88\x86",             // 水分
            "\xE8\xBB\x8A\xE6\xA4\x85\xE5\xAD\x90", // 車椅子
            "\xE3\x83\x88\xE3\x82\xA4\xE3\x83\xAC", // トイレ
            "\xE9\xA3\x9F\xE4\xBA\x8B",             // 食事
            "\xE6\x8E\x92\xE6\xB3\x84",             // 排泄
            "\xE6\xB8\x85\xE6\x8B\xAD",             // 清拭
            "\xE7\xA7\xBB\xE4\xB9\x97",             // 移乗
            "\xE5\x9A\xA5\xE4\xB8\x8B",             // 嚥下
            "\xE8\xA4\xA5\xE7\x98\xA1",             // 褥瘡
            "\xE8\xAA\x8D\xE7\x9F\xA5\xE7\x97\x87", // 認知症
            "\xE5\xA4\xA7\xE4\xB8\x88\xE5\xA4\xAB", // 大丈夫
            "\xE7\x97\x9B\xE3\x81\xBF",             // 痛み
            "\xE7\x97\x9B\xE3\x81\x84",             // 痛い
            "\xE3\x81\x8A\xE6\xB0\xB4",             // お水
            "\xE3\x81\x8A\xE8\x96\xAC",             // お薬
            "\xE3\x81\x8A\xE9\xA2\xA8\xE5\x91\x82"  // お風呂
        };
        for (const char* term : kCareTerms) {
            if (cand.find(term) != std::string::npos) bonus += 0.65f;
        }
        // Extract 2+ UTF-8 character substrings from recent context hints (3-minute window).
        for (const auto& ctx : context_hints) {
            if (ctx.size() < 6) continue;
            std::vector<size_t> starts;
            for (size_t i = 0; i < ctx.size();) {
                uint8_t c = static_cast<uint8_t>(ctx[i]);
                starts.push_back(i);
                if (c < 0x80) i += 1;
                else if ((c & 0xE0) == 0xC0) i += 2;
                else if ((c & 0xF0) == 0xE0) i += 3;
                else i += 4;
            }
            starts.push_back(ctx.size());
            int hits = 0;
            for (size_t i = 0; i + 2 < starts.size() && hits < 3; ++i) {
                size_t len = starts[i + 2] - starts[i];
                if (len < 6) continue; // Only match 2+ multibyte (Japanese) chars
                std::string gram = ctx.substr(starts[i], len);
                if (cand.find(gram) != std::string::npos) {
                    bonus += 0.35f;
                    ++hits;
                }
            }
        }
        return std::min(bonus, 2.2f);
    }

    static bool is_state_h(const std::string& nm) {
        return contains_ci(nm, "states.1") || contains_ci(nm, "state1") ||
               contains_ci(nm, "_h") || contains_ci(nm, "h_") || nm == "h" || contains_ci(nm, "hidden");
    }

    static bool is_state_c(const std::string& nm) {
        return contains_ci(nm, "states.2") || contains_ci(nm, "state2") ||
               contains_ci(nm, "_c") || contains_ci(nm, "c_") || nm == "c" || contains_ci(nm, "cell");
    }

    std::string run_parakeet(const std::vector<float>& pcm, bool ja_refine,
                             const std::vector<std::string>& context_hints,
                             bool* refined_applied) {
        if (!parakeet_enc_sess_ || !parakeet_dec_sess_ || parakeet_vocab_.empty()) return "";
        if (abort_.load()) return "";
        Ort::AllocatorWithDefaultOptions alloc;
        auto in0 = parakeet_enc_sess_->GetInputNameAllocated(0, alloc);
        auto in1 = parakeet_enc_sess_->GetInputNameAllocated(1, alloc);
        auto out0 = parakeet_enc_sess_->GetOutputNameAllocated(0, alloc);
        bool len_first = contains_ci(in0.get(), "len");

        auto feat_sh = parakeet_enc_sess_->GetInputTypeInfo(len_first ? 1 : 0).GetTensorTypeAndShapeInfo().GetShape();
        int n_mels = (feat_sh.size() == 3 && feat_sh[1] > 0) ? static_cast<int>(feat_sh[1]) : 80;
        if (n_mels != 80 && n_mels != 128) return "";

        int frames = 0;
        auto mel = magi_audio::compute_log_mel(pcm, frames, n_mels, true, 0, false);
        if (frames <= 0 || abort_.load()) return "";

        Ort::MemoryInfo mem = Ort::MemoryInfo::CreateCpu(OrtArenaAllocator, OrtMemTypeDefault);
        std::vector<float> mel_t(mel.size());
        for (int t = 0; t < frames; ++t)
            for (int m = 0; m < n_mels; ++m)
                mel_t[static_cast<size_t>(m) * frames + t] = mel[static_cast<size_t>(t) * n_mels + m];

        int64_t mel_shape[3] = {1, n_mels, frames}, len_val = frames, len_shape[1] = {1};
        std::vector<Ort::Value> enc_inputs;
        if (len_first) {
            enc_inputs.push_back(Ort::Value::CreateTensor<int64_t>(mem, &len_val, 1, len_shape, 1));
            enc_inputs.push_back(Ort::Value::CreateTensor<float>(mem, mel_t.data(), mel_t.size(), mel_shape, 3));
        } else {
            enc_inputs.push_back(Ort::Value::CreateTensor<float>(mem, mel_t.data(), mel_t.size(), mel_shape, 3));
            enc_inputs.push_back(Ort::Value::CreateTensor<int64_t>(mem, &len_val, 1, len_shape, 1));
        }
        const char* enc_in_n[] = {in0.get(), in1.get()}, *enc_out_n[] = {out0.get()};

        auto enc_outs = parakeet_enc_sess_->Run(Ort::RunOptions{nullptr}, enc_in_n, enc_inputs.data(), 2, enc_out_n, 1);
        if (enc_outs.empty() || abort_.load()) return "";

        auto eshape = enc_outs[0].GetTensorTypeAndShapeInfo().GetShape();
        auto static_eshape = parakeet_enc_sess_->GetOutputTypeInfo(0).GetTensorTypeAndShapeInfo().GetShape();
        if (eshape.size() != 3) return "";

        size_t dec_in_c = parakeet_dec_sess_->GetInputCount(), dec_out_c = parakeet_dec_sess_->GetOutputCount();
        std::vector<Ort::AllocatedStringPtr> din_a, dout_a;
        std::vector<const char*> din_n, dout_n;
        for (size_t i = 0; i < dec_in_c; ++i) { din_a.push_back(parakeet_dec_sess_->GetInputNameAllocated(i, alloc)); din_n.push_back(din_a.back().get()); }
        for (size_t i = 0; i < dec_out_c; ++i) { dout_a.push_back(parakeet_dec_sess_->GetOutputNameAllocated(i, alloc)); dout_n.push_back(dout_a.back().get()); }

        // Strict LSTM state input/output matching (No.20): match h/c or 1/2 explicitly,
        // then fall back to positional order.
        int enc_in_idx = 0, tgt_idx = -1, tgt_len_idx = -1, st1_idx = -1, st2_idx = -1;
        for (size_t i = 0; i < dec_in_c; ++i) {
            std::string nm = din_n[i];
            if (contains_ci(nm, "enc")) enc_in_idx = static_cast<int>(i);
            else if (contains_ci(nm, "len")) tgt_len_idx = static_cast<int>(i);
            else if (contains_ci(nm, "target") || contains_ci(nm, "token") || contains_ci(nm, "pred")) tgt_idx = static_cast<int>(i);
            else if (is_state_h(nm) && st1_idx < 0) st1_idx = static_cast<int>(i);
            else if (is_state_c(nm) && st2_idx < 0) st2_idx = static_cast<int>(i);
        }
        for (size_t i = 0; i < dec_in_c; ++i) {
            int idx = static_cast<int>(i);
            if (idx == enc_in_idx || idx == tgt_idx || idx == tgt_len_idx || idx == st1_idx || idx == st2_idx) continue;
            if (st1_idx < 0) st1_idx = idx;
            else if (st2_idx < 0) st2_idx = idx;
        }
        if (st1_idx >= 0 && st2_idx >= 0 && contains_ci(din_n[st1_idx], "2") && contains_ci(din_n[st2_idx], "1")) {
            std::swap(st1_idx, st2_idx);
        }
        if (tgt_idx < 0 && dec_in_c >= 2) tgt_idx = (enc_in_idx == 0) ? 1 : 0;

        int out_st1_idx = -1, out_st2_idx = -1;
        for (size_t oi = 1; oi < dec_out_c; ++oi) {
            std::string nm = dout_n[oi];
            if (is_state_h(nm) && out_st1_idx < 0) out_st1_idx = static_cast<int>(oi);
            else if (is_state_c(nm) && out_st2_idx < 0) out_st2_idx = static_cast<int>(oi);
        }
        for (size_t oi = 1; oi < dec_out_c; ++oi) {
            int idx = static_cast<int>(oi);
            if (idx == out_st1_idx || idx == out_st2_idx) continue;
            if (parakeet_dec_sess_->GetOutputTypeInfo(oi).GetTensorTypeAndShapeInfo().GetElementType() != ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT) continue;
            if (out_st1_idx < 0) out_st1_idx = idx;
            else if (out_st2_idx < 0) out_st2_idx = idx;
        }

        auto dec_enc_sh = parakeet_dec_sess_->GetInputTypeInfo(enc_in_idx).GetTensorTypeAndShapeInfo().GetShape();
        int64_t expected_dim = -1;
        bool dec_is_2d = (dec_enc_sh.size() == 2);
        bool dec_time_middle = false;
        if (dec_enc_sh.size() == 3) {
            if (dec_enc_sh[1] > 1) expected_dim = dec_enc_sh[1];
            else if (dec_enc_sh[2] > 1) { expected_dim = dec_enc_sh[2]; dec_time_middle = true; }
        } else if (dec_is_2d && dec_enc_sh[1] > 1) {
            expected_dim = dec_enc_sh[1];
        }

        auto is_known_dim = [](int64_t v) {
            return v == 176 || v == 256 || v == 320 || v == 384 || v == 512 || v == 640 || v == 768 || v == 1024;
        };
        bool dim_first = (expected_dim > 0 && eshape[1] == expected_dim) ||
                         (expected_dim <= 0 && static_eshape.size() == 3 && static_eshape[1] > 0 && static_eshape[2] <= 0) ||
                         (expected_dim <= 0 && is_known_dim(eshape[1]) && !is_known_dim(eshape[2]));
        int64_t enc_dim = dim_first ? eshape[1] : eshape[2];
        int64_t enc_len = dim_first ? eshape[2] : eshape[1];
        const float* enc_data = enc_outs[0].GetTensorData<float>();

        auto get_st_shape = [&](int idx) -> std::vector<int64_t> {
            if (idx < 0 || static_cast<size_t>(idx) >= dec_in_c) return {2, 1, 640};
            auto s = parakeet_dec_sess_->GetInputTypeInfo(idx).GetTensorTypeAndShapeInfo().GetShape();
            for (auto& d : s) if (d <= 0) d = 1;
            return s;
        };
        auto st1_sh = get_st_shape(st1_idx), st2_sh = get_st_shape(st2_idx);
        size_t st1_sz = 1, st2_sz = 1;
        for (auto d : st1_sh) st1_sz *= static_cast<size_t>(d);
        for (auto d : st2_sh) st2_sz *= static_cast<size_t>(d);

        bool tgt_is_i64 = (tgt_idx >= 0) && parakeet_dec_sess_->GetInputTypeInfo(tgt_idx).GetTensorTypeAndShapeInfo().GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64;
        bool tgt_is_1d = (tgt_idx >= 0) && parakeet_dec_sess_->GetInputTypeInfo(tgt_idx).GetTensorTypeAndShapeInfo().GetShape().size() == 1;
        bool len_is_i64 = (tgt_len_idx >= 0) && parakeet_dec_sess_->GetInputTypeInfo(tgt_len_idx).GetTensorTypeAndShapeInfo().GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64;

        int64_t ef_sh3[3] = {1, dec_time_middle ? 1 : enc_dim, dec_time_middle ? enc_dim : 1};
        int64_t ef_sh2[2] = {1, enc_dim};
        std::vector<float> eframe(static_cast<size_t>(enc_dim));

        auto run_dec_step = [&](const std::vector<float>& ef, int tok,
                                std::vector<float>& s1, std::vector<float>& s2) -> std::vector<Ort::Value> {
            int32_t yv32 = tok, yl32 = 1;
            int64_t yv64 = tok, yl64 = 1;
            int64_t ys2[2] = {1, 1}, ys1[1] = {1}, yls[1] = {1};
            std::vector<Ort::Value> di;
            di.reserve(dec_in_c);
            for (size_t i = 0; i < dec_in_c; ++i) {
                int idx = static_cast<int>(i);
                if (idx == enc_in_idx) {
                    if (dec_is_2d) di.push_back(Ort::Value::CreateTensor<float>(mem, const_cast<float*>(ef.data()), ef.size(), ef_sh2, 2));
                    else di.push_back(Ort::Value::CreateTensor<float>(mem, const_cast<float*>(ef.data()), ef.size(), ef_sh3, 3));
                } else if (idx == tgt_idx) {
                    const int64_t* ysh = tgt_is_1d ? ys1 : ys2;
                    size_t yndim = tgt_is_1d ? 1 : 2;
                    if (tgt_is_i64) di.push_back(Ort::Value::CreateTensor<int64_t>(mem, &yv64, 1, ysh, yndim));
                    else di.push_back(Ort::Value::CreateTensor<int32_t>(mem, &yv32, 1, ysh, yndim));
                } else if (idx == tgt_len_idx) {
                    if (len_is_i64) di.push_back(Ort::Value::CreateTensor<int64_t>(mem, &yl64, 1, yls, 1));
                    else di.push_back(Ort::Value::CreateTensor<int32_t>(mem, &yl32, 1, yls, 1));
                } else if (idx == st1_idx) {
                    di.push_back(Ort::Value::CreateTensor<float>(mem, s1.data(), s1.size(), st1_sh.data(), st1_sh.size()));
                } else if (idx == st2_idx) {
                    di.push_back(Ort::Value::CreateTensor<float>(mem, s2.data(), s2.size(), st2_sh.data(), st2_sh.size()));
                }
            }
            return parakeet_dec_sess_->Run(Ort::RunOptions{nullptr}, din_n.data(), di.data(), di.size(), dout_n.data(), dout_n.size());
        };

        auto copy_states = [&](const std::vector<Ort::Value>& dout, std::vector<float>& dst_s1, std::vector<float>& dst_s2) {
            if (out_st1_idx > 0 && static_cast<size_t>(out_st1_idx) < dout.size()) {
                auto info = dout[out_st1_idx].GetTensorTypeAndShapeInfo();
                if (info.GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT && info.GetElementCount() == dst_s1.size()) {
                    std::copy_n(dout[out_st1_idx].GetTensorData<float>(), dst_s1.size(), dst_s1.begin());
                }
            }
            if (out_st2_idx > 0 && static_cast<size_t>(out_st2_idx) < dout.size()) {
                auto info = dout[out_st2_idx].GetTensorTypeAndShapeInfo();
                if (info.GetElementType() == ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT && info.GetElementCount() == dst_s2.size()) {
                    std::copy_n(dout[out_st2_idx].GetTensorData<float>(), dst_s2.size(), dst_s2.begin());
                }
            }
        };

        if (!ja_refine) {
            // Fast greedy decoding (default low-latency mode and partial snapshots).
            std::vector<float> s1(st1_sz, 0.0f), s2(st2_sz, 0.0f);
            int last_tok = parakeet_blank_id_;
            std::vector<int> ids;

            for (int64_t t = 0; t < enc_len;) {
                if (abort_.load()) return "";
                for (int64_t d = 0; d < enc_dim; ++d)
                    eframe[static_cast<size_t>(d)] = dim_first ? enc_data[static_cast<size_t>(d) * enc_len + t] : enc_data[static_cast<size_t>(t) * enc_dim + d];
                int64_t step_advance = 0;
                for (int sym = 0; sym < 6; ++sym) {
                    if (abort_.load()) return "";
                    auto dout = run_dec_step(eframe, last_tok, s1, s2);
                    if (dout.empty()) break;
                    const float* lg = dout[0].GetTensorData<float>();
                    int64_t total_out = dout[0].GetTensorTypeAndShapeInfo().GetShape().back();
                    int64_t vsz = std::min<int64_t>(total_out, static_cast<int64_t>(parakeet_vocab_.size()));

                    int bid = parakeet_blank_id_; float bv = -1e30f;
                    for (int64_t v = 0; v < vsz; ++v) if (lg[v] > bv) { bv = lg[v]; bid = static_cast<int>(v); }

                    step_advance = 0;
                    if (total_out > vsz) {
                        int64_t dur_n = total_out - vsz;
                        int64_t best_dur = 0; float bdv = -1e30f;
                        for (int64_t d = 0; d < dur_n; ++d) if (lg[vsz + d] > bdv) { bdv = lg[vsz + d]; best_dur = d; }
                        step_advance = best_dur;
                    }

                    if (bid == parakeet_blank_id_) break;
                    ids.push_back(bid); last_tok = bid;
                    copy_states(dout, s1, s2);
                    if (total_out > vsz && step_advance > 0) break;
                    if (total_out <= vsz) { step_advance = 0; }
                }
                t += std::max<int64_t>(1, step_advance);
            }
            return detokenize_sp(ids, parakeet_vocab_);
        }

        // High-accuracy mode: lightweight beam search (beam=3) over Parakeet acoustic scores
        // followed by 3-minute context + caregiving lexicon reranking with acoustic score gate.
        struct BeamHyp {
            std::vector<int> ids;
            std::vector<float> s1, s2;
            int last_tok = 0;
            float score = 0.0f;
            int64_t next_t = 0;
        };
        constexpr size_t kBeamSize = 3;
        std::vector<BeamHyp> beams(1);
        beams[0].s1.assign(st1_sz, 0.0f);
        beams[0].s2.assign(st2_sz, 0.0f);
        beams[0].last_tok = parakeet_blank_id_;

        for (int64_t t = 0; t < enc_len; ++t) {
            if (abort_.load()) return "";
            for (int64_t d = 0; d < enc_dim; ++d)
                eframe[static_cast<size_t>(d)] = dim_first ? enc_data[static_cast<size_t>(d) * enc_len + t] : enc_data[static_cast<size_t>(t) * enc_dim + d];

            std::vector<BeamHyp> next_beams;
            next_beams.reserve(kBeamSize * 3);
            for (auto& h : beams) {
                if (h.next_t > t) {
                    next_beams.push_back(h);
                    continue;
                }
                auto dout = run_dec_step(eframe, h.last_tok, h.s1, h.s2);
                if (dout.empty()) { next_beams.push_back(h); continue; }
                const float* lg = dout[0].GetTensorData<float>();
                int64_t total_out = dout[0].GetTensorTypeAndShapeInfo().GetShape().back();
                int64_t vsz = std::min<int64_t>(total_out, static_cast<int64_t>(parakeet_vocab_.size()));

                float max_lg = -1e30f;
                int top1 = parakeet_blank_id_, top2 = -1;
                float v1 = -1e30f, v2 = -1e30f;
                for (int64_t v = 0; v < vsz; ++v) {
                    float val = lg[v];
                    if (val > max_lg) max_lg = val;
                    if (val > v1) { v2 = v1; top2 = top1; v1 = val; top1 = static_cast<int>(v); }
                    else if (val > v2) { v2 = val; top2 = static_cast<int>(v); }
                }
                double sum_exp = 0.0;
                for (int64_t v = 0; v < vsz; ++v) sum_exp += std::exp(static_cast<double>(lg[v] - max_lg));
                float log_z = max_lg + static_cast<float>(std::log(std::max(sum_exp, 1e-12)));

                int64_t dur_step = 1;
                if (total_out > vsz) {
                    int64_t dur_n = total_out - vsz;
                    int64_t best_dur = 0; float bdv = -1e30f;
                    for (int64_t d = 0; d < dur_n; ++d) if (lg[vsz + d] > bdv) { bdv = lg[vsz + d]; best_dur = d; }
                    dur_step = std::max<int64_t>(1, best_dur);
                }

                int cands[2] = {top1, top2};
                float cvals[2] = {v1, v2};
                int n_cands = (top2 >= 0 && (v1 - v2) < 2.5f) ? 2 : 1;
                for (int ci = 0; ci < n_cands; ++ci) {
                    int tok = cands[ci];
                    float lp = cvals[ci] - log_z;
                    BeamHyp nh = h;
                    nh.score += lp;
                    nh.next_t = t + dur_step;
                    if (tok != parakeet_blank_id_) {
                        nh.ids.push_back(tok);
                        nh.last_tok = tok;
                        copy_states(dout, nh.s1, nh.s2);
                    }
                    next_beams.push_back(std::move(nh));
                }
            }
            if (next_beams.empty()) break;
            std::sort(next_beams.begin(), next_beams.end(), [](const BeamHyp& a, const BeamHyp& b) {
                return a.score > b.score;
            });
            // Deduplicate identical token sequences before pruning.
            beams.clear();
            for (auto& cand : next_beams) {
                bool dup = false;
                for (const auto& kept : beams) {
                    if (kept.ids == cand.ids) { dup = true; break; }
                }
                if (!dup) {
                    beams.push_back(std::move(cand));
                    if (beams.size() >= kBeamSize) break;
                }
            }
        }

        if (beams.empty()) return "";
        std::string top_text = detokenize_sp(beams[0].ids, parakeet_vocab_);
        float best_acoustic = beams[0].score;
        float best_total = best_acoustic + score_ja_context_bonus(top_text, context_hints);
        std::string chosen = top_text;

        for (size_t i = 1; i < beams.size(); ++i) {
            // Acoustic safety gate: never accept a candidate too far below the top acoustic score.
            if (beams[i].score < best_acoustic - 2.5f) continue;
            std::string cand_text = detokenize_sp(beams[i].ids, parakeet_vocab_);
            if (cand_text.empty() || cand_text == top_text) continue;
            float total = beams[i].score + score_ja_context_bonus(cand_text, context_hints);
            if (total > best_total) {
                best_total = total;
                chosen = std::move(cand_text);
            }
        }
        if (refined_applied && chosen != top_text) *refined_applied = true;
        return chosen;
    }

    std::string run_whisper(const std::vector<float>& pcm, const std::string& lang) {
        if (!whisper_enc_sess_ || !whisper_dec_sess_ || whisper_vocab_.empty()) return "";
        if (abort_.load()) return "";
        auto esh = whisper_enc_sess_->GetInputTypeInfo(0).GetTensorTypeAndShapeInfo().GetShape();
        if (esh.size() >= 2 && esh[1] > 0 && esh[1] != 80 && esh[1] != 128) return "";
        int n_mels = 80;
        if (esh.size() >= 2 && esh[1] == 128) n_mels = 128;
        else if ((esh.size() < 2 || esh[1] <= 0) && whisper_vocab_.size() >= 51866) n_mels = 128;
        int target_f = (esh.size() >= 3 && esh[2] > 0) ? static_cast<int>(esh[2]) : 3000;
        int frames = 0;
        auto mel = magi_audio::compute_log_mel(pcm, frames, n_mels, false, target_f, true);
        if (frames <= 0 || abort_.load()) return "";

        Ort::MemoryInfo mem = Ort::MemoryInfo::CreateCpu(OrtArenaAllocator, OrtMemTypeDefault);
        std::vector<float> mel_t(mel.size());
        for (int t = 0; t < frames; ++t)
            for (int m = 0; m < n_mels; ++m)
                mel_t[static_cast<size_t>(m) * frames + t] = mel[static_cast<size_t>(t) * n_mels + m];

        int64_t msh[3] = {1, n_mels, frames};
        Ort::AllocatorWithDefaultOptions alloc;
        auto ein = whisper_enc_sess_->GetInputNameAllocated(0, alloc), eout = whisper_enc_sess_->GetOutputNameAllocated(0, alloc);
        const char* ein_n[] = {ein.get()}, *eout_n[] = {eout.get()};
        Ort::Value e_in = Ort::Value::CreateTensor<float>(mem, mel_t.data(), mel_t.size(), msh, 3);
        auto enc_outs = whisper_enc_sess_->Run(Ort::RunOptions{nullptr}, ein_n, &e_in, 1, eout_n, 1);
        if (enc_outs.empty() || abort_.load()) return "";

        if (whisper_dec_sess_->GetInputCount() != 2) return "";
        auto in0_type = whisper_dec_sess_->GetInputTypeInfo(0).GetTensorTypeAndShapeInfo().GetElementType();
        auto in1_type = whisper_dec_sess_->GetInputTypeInfo(1).GetTensorTypeAndShapeInfo().GetElementType();
        bool tok_first = (in0_type == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64 || in0_type == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT32);
        auto tok_type = tok_first ? in0_type : in1_type;
        bool tok_is_i32 = (tok_type == ONNX_TENSOR_ELEMENT_DATA_TYPE_INT32);

        const int64_t v3 = (n_mels == 128) ? 1 : 0;
        int64_t sot = lookup_whisper_tok("<|startoftranscript|>", 50258);
        int64_t lang_id = (lang == "vi") ? lookup_whisper_tok("<|vi|>", 50278) : lookup_whisper_tok("<|ne|>", 50313);
        int64_t trans = lookup_whisper_tok("<|transcribe|>", 50359 + v3);
        int64_t nospeech = lookup_whisper_tok("<|nospeech|>", 50362 + v3);
        int64_t nots = lookup_whisper_tok("<|notimestamps|>", 50363 + v3);
        int64_t eot = lookup_whisper_tok("<|endoftext|>", 50257);

        std::vector<int64_t> toks = {sot, lang_id, trans, nots};
        auto din0 = whisper_dec_sess_->GetInputNameAllocated(0, alloc), din1 = whisper_dec_sess_->GetInputNameAllocated(1, alloc);
        auto dout0 = whisper_dec_sess_->GetOutputNameAllocated(0, alloc);
        const char* din_n[] = {din0.get(), din1.get()}, *dout_n[] = {dout0.get()};

        std::vector<int> out_ids;
        int ts_streak = 0;
        for (int s = 0; s < 224; ++s) {
            if (abort_.load()) return "";
            int64_t tsh[2] = {1, static_cast<int64_t>(toks.size())};
            std::vector<int32_t> toks32;
            if (tok_is_i32) {
                toks32.reserve(toks.size());
                for (int64_t v : toks) toks32.push_back(static_cast<int32_t>(v));
            }
            Ort::Value tok_val = tok_is_i32
                ? Ort::Value::CreateTensor<int32_t>(mem, toks32.data(), toks32.size(), tsh, 2)
                : Ort::Value::CreateTensor<int64_t>(mem, toks.data(), toks.size(), tsh, 2);

            std::vector<Ort::Value> di;
            if (tok_first) {
                di.push_back(std::move(tok_val));
                di.push_back(std::move(enc_outs[0]));
            } else {
                di.push_back(std::move(enc_outs[0]));
                di.push_back(std::move(tok_val));
            }
            auto dout = whisper_dec_sess_->Run(Ort::RunOptions{nullptr}, din_n, di.data(), 2, dout_n, 1);
            enc_outs[0] = std::move(tok_first ? di[1] : di[0]);
            if (dout.empty()) break;
            auto lsh = dout[0].GetTensorTypeAndShapeInfo().GetShape();
            if (lsh.size() < 3 || lsh[1] <= 0 || lsh[2] <= 0) break;

            // Check <|nospeech|> softmax probability at the SOT position (index 0) on step 0 (No.19).
            if (s == 0 && nospeech >= 0 && nospeech < lsh[2]) {
                const float* sot_lg = dout[0].GetTensorData<float>();
                float mx = -1e30f;
                for (int64_t v = 0; v < lsh[2]; ++v) if (sot_lg[v] > mx) mx = sot_lg[v];
                double sum_e = 0.0;
                for (int64_t v = 0; v < lsh[2]; ++v) sum_e += std::exp(static_cast<double>(sot_lg[v] - mx));
                double p_ns = std::exp(static_cast<double>(sot_lg[nospeech] - mx)) / std::max(sum_e, 1e-12);
                if (p_ns > 0.60) return "";
            }

            const float* last_lg = dout[0].GetTensorData<float>() + (lsh[1] - 1) * lsh[2];
            int64_t nid = eot; float bv = -1e30f;
            for (int64_t v = 0; v < lsh[2]; ++v) if (last_lg[v] > bv) { bv = last_lg[v]; nid = v; }
            if (nid == eot) break;
            if (nid > nots) { if (++ts_streak >= 6) break; } else { ts_streak = 0; }
            toks.push_back(nid); out_ids.push_back(static_cast<int>(nid));
            if (out_ids.size() >= 8) {
                size_t n = out_ids.size();
                if (std::equal(out_ids.end() - 4, out_ids.end(), out_ids.end() - 8)) {
                    out_ids.resize(n - 4);
                    break;
                }
            }
        }
        return detokenize_whisper(out_ids);
    }

    int threads_ = 2, parakeet_blank_id_ = 0;
    bool whisper_is_gpt2_bpe_ = false, whisper_is_base64_ = false, whisper_unsupported_ = false;
    std::atomic<bool> abort_{false};
    std::mutex mtx_; std::unique_ptr<Ort::Env> env_; Ort::SessionOptions opts_;
    std::string parakeet_enc_path_, parakeet_dec_path_, whisper_enc_path_, whisper_dec_path_;
    std::unique_ptr<Ort::Session> parakeet_enc_sess_, parakeet_dec_sess_, whisper_enc_sess_, whisper_dec_sess_;
    std::vector<std::string> parakeet_vocab_, whisper_vocab_;
    std::unordered_map<std::string, int64_t> whisper_token_to_id_;
    std::unordered_map<int, uint8_t> gpt2_u2b_;
};