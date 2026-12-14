#pragma once
#include <algorithm>
#include <cmath>
#include <complex>
#include <vector>


namespace magi_audio {


constexpr double kPi = 3.14159265358979323846;


struct FftTwiddles {
    static constexpr size_t N = 512;
    std::vector<std::complex<double>> w;
    FftTwiddles() : w(N / 2) {
        for (size_t k = 0; k < N / 2; ++k) {
            double ang = -2.0 * kPi * static_cast<double>(k) / static_cast<double>(N);
            w[k] = std::complex<double>(std::cos(ang), std::sin(ang));
        }
    }
};


inline const FftTwiddles& get_fft_twiddles() {
    static const FftTwiddles tw;
    return tw;
}


inline void fft_radix2_512(std::vector<std::complex<double>>& a) {
    constexpr size_t n = 512;
    const auto& tw = get_fft_twiddles();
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
                auto v = a[i + j + len / 2] * tw.w[j * step];
                a[i + j] = u + v;
                a[i + j + len / 2] = u - v;
            }
        }
    }
}


inline double hz_to_mel_htk(double hz) { return 2595.0 * std::log10(1.0 + hz / 700.0); }
inline double mel_to_hz_htk(double mel) { return 700.0 * (std::pow(10.0, mel / 2595.0) - 1.0); }


inline double hz_to_mel_slaney(double hz) {
    constexpr double f_min = 0.0, f_sp = 200.0 / 3.0, min_log_hz = 1000.0;
    double mel = (hz - f_min) / f_sp;
    if (hz >= min_log_hz) {
        constexpr double min_log_mel = (min_log_hz - f_min) / f_sp;
        const double logstep = std::log(6.4) / 27.0;
        mel = min_log_mel + std::log(hz / min_log_hz) / logstep;
    }
    return mel;
}


inline double mel_to_hz_slaney(double mel) {
    constexpr double f_min = 0.0, f_sp = 200.0 / 3.0, min_log_hz = 1000.0;
    constexpr double min_log_mel = (min_log_hz - f_min) / f_sp;
    if (mel >= min_log_mel) {
        const double logstep = std::log(6.4) / 27.0;
        return min_log_hz * std::exp(logstep * (mel - min_log_mel));
    }
    return f_min + f_sp * mel;
}


struct MelTables {
    static constexpr int sr = 16000, win_len = 400, hop_len = 160, n_fft = 512, n_bins = 257;
    int n_mels;
    std::vector<double> window;
    std::vector<std::vector<double>> fb;


    MelTables(int mels, bool slaney)
        : n_mels(mels), window(win_len), fb(mels, std::vector<double>(n_bins, 0.0)) {
        for (int i = 0; i < win_len; ++i)
            window[i] = 0.5 * (1.0 - std::cos(2.0 * kPi * i / win_len));


        double mel_min = slaney ? hz_to_mel_slaney(0.0) : hz_to_mel_htk(0.0);
        double mel_max = slaney ? hz_to_mel_slaney(sr / 2.0) : hz_to_mel_htk(sr / 2.0);
        std::vector<double> freqs(n_mels + 2);
        for (int i = 0; i < n_mels + 2; ++i) {
            double m = mel_min + (mel_max - mel_min) * i / (n_mels + 1);
            freqs[i] = slaney ? mel_to_hz_slaney(m) : mel_to_hz_htk(m);
        }


        if (slaney) {
            for (int m = 0; m < n_mels; ++m) {
                double f_l = freqs[m], f_c = freqs[m + 1], f_r = freqs[m + 2];
                double enorm = (f_r > f_l) ? (2.0 / (f_r - f_l)) : 1.0;
                for (int k = 0; k < n_bins; ++k) {
                    double f_k = static_cast<double>(k) * sr / n_fft;
                    if (f_k >= f_l && f_k <= f_c && f_c > f_l)
                        fb[m][k] = enorm * (f_k - f_l) / (f_c - f_l);
                    else if (f_k > f_c && f_k <= f_r && f_r > f_c)
                        fb[m][k] = enorm * (f_r - f_k) / (f_r - f_c);
                }
            }
        } else {
            std::vector<int> bin_pts(n_mels + 2);
            for (int i = 0; i < n_mels + 2; ++i)
                bin_pts[i] = static_cast<int>(std::floor((n_fft + 1) * freqs[i] / sr));
            for (int m = 1; m <= n_mels; ++m) {
                int left = bin_pts[m - 1], center = bin_pts[m], right = bin_pts[m + 1];
                for (int k = left; k < center; ++k)
                    if (k >= 0 && k < n_bins && center > left) fb[m - 1][k] = static_cast<double>(k - left) / (center - left);
                for (int k = center; k <= right; ++k)
                    if (k >= 0 && k < n_bins && right > center) fb[m - 1][k] = static_cast<double>(right - k) / (right - center);
            }
        }
    }
};


