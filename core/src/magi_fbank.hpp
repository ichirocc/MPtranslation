#pragma once
#include <algorithm>
#include <cmath>
#include <complex>
#include <memory>
#include <mutex>
#include <vector>


// Log-mel front ends for the two ASR models.
//
// Parakeet (NeMo AudioToMelSpectrogramPreprocessor):
//   preemphasis 0.97 on the whole signal, center=True with zero padding of
//   n_fft/2, n_fft=512, symmetric Hann window of 400 samples centred in the
//   FFT frame, power spectrum, librosa slaney mel scale + slaney norm,
//   log(x + 2^-24), per-feature normalisation with unbiased std + 1e-5.
//
// Whisper (whisper.audio.log_mel_spectrogram):
//   center=True with reflect padding of n_fft/2, n_fft=400, periodic Hann
//   window of 400 samples, power spectrum, the last STFT frame dropped,
//   librosa slaney mel scale + slaney norm, log10 clamped at 1e-10, floor at
//   max-8, then (x+4)/4.
namespace magi_audio {


constexpr double kPi = 3.14159265358979323846;
constexpr int kSampleRate = 16000;
constexpr int kWinLen = 400;
constexpr int kHopLen = 160;


// Radix-2 FFT for n = 512 (Parakeet).
constexpr size_t kFft512 = 512;


inline void fft_radix2_512(std::vector<std::complex<double>>& a) {
    constexpr size_t n = kFft512;
    static const std::vector<std::complex<double>> tw = [] {
        std::vector<std::complex<double>> w(kFft512 / 2);
        for (size_t k = 0; k < kFft512 / 2; ++k) {
            double ang = -2.0 * kPi * static_cast<double>(k) / static_cast<double>(kFft512);
            w[k] = std::complex<double>(std::cos(ang), std::sin(ang));
        }
        return w;
    }();
    for (size_t i = 1, j = 0; i < n; ++i) {
        size_t bit = n >> 1;
        for (; j & bit; bit >>= 1) j ^= bit;
        j ^= bit;
        if (i < j) std::swap(a[i], a[j]);
    }
    for (size_t len = 2; len <= n; len <<= 1) {
        size_t step = n / len;
        for (size_t i = 0; i < n; i += len) {
            for (size_t j = 0; j < len / 2; ++j) {
                auto u = a[i + j];
                auto v = a[i + j + len / 2] * tw[j * step];
                a[i + j] = u + v;
                a[i + j + len / 2] = u - v;
            }
        }
    }
}


inline double hz_to_mel_slaney(double hz) {
    constexpr double f_sp = 200.0 / 3.0, min_log_hz = 1000.0;
    if (hz < min_log_hz) return hz / f_sp;
    const double logstep = std::log(6.4) / 27.0;
    return min_log_hz / f_sp + std::log(hz / min_log_hz) / logstep;
}


inline double mel_to_hz_slaney(double mel) {
    constexpr double f_sp = 200.0 / 3.0, min_log_hz = 1000.0;
    constexpr double min_log_mel = min_log_hz / f_sp;
    if (mel < min_log_mel) return f_sp * mel;
    const double logstep = std::log(6.4) / 27.0;
    return min_log_hz * std::exp(logstep * (mel - min_log_mel));
}


struct MelTables {
    int n_mels, n_fft, n_bins;
    bool whisper;
    std::vector<double> window;            // kWinLen samples
    std::vector<std::vector<double>> fb;   // n_mels x n_bins
    std::vector<double> dft_cos, dft_sin;  // n_bins x n_fft, only when n_fft != 512


