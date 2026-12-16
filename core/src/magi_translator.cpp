#define MINIAUDIO_IMPLEMENTATION
#include "magi_core.h"
#include "magi_vad_wasapi.hpp"
#include "magi_asr_ort.hpp"
#include "magi_text_util.hpp"
#include "magi_glossary.hpp"
#include "llama.h"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <chrono>
#include <condition_variable>
#include <exception>
#include <mutex>
#include <optional>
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

using Clock = std::chrono::steady_clock;
constexpr auto kHistoryTtl = std::chrono::seconds(180); // 3-minute history TTL

struct AsrTask { int64_t id; uint64_t gen; uint64_t hist_gen; std::vector<float> pcm; std::string src_lang, dst_lang; };
struct PartialTask { int64_t id; uint64_t gen; uint64_t hist_gen; std::vector<float> pcm; std::string src_lang; };
// ctx_ok: a Japanese translation of this task may become refine context (spec 4.4).
struct TransTask { int64_t id; uint64_t hist_gen; std::string text, src_lang, dst_lang; bool ctx_ok = false; };
struct HistTurn { std::string input, output; Clock::time_point ts; };
struct ContextEntry { std::string text; float weight; Clock::time_point ts; };
// Context weights and limits (docs/spec_ja_context_refine.md 4.2, 4.4).
constexpr float kCtxTyped = 1.0f, kCtxAsr = 0.6f, kCtxTrans = 0.4f, kCtxRefined = 0.3f;
constexpr size_t kCtxMaxEntries = 8, kCtxMaxChars = 200;
constexpr float kOtherMinLogprob = -0.7f;   // Whisper confidence needed for ja_trans context
constexpr int kOtherMinChars = 3;
constexpr double kRefineAutoOffMs = 1000.0; // mean extra time over the last 5 refined utterances

class MagiRuntime {
public:
    // The runtime is never destroyed (see rt() below): at process exit the
    // worker and audio threads are already gone, possibly holding a mutex, so
    // joining or locking there could hang. magi_shutdown() is the way to stop.

    bool init(const magi_config_t& cfg) {
        if (cfg.struct_size != static_cast<int32_t>(sizeof(magi_config_t))) return false;
        std::lock_guard<std::mutex> init_lk(init_mtx_);
        if (initialized_.load()) shutdown_unlocked(/*keep_callbacks=*/true);
        lora_error_.store(false);
        asr_.clear_abort();
        int total_cores = cfg.max_threads > 0 ? std::clamp(cfg.max_threads, 1, 8) : detect_physical_cores();
        int asr_threads = std::max(1, total_cores / 2);
        int llm_threads = std::max(1, total_cores - asr_threads);
        max_utt_ms_ = std::clamp(cfg.max_utterance_ms > 0 ? cfg.max_utterance_ms : 12000, 3000, 28000);
        vad_sil_ms_ = std::clamp(cfg.vad_silence_ms > 0 ? cfg.vad_silence_ms : 1000, 300, 3000);

        llama_backend_init();
        llama_model_params mp = llama_model_default_params();
        mp.load_mode = LLAMA_LOAD_MODE_MMAP;
        mp.n_gpu_layers = 0;
        model_ = llama_model_load_from_file(cfg.plamo_model_path, mp);
        if (!model_) { llama_backend_free(); return false; }

        llama_context_params cp = llama_context_default_params();
        cp.n_ctx = 1536; cp.n_batch = 1536; cp.n_threads = llm_threads; cp.n_threads_batch = llm_threads;
        ctx_ = llama_init_from_model(model_, cp);
        if (!ctx_) { llama_model_free(model_); model_ = nullptr; llama_backend_free(); return false; }

        sampler_ = llama_sampler_chain_init(llama_sampler_chain_default_params());
        // No.36: light repetition penalty before greedy decoding to prevent runaway loops.
        llama_sampler_chain_add(sampler_, llama_sampler_init_penalties(llama_vocab_n_tokens(llama_model_get_vocab(model_)), 64, 1.1f, 0.0f, 0.0f));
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
        // Optional facility lexicon next to the models (spec 5.5).
        std::string glossary_dir;
        if (cfg.parakeet_vocab_path && cfg.parakeet_vocab_path[0]) {
            std::string dir = cfg.parakeet_vocab_path;
            size_t cut = dir.find_last_of("/\\");
            dir = (cut == std::string::npos) ? std::string() : dir.substr(0, cut + 1);
            asr_.load_care_lexicon(dir + "care_lexicon_ja.txt");
            glossary_dir = dir;
        }
        {
            // Care/medical glossary for ja <-> ne (built in, plus the facility's lists next to the models).
            std::lock_guard<std::mutex> lk(llm_mtx_);
            glossary_.load_builtin();
            if (!glossary_dir.empty()) glossary_.load_user(glossary_dir);
        }
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            ja_context_hist_.clear();
            ctx_pair_.clear();
            refine_ms_hist_.clear();
            refine_auto_off_ = false;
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

    void set_validate_callback(magi_validate_callback_t v) { on_validate_.store(v); }
    void set_ja_refine_enabled(bool enabled) {
        ja_refine_enabled_.store(enabled);
        if (enabled) reset_refine_timing();
    }

    void set_refined_callback(magi_asr_refined_callback_t cb) {
        std::lock_guard<std::mutex> lk(cb_mtx_);
        on_refined_ = cb;
    }

    int32_t load_care_lexicon(const char* path) {
        if (!path || !path[0]) return -1;
        return asr_.load_care_lexicon(path);
    }

    // External context (spec 7): 0 = ASR, 1 = typed, 2 = translation.
    void add_ja_context(const char* text, int32_t source) {
        if (!text || !text[0]) return;
        float w = source == 1 ? kCtxTyped : (source == 2 ? kCtxTrans : kCtxAsr);
        push_recent_ja_context(text, w, current_hist_gen());
    }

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
            clear_ja_context();
            return true;
        }
        llama_adapter_lora* next_lora = llama_adapter_lora_init(model_, path);
        if (!next_lora) return false;