inline const MelTables& get_mel_tables(int n_mels, bool slaney) {
    static const MelTables pk80(80, false);
    static const MelTables wh80(80, true);
    static const MelTables wh128(128, true);
    if (!slaney) return pk80;
    return (n_mels == 128) ? wh128 : wh80;
}


inline bool is_silent_pcm(const std::vector<float>& pcm) {
    if (pcm.empty()) return true;
    float peak = 0.0f;
    for (float s : pcm) {
        float a = std::fabs(s);
        if (a > peak) peak = a;
    }
    return peak < 1e-4f;
}


inline std::vector<float> compute_log_mel(
    const std::vector<float>& pcm,
    int& out_frames,
    int n_mels = 80,
    bool apply_cmvn = true,
    int fixed_target_frames = 0,
    bool whisper_norm = false)
{
    const auto& tbl = get_mel_tables(n_mels, whisper_norm);
    if (pcm.empty()) { out_frames = 0; return {}; }


    std::vector<float> src;
    if (whisper_norm) {
        constexpr int pad = MelTables::win_len / 2;
        int n = static_cast<int>(pcm.size());
        src.resize(pcm.size() + pad * 2, 0.0f);
        std::copy(pcm.begin(), pcm.end(), src.begin() + pad);
        for (int i = 0; i < pad; ++i) {
            int idx = std::min(i, n - 1);
            src[pad - 1 - i] = pcm[idx];
            src[pad + n + i] = pcm[n - 1 - idx];
        }
    } else {
        if (pcm.size() < static_cast<size_t>(MelTables::win_len)) { out_frames = 0; return {}; }
        src = pcm;
    }


    int raw_frames = static_cast<int>((src.size() - MelTables::win_len) / MelTables::hop_len + 1);
    out_frames = (fixed_target_frames > 0) ? fixed_target_frames : raw_frames;


    std::vector<float> mel(static_cast<size_t>(out_frames) * tbl.n_mels, 0.0f);
    std::vector<std::complex<double>> fft_buf(MelTables::n_fft);
    std::vector<double> power(MelTables::n_bins);


    int proc_frames = std::min(raw_frames, out_frames);
    double max_log10 = -1e30;


    for (int t = 0; t < proc_frames; ++t) {
        size_t base = static_cast<size_t>(t) * MelTables::hop_len;
        std::fill(fft_buf.begin(), fft_buf.end(), std::complex<double>(0.0, 0.0));
        for (int i = 0; i < MelTables::win_len; ++i) {
            double s = src[base + i];
            if (!whisper_norm) {
                double prev = (base + i > 0) ? src[base + i - 1] : 0.0;
                s = s - 0.97 * prev;
            }
            fft_buf[i] = std::complex<double>(s * tbl.window[i], 0.0);
        }
        fft_radix2_512(fft_buf);
        for (int k = 0; k < MelTables::n_bins; ++k)
            power[k] = fft_buf[k].real() * fft_buf[k].real() + fft_buf[k].imag() * fft_buf[k].imag();
        for (int m = 0; m < tbl.n_mels; ++m) {
            double e = 0.0;
            for (int k = 0; k < MelTables::n_bins; ++k) e += tbl.fb[m][k] * power[k];
            double val = whisper_norm ? std::log10(std::max(1e-10, e)) : std::log(std::max(1e-10, e));
            if (whisper_norm && val > max_log10) max_log10 = val;
            mel[static_cast<size_t>(t) * tbl.n_mels + m] = static_cast<float>(val);
        }
    }


    if (whisper_norm && proc_frames > 0) {
        double floor_val = max_log10 - 8.0;
        float norm_floor = static_cast<float>((floor_val + 4.0) / 4.0);
        for (int t = 0; t < proc_frames; ++t) {
            for (int m = 0; m < tbl.n_mels; ++m) {
                size_t idx = static_cast<size_t>(t) * tbl.n_mels + m;
                double v = std::max(static_cast<double>(mel[idx]), floor_val);
                mel[idx] = static_cast<float>((v + 4.0) / 4.0);
            }
        }
        for (int t = proc_frames; t < out_frames; ++t) {
            for (int m = 0; m < tbl.n_mels; ++m)
                mel[static_cast<size_t>(t) * tbl.n_mels + m] = norm_floor;
        }
    } else if (apply_cmvn && proc_frames > 10) {
        for (int m = 0; m < tbl.n_mels; ++m) {
            double sum = 0.0, sq = 0.0;
            for (int t = 0; t < proc_frames; ++t) {
                double v = mel[static_cast<size_t>(t) * tbl.n_mels + m];
                sum += v; sq += v * v;
            }
            double mean = sum / proc_frames;
            double inv_std = 1.0 / std::sqrt(std::max(1e-6, sq / proc_frames - mean * mean));
            for (int t = 0; t < proc_frames; ++t) {
                size_t idx = static_cast<size_t>(t) * tbl.n_mels + m;
                mel[idx] = static_cast<float>((mel[idx] - mean) * inv_std);
            }
        }
    }
    return mel;
}


} // namespace magi_audio