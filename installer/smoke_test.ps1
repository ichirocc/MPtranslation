# Installs the built setup silently (per-user), checks that magi_core.dll and
# its dependencies load, translates one sentence when the models are bundled,
# and uninstalls again. Used by the GitHub Actions workflow.
param(
    [string]$SetupDir = "dist/setup",
    [string]$InstallDir = (Join-Path ([System.IO.Path]::GetTempPath()) "MagiTranslatorSmoke")
)
$ErrorActionPreference = "Stop"

$setup = Join-Path $SetupDir "MagiTranslator-AllInOne-Setup-x64.exe"
if (!(Test-Path $setup)) { throw "Setup not found: $setup" }
if (Test-Path $InstallDir) { Remove-Item $InstallDir -Recurse -Force }
$log = Join-Path ([System.IO.Path]::GetTempPath()) "magi_setup.log"

Write-Host "Installing (silent, current user) to $InstallDir ..."
$p = Start-Process -FilePath $setup -Wait -PassThru -ArgumentList @(
    "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/NOICONS",
    "/DIR=`"$InstallDir`"", "/LOG=`"$log`"")
if ($p.ExitCode -ne 0) {
    if (Test-Path $log) { Get-Content $log -Tail 40 }
    throw "Setup exited with code $($p.ExitCode)"
}

foreach ($f in @("MagiTranslator.Win.exe", "magi_core.dll", "onnxruntime.dll")) {
    if (!(Test-Path (Join-Path $InstallDir $f))) { throw "Missing after install: $f" }
}
Write-Host "Installed files OK"

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Threading;

public static class MagiSmoke
{
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr LoadLibraryExW(string path, IntPtr file, uint flags);
    [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Ansi)]
    static extern IntPtr GetProcAddress(IntPtr mod, string name);

    [StructLayout(LayoutKind.Sequential)]
    struct Config
    {
        public int struct_size;
        public IntPtr plamo, lora, penc, pdec, pvocab, wenc, wdec, wvocab;
        public int max_threads, max_utterance_ms, vad_silence_ms;
    }

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate void TransCb(long id, IntPtr src, IntPtr dst, IntPtr pair, double ms, IntPtr ud);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate int InitFn(ref Config c);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate void SetCbFn(IntPtr asr, IntPtr trans, IntPtr status, IntPtr ud);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate long TranslateFn(IntPtr text, IntPtr src, IntPtr dst);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate void ShutdownFn();
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate int FlagFn();

    static IntPtr mod;
    static T Fn<T>(string name)
    {
        IntPtr p = GetProcAddress(mod, name);
        if (p == IntPtr.Zero) throw new Exception("Export not found: " + name);
        return Marshal.GetDelegateForFunctionPointer<T>(p);
    }

    public static void Load(string dll)
    {
        // LOAD_WITH_ALTERED_SEARCH_PATH: dependencies resolve from the DLL's folder.
        mod = LoadLibraryExW(dll, IntPtr.Zero, 0x8);
        if (mod == IntPtr.Zero) throw new Exception("LoadLibrary failed, error " + Marshal.GetLastWin32Error());
        foreach (var n in new[] { "magi_init", "magi_set_callbacks", "magi_translate_text", "magi_start_listening",
                                  "magi_stop_listening", "magi_clear_history", "magi_shutdown", "magi_has_whisper",
                                  "magi_has_whisper_unsupported" })
            if (GetProcAddress(mod, n) == IntPtr.Zero) throw new Exception("Export not found: " + n);
    }

    static string result;
    static readonly ManualResetEventSlim done = new ManualResetEventSlim(false);
    static TransCb keep;
    // Set by Translate: whether the partner's recognizer (Whisper, three files) loaded.
    public static int HasWhisper;
    public static int WhisperUnsupported;

    public static string Translate(string dir, string text, string src, string dst, bool whisper)
    {
        Func<string, IntPtr> u = s => s == null ? IntPtr.Zero : Marshal.StringToCoTaskMemUTF8(s);
        var c = new Config
        {
            struct_size = Marshal.SizeOf<Config>(),
            plamo = u(dir + "\\plamo-3-translate-0.8b-Q4_K_M.gguf"),
            penc = u(dir + "\\encoder.int8.onnx"),
            pdec = u(dir + "\\decoder_joint.int8.onnx"),
            pvocab = u(dir + "\\tokens.txt"),
            // Whisper_decoder_with_past.onnx is found next to the decoder by magi_core.
            wenc = whisper ? u(dir + "\\Whisper_encoder.onnx") : IntPtr.Zero,
            wdec = whisper ? u(dir + "\\Whisper_decoder.onnx") : IntPtr.Zero,
            wvocab = whisper ? u(dir + "\\whisper_tokens.txt") : IntPtr.Zero,
            max_threads = 4, max_utterance_ms = 12000, vad_silence_ms = 1000
        };
        keep = (id, s, t, pair, ms, ud) => { result = Marshal.PtrToStringUTF8(t); done.Set(); };
        Fn<SetCbFn>("magi_set_callbacks")(IntPtr.Zero, Marshal.GetFunctionPointerForDelegate(keep), IntPtr.Zero, IntPtr.Zero);
        int rc = Fn<InitFn>("magi_init")(ref c);
        if (rc != 0) throw new Exception("magi_init failed: " + rc);
        try
        {
            HasWhisper = Fn<FlagFn>("magi_has_whisper")();
            WhisperUnsupported = Fn<FlagFn>("magi_has_whisper_unsupported")();
            long id = Fn<TranslateFn>("magi_translate_text")(u(text), u(src), u(dst));
            if (id <= 0) throw new Exception("magi_translate_text failed: " + id);
            if (!done.Wait(TimeSpan.FromSeconds(180))) throw new Exception("translation timed out");
            return result;
        }
        finally { Fn<ShutdownFn>("magi_shutdown")(); }
    }
}
"@

