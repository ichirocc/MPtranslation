#define MINIAUDIO_IMPLEMENTATION
#include "magi_core.h"
#include "magi_vad_wasapi.hpp"
#include "magi_asr_ort.hpp"
#include "llama.h"


#include <algorithm>
#include <atomic>
#include <cctype>
#include <chrono>
#include <condition_variable>
#include <mutex>
#include <queue>
#include <string>
#include <string_view>
#include <thread>
#include <unordered_map>
#include <unordered_set>
#include <vector>
#ifdef _WIN32
#include <windows.h>
#endif


namespace {


int detect_physical_cores() {
#ifdef _WIN32
    DWORD len = 0;
    GetLogicalProcessorInformationEx(RelationProcessorCore, nullptr, &len);
    if (GetLastError() == ERROR_INSUFFICIENT_BUFFER && len > 0) {
        std::vector<uint8_t> buf(len);
        if (GetLogicalProcessorInformationEx(RelationProcessorCore, reinterpret_cast<PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(buf.data()), &len)) {
            int count = 0; DWORD off = 0;
            while (off < len) {
                auto* info = reinterpret_cast<PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(buf.data() + off);
                if (info->Relationship == RelationProcessorCore) ++count;
                off += info->Size;
            }
            if (count > 0) return std::min(count, 8);
        }
    }
#endif
    return 4;
}


struct AsrTask { int64_t id; uint64_t gen; std::vector<float> pcm; std::string src_lang, dst_lang; };
struct TransTask { int64_t id; uint64_t hist_gen; std::string text, src_lang, dst_lang; };
struct HistTurn { std::string input, output; };


class MagiRuntime {
public:
    bool init(const magi_config_t& cfg) {
        if (cfg.struct_size != static_cast<int32_t>(sizeof(magi_config_t))) return false;
        std::lock_guard<std::mutex> init_lk(init_mtx_);
        if (initialized_.load()) shutdown_unlocked();
        lora_error_.store(false);
        int total_cores = cfg.max_threads > 0 ? std::clamp(cfg.max_threads, 1, 8) : detect_physical_cores();
        int asr_threads = std::max(1, total_cores / 2);
        int llm_threads = std::max(1, total_cores - asr_threads);
        max_utt_ms_ = cfg.max_utterance_ms > 0 ? cfg.max_utterance_ms : 12000;
        vad_sil_ms_ = cfg.vad_silence_ms > 0 ? cfg.vad_silence_ms : 1000;


        llama_backend_init();
        llama_model_params mp = llama_model_default_params();
        mp.load_mode = LLAMA_LOAD_MODE_MMAP; mp.n_gpu_layers = 0;
        model_ = llama_model_load_from_file(cfg.plamo_model_path, mp);
        if (!model_) { llama_backend_free(); return false; }


        llama_context_params cp = llama_context_default_params();
        cp.n_ctx = 1536; cp.n_batch = 1536; cp.n_threads = llm_threads; cp.n_threads_batch = llm_threads;
        ctx_ = llama_init_from_model(model_, cp);
        if (!ctx_) { llama_model_free(model_); model_ = nullptr; llama_backend_free(); return false; }


        sampler_ = llama_sampler_chain_init(llama_sampler_chain_default_params());
        llama_sampler_chain_add(sampler_, llama_sampler_init_greedy());


        if (cfg.lora_path && cfg.lora_path[0] != '\0') {
            if (!load_lora(cfg.lora_path)) {
                lora_error_.store(true);
            }
        }


        init_phrasebook();
        if (!asr_.init(cfg.parakeet_enc_path ? cfg.parakeet_enc_path : "",
                       cfg.parakeet_dec_path ? cfg.parakeet_dec_path : "",
                       cfg.parakeet_vocab_path ? cfg.parakeet_vocab_path : "",
                       cfg.whisper_enc_path ? cfg.whisper_enc_path : "",
                       cfg.whisper_dec_path ? cfg.whisper_dec_path : "",
                       cfg.whisper_vocab_path ? cfg.whisper_vocab_path : "", asr_threads)) {
            if (sampler_) { llama_sampler_free(sampler_); sampler_ = nullptr; }
            if (lora_ && ctx_) { llama_set_adapters_lora(ctx_, nullptr, 0, nullptr); llama_adapter_lora_free(lora_); lora_ = nullptr; }
            llama_free(ctx_); ctx_ = nullptr;
            llama_model_free(model_); model_ = nullptr;
            llama_backend_free();
            return false;
        }


        workers_running_.store(true);
        asr_worker_ = std::thread(&MagiRuntime::asr_loop, this);
        trans_worker_ = std::thread(&MagiRuntime::trans_loop, this);
        initialized_.store(true);
        return true;
    }


