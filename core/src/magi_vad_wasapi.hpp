#pragma once
#include "miniaudio.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <deque>
#include <functional>
#include <thread>
#include <vector>

class MagiWasapiCapture {
public:
    using AllocIdCallback = std::function<int64_t()>;
    using ChunkCallback   = std::function<void(int64_t utt_id, std::vector<float>&& pcm16k)>;
    using PartialCallback = std::function<void(int64_t utt_id, std::vector<float>&& pcm16k)>;
    using ErrorCallback   = std::function<void(const char* status)>;

    bool start(int max_utterance_ms, int vad_silence_ms,
               AllocIdCallback alloc_id,
               ChunkCallback on_chunk,
               PartialCallback on_partial = nullptr,
               ErrorCallback on_error = nullptr) {
        stop();
        // Clamp to 28s so chunks always fit inside Whisper's 30s window (No.27).
        max_utterance_ms_ = std::clamp(max_utterance_ms > 0 ? max_utterance_ms : 12000, 3000, 28000);
        vad_silence_ms_ = vad_silence_ms > 0 ? vad_silence_ms : 1000;
        alloc_id_   = std::move(alloc_id);
        on_chunk_   = std::move(on_chunk);
        on_partial_ = std::move(on_partial);
        on_error_   = std::move(on_error);

        ring_buf_.assign(kRingCapacity, 0.0f);
        ring_write_.store(0, std::memory_order_relaxed);
        ring_read_.store(0, std::memory_order_relaxed);

        device_ = ma_device{};
        ma_device_config cfg = ma_device_config_init(ma_device_type_capture);
        cfg.capture.format   = ma_format_f32;
        cfg.capture.channels = 1;
        cfg.sampleRate       = 16000;
        cfg.dataCallback     = &MagiWasapiCapture::data_callback;
        cfg.pUserData        = this;

        if (ma_device_init(nullptr, &cfg, &device_) != MA_SUCCESS) {
            cleanup_resources();
            return false;
        }
        device_inited_.store(true);
        if (ma_device_start(&device_) != MA_SUCCESS) {
            ma_device_uninit(&device_);
            device_inited_.store(false);
            cleanup_resources();
            return false;
        }

        running_.store(true);
        started_.store(true);
        vad_thread_ = std::thread(&MagiWasapiCapture::vad_loop, this);
        return true;
    }

    void stop() {
        started_.store(false);
        running_.store(false);
        if (vad_thread_.joinable()) vad_thread_.join();
        if (device_inited_.exchange(false)) {
            ma_device_uninit(&device_);
        }
        cleanup_resources();
    }

    ~MagiWasapiCapture() { stop(); }

private:
    // Power-of-two capacity (~16.38s at 16 kHz) for lock-free SPSC ring buffer (No.23).
    static constexpr size_t kRingCapacity = 262144;
    static constexpr size_t kRingMask     = kRingCapacity - 1;
    // Unified minimum utterance length for normal and stop/disconnect cuts (No.26).
    static constexpr size_t kMinUtteranceSamples = 4800;
    // Voiced time (frames above the gate) an utterance needs; a click or a
    // cough of one 100 ms frame is not sent to recognition.
    static constexpr int kMinVoicedMs = 200;
    // Trailing silence kept at the end of an utterance; the rest of the
    // end-of-speech wait (vad_silence_ms) is cut before recognition.
    static constexpr int kKeepTailSilenceMs = 300;

    void cleanup_resources() {
        std::vector<float>().swap(ring_buf_);
        ring_write_.store(0, std::memory_order_relaxed);
        ring_read_.store(0, std::memory_order_relaxed);
        alloc_id_   = nullptr;
        on_chunk_   = nullptr;
        on_partial_ = nullptr;
        on_error_   = nullptr;
    }

    // Lock-free SPSC producer called from WASAPI real-time audio thread (No.23).
    static void data_callback(ma_device* pDevice, void*, const void* pInput, ma_uint32 frameCount) {
        auto* self = static_cast<MagiWasapiCapture*>(pDevice->pUserData);
        if (!self || !pInput || frameCount == 0 || self->ring_buf_.empty()) return;
        const float* samples = static_cast<const float*>(pInput);

        size_t w = self->ring_write_.load(std::memory_order_relaxed);
        size_t r = self->ring_read_.load(std::memory_order_acquire);
        size_t used = w - r;
        size_t avail = (used < kRingCapacity) ? (kRingCapacity - used) : 0;
        size_t to_write = std::min(static_cast<size_t>(frameCount), avail);
        for (size_t i = 0; i < to_write; ++i) {
            self->ring_buf_[(w + i) & kRingMask] = samples[i];
        }
        self->ring_write_.store(w + to_write, std::memory_order_release);
    }

