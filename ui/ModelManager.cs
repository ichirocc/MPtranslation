using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;


namespace MagiTranslator.Win;


public record ModelCheckResult(bool IsReady, bool HasWhisper, bool MissingOverrideLora, List<string> MissingRequired, MagiConfig Config);


public static class ModelManager
{
    public static ModelCheckResult Validate(string modelDir, string? overrideLoraPath, bool loraDisabled = false)
    {
        var missing = new List<string>();
        string plamo = Path.Combine(modelDir, "plamo-3-translate-0.8b-Q4_K_M.gguf");
        string pEnc  = Path.Combine(modelDir, "encoder.int8.onnx");
        string pDec  = Path.Combine(modelDir, "decoder_joint.int8.onnx");
        string pVoc  = Path.Combine(modelDir, "tokens.txt");
        string wEnc  = Path.Combine(modelDir, "Whisper_encoder.onnx");
        string wDec  = Path.Combine(modelDir, "Whisper_decoder.onnx");
        // Read by magi_core next to Whisper_decoder.onnx (decoding with the key/value cache).
        string wPast = Path.Combine(modelDir, "Whisper_decoder_with_past.onnx");
        string wVoc  = Path.Combine(modelDir, "whisper_tokens.txt");
        string defLora = Path.Combine(modelDir, "personal_lora.gguf");


        bool missingOverrideLora = !loraDisabled && !string.IsNullOrEmpty(overrideLoraPath) && !File.Exists(overrideLoraPath);
        string? lora = loraDisabled ? null
            : (!string.IsNullOrEmpty(overrideLoraPath) && File.Exists(overrideLoraPath))
                ? overrideLoraPath
                : (File.Exists(defLora) ? defLora : null);


        if (!File.Exists(plamo) || new FileInfo(plamo).Length < 100 * 1024 * 1024) missing.Add("plamo-3-translate-0.8b-Q4_K_M.gguf");
        if (!File.Exists(pEnc)  || new FileInfo(pEnc).Length < 10 * 1024 * 1024)   missing.Add("encoder.int8.onnx");
        if (!File.Exists(pDec)  || new FileInfo(pDec).Length < 1 * 1024 * 1024)    missing.Add("decoder_joint.int8.onnx");
        if (!File.Exists(pVoc)  || new FileInfo(pVoc).Length < 1024)               missing.Add("tokens.txt");


        bool hasWhisper = File.Exists(wEnc) && new FileInfo(wEnc).Length >= 1024 * 1024 &&
                          File.Exists(wDec) && new FileInfo(wDec).Length >= 1024 * 1024 &&
                          File.Exists(wPast) && new FileInfo(wPast).Length >= 1024 * 1024 &&
                          File.Exists(wVoc) && new FileInfo(wVoc).Length >= 1024;


        return new ModelCheckResult(missing.Count == 0, hasWhisper, missingOverrideLora, missing, new MagiConfig
        {
            struct_size = Marshal.SizeOf<MagiConfig>(),
            plamo_model_path = plamo, lora_path = lora, parakeet_enc_path = pEnc, parakeet_dec_path = pDec, parakeet_vocab_path = pVoc,
            whisper_enc_path = hasWhisper ? wEnc : null,
            whisper_dec_path = hasWhisper ? wDec : null,
            whisper_vocab_path = hasWhisper ? wVoc : null,
            max_threads = 0, max_utterance_ms = 12000, vad_silence_ms = 1000
        });
    }
}