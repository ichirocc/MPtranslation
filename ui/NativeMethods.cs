using System;
using System.Runtime.InteropServices;

namespace MagiTranslator.Win;

[StructLayout(LayoutKind.Sequential)]
public struct MagiConfig
{
    public int struct_size;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string plamo_model_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string? lora_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string parakeet_enc_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string? parakeet_dec_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string? parakeet_vocab_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string? whisper_enc_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string? whisper_dec_path;
    [MarshalAs(UnmanagedType.LPUTF8Str)] public string? whisper_vocab_path;
    public int max_threads;
    public int max_utterance_ms;
    public int vad_silence_ms;
}

internal static class NativeMethods
{
    private const string DllName = "magi_core.dll";
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate void AsrCallback(long uttId, IntPtr textUtf8, IntPtr langUtf8, double elapsedMs, IntPtr userData);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate void AsrRefinedCallback(long uttId, IntPtr refinedUtf8, IntPtr originalUtf8, IntPtr userData);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate void AsrPartialCallback(long uttId, IntPtr textUtf8, IntPtr langUtf8, int isFinal, double elapsedMs, IntPtr userData);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate void TransCallback(long uttId, IntPtr sourceUtf8, IntPtr translatedUtf8, IntPtr pairUtf8, double elapsedMs, IntPtr userData);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate void StatusCallback(IntPtr statusUtf8, IntPtr userData);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    public delegate int ValidateCallback(IntPtr sourceUtf8, IntPtr sourceLang, IntPtr translatedUtf8, IntPtr targetLang, IntPtr issuesBuf, int issuesBufSize, IntPtr userData);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int magi_init(ref MagiConfig config);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int magi_has_whisper();

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int magi_has_lora_error();

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int magi_has_whisper_unsupported();

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_set_callbacks(AsrCallback? onAsr, TransCallback? onTrans, StatusCallback? onStatus, IntPtr userData);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_set_partial_callback(AsrPartialCallback? onPartial);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_set_ja_refine_enabled(int enabled);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_set_refined_callback(AsrRefinedCallback? onRefined);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_set_validate_callback(ValidateCallback? onValidate);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int magi_start_listening(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string sourceLang,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string targetLang);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_stop_listening();

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern long magi_translate_text(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string textUtf8,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string sourceLang,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string targetLang);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern int magi_load_lora([MarshalAs(UnmanagedType.LPUTF8Str)] string loraPathUtf8);

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern long magi_clear_history();

    [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
    public static extern void magi_shutdown();
}