    MelTables(int mels, bool is_whisper)
        : n_mels(mels), n_fft(is_whisper ? 400 : 512), n_bins(n_fft / 2 + 1), whisper(is_whisper),
          window(kWinLen), fb(static_cast<size_t>(mels), std::vector<double>(static_cast<size_t>(n_bins), 0.0)) {
        // Whisper: torch.hann_window(400) (periodic). NeMo: periodic=False (symmetric).
        const double denom = is_whisper ? kWinLen : (kWinLen - 1);
        for (int i = 0; i < kWinLen; ++i)
            window[i] = 0.5 * (1.0 - std::cos(2.0 * kPi * i / denom));


        // librosa.filters.mel(sr, n_fft, n_mels) defaults: slaney scale, slaney norm, fmin 0, fmax sr/2.
        const double mel_min = hz_to_mel_slaney(0.0), mel_max = hz_to_mel_slaney(kSampleRate / 2.0);
        std::vector<double> freqs(static_cast<size_t>(n_mels) + 2);
        for (int i = 0; i < n_mels + 2; ++i)
            freqs[i] = mel_to_hz_slaney(mel_min + (mel_max - mel_min) * i / (n_mels + 1));
        for (int m = 0; m < n_mels; ++m) {
            const double f_l = freqs[m], f_c = freqs[m + 1], f_r = freqs[m + 2];
            const double enorm = 2.0 / (f_r - f_l);
            for (int k = 0; k < n_bins; ++k) {
                const double f_k = static_cast<double>(k) * kSampleRate / n_fft;
                const double lower = (f_k - f_l) / (f_c - f_l);
                const double upper = (f_r - f_k) / (f_r - f_c);
                fb[m][k] = enorm * std::max(0.0, std::min(lower, upper));
            }
        }


        if (n_fft != 512) {
            dft_cos.resize(static_cast<size_t>(n_bins) * n_fft);
            dft_sin.resize(static_cast<size_t>(n_bins) * n_fft);
            for (int k = 0; k < n_bins; ++k)
                for (int i = 0; i < n_fft; ++i) {
                    const double ang = 2.0 * kPi * static_cast<double>((static_cast<long long>(k) * i) % n_fft) / n_fft;
                    dft_cos[static_cast<size_t>(k) * n_fft + i] = std::cos(ang);
                    dft_sin[static_cast<size_t>(k) * n_fft + i] = std::sin(ang);
                }
        }
    }