        float scale = 1.0f;
        if (llama_set_adapters_lora(ctx_, &next_lora, 1, &scale) != 0) {
            llama_adapter_lora_free(next_lora);
            // Restore a defined adapter state: the previous LoRA, or none.
            if (lora_) llama_set_adapters_lora(ctx_, &lora_, 1, &scale);
            else llama_set_adapters_lora(ctx_, nullptr, 0, nullptr);
            return false;
        }
        if (lora_) llama_adapter_lora_free(lora_);
        lora_ = next_lora;
        history_by_pair_.clear();
        llama_memory_clear(llama_get_memory(ctx_), true);
        lora_error_.store(false);
        clear_ja_context();
        return true;
    }

    void set_callbacks(magi_asr_callback_t a, magi_trans_callback_t t, magi_status_callback_t s, void* ud) {
        std::lock_guard<std::mutex> lk(cb_mtx_);
        on_asr_ = a; on_trans_ = t; on_status_ = s; user_data_ = ud;
    }

    void set_partial_callback(magi_asr_partial_callback_t p) {
        std::lock_guard<std::mutex> lk(cb_mtx_);
        on_partial_ = p;
    }

    bool start_listening(const char* src, const char* dst) {
        if (!initialized_.load()) return false;
        std::string s = src ? src : "ja";
        std::string d = dst ? dst : "ne";
        if (!magi_text::valid_pair(s, d)) return false;
        if (s != "ja" && !asr_.has_whisper()) return false;

        // No.25: pressing the same active mic button again should not discard in-progress speech.
        if (is_listening_.load() && same_active_pair(s, d)) {
            return true;
        }

        // Changing the language pair while listening discards the cut-off
        // session (including the utterance stop() flushes now). Switching the
        // microphone within the same pair (staff -> partner and back) and a
        // session ended by Stop are kept: their last utterance is translated.
        note_ctx_pair(s == "ja" ? d : s);
        bool was_listening = is_listening_.load();
        std::string prev_s, prev_d;
        get_active_pair(prev_s, prev_d);
        bool same_langs = (prev_s == d && prev_d == s);
        uint64_t prev_gen = listen_gen_.load();
        capture_.stop();
        if (was_listening && !same_langs) {
            discard_listen_gen(prev_gen);
            // Stop recognising a discarded utterance now instead of finishing it.
            asr_.cancel_current_if([&] { return asr_cur_gen_.load() == prev_gen; });
        }
        uint64_t gen = listen_gen_.fetch_add(1) + 1;
        set_active_pair(s, d);
        is_listening_.store(true);
        update_status();
        bool ok = capture_.start(
            max_utt_ms_, vad_sil_ms_,
            [this]() -> int64_t {
                std::lock_guard<std::mutex> lk(state_mtx_);
                return next_utt_id_++;
            },
            [this, gen, s, d](int64_t utt_id, std::vector<float>&& pcm) {
                uint64_t hg = 0;
                bool cleared = false;
                {
                    std::lock_guard<std::mutex> lk(state_mtx_);
                    if (utt_id <= 0) utt_id = next_utt_id_++;
                    hg = history_gen_;
                    // Started before "clear history": the UI already dropped it.
                    cleared = utt_id <= cleared_max_id_;
                }
                if (pcm.empty() || cleared) {
                    // Short/rejected utterance: tell UI to dismiss any partial bubble.
                    notify_partial(utt_id, "", s, 1, 0.0);
                    return;
                }
                enqueue_asr({utt_id, gen, hg, std::move(pcm), s, d});
            },
            [this, gen, s](int64_t utt_id, std::vector<float>&& pcm) {
                if (s != "ja") return; // Partial streaming preview is Japanese Parakeet only
                uint64_t hg = 0;
                {
                    std::lock_guard<std::mutex> lk(state_mtx_);
                    if (utt_id <= cleared_max_id_) return;
                    hg = history_gen_;
                }
                set_pending_partial({utt_id, gen, hg, std::move(pcm), s});
            },
            [this](const char* err) {
                is_listening_.store(false);
                set_active_pair("", "");
                notify_status(err);
            }
        );
        if (!ok) {
            is_listening_.store(false);
            set_active_pair("", "");
            update_status();
        }
        return ok;
    }

    void stop_listening() {
        is_listening_.store(false);
        set_active_pair("", "");
        capture_.stop();
        update_status();
    }

    int64_t translate_text_async(const char* txt, const char* src, const char* dst) {
        if (!initialized_.load() || !txt || txt[0] == '\0') return -1;
        std::string clean = sanitize_prompt_input(txt);
        bool has_non_ws = false;
        for (unsigned char c : clean) { if (c > ' ') { has_non_ws = true; break; } }
        if (!has_non_ws) return -1;

        std::string s_lang = src ? src : "ja", d_lang = dst ? dst : "ne";
        if (!magi_text::valid_pair(s_lang, d_lang)) return -1;

        int64_t id = 0;
        uint64_t hg = 0;
        bool has_dropped = false;
        TransTask dropped;
        {
            // No.9 & No.10: allocate id, capture history_gen_, and enqueue atomically under state_mtx_.
            std::lock_guard<std::mutex> lk(state_mtx_);
            id = next_utt_id_++;
            hg = history_gen_;
            if (trans_queue_.size() >= 16) {
                dropped = std::move(trans_queue_.front());
                trans_queue_.pop();
                has_dropped = true;
            }
            note_ctx_pair_locked(s_lang == "ja" ? d_lang : s_lang);
            // Typed Japanese is reliable context; typed text of the other side
            // did not go through ASR, so its translation may be context too.
            if (s_lang == "ja") push_ctx_locked(clean, kCtxTyped);
            trans_queue_.push({id, hg, clean, s_lang, d_lang, s_lang != "ja"});
        }
        if (has_dropped) {
            notify_status("queue_drop");
            notify_trans(dropped.id, dropped.text, "", "queue_drop", 0.0);
        }
        trans_cv_.notify_one();
        return id;
    }

    int64_t clear_history() {
        int64_t max_cleared_id = 0;
        {
            // No.9 & No.10: serialize history_gen_ bump, queue clears, and id watermark under state_mtx_.
            std::lock_guard<std::mutex> lk(state_mtx_);
            ++history_gen_;
            max_cleared_id = next_utt_id_ - 1;
            cleared_max_id_ = max_cleared_id;
            std::queue<AsrTask> empty_a;
            std::swap(asr_queue_, empty_a);
            pending_partial_.reset();
            std::queue<TransTask> empty_t;
            std::swap(trans_queue_, empty_t);
            ja_context_hist_.clear();
            refine_ms_hist_.clear();
            refine_auto_off_ = false;
        }
        // A recognition still running for the cleared conversation is stopped.
        uint64_t hg = current_hist_gen();
        asr_.cancel_current_if([&] { return asr_running_.load() && asr_cur_hist_.load() != hg; });
        {
            std::lock_guard<std::mutex> lk(llm_mtx_);
            history_by_pair_.clear();
            if (ctx_) llama_memory_clear(llama_get_memory(ctx_), true);
        }
        update_status();
        return max_cleared_id;
    }

    void shutdown() {
        std::lock_guard<std::mutex> init_lk(init_mtx_);
        shutdown_unlocked();
    }