$dll = Join-Path $InstallDir "magi_core.dll"
[MagiSmoke]::Load($dll)
Write-Host "magi_core.dll and its dependencies load; exports OK"

$models = Join-Path $InstallDir "models"
$summary = @("### Install smoke test", "", "- Silent per-user install: OK", "- magi_core.dll load and exports: OK")
if (Test-Path (Join-Path $models "plamo-3-translate-0.8b-Q4_K_M.gguf")) {
    $src = "お薬の時間です。お水と一緒に飲みましょう。"
    $whisper = @("Whisper_encoder.onnx", "Whisper_decoder.onnx", "Whisper_decoder_with_past.onnx", "whisper_tokens.txt") |
        ForEach-Object { Test-Path (Join-Path $models $_) }
    $whisper = -not ($whisper -contains $false)
    $out = [MagiSmoke]::Translate($models, $src, "ja", "vi", $whisper)
    Write-Host "ja->vi: $src => $out"
    if ([string]::IsNullOrWhiteSpace($out)) { throw "Empty translation" }
    $summary += "- Bundled models, ja->vi: ``$src`` → ``$out``"
    if ($whisper) {
        if ([MagiSmoke]::HasWhisper -ne 1) { throw "Whisper files bundled but not loaded (unsupported=$([MagiSmoke]::WhisperUnsupported))" }
        Write-Host "Whisper (encoder, decoder, decoder with past) loaded"
        $summary += "- Bundled Whisper (key/value cache decoder): loaded"
    }
} else {
    Write-Host "Models not bundled: translation test skipped"
    $summary += "- Models not bundled: translation test skipped"
}

Write-Host "Uninstalling ..."
$unins = Join-Path $InstallDir "unins000.exe"
if (Test-Path $unins) {
    $u = Start-Process -FilePath $unins -Wait -PassThru -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")
    if ($u.ExitCode -ne 0) { throw "Uninstall exited with code $($u.ExitCode)" }
    $summary += "- Silent uninstall: OK"
}
if ($env:GITHUB_STEP_SUMMARY) { $summary -join "`n" | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8 }
Write-Host "Smoke test passed" -ForegroundColor Green