    // Power spectrum of one windowed frame of n_fft samples.
    void power_spectrum(const std::vector<double>& frame, std::vector<double>& power,
                        std::vector<std::complex<double>>& buf) const {
        if (n_fft == 512) {
            for (int i = 0; i < 512; ++i) buf[i] = std::complex<double>(frame[i], 0.0);
            fft_radix2_512(buf);
            for (int k = 0; k < n_bins; ++k) power[k] = std::norm(buf[k]);
        } else {
            for (int k = 0; k < n_bins; ++k) {
                const double* c = &dft_cos[static_cast<size_t>(k) * n_fft];
                const double* s = &dft_sin[static_cast<size_t>(k) * n_fft];
                double re = 0.0, im = 0.0;
                for (int i = 0; i < n_fft; ++i) { re += frame[i] * c[i]; im -= frame[i] * s[i]; }
                power[k] = re * re + im * im;
            }
        }
    }
};


inline const MelTables& get_mel_tables(int n_mels, bool whisper) {
    static std::mutex mtx;
    static std::vector<std::unique_ptr<MelTables>> cache;
    std::lock_guard<std::mutex> lk(mtx);
    for (const auto& t : cache)
        if (t->n_mels == n_mels && t->whisper == whisper) return *t;
    cache.push_back(std::make_unique<MelTables>(n_mels, whisper));
    return *cache.back();
}


inline bool is_silent_pcm(const std::vector<float>& pcm) {
    if (pcm.empty()) return true;
    float peak = 0.0f;
    for (float s : pcm) peak = std::max(peak, std::fabs(s));
    return peak < 1e-4f;
}


// Returns frames x n_mels, row-major by frame. out_frames receives the frame
// count; with fixed_target_frames > 0 the output is padded or truncated to
// that many frames (Whisper's 30 s window).
inline std::vector<float> compute_log_mel(
    const std::vector<float>& pcm,
    int& out_frames,
    int n_mels = 80,
    bool apply_cmvn = true,
    int fixed_target_frames = 0,
    bool whisper_norm = false)
{
    out_frames = 0;
    if (pcm.size() < 2 || n_mels <= 0) return {};
    const auto& tbl = get_mel_tables(n_mels, whisper_norm);
    const int n_fft = tbl.n_fft;
    const int pad = n_fft / 2;
    const int n = static_cast<int>(pcm.size());


    // Centre padding: reflect for Whisper, zeros (after preemphasis) for NeMo.
    // With a fixed 30 s window Whisper first appends zeros to the audio, so
    // only the left edge is reflected and frames may run past the audio.
    const bool zero_tail = whisper_norm && fixed_target_frames > 0;
    std::vector<double> src(static_cast<size_t>(n) + 2 * static_cast<size_t>(pad) + (zero_tail ? kWinLen : 0), 0.0);
    if (whisper_norm) {
        for (int i = 0; i < n; ++i) src[pad + i] = pcm[i];
        for (int i = 0; i < pad; ++i) {
            // torch reflect padding mirrors around the edge sample without repeating it
            src[pad - 1 - i] = pcm[std::min(i + 1, n - 1)];
            if (!zero_tail) src[pad + n + i] = pcm[std::max(n - 2 - i, 0)];
        }
    } else {
        src[pad] = pcm[0];
        for (int i = 1; i < n; ++i) src[pad + i] = static_cast<double>(pcm[i]) - 0.97 * static_cast<double>(pcm[i - 1]);
    }


    int raw_frames = 1 + n / kHopLen;
    if (zero_tail) raw_frames = (n + pad + kHopLen - 1) / kHopLen;   // last frame that still overlaps audio
    else if (whisper_norm) raw_frames -= 1;   // whisper drops the last STFT frame
    if (raw_frames <= 0) return {};
    out_frames = (fixed_target_frames > 0) ? fixed_target_frames : raw_frames;
    const int proc_frames = std::min(raw_frames, out_frames);


    std::vector<float> mel(static_cast<size_t>(out_frames) * n_mels, 0.0f);
    std::vector<double> frame(n_fft), power(tbl.n_bins);
    std::vector<std::complex<double>> buf(n_fft);
    const int win_off = (n_fft - kWinLen) / 2;   // torch.stft centres a shorter window in the frame
    double max_log10 = -1e30;


    for (int t = 0; t < proc_frames; ++t) {
        const size_t base = static_cast<size_t>(t) * kHopLen;
        std::fill(frame.begin(), frame.end(), 0.0);
        for (int i = 0; i < kWinLen; ++i) frame[win_off + i] = src[base + win_off + i] * tbl.window[i];
        tbl.power_spectrum(frame, power, buf);
        for (int m = 0; m < n_mels; ++m) {
            double e = 0.0;
            for (int k = 0; k < tbl.n_bins; ++k) e += tbl.fb[m][k] * power[k];
            double val;
            if (whisper_norm) {
                val = std::log10(std::max(1e-10, e));
                max_log10 = std::max(max_log10, val);
            } else {
                val = std::log(e + 5.960464477539063e-08);   // 2^-24, NeMo log_zero_guard_value
            }
            mel[static_cast<size_t>(t) * n_mels + m] = static_cast<float>(val);
        }
    }


    if (whisper_norm) {
        // Frames past the audio are log10(1e-10) in Whisper's 30 s padding, i.e. clamped to max-8.
        const double floor_val = max_log10 - 8.0;
        for (int t = 0; t < out_frames; ++t)
            for (int m = 0; m < n_mels; ++m) {
                const size_t idx = static_cast<size_t>(t) * n_mels + m;
                const double v = (t < proc_frames) ? std::max(static_cast<double>(mel[idx]), floor_val) : floor_val;
                mel[idx] = static_cast<float>((v + 4.0) / 4.0);
            }
    } else if (apply_cmvn && proc_frames > 1) {
        for (int m = 0; m < n_mels; ++m) {
            double sum = 0.0;
            for (int t = 0; t < proc_frames; ++t) sum += mel[static_cast<size_t>(t) * n_mels + m];
            const double mean = sum / proc_frames;
            double sq = 0.0;
            for (int t = 0; t < proc_frames; ++t) {
                const double d = mel[static_cast<size_t>(t) * n_mels + m] - mean;
                sq += d * d;
            }
            const double inv_std = 1.0 / (std::sqrt(sq / (proc_frames - 1)) + 1e-5);
            for (int t = 0; t < proc_frames; ++t) {
                const size_t idx = static_cast<size_t>(t) * n_mels + m;
                mel[idx] = static_cast<float>((mel[idx] - mean) * inv_std);
            }
        }
    }
    return mel;
}


} // namespace magi_audio