private:
    void shutdown_unlocked(bool keep_callbacks = false) {
        if (!initialized_.exchange(false)) return;
        asr_.request_abort(); // No.40: abort in-flight Whisper/Parakeet decoding immediately
        listen_gen_.fetch_add(1);
        {
            // Nothing recorded before shutdown is processed afterwards.
            std::lock_guard<std::mutex> lk(gen_mtx_);
            min_valid_gen_ = listen_gen_.load() + 1;
            discarded_gens_.clear();
        }
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            ++history_gen_;
        }
        is_listening_.store(false);
        set_active_pair("", "");
        capture_.stop();
        workers_running_.store(false);
        asr_cv_.notify_all();
        trans_cv_.notify_all();
        if (asr_worker_.joinable()) asr_worker_.join();
        if (trans_worker_.joinable()) trans_worker_.join();
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            std::queue<AsrTask> empty_a; std::swap(asr_queue_, empty_a);
            pending_partial_.reset();
            std::queue<TransTask> empty_t; std::swap(trans_queue_, empty_t);
            ja_context_hist_.clear();
        }
        if (!keep_callbacks) {
            set_callbacks(nullptr, nullptr, nullptr, nullptr);
            set_partial_callback(nullptr);
            set_refined_callback(nullptr);
        }
        std::lock_guard<std::mutex> lk(llm_mtx_);
        history_by_pair_.clear();   // a new engine never sees the old conversation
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
        bool has_asr_q = false, has_trans_q = false;
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            has_asr_q = !asr_queue_.empty();
            has_trans_q = !trans_queue_.empty();
        }
        std::lock_guard<std::mutex> lk(cb_mtx_);
        if (!on_status_) return;
        // No.39: do not report "idle" while queued tasks are still pending.
        const char* st = "idle";
        if (trans_busy_.load() || has_trans_q) st = "translating";
        else if (asr_busy_.load() || has_asr_q) st = "recognizing";
        else if (is_listening_.load()) st = "listening";
        on_status_(st, user_data_);
    }

    void enqueue_asr(AsrTask&& task) {
        bool dropped = false;
        int64_t dropped_id = 0;
        std::string dropped_lang;
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            if (asr_queue_.size() >= 8) {
                dropped_id = asr_queue_.front().id;
                dropped_lang = asr_queue_.front().src_lang;
                asr_queue_.pop();
                dropped = true;
            }
            asr_queue_.push(std::move(task));
            // Discard any stale partial for the same or earlier utterance.
            if (pending_partial_ && pending_partial_->id <= asr_queue_.back().id) {
                pending_partial_.reset();
            }
        }
        if (dropped) {
            notify_partial(dropped_id, "", dropped_lang, 1, 0.0);
            notify_status("queue_drop");
        }
        asr_cv_.notify_one();
    }

    void set_pending_partial(PartialTask&& task) {
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            // Always overwrite with the latest single snapshot; never queue partials.
            pending_partial_ = std::move(task);
        }
        asr_cv_.notify_one();
    }

    void enqueue_trans(TransTask&& task) {
        bool has_dropped = false;
        TransTask dropped;
        {
            std::lock_guard<std::mutex> lk(state_mtx_);
            if (task.hist_gen != history_gen_) return;
            if (trans_queue_.size() >= 16) {
                dropped = std::move(trans_queue_.front());
                trans_queue_.pop();
                has_dropped = true;
            }
            trans_queue_.push(std::move(task));
        }
        if (has_dropped) {
            notify_status("queue_drop");
            notify_trans(dropped.id, dropped.text, "", "queue_drop", 0.0);
        }
        trans_cv_.notify_one();
    }

    std::vector<magi_refine::ContextItem> get_recent_ja_context() {
        auto now = Clock::now();
        std::vector<magi_refine::ContextItem> res;
        std::lock_guard<std::mutex> lk(state_mtx_);
        while (!ja_context_hist_.empty() && (now - ja_context_hist_.front().ts) > kHistoryTtl) {
            ja_context_hist_.erase(ja_context_hist_.begin());
        }
        for (const auto& e : ja_context_hist_) res.push_back({e.text, e.weight});
        return res;
    }

    void push_ctx_locked(const std::string& text, float weight) {
        if (text.empty()) return;
        auto now = Clock::now();
        while (!ja_context_hist_.empty() && (now - ja_context_hist_.front().ts) > kHistoryTtl) {
            ja_context_hist_.erase(ja_context_hist_.begin());
        }
        ja_context_hist_.push_back({magi_refine::tail_chars(text, kCtxMaxChars), weight, now});
        while (ja_context_hist_.size() > kCtxMaxEntries) ja_context_hist_.erase(ja_context_hist_.begin());
    }

    void push_recent_ja_context(const std::string& text, float weight, uint64_t expected_hist_gen) {
        std::lock_guard<std::mutex> lk(state_mtx_);
        if (expected_hist_gen != history_gen_) return;
        push_ctx_locked(text, weight);
    }

    void clear_ja_context() {
        std::lock_guard<std::mutex> lk(state_mtx_);
        ja_context_hist_.clear();
    }

    // Switching the language pair (ne <-> vi) starts a new conversation (spec 4.3).
    void note_ctx_pair_locked(const std::string& other) {
        if (!ctx_pair_.empty() && ctx_pair_ != other) ja_context_hist_.clear();
        ctx_pair_ = other;
    }
    void note_ctx_pair(const std::string& other) {
        std::lock_guard<std::mutex> lk(state_mtx_);
        note_ctx_pair_locked(other);
    }

    void set_active_pair(const std::string& s, const std::string& d) {
        std::lock_guard<std::mutex> lk(active_mtx_);
        active_src_ = s; active_dst_ = d;
    }
    void get_active_pair(std::string& s, std::string& d) {
        std::lock_guard<std::mutex> lk(active_mtx_);
        s = active_src_; d = active_dst_;
    }
    bool same_active_pair(const std::string& s, const std::string& d) {
        std::lock_guard<std::mutex> lk(active_mtx_);
        return active_src_ == s && active_dst_ == d;
    }

    void reset_refine_timing() {
        std::lock_guard<std::mutex> lk(state_mtx_);
        refine_ms_hist_.clear();
        refine_auto_off_ = false;
    }

    // Returns true when refining just got switched off for being too slow (spec 9).
    bool record_refine_ms(double ms) {
        std::lock_guard<std::mutex> lk(state_mtx_);
        refine_ms_hist_.push_back(ms);
        if (refine_ms_hist_.size() > 5) refine_ms_hist_.erase(refine_ms_hist_.begin());
        if (refine_auto_off_ || refine_ms_hist_.size() < 5) return false;
        double sum = 0.0;
        for (double v : refine_ms_hist_) sum += v;
        if (sum / 5.0 <= kRefineAutoOffMs) return false;
        refine_auto_off_ = true;
        return true;
    }

    bool refine_active() {
        if (!ja_refine_enabled_.load()) return false;
        std::lock_guard<std::mutex> lk(state_mtx_);
        return !refine_auto_off_;
    }

    uint64_t current_hist_gen() {
        std::lock_guard<std::mutex> lk(state_mtx_);
        return history_gen_;
    }

    void asr_loop() {
        while (workers_running_.load()) {
            std::optional<AsrTask> final_task;
            std::optional<PartialTask> partial_task;
            {
                std::unique_lock<std::mutex> lk(state_mtx_);
                asr_cv_.wait(lk, [&] {
                    return !workers_running_.load() || !asr_queue_.empty() || pending_partial_.has_value();
                });
                if (!workers_running_.load()) break;
                if (!asr_queue_.empty()) {
                    final_task = std::move(asr_queue_.front());
                    asr_queue_.pop();
                    asr_busy_.store(true);   // set with the pop so status never reads "idle" in between
                } else if (pending_partial_.has_value()) {
                    // Core i3 CPU protection: run partial preview only when translation worker is idle.
                    if (!trans_busy_.load() && trans_queue_.empty()) {
                        partial_task = std::move(*pending_partial_);
                    }
                    pending_partial_.reset();
                }
            }

            if (final_task.has_value()) {
                auto& task = *final_task;
                if (!listen_gen_valid(task.gen) || task.hist_gen != current_hist_gen()) {
                    asr_busy_.store(false);
                    notify_partial(task.id, "", task.src_lang, 1, 0.0);
                    update_status();
                    continue;
                }
                update_status();
                asr_cur_gen_.store(task.gen);
                asr_cur_hist_.store(task.hist_gen);
                asr_running_.store(true);
                bool refine = (task.src_lang == "ja") && refine_active();
                std::vector<magi_refine::ContextItem> ctx = refine ? get_recent_ja_context() : std::vector<magi_refine::ContextItem>{};
                auto t0 = Clock::now();
                AsrResult res = asr_.transcribe_ex(task.pcm, task.src_lang, refine, ctx);
                double ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
                asr_running_.store(false);
                asr_busy_.store(false);
                std::string text = res.text;

                if (text.empty() || !listen_gen_valid(task.gen) || task.hist_gen != current_hist_gen()) {
                    notify_partial(task.id, "", task.src_lang, 1, 0.0);
                    update_status();
                    continue;
                }

                bool ctx_ok = false;
                // Punctuation-only changes from the N-best are not reported as corrections.
                bool word_change = res.refined && !magi_refine::same_words(res.text, res.original);
                if (task.src_lang == "ja") {
                    // A refined result weighs less so a mistake cannot reinforce itself (spec 4.4).
                    push_recent_ja_context(text, word_change ? kCtxRefined : kCtxAsr, task.hist_gen);
                    if (refine && record_refine_ms(res.refine_ms)) notify_status("ja_refine_auto_off");
                } else {
                    // Only confidently recognised speech of the other side may feed context.
                    ctx_ok = res.n_tokens > 0 && res.avg_logprob >= kOtherMinLogprob &&
                             static_cast<int>(magi_refine::to_u32(text).size()) >= kOtherMinChars;
                }
                if (word_change) {
                    notify_status("ja_refined");
                    notify_refined(task.id, text, res.original);
                }
                notify_partial(task.id, text, task.src_lang, 1, ms);
                notify_asr(task.id, text, task.src_lang, ms);
                enqueue_trans({task.id, task.hist_gen, std::move(text), std::move(task.src_lang), std::move(task.dst_lang), ctx_ok});
                update_status();
            } else if (partial_task.has_value()) {
                auto& p = *partial_task;
                if (p.gen != listen_gen_.load() || p.hist_gen != current_hist_gen()) continue;
                auto t0 = Clock::now();
                asr_cur_gen_.store(p.gen);
                asr_cur_hist_.store(p.hist_gen);
                asr_running_.store(true);
                std::string text = asr_.transcribe(p.pcm, p.src_lang);
                asr_running_.store(false);
                double ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
                if (!text.empty() && p.gen == listen_gen_.load() && p.hist_gen == current_hist_gen()) {
                    notify_partial(p.id, text, p.src_lang, 0, ms);
                }
            }
        }
    }

    void trans_loop() {
        while (workers_running_.load()) {
            TransTask task;
            {
                std::unique_lock<std::mutex> lk(state_mtx_);
                trans_cv_.wait(lk, [&] { return !workers_running_.load() || !trans_queue_.empty(); });
                if (!workers_running_.load()) break;
                task = std::move(trans_queue_.front());
                trans_queue_.pop();
                // Set with the pop: the ASR worker checks it (under this lock)
                // before starting a partial preview.
                trans_busy_.store(true);
            }
            if (task.hist_gen != current_hist_gen()) {
                trans_busy_.store(false);
                update_status();
                continue;
            }
            update_status();
            int err_code = 0;
            auto t1 = Clock::now();
            std::string issues;
            std::string tr = run_translation(task.text, task.src_lang, task.dst_lang, task.hist_gen, err_code, &issues);
            double tms = std::chrono::duration<double, std::milli>(Clock::now() - t1).count();
            trans_busy_.store(false);
            bool shown = false;
            if (task.hist_gen == current_hist_gen()) {
                notify_trans(task.id, task.text, tr, task.src_lang + "->" + task.dst_lang, tms);
                shown = true;
                // A cut-off translation is not reliable context.
                if (task.ctx_ok && task.dst_lang == "ja" && !tr.empty() && err_code == 0)
                    push_recent_ja_context(tr, kCtxTrans, task.hist_gen);
            }
            update_status();
            if (err_code == 1) notify_status("input_too_long");
            else if (err_code == 2) notify_status("decode_error");
            else if (err_code == 3) notify_status("output_truncated");
            else if (err_code == 4) notify_status("translation_empty");
            // Warnings for the reader; the translation is still shown.
            if (shown && !tr.empty()) {
                if (!magi_text::script_matches(tr, task.dst_lang)) notify_status("check_language");
                else if (!issues.empty()) notify_status("check_meaning:" + issues);
                else if (!magi_text::numbers_consistent(task.text, tr)) notify_status("check_numbers");
            }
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

    static bool starts_with(const std::string& s, const char* pre, size_t n) {
        return s.size() >= n && s.compare(0, n, pre) == 0;
    }

    // No.28: lowercase Vietnamese accented uppercase characters in UTF-8 as well as ASCII.
    static void lowercase_vietnamese_utf8(std::string& s) {
        for (char& c : s) {
            unsigned char uc = static_cast<unsigned char>(c);
            if (uc < 0x80) c = static_cast<char>(std::tolower(uc));
        }
        static const std::pair<const char*, const char*> kViUpperToLower[] = {
            {"À","à"}, {"Á","á"}, {"Â","â"}, {"Ã","ã"},
            {"È","è"}, {"É","é"}, {"Ê","ê"},
            {"Ì","ì"}, {"Í","í"},
            {"Ò","ò"}, {"Ó","ó"}, {"Ô","ô"}, {"Õ","õ"},
            {"Ù","ù"}, {"Ú","ú"}, {"Ý","ý"},
            {"Ă","ă"}, {"Đ","đ"}, {"Ĩ","ĩ"},
            {"Ũ","ũ"}, {"Ơ","ơ"}, {"Ư","ư"},
            {"Ạ","ạ"}, {"Ả","ả"}, {"Ấ","ấ"},
            {"Ầ","ầ"}, {"Ẩ","ẩ"}, {"Ẫ","ẫ"},
            {"Ậ","ậ"}, {"Ắ","ắ"}, {"Ằ","ằ"},
            {"Ẳ","ẳ"}, {"Ẵ","ẵ"}, {"Ặ","ặ"},
            {"Ẹ","ẹ"}, {"Ẻ","ẻ"}, {"Ẽ","ẽ"},
            {"Ế","ế"}, {"Ề","ề"}, {"Ể","ể"},
            {"Ễ","ễ"}, {"Ệ","ệ"}, {"Ỉ","ỉ"},
            {"Ị","ị"}, {"Ọ","ọ"}, {"Ỏ","ỏ"},
            {"Ố","ố"}, {"Ồ","ồ"}, {"Ổ","ổ"},
            {"Ỗ","ỗ"}, {"Ộ","ộ"}, {"Ớ","ớ"},
            {"Ờ","ờ"}, {"Ở","ở"}, {"Ỡ","ỡ"},
            {"Ợ","ợ"}, {"Ụ","ụ"}, {"Ủ","ủ"},
            {"Ứ","ứ"}, {"Ừ","ừ"}, {"Ử","ử"},
            {"Ữ","ữ"}, {"Ự","ự"}, {"Ỳ","ỳ"},
            {"Ỵ","ỵ"}, {"Ỷ","ỷ"}, {"Ỹ","ỹ"}
        };
        for (const auto& kv : kViUpperToLower) replace_all(s, kv.first, kv.second);
    }

    // No.28 & No.29: trim full-width spaces and Japanese commas/punctuation too.
    static std::string normalize_key(std::string s, bool lowercase_vi) {
        for (;;) {
            if (!s.empty() && (s.front() == ' ' || s.front() == '\t' || s.front() == '\n' || s.front() == '\r')) {
                s.erase(0, 1);
            } else if (starts_with(s, "　", 3)) { // full-width space
                s.erase(0, 3);
            } else {
                break;
            }
        }
        for (;;) {
            if (!s.empty() && (s.back() == ' ' || s.back() == ',' || s.back() == '.' || s.back() == '?' || s.back() == '!' || s.back() == '\n' || s.back() == '\r')) {
                s.pop_back();
            } else if (ends_with(s, "　", 3) || // full-width space
                       ends_with(s, "、", 3) || // 、
                       ends_with(s, "。", 3) || // 。
                       ends_with(s, "？", 3) || // ？
                       ends_with(s, "！", 3) || // ！
                       ends_with(s, "।", 3)) { // ।
                s.erase(s.size() - 3);
            } else {
                break;
            }
        }
        if (lowercase_vi) lowercase_vietnamese_utf8(s);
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
        return magi_text::sanitize_care_output(std::move(out), dst);
    }

    static void prune_expired_history(std::vector<HistTurn>& hist, Clock::time_point now) {
        while (!hist.empty() && (now - hist.front().ts) > kHistoryTtl) {
            hist.erase(hist.begin());
        }
    }

    std::string run_translation(const std::string& raw_text, const std::string& src, const std::string& dst, uint64_t task_hist_gen, int& err_code,
                                std::string* issues_out = nullptr) {
        err_code = 0;
        std::string text = sanitize_prompt_input(raw_text);
        std::string pair = src + "->" + dst;
        auto now = Clock::now();

        auto ip = phrasebook_.find(pair);
        if (ip != phrasebook_.end()) {
            std::string nkey = normalize_key(text, src == "vi");
            auto it = ip->second.find(nkey);
            // "ठिक छ?" (is it OK?) must not get the answer "大丈夫です。".
            bool question = magi_text::ends_with_question(text);
            if (it != ip->second.end() && (!question || magi_text::phrase_key_is_question(it->first, src))) {
                std::string res = sanitize_care_output(it->second, dst);
                std::lock_guard<std::mutex> lk(llm_mtx_);
                if (task_hist_gen == current_hist_gen()) {
                    auto& hist = history_by_pair_[pair];
                    prune_expired_history(hist, now);
                    hist.push_back({text, res, now});
                    if (hist.size() > 3) hist.erase(hist.begin());
                }
                return res;
            }
        }

        std::lock_guard<std::mutex> lk(llm_mtx_);
        if (task_hist_gen != current_hist_gen() || !ctx_ || !model_ || !sampler_) return "";
        llama_memory_clear(llama_get_memory(ctx_), true);
        llama_sampler_reset(sampler_);

        auto& hist = history_by_pair_[pair];
        prune_expired_history(hist, now);

        const llama_vocab* vocab = llama_model_get_vocab(model_);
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
        // No.6: history is skipped with a local start index, never erased here.
        const std::string src_code = lang_code(src), dst_code = lang_code(dst);
        // Glossary hints (ported from MagiTranslator): only for ja <-> ne, placed right
        // before the current input as the PLaMo 3 Translate model card describes.
        std::vector<MagiGlossary::Term> terms;
        if (src_code == "ja" && dst_code == "ne") terms = glossary_.terms_ja_ne(text);
        else if (src_code == "ne" && dst_code == "ja") terms = glossary_.terms_ne_ja(text);
        bool use_glossary = !terms.empty();
        auto build_tokens = [&](size_t start_idx) {
            std::vector<llama_token> t;
            tok_err = false;
            auto markup = [&](const std::string& m, bool bos) { append_tokens(t, m, bos, true); };
            auto raw = [&](const std::string& body) { append_tokens(t, body, false, false); };
            const std::string in_tag = "<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>" + src_code + "<|plamo:msg|>";
            const std::string out_tag = "<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>" + dst_code + "<|plamo:msg|>";
            markup("<|plamo:tag|>dataset<|plamo:msg|>translation", true);
            for (size_t i = start_idx; i < hist.size(); ++i) {
                markup(in_tag, false);  raw(hist[i].input);
                markup(out_tag, false); raw(hist[i].output);
            }
            if (use_glossary) {
                markup("<|plamo:tag|>glossary", false);
                for (const auto& g : terms) {
                    markup("<|plamo:index|>", false); raw(g.source);
                    markup("<|plamo:item|>", false);  raw(g.target);
                }
            }
            markup(in_tag, false); raw(text);
            markup(out_tag, false);
            return t;
        };

        // One translation: with or without the conversation history, with or without the glossary.
        struct Cand {
            std::string out;
            bool ended = false;      // EOG or end marker seen (otherwise cut at max_gen)
            bool used_hist = false;  // history turns were in the prompt
            int score = -1;          // validator: 0 = no hard issue, larger = worse, -1 = not checked
            std::string issues;
        };
        auto generate = [&](bool with_hist, bool with_glossary, Cand& c) -> bool {
            use_glossary = with_glossary && !terms.empty();
            llama_memory_clear(llama_get_memory(ctx_), true);
            llama_sampler_reset(sampler_);
            size_t hist_start = with_hist ? 0 : hist.size();
            std::vector<llama_token> tokens = build_tokens(hist_start);
            int nt = static_cast<int>(tokens.size());
            while (nt > 1200 && hist_start < hist.size()) {
                ++hist_start;
                tokens = build_tokens(hist_start);
                nt = static_cast<int>(tokens.size());
            }
            c.used_hist = hist_start < hist.size();
            if (tok_err || nt <= 0 || nt >= 1280) {
                err_code = (!tok_err && nt >= 1280) ? 1 : 2;
                return false;
            }
            if (llama_decode(ctx_, llama_batch_get_one(tokens.data(), static_cast<int32_t>(tokens.size()))) != 0) {
                err_code = 2;
                return false;
            }
            std::string& out = c.out;
            out.clear();
            c.ended = false;
            int max_gen = std::min(384, 1536 - nt);
            for (int i = 0; i < max_gen; ++i) {
                if (!workers_running_.load() || task_hist_gen != current_hist_gen()) return false;
                llama_token tok = llama_sampler_sample(sampler_, ctx_, -1);
                if (llama_vocab_is_eog(vocab, tok)) { c.ended = true; break; }

                char sp_buf[256];
                int sp_n = llama_token_to_piece(vocab, tok, sp_buf, sizeof(sp_buf), 0, true);
                if (sp_n > 0 && std::string_view(sp_buf, sp_n).find("<|plamo:") != std::string_view::npos) { c.ended = true; break; }

                char piece[256];
                int n = llama_token_to_piece(vocab, tok, piece, sizeof(piece), 0, false);
                if (n > 0) {
                    out.append(piece, n);
                } else if (n < 0) {
                    std::string big(static_cast<size_t>(-n), '\0');
                    int n2 = llama_token_to_piece(vocab, tok, &big[0], -n, 0, false);
                    if (n2 > 0) out.append(big.data(), n2);
                }
                if (llama_decode(ctx_, llama_batch_get_one(&tok, 1)) != 0) {
                    // No.7: discard truncated partial translation on decode error.
                    err_code = 2;
                    return false;
                }
            }
            out = magi_text::strip_invalid_utf8(out);
            auto is_ws = [](char ch) { return ch == '\n' || ch == '\r' || ch == ' ' || ch == '\t'; };
            while (!out.empty() && is_ws(out.back())) out.pop_back();
            size_t lead = 0;
            while (lead < out.size() && is_ws(out[lead])) ++lead;
            out.erase(0, lead);
            out = sanitize_care_output(std::move(out), dst);
            return true;
        };
        auto usable = [](const Cand& c) { return c.ended && !c.out.empty(); };
        auto check = [&](Cand& c) {
            c.score = -1;
            c.issues.clear();
            if (!usable(c)) return;
            magi_validate_callback_t cb = on_validate_.load();
            if (!cb) return;
            char buf[256] = {0};
            int32_t sc = cb(text.c_str(), src_code.c_str(), c.out.c_str(), dst_code.c_str(), buf, static_cast<int32_t>(sizeof(buf)), user_data_);
            buf[sizeof(buf) - 1] = '\0';
            c.score = sc < 0 ? -1 : sc;
            c.issues = buf;
        };

        Cand best;
        if (!generate(true, true, best)) return "";
        if (!terms.empty() && !usable(best)) {
            // A glossary hint can start the model on a loop or an empty answer:
            // once more without it (as MagiTranslator does).
            Cand bare;
            if (!generate(true, false, bare)) return "";
            best = std::move(bare);
        }
        check(best);
        if (best.score > 0 && best.used_hist) {
            // Ported from MagiTranslator: a translation with a hard problem (a lost negation,
            // number, question word ...) is made once more without the conversation history,
            // which can pull the model off the current sentence; the better one is kept.
            Cand plain;
            if (!generate(false, true, plain)) {
                if (err_code != 0 && workers_running_.load() && task_hist_gen == current_hist_gen()) err_code = 0;
                else return "";
            } else {
                check(plain);
                if (usable(plain) && plain.score >= 0 && plain.score < best.score) best = std::move(plain);
            }
        }
        if (issues_out && best.score > 0) *issues_out = best.issues;

        std::string out = std::move(best.out);
        if (out.empty()) { err_code = 4; return ""; }
        if (!best.ended) {
            // Cut at the length limit: shown with a warning, kept out of history.
            err_code = 3;
            return out;
        }
        if (task_hist_gen == current_hist_gen()) {
            hist.push_back({text, out, Clock::now()});
            if (hist.size() > 3) hist.erase(hist.begin());
        }
        return out;
    }

    void notify_asr(int64_t id, const std::string& t, const std::string& l, double ms) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_asr_) on_asr_(id, t.c_str(), l.c_str(), ms, user_data_); }
    void notify_refined(int64_t id, const std::string& refined, const std::string& original) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_refined_) on_refined_(id, refined.c_str(), original.c_str(), user_data_); }
    void notify_partial(int64_t id, const std::string& t, const std::string& l, int32_t is_final, double ms) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_partial_) on_partial_(id, t.c_str(), l.c_str(), is_final, ms, user_data_); }
    void notify_trans(int64_t id, const std::string& s, const std::string& tr, const std::string& p, double ms) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_trans_) on_trans_(id, s.c_str(), tr.c_str(), p.c_str(), ms, user_data_); }
    void notify_status(const std::string& st) { std::lock_guard<std::mutex> lk(cb_mtx_); if (on_status_) on_status_(st.c_str(), user_data_); }

    llama_model* model_ = nullptr; llama_context* ctx_ = nullptr; llama_adapter_lora* lora_ = nullptr; llama_sampler* sampler_ = nullptr;
    MagiWasapiCapture capture_; MagiAsrEngine asr_;
    std::mutex init_mtx_, llm_mtx_, state_mtx_, cb_mtx_;
    std::condition_variable asr_cv_, trans_cv_;
    std::queue<AsrTask> asr_queue_;
    std::optional<PartialTask> pending_partial_;
    std::queue<TransTask> trans_queue_;
    std::vector<ContextEntry> ja_context_hist_;
    MagiGlossary glossary_;   // guarded by llm_mtx_
    std::thread asr_worker_, trans_worker_;
    std::atomic<bool> initialized_{false}, workers_running_{false}, is_listening_{false}, asr_busy_{false}, trans_busy_{false}, lora_error_{false}, ja_refine_enabled_{false};
    std::atomic<uint64_t> listen_gen_{0};
    // The utterance the ASR worker is recognising (for cancelling discarded work).
    std::atomic<uint64_t> asr_cur_gen_{0}, asr_cur_hist_{0};
    std::atomic<bool> asr_running_{false};
    int64_t next_utt_id_ = 1;                       // guarded by state_mtx_
    int64_t cleared_max_id_ = 0;                    // guarded by state_mtx_: ids up to this were cleared
    uint64_t history_gen_ = 0;                      // guarded by state_mtx_
    std::mutex active_mtx_;
    std::string active_src_, active_dst_;   // guarded by active_mtx_ (also written by the capture thread)
    std::mutex gen_mtx_;
    uint64_t min_valid_gen_ = 1;                    // guarded by gen_mtx_
    std::unordered_set<uint64_t> discarded_gens_;   // guarded by gen_mtx_
    int max_utt_ms_ = 12000, vad_sil_ms_ = 1000;
    std::unordered_map<std::string, std::vector<HistTurn>> history_by_pair_;
    std::unordered_map<std::string, std::unordered_map<std::string, std::string>> phrasebook_;
    magi_asr_callback_t on_asr_ = nullptr;
    magi_asr_partial_callback_t on_partial_ = nullptr;
    magi_asr_refined_callback_t on_refined_ = nullptr;
    std::string ctx_pair_;                 // guarded by state_mtx_
    std::vector<double> refine_ms_hist_;   // guarded by state_mtx_
    bool refine_auto_off_ = false;         // guarded by state_mtx_
    magi_trans_callback_t on_trans_ = nullptr;
    std::atomic<magi_validate_callback_t> on_validate_{nullptr};
    magi_status_callback_t on_status_ = nullptr;
    void* user_data_ = nullptr;
};
// Created on first use and never destroyed: no static destructor runs at
// process exit, when worker threads may already have been terminated.
MagiRuntime& rt() {
    static MagiRuntime* p = new MagiRuntime();
    return *p;
}

