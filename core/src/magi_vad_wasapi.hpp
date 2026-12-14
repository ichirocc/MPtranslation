#pragma once
#include "miniaudio.h"


#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <deque>
#include <functional>
#include <mutex>
#include <thread>
#include <vector>


class MagiWasapiCapture {
public:
    using ChunkCallback = std::function<void(std::vector<float>&& pcm16k)>;
    using ErrorCallback = std::function<void(const char* status)>;


    bool start(int max_utterance_ms, int vad_silence_ms, ChunkCallback on_chunk, ErrorCallback on_error = nullptr) {
        stop();
        max_utterance_ms_ = std::max(3000, max_utterance_ms > 0 ? max_utterance_ms : 12000);
        vad_silence_ms_ = vad_silence_ms > 0 ? vad_silence_ms : 1000;
        on_chunk_ = std::move(on_chunk);
        on_error_ = std::move(on_error);


        {
            std::lock_guard<std::mutex> lk(buf_mtx_);
            ring_buf_.assign(kMaxRingSamples, 0.0f);
            ring_head_ = 0; ring_tail_ = 0; ring_count_ = 0;
        }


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
    static constexpr size_t kMaxRingSamples = 16000 * 15;


    void cleanup_resources() {
        {
            std::lock_guard<std::mutex> lk(buf_mtx_);
            std::vector<float>().swap(ring_buf_);
            ring_head_ = 0; ring_tail_ = 0; ring_count_ = 0;
        }
        on_chunk_ = nullptr;
        on_error_ = nullptr;
    }


    static void data_callback(ma_device* pDevice, void*, const void* pInput, ma_uint32 frameCount) {
        auto* self = static_cast<MagiWasapiCapture*>(pDevice->pUserData);
        if (!self || !pInput || frameCount == 0) return;
        const float* samples = static_cast<const float*>(pInput);
        std::lock_guard<std::mutex> lk(self->buf_mtx_);
        if (self->ring_buf_.empty()) return;
        for (ma_uint32 i = 0; i < frameCount; ++i) {
            if (self->ring_count_ == kMaxRingSamples) {
                self->ring_head_ = (self->ring_head_ + 1) % kMaxRingSamples;
                --self->ring_count_;
            }
            self->ring_buf_[self->ring_tail_] = samples[i];
            self->ring_tail_ = (self->ring_tail_ + 1) % kMaxRingSamples;
            ++self->ring_count_;
        }
    }


    void drain_ring(std::vector<float>& scratch, std::vector<float>& dst) {
        size_t n = 0;
        {
            std::lock_guard<std::mutex> lk(buf_mtx_);
            if (ring_count_ == 0 || ring_buf_.empty()) return;
            n = ring_count_;
            if (scratch.size() < n) scratch.resize(n);
            size_t first = std::min(n, kMaxRingSamples - ring_head_);
            std::copy_n(ring_buf_.data() + ring_head_, first, scratch.data());
            if (n > first) {
                std::copy_n(ring_buf_.data(), n - first, scratch.data() + first);
            }
            ring_head_ = 0; ring_tail_ = 0; ring_count_ = 0;
        }
        dst.insert(dst.end(), scratch.begin(), scratch.begin() + static_cast<ptrdiff_t>(n));
    }


    void vad_loop() {
        constexpr int kSampleRate = 16000;
        constexpr int kStepSamples = 1600;
        const size_t max_samples = static_cast<size_t>(kSampleRate) * static_cast<size_t>(max_utterance_ms_) / 1000;
        std::vector<float> utterance;
        utterance.reserve(kSampleRate * 13);
        std::deque<std::vector<float>> preroll;
        std::vector<float> pending;
        pending.reserve(kMaxRingSamples);
        std::vector<float> scratch(kMaxRingSamples);


        bool in_speech = false;
        int silence_ms = 0;
        int speech_ms = 0;
        int consecutive_max_cuts = 0;
        int calib_frames = 0;
        float calib_min_rms = 1.0f;
        float bg_rms = 0.003f;


        while (running_.load()) {
            for (int w = 0; w < 5 && running_.load(); ++w)
                std::this_thread::sleep_for(std::chrono::milliseconds(20));


            if (running_.load() && !ma_device_is_started(&device_)) {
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


                if (calib_frames < 3 && !in_speech) {
                    if (rms > 0.030f) {
                        calib_frames = 3;
                    } else {
                        calib_min_rms = std::min(calib_min_rms, rms);
                        ++calib_frames;
                        if (calib_frames == 3) {
                            bg_rms = std::clamp(calib_min_rms * 0.9f, 0.003f, 0.020f);
                        }
                        preroll.emplace_back(pending.begin() + off, pending.begin() + off + kStepSamples);
                        if (preroll.size() > 2) preroll.pop_front();
                        continue;
                    }
                }


                float gate = std::max(0.006f, bg_rms * 2.2f);
                if (rms > gate) {
                    if (!in_speech) {
                        in_speech = true; silence_ms = 0; speech_ms = 0;
                        for (const auto& pr : preroll) {
                            utterance.insert(utterance.end(), pr.begin(), pr.end());
                            speech_ms += 100;
                        }
                        preroll.clear();
                    }
                    utterance.insert(utterance.end(), pending.begin() + off, pending.begin() + off + kStepSamples);
                    speech_ms += 100;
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
                            emit(utterance, 6400);
                            in_speech = false; speech_ms = 0; silence_ms = 0;
                        }
                    } else {
                        preroll.emplace_back(pending.begin() + off, pending.begin() + off + kStepSamples);
                        if (preroll.size() > 2) preroll.pop_front();
                    }
                }
                if (in_speech && speech_ms >= max_utterance_ms_) {
                    ++consecutive_max_cuts;
                    if (consecutive_max_cuts >= 2) {
                        bg_rms = std::min(0.03f, std::max(bg_rms, rms * 0.8f));
                    }
                    preroll.clear();
                    emit(utterance, 6400);
                    in_speech = false; speech_ms = 0; silence_ms = 0;
                }
            }
            if (off > 0) pending.erase(pending.begin(), pending.begin() + off);
        }


        drain_ring(scratch, pending);
        if (in_speech) {
            if (!pending.empty() && utterance.size() < max_samples) {
                size_t room = max_samples - utterance.size();
                size_t take = std::min(room, pending.size());
                utterance.insert(utterance.end(), pending.begin(), pending.begin() + take);
            }
            emit(utterance, 3200);
        }
    }


    void emit(std::vector<float>& utt, size_t min_samples) {
        if (utt.size() >= min_samples && on_chunk_) {
            std::vector<float> moved;
            moved.swap(utt);
            on_chunk_(std::move(moved));
        } else {
            utt.clear();
        }
    }


    ma_device device_{};
    std::atomic<bool> running_{false}, started_{false}, device_inited_{false};
    std::thread vad_thread_;
    std::mutex buf_mtx_;
    std::vector<float> ring_buf_;
    size_t ring_head_ = 0, ring_tail_ = 0, ring_count_ = 0;
    int max_utterance_ms_ = 12000;
    int vad_silence_ms_ = 1000;
    ChunkCallback on_chunk_;
    ErrorCallback on_error_;
};