    bool has_whisper() const { return asr_.has_whisper(); }
    bool has_lora_error() const { return lora_error_.load(); }
    bool has_whisper_unsupported() const { return asr_.whisper_unsupported(); }


    bool load_lora(const char* path) {
        std::lock_guard<std::mutex> lk(llm_mtx_);
        if (!model_ || !ctx_) return false;
        if (!path || path[0] == '\0') {
            if (lora_) {
                llama_set_adapters_lora(ctx_, nullptr, 0, nullptr);
                llama_adapter_lora_free(lora_);
                lora_ = nullptr;
            }
            history_by_pair_.clear();
            llama_memory_clear(llama_get_memory(ctx_), true);
            lora_error_.store(false);
            return true;
        }
        llama_adapter_lora* next_lora = llama_adapter_lora_init(model_, path);
        if (!next_lora) return false;


        float scale = 1.0f;
        if (llama_set_adapters_lora(ctx_, &next_lora, 1, &scale) != 0) {
            llama_adapter_lora_free(next_lora);
            if (lora_) llama_set_adapters_lora(ctx_, &lora_, 1, &scale);
            return false;
        }
        if (lora_) llama_adapter_lora_free(lora_);
        lora_ = next_lora;
        history_by_pair_.clear();
        llama_memory_clear(llama_get_memory(ctx_), true);
        lora_error_.store(false);
        return true;
    }


    void set_callbacks(magi_asr_callback_t a, magi_trans_callback_t t, magi_status_callback_t s, void* ud) {
        std::lock_guard<std::mutex> lk(cb_mtx_);
        on_asr_ = a; on_trans_ = t; on_status_ = s; user_data_ = ud;
    }


    bool start_listening(const char* src, const char* dst) {
        if (!initialized_.load()) return false;
        std::string s = src ? src : "ja";
        std::string d = dst ? dst : "ne";
        if (s != "ja" && !asr_.has_whisper()) return false;


        // Switching mic/pair while listening discards the cut-off session
        // (including the utterance stop() flushes now). A session ended by the
        // Stop button is not discarded: its last utterance is still translated.
        bool was_listening = is_listening_.load();
        uint64_t prev_gen = listen_gen_.load();
        capture_.stop();
        if (was_listening) discard_listen_gen(prev_gen);
        uint64_t gen = listen_gen_.fetch_add(1) + 1;
        is_listening_.store(true);
        update_status();
        bool ok = capture_.start(
            max_utt_ms_, vad_sil_ms_,
            [this, gen, s, d](std::vector<float>&& pcm) {
                enqueue_asr({next_utt_id_.fetch_add(1), gen, std::move(pcm), s, d});
            },
            [this](const char* err) {
                is_listening_.store(false);
                notify_status(err);
            }
        );
        if (!ok) { is_listening_.store(false); update_status(); }
        return ok;
    }


    void stop_listening() {
        is_listening_.store(false);
        capture_.stop();
        update_status();
    }


    int64_t translate_text_async(const char* txt, const char* src, const char* dst) {
        if (!initialized_.load() || !txt || txt[0] == '\0') return -1;
        std::string clean = sanitize_prompt_input(txt);
        bool has_non_ws = false;
        for (unsigned char c : clean) { if (c > ' ') { has_non_ws = true; break; } }
        if (!has_non_ws) return -1;
        int64_t id = next_utt_id_.fetch_add(1);
        enqueue_trans({id, history_gen_.load(), std::move(clean), src ? src : "ja", dst ? dst : "ne"});
        return id;
    }