    // Lock-free SPSC consumer called from vad_thread_.
    void drain_ring(std::vector<float>& scratch, std::vector<float>& dst) {
        if (ring_buf_.empty()) return;
        size_t r = ring_read_.load(std::memory_order_relaxed);
        size_t w = ring_write_.load(std::memory_order_acquire);
        size_t n = w - r;
        if (n == 0) return;
        if (n > kRingCapacity) n = kRingCapacity;
        if (scratch.size() < n) scratch.resize(n);
        size_t start_idx = r & kRingMask;
        size_t first = std::min(n, kRingCapacity - start_idx);
        std::copy_n(ring_buf_.data() + start_idx, first, scratch.data());
        if (n > first) {
            std::copy_n(ring_buf_.data(), n - first, scratch.data() + first);
        }
        ring_read_.store(r + n, std::memory_order_release);
        dst.insert(dst.end(), scratch.begin(), scratch.begin() + static_cast<ptrdiff_t>(n));
    }

    void vad_loop() {
        constexpr int kSampleRate = 16000;
        constexpr int kStepSamples = 1600; // 100 ms
        const size_t max_samples = static_cast<size_t>(kSampleRate) * static_cast<size_t>(max_utterance_ms_) / 1000;
        std::vector<float> utterance;
        utterance.reserve(max_samples + kSampleRate);
        std::deque<std::vector<float>> preroll;
        std::vector<float> pending;
        pending.reserve(kRingCapacity);
        std::vector<float> scratch(kRingCapacity);

        bool in_speech = false;
        int64_t cur_utt_id = 0;
        int silence_ms = 0;
        int speech_ms = 0;
        int voiced_ms = 0;
        int last_partial_ms = 0;
        int consecutive_max_cuts = 0;
        int calib_frames = 0;
        float calib_min_rms = 1.0f;
        float bg_rms = 0.003f;

        // Ends the current utterance: trims the end-of-speech silence and drops
        // it when it holds too little voice.
        auto finish = [&](int trailing_silence_ms) {
            if (trailing_silence_ms > kKeepTailSilenceMs) {
                size_t cut = static_cast<size_t>(trailing_silence_ms - kKeepTailSilenceMs) * kSampleRate / 1000;
                utterance.resize(utterance.size() > cut ? utterance.size() - cut : 0);
            }
            if (voiced_ms < kMinVoicedMs) utterance.clear();
            emit(cur_utt_id, utterance);
            in_speech = false; cur_utt_id = 0; speech_ms = 0; silence_ms = 0; voiced_ms = 0; last_partial_ms = 0;
        };

        while (running_.load()) {
            for (int w = 0; w < 5 && running_.load(); ++w)
                std::this_thread::sleep_for(std::chrono::milliseconds(20));

            if (running_.load() && !ma_device_is_started(&device_)) {
                // Flush in-progress utterance on mic disconnect instead of dropping it (No.21).
                drain_ring(scratch, pending);
                if (in_speech) {
                    if (!pending.empty() && utterance.size() < max_samples) {
                        size_t take = std::min(max_samples - utterance.size(), pending.size());
                        utterance.insert(utterance.end(), pending.begin(), pending.begin() + static_cast<ptrdiff_t>(take));
                    }
                    finish(silence_ms);
                }
                started_.store(false);
                running_.store(false);
                if (on_error_) on_error_("mic_disconnected");
                return;
            }

            drain_ring(scratch, pending);
            if (pending.size() < kStepSamples) continue;

            size_t off = 0;
            for (; off + kStepSamples <= pending.size(); off += kStepSamples) {
                double sum = 0.0;
                for (int i = 0; i < kStepSamples; ++i) sum += pending[off + i];
                double mean = sum / kStepSamples;

                double sum_sq = 0.0;
                for (int i = 0; i < kStepSamples; ++i) {
                    double d = pending[off + i] - mean;
                    sum_sq += d * d;
                }
                float rms = static_cast<float>(std::sqrt(sum_sq / kStepSamples));

                // Allow immediate speech onset even for soft voices during calibration (No.22),
                // and keep 300 ms of preroll so the start of speech is not clipped.
                if (calib_frames < 3 && !in_speech) {
                    if (rms > 0.015f) {
                        calib_frames = 3;
                    } else {
                        calib_min_rms = std::min(calib_min_rms, rms);
                        ++calib_frames;
                        if (calib_frames == 3) {
                            bg_rms = std::clamp(calib_min_rms * 0.9f, 0.003f, 0.020f);
                        }
                        preroll.emplace_back(pending.begin() + off, pending.begin() + off + kStepSamples);
                        if (preroll.size() > 3) preroll.pop_front();
                        continue;
                    }
                }

                float gate = std::max(0.006f, bg_rms * 2.2f);
                if (rms > gate) {
                    if (!in_speech) {
                        in_speech = true;
                        silence_ms = 0;
                        speech_ms = 0;
                        voiced_ms = 0;
                        last_partial_ms = 0;
                        cur_utt_id = alloc_id_ ? alloc_id_() : 0;
                        for (const auto& pr : preroll) {
                            utterance.insert(utterance.end(), pr.begin(), pr.end());
                            speech_ms += 100;
                        }
                        preroll.clear();
                    }
                    utterance.insert(utterance.end(), pending.begin() + off, pending.begin() + off + kStepSamples);
                    speech_ms += 100;
                    voiced_ms += 100;
                    silence_ms = 0;
                } else {
                    if (!in_speech) {
                        float alpha = (rms < bg_rms) ? 0.15f : 0.05f;
                        bg_rms = bg_rms * (1.0f - alpha) + rms * alpha;
                    }
                    if (in_speech) {
                        utterance.insert(utterance.end(), pending.begin() + off, pending.begin() + off + kStepSamples);
                        speech_ms += 100;
                        silence_ms += 100;
                        bool soft_cut = (speech_ms >= max_utterance_ms_ - 2000 && silence_ms >= 300);
                        if (silence_ms >= vad_silence_ms_ || soft_cut) {
                            consecutive_max_cuts = 0;
                            finish(silence_ms);
                        }
                    } else {
                        preroll.emplace_back(pending.begin() + off, pending.begin() + off + kStepSamples);
                        if (preroll.size() > 3) preroll.pop_front();
                    }
                }

                // Low-overhead partial snapshot during long speech (>=1.5s, every ~2.0s).
                if (in_speech && on_partial_ && cur_utt_id > 0 && speech_ms >= 1500 &&
                    (last_partial_ms == 0 || speech_ms - last_partial_ms >= 2000) &&
                    speech_ms < max_utterance_ms_ - 500) {
                    last_partial_ms = speech_ms;
                    std::vector<float> snap = utterance;
                    on_partial_(cur_utt_id, std::move(snap));
                }

                if (in_speech && speech_ms >= max_utterance_ms_) {
                    ++consecutive_max_cuts;
                    if (consecutive_max_cuts >= 2) {
                        bg_rms = std::min(0.03f, std::max(bg_rms, rms * 0.8f));
                    }
                    preroll.clear();
                    finish(silence_ms);
                }
            }
            if (off > 0) pending.erase(pending.begin(), pending.begin() + static_cast<ptrdiff_t>(off));
        }

        drain_ring(scratch, pending);
        if (in_speech) {
            if (!pending.empty() && utterance.size() < max_samples) {
                size_t room = max_samples - utterance.size();
                size_t take = std::min(room, pending.size());
                utterance.insert(utterance.end(), pending.begin(), pending.begin() + static_cast<ptrdiff_t>(take));
            }
            finish(silence_ms);
        }
    }

    void emit(int64_t utt_id, std::vector<float>& utt) {
        if (utt.size() >= kMinUtteranceSamples && on_chunk_) {
            std::vector<float> moved;
            moved.swap(utt);
            on_chunk_(utt_id, std::move(moved));
        } else {
            utt.clear();
            // Notify empty chunk so any temporary partial bubble for utt_id can be dismissed.
            if (utt_id > 0 && on_chunk_) {
                on_chunk_(utt_id, {});
            }
        }
    }

    ma_device device_{};
    std::atomic<bool> running_{false}, started_{false}, device_inited_{false};
    std::thread vad_thread_;
    std::vector<float> ring_buf_;
    std::atomic<size_t> ring_write_{0}, ring_read_{0};
    int max_utterance_ms_ = 12000;
    int vad_silence_ms_ = 1000;
    AllocIdCallback alloc_id_;
    ChunkCallback on_chunk_;
    PartialCallback on_partial_;
    ErrorCallback on_error_;
};