// No C++ exception may cross the C API (std::bad_alloc, std::system_error
// from a thread, ONNX Runtime errors): it would terminate the host process.
template <class F, class R>
R guarded(F&& f, R on_error) {
    try { return f(); } catch (...) { return on_error; }
}
template <class F>
void guarded_void(F&& f) {
    try { f(); } catch (...) {}
}
}

extern "C" {
MAGI_API int32_t MAGI_CALL magi_init(const magi_config_t* config) { return guarded([&] { return config && rt().init(*config) ? 0 : -1; }, -1); }
MAGI_API int32_t MAGI_CALL magi_has_whisper(void) { return guarded([&] { return rt().has_whisper() ? 1 : 0; }, 0); }
MAGI_API int32_t MAGI_CALL magi_has_lora_error(void) { return guarded([&] { return rt().has_lora_error() ? 1 : 0; }, 0); }
MAGI_API int32_t MAGI_CALL magi_has_whisper_unsupported(void) { return guarded([&] { return rt().has_whisper_unsupported() ? 1 : 0; }, 0); }
MAGI_API void MAGI_CALL magi_set_callbacks(magi_asr_callback_t a, magi_trans_callback_t t, magi_status_callback_t s, void* ud) { guarded_void([&] { rt().set_callbacks(a, t, s, ud); }); }
MAGI_API void MAGI_CALL magi_set_partial_callback(magi_asr_partial_callback_t p) { guarded_void([&] { rt().set_partial_callback(p); }); }
MAGI_API void MAGI_CALL magi_set_ja_refine_enabled(int32_t enabled) { guarded_void([&] { rt().set_ja_refine_enabled(enabled != 0); }); }
MAGI_API void MAGI_CALL magi_set_validate_callback(magi_validate_callback_t v) { guarded_void([&] { rt().set_validate_callback(v); }); }
MAGI_API void MAGI_CALL magi_set_refined_callback(magi_asr_refined_callback_t on_refined) { guarded_void([&] { rt().set_refined_callback(on_refined); }); }
MAGI_API void MAGI_CALL magi_add_ja_context(const char* text_utf8, int32_t source) { guarded_void([&] { rt().add_ja_context(text_utf8, source); }); }
MAGI_API int32_t MAGI_CALL magi_load_care_lexicon(const char* path_utf8) { return guarded([&] { return rt().load_care_lexicon(path_utf8); }, -1); }
MAGI_API int32_t MAGI_CALL magi_start_listening(const char* src, const char* dst) { return guarded([&] { return rt().start_listening(src, dst) ? 0 : -1; }, -1); }
MAGI_API void MAGI_CALL magi_stop_listening(void) { guarded_void([&] { rt().stop_listening(); }); }
MAGI_API int64_t MAGI_CALL magi_translate_text(const char* txt, const char* src, const char* dst) { return guarded([&] { return rt().translate_text_async(txt, src, dst); }, static_cast<int64_t>(-1)); }
MAGI_API int32_t MAGI_CALL magi_load_lora(const char* path) { return guarded([&] { return rt().load_lora(path) ? 0 : -1; }, -1); }
MAGI_API int64_t MAGI_CALL magi_clear_history(void) { return guarded([&] { return rt().clear_history(); }, static_cast<int64_t>(0)); }
MAGI_API void MAGI_CALL magi_shutdown(void) { guarded_void([&] { rt().shutdown(); }); }
}