    int64_t clear_history() {
        history_gen_.fetch_add(1);
        {
            std::lock_guard<std::mutex> lk(asr_q_mtx_);
            std::queue<AsrTask> empty;
            std::swap(asr_queue_, empty);
        }
        {
            std::lock_guard<std::mutex> lk(trans_q_mtx_);
            std::queue<TransTask> empty;
            std::swap(trans_queue_, empty);
        }
        std::lock_guard<std::mutex> lk(llm_mtx_);
        history_by_pair_.clear();
        if (ctx_) llama_memory_clear(llama_get_memory(ctx_), true);
        return next_utt_id_.load() - 1;
    }


    void shutdown() {
        std::lock_guard<std::mutex> init_lk(init_mtx_);
        shutdown_unlocked();
    }


private:
    void shutdown_unlocked() {
        if (!initialized_.exchange(false)) return;
        listen_gen_.fetch_add(1);
        {
            // Nothing recorded before shutdown is processed afterwards.
            std::lock_guard<std::mutex> lk(gen_mtx_);
            min_valid_gen_ = listen_gen_.load() + 1;
            discarded_gens_.clear();
        }
        history_gen_.fetch_add(1);
        is_listening_.store(false);
        capture_.stop();
        workers_running_.store(false);
        asr_cv_.notify_all();
        trans_cv_.notify_all();
        if (asr_worker_.joinable()) asr_worker_.join();
        if (trans_worker_.joinable()) trans_worker_.join();
        {
            std::lock_guard<std::mutex> lk(asr_q_mtx_);
            std::queue<AsrTask> empty; std::swap(asr_queue_, empty);
        }
        {
            std::lock_guard<std::mutex> lk(trans_q_mtx_);
            std::queue<TransTask> empty; std::swap(trans_queue_, empty);
        }
        set_callbacks(nullptr, nullptr, nullptr, nullptr);
        std::lock_guard<std::mutex> lk(llm_mtx_);
        if (sampler_) { llama_sampler_free(sampler_); sampler_ = nullptr; }
        if (lora_ && ctx_) { llama_set_adapters_lora(ctx_, nullptr, 0, nullptr); llama_adapter_lora_free(lora_); lora_ = nullptr; }
        if (ctx_) { llama_free(ctx_); ctx_ = nullptr; }
        if (model_) { llama_model_free(model_); model_ = nullptr; }
        llama_backend_free();
    }


    void discard_listen_gen(uint64_t gen) {
        std::lock_guard<std::mutex> lk(gen_mtx_);
        discarded_gens_.insert(gen);
        // The ASR queue holds at most 8 tasks, so very old entries cannot matter.
        for (auto it = discarded_gens_.begin(); it != discarded_gens_.end();) {
            if (*it + 64 < gen) it = discarded_gens_.erase(it); else ++it;
        }
    }


    bool listen_gen_valid(uint64_t gen) {
        std::lock_guard<std::mutex> lk(gen_mtx_);
        return gen >= min_valid_gen_ && discarded_gens_.count(gen) == 0;
    }


    void update_status() {
        std::lock_guard<std::mutex> lk(cb_mtx_);
        if (!on_status_) return;
        const char* st = "idle";
        if (trans_busy_.load()) st = "translating";
        else if (asr_busy_.load()) st = "recognizing";
        else if (is_listening_.load()) st = "listening";
        on_status_(st, user_data_);
    }


    void enqueue_asr(AsrTask&& task) {
        bool dropped = false;
        {
            std::lock_guard<std::mutex> lk(asr_q_mtx_);
            if (asr_queue_.size() >= 8) { asr_queue_.pop(); dropped = true; }
            asr_queue_.push(std::move(task));
        }
        if (dropped) notify_status("queue_drop");
        asr_cv_.notify_one();
    }


    void enqueue_trans(TransTask&& task) {
        bool has_dropped = false;
        TransTask dropped;
        {
            std::lock_guard<std::mutex> lk(trans_q_mtx_);
            if (trans_queue_.size() >= 16) {
                dropped = std::move(trans_queue_.front());
                trans_queue_.pop();
                has_dropped = true;
            }
            trans_queue_.push(std::move(task));
        }
        if (has_dropped) {
            notify_trans(dropped.id, dropped.text, "", dropped.src_lang + "->" + dropped.dst_lang, 0.0);
        }
        trans_cv_.notify_one();
    }


    void asr_loop() {
        while (workers_running_.load()) {
            AsrTask task;
            {
                std::unique_lock<std::mutex> lk(asr_q_mtx_);
                asr_cv_.wait(lk, [&] { return !workers_running_.load() || !asr_queue_.empty(); });
                if (!workers_running_.load()) break;
                task = std::move(asr_queue_.front());
                asr_queue_.pop();
            }
            if (!listen_gen_valid(task.gen)) continue;
            uint64_t hg = history_gen_.load();
            asr_busy_.store(true);
            update_status();
            auto t0 = std::chrono::steady_clock::now();
            std::string text = asr_.transcribe(task.pcm, task.src_lang);
            double ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t0).count();
            asr_busy_.store(false);
            if (text.empty() || !listen_gen_valid(task.gen) || hg != history_gen_.load()) { update_status(); continue; }


            notify_asr(task.id, text, task.src_lang, ms);
            enqueue_trans({task.id, hg, std::move(text), std::move(task.src_lang), std::move(task.dst_lang)});
        }
    }


    void trans_loop() {
        while (workers_running_.load()) {
            TransTask task;
            {
                std::unique_lock<std::mutex> lk(trans_q_mtx_);
                trans_cv_.wait(lk, [&] { return !workers_running_.load() || !trans_queue_.empty(); });
                if (!workers_running_.load()) break;
                task = std::move(trans_queue_.front());
                trans_queue_.pop();
            }
            if (task.hist_gen != history_gen_.load()) continue;
            trans_busy_.store(true);
            update_status();
            int err_code = 0;
            auto t1 = std::chrono::steady_clock::now();
            std::string tr = run_translation(task.text, task.src_lang, task.dst_lang, task.hist_gen, err_code);
            double tms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t1).count();
            trans_busy_.store(false);
            if (task.hist_gen == history_gen_.load()) {
                notify_trans(task.id, task.text, tr, task.src_lang + "->" + task.dst_lang, tms);
            }
            update_status();
            if (err_code == 1) notify_status("input_too_long");
            else if (err_code == 2) notify_status("decode_error");
        }
    }


    void init_phrasebook() {
        phrasebook_["ja->ne"]["こんにちは"] = "नमस्ते।";
        phrasebook_["ja->ne"]["おはようございます"] = "शुभ बिहानी।";
        phrasebook_["ja->ne"]["ありがとうございます"] = "धन्यवाद।";
        phrasebook_["ja->ne"]["ありがとう"] = "धन्यवाद।";
        phrasebook_["ja->ne"]["はい"] = "हजुर।";
        phrasebook_["ja->ne"]["いいえ"] = "होइन।";
        phrasebook_["ja->ne"]["うん"] = "अँ।";
        phrasebook_["ja->ne"]["大丈夫ですか"] = "ठिक हुनुहुन्छ?";
        phrasebook_["ja->ne"]["痛いですか"] = "दुखेको छ?";
        phrasebook_["ja->ne"]["お水"] = "पानी।";
        phrasebook_["ja->ne"]["トイレ"] = "शौचालय।";
        phrasebook_["ne->ja"]["नमस्ते"] = "こんにちは。";
        phrasebook_["ne->ja"]["धन्यवाद"] = "ありがとうございます。";
        phrasebook_["ne->ja"]["हजुर"] = "はい。";
        phrasebook_["ne->ja"]["होइन"] = "いいえ。";
        phrasebook_["ne->ja"]["ठिक छ"] = "大丈夫です。";
        phrasebook_["ne->ja"]["दुखेको छ"] = "痛いです。";
        phrasebook_["ne->ja"]["पानी"] = "お水。";


        phrasebook_["ja->vi"]["こんにちは"] = "Xin chào.";
        phrasebook_["ja->vi"]["おはようございます"] = "Chào buổi sáng.";
        phrasebook_["ja->vi"]["ありがとうございます"] = "Cảm ơn bạn.";
        phrasebook_["ja->vi"]["ありがとう"] = "Cảm ơn.";
        phrasebook_["ja->vi"]["はい"] = "Vâng.";
        phrasebook_["ja->vi"]["うん"] = "Vâng.";
        phrasebook_["ja->vi"]["いいえ"] = "Không.";
        phrasebook_["ja->vi"]["大丈夫ですか"] = "Bạn có ổn không?";
        phrasebook_["ja->vi"]["痛いですか"] = "Bạn có đau không?";
        phrasebook_["ja->vi"]["お水"] = "Nước.";
        phrasebook_["ja->vi"]["トイレ"] = "Nhà vệ sinh.";
        phrasebook_["vi->ja"]["xin chào"] = "こんにちは。";
        phrasebook_["vi->ja"]["cảm ơn"] = "ありがとうございます。";
        phrasebook_["vi->ja"]["cảm ơn bạn"] = "ありがとうございます。";
        phrasebook_["vi->ja"]["vâng"] = "はい。";
        phrasebook_["vi->ja"]["không"] = "いいえ。";
        phrasebook_["vi->ja"]["nước"] = "お水。";
    }


    static bool ends_with(const std::string& s, const char* suf, size_t n) {
        return s.size() >= n && s.compare(s.size() - n, n, suf) == 0;
    }


    static std::string normalize_key(std::string s, bool lowercase_ascii) {
        size_t start = 0;
        while (start < s.size() && (s[start] == ' ' || s[start] == '\t' || s[start] == '\n' || s[start] == '\r')) ++start;
        if (start > 0) s.erase(0, start);


        for (;;) {
            if (!s.empty() && (s.back() == ' ' || s.back() == '.' || s.back() == '?' || s.back() == '!' || s.back() == '\n' || s.back() == '\r')) {
                s.pop_back();
            } else if (ends_with(s, "。", 3) || ends_with(s, "？", 3) || ends_with(s, "！", 3) || ends_with(s, "।", 3)) {
                s.erase(s.size() - 3);
            } else {
                break;
            }
        }
        if (lowercase_ascii) {
            for (char& c : s) {
                unsigned char uc = static_cast<unsigned char>(c);
                if (uc < 0x80) c = static_cast<char>(std::tolower(uc));
            }
        }
        return s;
    }


    // User text is tokenized without special-token parsing, so markup in it
    // cannot change the prompt; newlines are flattened to keep one segment.
    static std::string sanitize_prompt_input(std::string s) {
        replace_all(s, "\r\n", " ");
        replace_all(s, "\n", " ");
        replace_all(s, "\r", " ");
        return s;
    }


    // ISO code for PFML3; anything unexpected falls back to Japanese.
    static std::string lang_code(const std::string& c) {
        return (c == "ja" || c == "ne" || c == "vi") ? c : "ja";
    }


    static void replace_all(std::string& s, const std::string& f, const std::string& t) {
        size_t p = 0;
        while ((p = s.find(f, p)) != std::string::npos) { s.replace(p, f.length(), t); p += t.length(); }
    }


    static std::string sanitize_care_output(std::string out, const std::string& dst) {
        if (dst == "ne") {
            replace_all(out, "आँखा मिला", "आँखामा हेरेर");
            replace_all(out, "पाउने मान्छे", "हेरचाह पाउने व्यक्ति");
        } else if (dst == "vi") {
            replace_all(out, "người nhận chăm sóc", "người được chăm sóc");
        }
        return out;
    }


    std::string run_translation(const std::string& raw_text, const std::string& src, const std::string& dst, uint64_t task_hist_gen, int& err_code) {
        err_code = 0;
        std::string text = sanitize_prompt_input(raw_text);
        std::string pair = src + "->" + dst;


        auto ip = phrasebook_.find(pair);
        if (ip != phrasebook_.end()) {
            std::string nkey = normalize_key(text, src == "vi");
            auto it = ip->second.find(nkey);
            if (it != ip->second.end()) {
                std::string res = sanitize_care_output(it->second, dst);
                std::lock_guard<std::mutex> lk(llm_mtx_);
                if (task_hist_gen == history_gen_.load()) {
                    auto& hist = history_by_pair_[pair];
                    hist.push_back({text, res});
                    if (hist.size() > 3) hist.erase(hist.begin());
                }
                return res;
            }
        }


        std::lock_guard<std::mutex> lk(llm_mtx_);
        if (task_hist_gen != history_gen_.load() || !ctx_ || !model_ || !sampler_) return "";
        llama_memory_clear(llama_get_memory(ctx_), true);
        llama_sampler_reset(sampler_);


        auto& hist = history_by_pair_[pair];
        const llama_vocab* vocab = llama_model_get_vocab(model_);
        // Only the PLaMo control markup may be parsed as special tokens. User
        // text and history are tokenized with parse_special=false so that text
        // such as "<|plamo:...|>" cannot inject control tokens into the prompt.
        bool tok_err = false;
        auto append_tokens = [&](std::vector<llama_token>& out, const std::string& str, bool add_bos, bool special) {
            if (str.empty()) return;
            int n = -llama_tokenize(vocab, str.c_str(), static_cast<int>(str.size()), nullptr, 0, add_bos, special);
            if (n <= 0) { tok_err = true; return; }
            size_t old = out.size();
            out.resize(old + static_cast<size_t>(n));
            if (llama_tokenize(vocab, str.c_str(), static_cast<int>(str.size()), out.data() + old, n, add_bos, special) < 0) tok_err = true;
        };
        // PLaMo 3 Translate prompt (PFML3), as in the model card:
        //   <|plamo:tag|>dataset<|plamo:msg|>translation
        //   <|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>SOURCE
        //   <|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ne<|plamo:msg|>TRANSLATION
        // with earlier pairs as history and an empty final output. llama.cpp adds
        // <|plamo:bos|>. Languages are ISO codes (ja, ne, vi). Only our markup is
        // parsed for special tokens; SOURCE/TRANSLATION are raw text.
        const std::string src_code = lang_code(src), dst_code = lang_code(dst);
        auto build_tokens = [&]() {
            std::vector<llama_token> t;
            tok_err = false;
            auto markup = [&](const std::string& m, bool bos) { append_tokens(t, m, bos, true); };
            auto raw = [&](const std::string& body) { append_tokens(t, body, false, false); };
            const std::string in_tag = "<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>" + src_code + "<|plamo:msg|>";
            const std::string out_tag = "<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>" + dst_code + "<|plamo:msg|>";
            markup("<|plamo:tag|>dataset<|plamo:msg|>translation", true);
            for (const auto& h : hist) {
                markup(in_tag, false);  raw(h.input);
                markup(out_tag, false); raw(h.output);
            }
            markup(in_tag, false); raw(text);
            markup(out_tag, false);
            return t;
        };


        std::vector<llama_token> tokens = build_tokens();
        int nt = static_cast<int>(tokens.size());
        while (nt > 1200 && !hist.empty()) {
            hist.erase(hist.begin());
            tokens = build_tokens();
            nt = static_cast<int>(tokens.size());
        }
        if (tok_err || nt <= 0 || nt >= 1280) {
            err_code = (!tok_err && nt >= 1280) ? 1 : 2;
            return "";
        }
        if (llama_decode(ctx_, llama_batch_get_one(tokens.data(), static_cast<int32_t>(tokens.size()))) != 0) {
            err_code = 2;
            return "";
        }


        std::string out;
        int max_gen = std::min(384, 1536 - nt);
        bool decode_ok = true;
        for (int i = 0; i < max_gen; ++i) {
            if (task_hist_gen != history_gen_.load()) { decode_ok = false; out.clear(); break; }
            llama_token tok = llama_sampler_sample(sampler_, ctx_, -1);
            if (llama_vocab_is_eog(vocab, tok)) break;


            char sp_buf[256];
            int sp_n = llama_token_to_piece(vocab, tok, sp_buf, sizeof(sp_buf), 0, true);
            if (sp_n > 0 && std::string_view(sp_buf, sp_n).find("<|plamo:") != std::string_view::npos) break;


            char piece[256];
            int n = llama_token_to_piece(vocab, tok, piece, sizeof(piece), 0, false);
            if (n > 0) {
                out.append(piece, n);
            } else if (n < 0) {
                std::string big(static_cast<size_t>(-n), '\0');
                int n2 = llama_token_to_piece(vocab, tok, &big[0], -n, 0, false);
                if (n2 > 0) out.append(big.data(), n2);
            }
            if (llama_decode(ctx_, llama_batch_get_one(&tok, 1)) != 0) { decode_ok = false; err_code = 2; break; }
        }
        MagiAsrEngine::trim_incomplete_utf8(out);
        while (!out.empty() && (out.back() == '\n' || out.back() == '\r' || out.back() == ' ')) out.pop_back();
        out = sanitize_care_output(std::move(out), dst);
        if (decode_ok && !out.empty() && task_hist_gen == history_gen_.load()) {
            hist.push_back({text, out});
            if (hist.size() > 3) hist.erase(hist.begin());
        }
        return out;
    }


    void notify_asr(int64_t id, const std::string& t, const std::string& l, double ms) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_asr_) on_asr_(id, t.c_str(), l.c_str(), ms, user_data_); }
    void notify_trans(int64_t id, const std::string& s, const std::string& tr, const std::string& p, double ms) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_trans_) on_trans_(id, s.c_str(), tr.c_str(), p.c_str(), ms, user_data_); }
    void notify_status(const std::string& st) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_status_) on_status_(st.c_str(), user_data_); }


    llama_model* model_ = nullptr; llama_context* ctx_ = nullptr; llama_adapter_lora* lora_ = nullptr; llama_sampler* sampler_ = nullptr;
    MagiWasapiCapture capture_; MagiAsrEngine asr_;
    std::mutex init_mtx_, llm_mtx_, asr_q_mtx_, trans_q_mtx_, cb_mtx_;
    std::condition_variable asr_cv_, trans_cv_;
    std::queue<AsrTask> asr_queue_;
    std::queue<TransTask> trans_queue_;
    std::thread asr_worker_, trans_worker_;
    std::atomic<bool> initialized_{false}, workers_running_{false}, is_listening_{false}, asr_busy_{false}, trans_busy_{false}, lora_error_{false};
    std::atomic<int64_t> next_utt_id_{1};
    std::atomic<uint64_t> listen_gen_{0}, history_gen_{0};
    std::mutex gen_mtx_;
    uint64_t min_valid_gen_ = 1;                    // guarded by gen_mtx_
    std::unordered_set<uint64_t> discarded_gens_;   // guarded by gen_mtx_
    int max_utt_ms_ = 12000, vad_sil_ms_ = 1000;
    std::unordered_map<std::string, std::vector<HistTurn>> history_by_pair_;
    std::unordered_map<std::string, std::unordered_map<std::string, std::string>> phrasebook_;
    magi_asr_callback_t on_asr_ = nullptr; magi_trans_callback_t on_trans_ = nullptr; magi_status_callback_t on_status_ = nullptr; void* user_data_ = nullptr;
};
MagiRuntime g_rt;
}


extern "C" {
MAGI_API int32_t MAGI_CALL magi_init(const magi_config_t* config) { return config && g_rt.init(*config) ? 0 : -1; }
MAGI_API int32_t MAGI_CALL magi_has_whisper(void) { return g_rt.has_whisper() ? 1 : 0; }
MAGI_API int32_t MAGI_CALL magi_has_lora_error(void) { return g_rt.has_lora_error() ? 1 : 0; }
MAGI_API int32_t MAGI_CALL magi_has_whisper_unsupported(void) { return g_rt.has_whisper_unsupported() ? 1 : 0; }
MAGI_API void MAGI_CALL magi_set_callbacks(magi_asr_callback_t a, magi_trans_callback_t t, magi_status_callback_t s, void* ud) { g_rt.set_callbacks(a, t, s, ud); }
MAGI_API int32_t MAGI_CALL magi_start_listening(const char* src, const char* dst) { return g_rt.start_listening(src, dst) ? 0 : -1; }
MAGI_API void MAGI_CALL magi_stop_listening(void) { g_rt.stop_listening(); }
MAGI_API int64_t MAGI_CALL magi_translate_text(const char* txt, const char* src, const char* dst) { return g_rt.translate_text_async(txt, src, dst); }
MAGI_API int32_t MAGI_CALL magi_load_lora(const char* path) { return g_rt.load_lora(path) ? 0 : -1; }
MAGI_API int64_t MAGI_CALL magi_clear_history(void) { return g_rt.clear_history(); }
MAGI_API void MAGI_CALL magi_shutdown(void) { g_rt.shutdown(); }
}