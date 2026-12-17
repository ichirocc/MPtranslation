using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Microsoft.Win32;

namespace MagiTranslator.Win;

public class ChatBubble : INotifyPropertyChanged
{
    private static readonly Brush FinalOriginalBrush = new SolidColorBrush(Color.FromRgb(0x44, 0x44, 0x44));
    private static readonly Brush PartialOriginalBrush = new SolidColorBrush(Color.FromRgb(0x77, 0x77, 0x77));

    private string _original = "";
    private string _translated = "";
    private bool _isFinal = true;
    private double _mainFontSize = 20;
    private double _subFontSize = 14;

    public string Original
    {
        get => _original;
        set { _original = value; OnPropertyChanged(); }
    }

    public bool IsFinal
    {
        get => _isFinal;
        set { _isFinal = value; OnPropertyChanged(); OnPropertyChanged(nameof(OriginalBrush)); OnPropertyChanged(nameof(CanCopy)); }
    }

    public Brush OriginalBrush => _isFinal ? FinalOriginalBrush : PartialOriginalBrush;

    // Set when context refine replaced the greedy recognition (spec 7, 8).
    private string _refinedFrom = "";
    public string RefinedFrom
    {
        get => _refinedFrom;
        set { _refinedFrom = value; OnPropertyChanged(); OnPropertyChanged(nameof(RefinedVisibility)); OnPropertyChanged(nameof(RefinedTip)); }
    }
    public Visibility RefinedVisibility => string.IsNullOrEmpty(_refinedFrom) ? Visibility.Collapsed : Visibility.Visible;
    public string RefinedTip => "\u5143\u306E\u8A8D\u8B58: " + _refinedFrom;

    public string Translated
    {
        get => _translated;
        set { _translated = value; OnPropertyChanged(); OnPropertyChanged(nameof(CanCopy)); }
    }

    public bool CanCopy => _isFinal && !string.IsNullOrWhiteSpace(_translated) &&
                           _translated != "\u8A8D\u8B58\u4E2D..." &&
                           _translated != "\u7FFB\u8A33\u4E2D..." &&
                           _translated != "(\u30B9\u30AD\u30C3\u30D7)";

    public HorizontalAlignment Align { get; set; }
    public Thickness BubbleMargin { get; set; } = new(0, 6, 44, 6);
    public Brush BubbleBrush { get; set; } = Brushes.LightBlue;
    public double MainFontSize { get => _mainFontSize; set { _mainFontSize = value; OnPropertyChanged(); } }
    public double SubFontSize { get => _subFontSize; set { _subFontSize = value; OnPropertyChanged(); } }

    public event PropertyChangedEventHandler? PropertyChanged;
    private void OnPropertyChanged([CallerMemberName] string? name = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

public partial class MainWindow : Window
{
    private readonly ObservableCollection<ChatBubble> _bubbles = new();
    private readonly Dictionary<long, ChatBubble> _pendingBubbles = new();
    private readonly Dictionary<long, string> _pendingRawTexts = new();
    private readonly List<string> _inputHistory = new();
    private readonly AppSettings _settings = AppSettings.Load();
    private int _historyIdx = -1;
    private string _draftInput = "";
    private double _fontScale = 1.25;
    private string _targetLang = "ne";
    private string _activeMic = "none";
    private int _textDirMode = 0;
    private bool _engineReady = false;
    private bool _isInitializing = false;
    private bool _isLoraBusy = false;
    private volatile bool _isClosing = false;
    private bool _suppressPairChanged = false;
    private bool _suppressRefineChanged = false;
    private long _minValidUttId = 0;
    private string _lastLatency = "";
    private NativeMethods.AsrCallback? _asrCb;
    private NativeMethods.AsrPartialCallback? _partialCb;
    private NativeMethods.AsrRefinedCallback? _refinedCb;
    private readonly Dictionary<long, string> _refinedOriginals = new();
    private NativeMethods.TransCallback? _transCb;
    private NativeMethods.StatusCallback? _statusCb;
    private CancellationTokenSource? _downloadCts;

    public MainWindow()
    {
        InitializeComponent();
        ChatList.ItemsSource = _bubbles;
        SetControlsEnabled(false);
        Loaded += MainWindow_Loaded;
        Closing += (_, _) => { _isClosing = true; _downloadCts?.Cancel(); SetControlsEnabled(false); Hide(); };
        Closed += (_, _) =>
        {
            _isClosing = true;
            // magi_core.dll may be missing or unloadable (the start-up error was already shown).
            try { NativeMethods.magi_shutdown(); }
            catch (Exception ex) { AppSettings.Log($"magi_shutdown failed: {ex.Message}"); }
        };
    }

    private void SetControlsEnabled(bool enabled)
    {
        bool canUse = enabled && !_isInitializing && !_isLoraBusy;
        BtnJaMic.IsEnabled = canUse;
        BtnTargetMic.IsEnabled = canUse;
        BtnAutoMic.IsEnabled = canUse;
        BtnSend.IsEnabled = canUse;
        BtnPaste.IsEnabled = canUse;
        InputBox.IsEnabled = canUse;
        BtnLoadLora.IsEnabled = canUse;
        BtnClearHistory.IsEnabled = canUse;
        ChkJaRefine.IsEnabled = canUse;
        PairCombo.IsEnabled = !_isInitializing && !_isLoraBusy;
        BtnModelDir.IsEnabled = !_isInitializing && !_isLoraBusy;
    }

    private void UpdateLoraButton(string? activeLoraPath)
    {
        bool active = !string.IsNullOrEmpty(activeLoraPath) && File.Exists(activeLoraPath);
        BtnLoadLora.Content = active ? "LoRA*" : "LoRA";
        BtnLoadLora.ToolTip = active
            ? $"\u9069\u7528\u4E2D: {Path.GetFileName(activeLoraPath)}\n\u30AF\u30EA\u30C3\u30AF: \u5909\u66F4 / \u53F3\u30AF\u30EA\u30C3\u30AF: \u89E3\u9664"
            : "\u30AF\u30EA\u30C3\u30AF: LoRA\u9078\u629E / \u53F3\u30AF\u30EA\u30C3\u30AF: LoRA\u89E3\u9664";
    }

    private void ScrollToBottom()
    {
        if (_bubbles.Count == 0) return;
        Dispatcher.InvokeAsync(() =>
        {
            if (!_isClosing && _bubbles.Count > 0)
                ChatList.ScrollIntoView(_bubbles[^1]);
        }, DispatcherPriority.Background);
    }

    private static bool TrySetClipboardText(string text)
    {
        for (int i = 0; i < 5; i++)
        {
            try
            {
                Clipboard.SetDataObject(text, true);
                return true;
            }
            catch
            {
                Thread.Sleep(25);
            }
        }
        return false;
    }

    private async void MainWindow_Loaded(object sender, RoutedEventArgs e)
    {
        try
        {
            _fontScale = _settings.FontScale;
            _targetLang = _settings.TargetLang;
            _suppressPairChanged = true;
            try { PairCombo.SelectedIndex = _targetLang == "vi" ? 1 : 0; }
            finally { _suppressPairChanged = false; }

            _suppressRefineChanged = true;
            try { ChkJaRefine.IsChecked = _settings.JaRefineEnabled; }
            finally { _suppressRefineChanged = false; }

            UpdateTargetLabels();
            await InitializeEngineAsync(_settings.ModelDir);
            if (_engineReady && !_isClosing) InputBox.Focus();
        }
        catch (Exception ex)
        {
            AppSettings.Log($"Startup exception: {ex}");
            StatusText.Text = $"\u8D77\u52D5\u30A8\u30E9\u30FC: {ex.Message}";
        }
    }

    private void UpdateTargetLabels()
    {
        BtnTargetMic.Content = _targetLang == "ne" ? "\u0928\u0947 (\u76F8\u624B)" : "\u0102 (\u76F8\u624B)";
        string shortTag = _targetLang == "ne" ? "\u0928\u0947" : "Vi";
        TextDirBtn.Content = _textDirMode switch { 1 => $"\u65E5\u2192{shortTag}", 2 => $"{shortTag}\u2192\u65E5", _ => "\u81EA\u52D5" };
    }

    private void AddBubble(ChatBubble bubble)
    {
        _bubbles.Add(bubble);
        while (_bubbles.Count > 200) _bubbles.RemoveAt(0);
    }

    private async Task InitializeEngineAsync(string initialDir)
    {
        if (_isInitializing || _isLoraBusy) return;
        _isInitializing = true;
        string modelDir = initialDir;
        try
        {
            while (!_isClosing)
            {
                _engineReady = false;
                _pendingBubbles.Clear();
                _pendingRawTexts.Clear();
                SetControlsEnabled(false);
                SetMicHighlight("none");
                await Task.Run(() => NativeMethods.magi_shutdown());

                StatusText.Text = "\u30E2\u30C7\u30EB\u691C\u8A3C\u4E2D...";
                try { Directory.CreateDirectory(modelDir); } catch { }
                // whisper_tokens.txt is derived from the downloaded tokenizer files; rebuild
                // it if an earlier run stopped before writing it.
                try { ModelDownloader.WriteWhisperTokensIfPossible(modelDir); }
                catch (Exception ex) { AppSettings.Log($"whisper_tokens.txt not written: {ex.Message}"); }
                var check = ModelManager.Validate(modelDir, _settings.LoraPath, _settings.LoraDisabled);
                if (check.MissingOverrideLora)
                {
                    AppSettings.Log($"Selected LoRA missing: {_settings.LoraPath}");
                    _settings.LoraPath = null;
                    _settings.Save();
                }

                if (!check.IsReady)
                {
                    StatusText.Text = "\u30E2\u30C7\u30EB\u4E0D\u8DB3";
                    // Required models plus Whisper, downloaded from the URLs in model_manifest.json.
                    var toGet = ModelDownloader.MissingFiles(modelDir, ModelDownloader.GroupTranslation,
                                                             ModelDownloader.GroupAsrJa, ModelDownloader.GroupWhisper);
                    if (toGet.Count > 0)
                    {
                        string dlMsg = "\u5FC5\u8981\u306A\u30E2\u30C7\u30EB\u304C\u898B\u3064\u304B\u308A\u307E\u305B\u3093:\n\u30FB" + string.Join("\n\u30FB", check.MissingRequired) +
                            $"\n\n\u30A4\u30F3\u30BF\u30FC\u30CD\u30C3\u30C8\u304B\u3089\u81EA\u52D5\u30C0\u30A6\u30F3\u30ED\u30FC\u30C9\u3057\u307E\u3059\u304B\uFF1F\uFF08\u7D04 {ModelDownloader.TotalBytes(toGet) / 1e9:F1} GB\uFF09" +
                            "\n\n\u300C\u306F\u3044\u300D: \u81EA\u52D5\u30C0\u30A6\u30F3\u30ED\u30FC\u30C9\n\u300C\u3044\u3044\u3048\u300D: \u30E2\u30C7\u30EB\u30D5\u30A9\u30EB\u30C0\u3092\u9078\u629E";
                        var ans = MessageBox.Show(dlMsg, "MagiTranslator", MessageBoxButton.YesNoCancel, MessageBoxImage.Question);
                        if (ans == MessageBoxResult.Yes)
                        {
                            string? newDir = await DownloadModelsAsync(modelDir, ModelDownloader.GroupTranslation,
                                                                       ModelDownloader.GroupAsrJa, ModelDownloader.GroupWhisper);
                            if (newDir == null) { UpdateLoraButton(null); return; }
                            modelDir = newDir;
                            continue;
                        }
                        if (ans == MessageBoxResult.Cancel) { UpdateLoraButton(null); return; }
                    }
                    string msg = "\u5FC5\u8981\u306A\u30E2\u30C7\u30EB\u304C\u898B\u3064\u304B\u308A\u307E\u305B\u3093:\n\u30FB" + string.Join("\n\u30FB", check.MissingRequired) + "\n\n\u30D5\u30A9\u30EB\u30C0\u3092\u9078\u629E\u3057\u307E\u3059\u304B\uFF1F";
                    if (toGet.Count > 0 || MessageBox.Show(msg, "MagiTranslator", MessageBoxButton.YesNo, MessageBoxImage.Question) == MessageBoxResult.Yes)
                    {
                        var dlg = new OpenFolderDialog { Title = "\u30E2\u30C7\u30EB\u30D5\u30A9\u30EB\u30C0\u3092\u9078\u629E" };
                        if (dlg.ShowDialog() == true)
                        {
                            modelDir = dlg.FolderName;
                            _settings.ModelDir = modelDir;
                            _settings.Save();
                            continue;
                        }
                    }
                    UpdateLoraButton(null);
                    return;
                }

                StatusText.Text = "\u30E2\u30C7\u30EB\u8AAD\u8FBC\u4E2D...";
                _asrCb = OnAsr; _partialCb = OnAsrPartial; _refinedCb = OnAsrRefined; _transCb = OnTrans; _statusCb = OnStatus;
                var cfg = check.Config;
                bool refineEnabled = _settings.JaRefineEnabled;
                int rc = await Task.Run(() =>
                {
                    NativeMethods.magi_set_callbacks(_asrCb, _transCb, _statusCb, IntPtr.Zero);
                    NativeMethods.magi_set_partial_callback(_partialCb);
                    NativeMethods.magi_set_refined_callback(_refinedCb);
                    // Translation checks run inside magi_core (Rust, on its translation thread).
                    NativeMethods.magi_set_validate_callback(null);
                    NativeMethods.magi_set_ja_refine_enabled(refineEnabled ? 1 : 0);
                    int r = NativeMethods.magi_init(ref cfg);
                    // The window closed while the models were loading: Closed may already
                    // have run magi_shutdown, so stop the engine that just started.
                    if (_isClosing && r == 0) NativeMethods.magi_shutdown();
                    return r;
                });
                if (_isClosing) return;
                _engineReady = (rc == 0);
                if (!_engineReady)
                {
                    AppSettings.Log($"magi_init failed (rc={rc}) for dir={modelDir}");
                    StatusText.Text = "\u521D\u671F\u5316\u30A8\u30E9\u30FC";
                    UpdateLoraButton(null);
                    return;
                }

                bool whisperOk = NativeMethods.magi_has_whisper() == 1;
                bool whisperUnsupported = NativeMethods.magi_has_whisper_unsupported() == 1;
                bool loraErr = NativeMethods.magi_has_lora_error() == 1;
                if (loraErr)
                {
                    // No.41: clear broken LoRA setting so startup does not repeatedly fail on every launch.
                    AppSettings.Log($"LoRA load failed during init: {cfg.lora_path}; disabling broken LoRA.");
                    _settings.LoraPath = null;
                    _settings.LoraDisabled = true;
                    _settings.Save();
                }
                UpdateLoraButton(loraErr ? null : cfg.lora_path);

                if (!whisperOk)
                {
                    BtnTargetMic.ToolTip = "\u76F8\u624B\u97F3\u58F0\u5165\u529B\u306B\u306F Whisper_encoder.onnx\u3001Whisper_decoder.onnx\u3001Whisper_decoder_with_past.onnx \u3068 whisper_tokens.txt \u304C\u5FC5\u8981\u3067\u3059";
                }
                else
                {
                    BtnTargetMic.ToolTip = null;
                }

                if (loraErr) StatusText.Text = "\u6E96\u5099\u5B8C\u4E86 (LoRA\u8AAD\u8FBC\u5931\u6557\u30FB\u89E3\u9664\u6E08\u307F)";
                else if (check.MissingOverrideLora) StatusText.Text = "\u6E96\u5099\u5B8C\u4E86 (\u65E7LoRA\u4E0D\u5728)";
                else if (whisperUnsupported || (check.HasWhisper && !whisperOk)) StatusText.Text = "\u6E96\u5099\u5B8C\u4E86 (Whisper\u975E\u5BFE\u5FDC)";
                else if (_settings.ModelDirFallbackUsed) { _settings.ModelDirFallbackUsed = false; StatusText.Text = "\u6E96\u5099\u5B8C\u4E86 (\u65E2\u5B9A\u30D5\u30A9\u30EB\u30C0)"; }
                else StatusText.Text = "\u6E96\u5099\u5B8C\u4E86";
                return;
            }
        }
        finally
        {
            _isInitializing = false;
            if (!_isClosing) SetControlsEnabled(_engineReady);
        }
    }


    /// <summary>
    /// Downloads the missing files of the given groups. Returns the folder the
    /// models are in (a per-user folder if modelDir is not writable), or null
    /// if the download failed or was cancelled. Partial files are resumed next time.
    /// </summary>
    private async Task<string?> DownloadModelsAsync(string modelDir, params string[] groups)
    {
        string dir = ModelDownloader.WritableModelDir(modelDir);
        if (!string.Equals(Path.GetFullPath(dir), Path.GetFullPath(modelDir), StringComparison.OrdinalIgnoreCase))
        {
            // Copy what the read-only folder already has, so only missing files are downloaded.
            StatusText.Text = "\u65E2\u5B58\u306E\u30E2\u30C7\u30EB\u3092\u30B3\u30D4\u30FC\u4E2D...";
            string src = modelDir;
            // Model files are gigabytes: copy off the UI thread.
            await Task.Run(() =>
            {
                foreach (var f in Directory.Exists(src) ? Directory.GetFiles(src) : Array.Empty<string>())
                {
                    string dst = Path.Combine(dir, Path.GetFileName(f));
                    if (!File.Exists(dst)) { try { File.Copy(f, dst); } catch { } }
                }
            });
            AppSettings.Log($"Model folder not writable ({modelDir}); using {dir}");
        }
        var files = ModelDownloader.MissingFiles(dir, groups);
        if (!ModelDownloader.HasFreeSpace(dir, ModelDownloader.TotalBytes(files)))
        {
            StatusText.Text = "\u30C7\u30A3\u30B9\u30AF\u306E\u7A7A\u304D\u5BB9\u91CF\u304C\u4E0D\u8DB3\u3057\u3066\u3044\u307E\u3059";
            return null;
        }
        _downloadCts = new CancellationTokenSource();
        var progress = new Progress<DownloadProgress>(p =>
        {
            if (_isClosing) return;
            double pct = p.Total > 0 ? 100.0 * p.Done / p.Total : 0;
            StatusText.Text = $"\u30E2\u30C7\u30EB\u3092\u30C0\u30A6\u30F3\u30ED\u30FC\u30C9\u4E2D ({p.Index + 1}/{p.Count}) {p.File} {pct:F0}% " +
                              $"({p.Done / 1048576} / {p.Total / 1048576} MB)";
        });
        try
        {
            await ModelDownloader.DownloadAsync(dir, files, progress, _downloadCts.Token);
            _settings.ModelDir = dir;
            _settings.Save();
            return dir;
        }
        catch (OperationCanceledException)
        {
            return null;
        }
        catch (Exception ex)
        {
            AppSettings.Log($"Model download failed: {ex}");
            if (!_isClosing)
                StatusText.Text = $"\u30E2\u30C7\u30EB\u306E\u30C0\u30A6\u30F3\u30ED\u30FC\u30C9\u306B\u5931\u6557\u3057\u307E\u3057\u305F: {ex.Message}";
            return null;
        }
        finally
        {
            _downloadCts.Dispose();
            _downloadCts = null;
        }
    }


    private async void SelectModelDir_Click(object s, RoutedEventArgs e)
    {
        if (_isInitializing || _isLoraBusy) return;
        var dlg = new OpenFolderDialog { Title = "\u30E2\u30C7\u30EB\u30D5\u30A9\u30EB\u30C0\u3092\u9078\u629E" };
        if (dlg.ShowDialog() == true)
        {
            _settings.ModelDir = dlg.FolderName;
            _settings.ModelDirFallbackUsed = false;
            _settings.Save();
            await InitializeEngineAsync(_settings.ModelDir);
        }
    }

    private void ChkJaRefine_Changed(object s, RoutedEventArgs e)
    {
        if (_suppressRefineChanged) return;
        bool enabled = ChkJaRefine.IsChecked == true;
        _settings.JaRefineEnabled = enabled;
        _settings.Save();
        if (_engineReady) NativeMethods.magi_set_ja_refine_enabled(enabled ? 1 : 0);
        StatusText.Text = enabled
            ? "\u6587\u8108\u6821\u6B63 (N-best\u97F3\u97FF\u7167\u5408): ON"
            : "\u6587\u8108\u6821\u6B63: OFF (\u4F4E\u9045\u5EF6)";
    }

    private void OnAsrPartial(long uttId, IntPtr tPtr, IntPtr lPtr, int isFinal, double ms, IntPtr _)
    {
        string text = Marshal.PtrToStringUTF8(tPtr) ?? "";
        string lang = Marshal.PtrToStringUTF8(lPtr) ?? "ja";
        bool isJa = lang == "ja";
        Dispatcher.InvokeAsync(() =>
        {
            if (_isClosing || uttId <= _minValidUttId) return;
            if (isFinal != 0 && string.IsNullOrWhiteSpace(text))
            {
                // Rejected short/silent utterance: remove any temporary partial bubble.
                if (_pendingBubbles.Remove(uttId, out var temp))
                {
                    _bubbles.Remove(temp);
                }
                return;
            }
            if (isFinal == 0)
            {
                if (_pendingBubbles.TryGetValue(uttId, out var existing))
                {
                    if (!existing.IsFinal) existing.Original = text;
                }
                else
                {
                    var bubble = new ChatBubble
                    {
                        Original = text,
                        Translated = "\u8A8D\u8B58\u4E2D...",
                        IsFinal = false,
                        Align = isJa ? HorizontalAlignment.Left : HorizontalAlignment.Right,
                        BubbleMargin = isJa ? new Thickness(0, 6, 44, 6) : new Thickness(44, 6, 0, 6),
                        BubbleBrush = new SolidColorBrush(isJa ? Color.FromRgb(0xD6, 0xEF, 0xFF) : Color.FromRgb(0xFF, 0xF0, 0xC2)),
                        MainFontSize = 18 * _fontScale,
                        SubFontSize = 13 * _fontScale
                    };
                    _pendingBubbles[uttId] = bubble;
                    AddBubble(bubble);
                    ScrollToBottom();
                }
            }
        });
    }

    private void OnAsrRefined(long uttId, IntPtr rPtr, IntPtr oPtr, IntPtr _)
    {
        string original = Marshal.PtrToStringUTF8(oPtr) ?? "";
        string refined = Marshal.PtrToStringUTF8(rPtr) ?? "";
        // Conversation text is not written to the log file (care records are personal data).
        AppSettings.Log($"ASR refined #{uttId}: {original.Length} -> {refined.Length} chars");
        // Runs before OnAsr for the same utterance (same dispatcher order).
        Dispatcher.InvokeAsync(() =>
        {
            if (_isClosing || uttId <= _minValidUttId) return;
            _refinedOriginals[uttId] = original;
            while (_refinedOriginals.Count > 64) _refinedOriginals.Remove(_refinedOriginals.Keys.Min());
        });
    }

    private void OnAsr(long uttId, IntPtr tPtr, IntPtr lPtr, double ms, IntPtr _)
    {
        string text = Marshal.PtrToStringUTF8(tPtr) ?? "";
        string lang = Marshal.PtrToStringUTF8(lPtr) ?? "ja";
        bool isJa = lang == "ja";
        Dispatcher.InvokeAsync(() =>
        {
            if (_isClosing || uttId <= _minValidUttId) return;
            if (_pendingBubbles.TryGetValue(uttId, out var existing))
            {
                existing.Original = text;
                existing.IsFinal = true;
                existing.Translated = "\u7FFB\u8A33\u4E2D...";
            }
            else
            {
                var bubble = new ChatBubble
                {
                    Original = text,
                    Translated = "\u7FFB\u8A33\u4E2D...",
                    IsFinal = true,
                    Align = isJa ? HorizontalAlignment.Left : HorizontalAlignment.Right,
                    BubbleMargin = isJa ? new Thickness(0, 6, 44, 6) : new Thickness(44, 6, 0, 6),
                    BubbleBrush = new SolidColorBrush(isJa ? Color.FromRgb(0xD6, 0xEF, 0xFF) : Color.FromRgb(0xFF, 0xF0, 0xC2)),
                    MainFontSize = 18 * _fontScale,
                    SubFontSize = 13 * _fontScale
                };
                _pendingBubbles[uttId] = bubble;
                AddBubble(bubble);
            }
            if (_refinedOriginals.Remove(uttId, out var orig) && _pendingBubbles.TryGetValue(uttId, out var rb))
                rb.RefinedFrom = orig;
            ScrollToBottom();
            StatusText.Text = $"\u8A8D\u8B58 ({ms:F0}ms)";
        });
    }

    private void OnTrans(long uttId, IntPtr sPtr, IntPtr trPtr, IntPtr pPtr, double ms, IntPtr _)
    {
        string src = Marshal.PtrToStringUTF8(sPtr) ?? "";
        string tr = Marshal.PtrToStringUTF8(trPtr) ?? "";
        string pair = Marshal.PtrToStringUTF8(pPtr) ?? "";
        bool isJa = pair.StartsWith("ja->");
        Dispatcher.InvokeAsync(() =>
        {
            _pendingRawTexts.Remove(uttId, out var rawText);
            if (_isClosing || uttId <= _minValidUttId) return;

            // No.8: distinguish queue overflow drop from translation/length errors.
            if (pair == "queue_drop")
            {
                if (_pendingBubbles.Remove(uttId, out var droppedBubble))
                {
                    droppedBubble.IsFinal = true;
                    droppedBubble.Translated = "(\u30B9\u30AD\u30C3\u30D7)";
                }
                // Typed text that was dropped goes back into the input box.
                if (!string.IsNullOrEmpty(rawText)) RestoreInput(rawText);
                StatusText.Text = "\u51E6\u7406\u6DF7\u96D1\u306E\u305F\u3081\u4E00\u90E8\u30B9\u30AD\u30C3\u30D7";
                return;
            }

            if (_pendingBubbles.TryGetValue(uttId, out var existing))
            {
                existing.IsFinal = true;
                if (string.IsNullOrWhiteSpace(tr) && !string.IsNullOrEmpty(rawText))
                {
                    // Typed text that failed: remove its bubble and give the text back.
                    _bubbles.Remove(existing);
                    RestoreInput(rawText);
                    StatusText.Text = "\u7FFB\u8A33\u30A8\u30E9\u30FC\uFF08\u9577\u6587\u307E\u305F\u306F\u63A8\u8AD6\u5931\u6557\uFF09";
                }
                else if (string.IsNullOrWhiteSpace(tr))
                {
                    existing.Translated = "(\u30B9\u30AD\u30C3\u30D7)";
                    StatusText.Text = "\u7FFB\u8A33\u30B9\u30AD\u30C3\u30D7";
                }
                else
                {
                    existing.Translated = tr;
                    _lastLatency = $"{ms:F0}ms";
                    StatusText.Text = $"\u5B8C\u4E86 ({_lastLatency})";
                }
                _pendingBubbles.Remove(uttId);
            }
            else if (!string.IsNullOrWhiteSpace(tr))
            {
                _lastLatency = $"{ms:F0}ms";
                AddBubble(new ChatBubble
                {
                    Original = src,
                    Translated = tr,
                    IsFinal = true,
                    Align = isJa ? HorizontalAlignment.Left : HorizontalAlignment.Right,
                    BubbleMargin = isJa ? new Thickness(0, 6, 44, 6) : new Thickness(44, 6, 0, 6),
                    BubbleBrush = new SolidColorBrush(isJa ? Color.FromRgb(0xD6, 0xEF, 0xFF) : Color.FromRgb(0xFF, 0xF0, 0xC2)),
                    MainFontSize = 18 * _fontScale,
                    SubFontSize = 13 * _fontScale
                });
                StatusText.Text = $"\u5B8C\u4E86 ({_lastLatency})";
            }
            else
            {
                string restore = !string.IsNullOrEmpty(rawText) ? rawText : src;
                if (string.IsNullOrWhiteSpace(InputBox.Text) && !string.IsNullOrWhiteSpace(restore))
                {
                    InputBox.Text = restore;
                    InputBox.CaretIndex = InputBox.Text.Length;
                }
                StatusText.Text = "\u7FFB\u8A33\u30A8\u30E9\u30FC\uFF08\u9577\u6587\u307E\u305F\u306F\u63A8\u8AD6\u5931\u6557\uFF09";
            }
            ScrollToBottom();
        });
    }

    private void RestoreInput(string text)
    {
        if (string.IsNullOrWhiteSpace(InputBox.Text) && !string.IsNullOrWhiteSpace(text))
        {
            InputBox.Text = text;
            InputBox.CaretIndex = InputBox.Text.Length;
        }
    }

    private void OnStatus(IntPtr stPtr, IntPtr _)
    {
        // Copy string synchronously before dispatching (No.1).
        string st = Marshal.PtrToStringUTF8(stPtr) ?? "";
        Dispatcher.InvokeAsync(() =>
        {
            if (_isClosing) return;
            if (st == "ja_refined")
            {
                AppSettings.Log("Japanese ASR candidate refined using 3-min context + acoustic score");
                return;
            }
            if (st == "decode_error") AppSettings.Log("LLM decode/tokenize error");
            if (st.StartsWith("check_meaning:", StringComparison.Ordinal))
            {
                AppSettings.Log("translation check: " + st);   // issue kinds only, no text
                StatusText.Text = TranslationCheck.Label(st);
                return;
            }
            if (st == "mic_disconnected") SetMicHighlight("none");
            string label = st switch
            {
                "listening" => string.IsNullOrEmpty(_lastLatency) ? "\u5F85\u6A5F\u30FB\u9332\u97F3\u4E2D" : $"\u9332\u97F3\u4E2D (\u524D\u56DE {_lastLatency})",
                "recognizing" => "\u97F3\u58F0\u8A8D\u8B58\u4E2D...",
                "translating" => "\u7FFB\u8A33\u4E2D...",
                "queue_drop" => "\u51E6\u7406\u6DF7\u96D1\u306E\u305F\u3081\u4E00\u90E8\u30B9\u30AD\u30C3\u30D7",
                "input_too_long" => "\u5165\u529B\u304C\u9577\u3059\u304E\u307E\u3059",
                "decode_error" => "\u63A8\u8AD6\u30A8\u30E9\u30FC\u304C\u767A\u751F\u3057\u307E\u3057\u305F",
                "ja_refine_auto_off" => "\u6587\u8108\u6821\u6B63\u3092\u4E00\u6642\u505C\u6B62\uFF08\u51E6\u7406\u304C\u9045\u3044\u305F\u3081\uFF09",
                "mic_disconnected" => "\u30DE\u30A4\u30AF\u304C\u5207\u65AD\u3055\u308C\u307E\u3057\u305F",
                "output_truncated" => "\u26A0 \u8A33\u6587\u304C\u9577\u3059\u304E\u3066\u9014\u4E2D\u3067\u5207\u308C\u307E\u3057\u305F",
                "translation_empty" => "\u7FFB\u8A33\u7D50\u679C\u304C\u7A7A\u3067\u3057\u305F\uFF08\u8A00\u3044\u63DB\u3048\u3066\u304F\u3060\u3055\u3044\uFF09",
                "check_numbers" => "\u26A0 \u8A33\u6587\u306E\u6570\u5B57\u3092\u78BA\u8A8D\u3057\u3066\u304F\u3060\u3055\u3044",
                "check_language" => "\u26A0 \u8A33\u6587\u304C\u76EE\u7684\u306E\u8A00\u8A9E\u3067\u306F\u3042\u308A\u307E\u305B\u3093",
                "idle" => string.IsNullOrEmpty(_lastLatency) ? "\u5F85\u6A5F\u4E2D" : $"\u5F85\u6A5F\u4E2D ({_lastLatency})",
                _ => st
            };
            StatusText.Text = label;
        });
    }

    private void SetMicHighlight(string active)
    {
        _activeMic = active;
        BtnJaMic.Background = new SolidColorBrush(active == "ja" ? Color.FromRgb(0x7C, 0xC8, 0xFF) : Color.FromRgb(0xD6, 0xEF, 0xFF));
        BtnTargetMic.Background = new SolidColorBrush(active == "target" ? Color.FromRgb(0xFF, 0xD6, 0x66) : Color.FromRgb(0xFF, 0xF0, 0xC2));
    }

    private static bool IsAsciiOnly(string text)
    {
        foreach (char c in text) if (c > 0x7F) return false;
        return true;
    }

    // No.34: exclude short ambiguous words ("met", "dau") that collide with English.
    private static bool LooksLikeAsciiVietnamese(string text)
    {
        string lower = text.ToLowerInvariant();
        string[] hints = { "xin chao", "cam on", "khong", "nguoi", "bac si", "co dau", "dau bung", "uong nuoc", "ve sinh", "ban co", "an com", "di ve sinh", "khat nuoc" };
        foreach (var h in hints)
            if (Regex.IsMatch(lower, $@"\b{Regex.Escape(h)}\b")) return true;
        return false;
    }

    private static bool LooksLikeAsciiNepali(string text)
    {
        string lower = text.ToLowerInvariant();
        string[] hints = { "namaste", "dhanyabad", "kasto chha", "thik chha", "dukhyo", "dukhcha", "khana", "ausadhi", "bhok lagyo", "chiso", "tato" };
        foreach (var h in hints)
            if (Regex.IsMatch(lower, $@"\b{Regex.Escape(h)}\b")) return true;
        return false;
    }

    // No.30-34: respect selected _targetLang, include halfwidth kana/CJK Ext-A/々,
    // use majority script count when mixed, and avoid classifying generic Latin-1 as Vietnamese.
    private (string src, string dst) ResolveTextPair(string text)
    {
        if (_textDirMode == 1) return ("ja", _targetLang);
        if (_textDirMode == 2) return (_targetLang, "ja");

        int neCount = 0, viStrongCount = 0, jaCount = 0, latinAccentCount = 0;
        foreach (char c in text)
        {
            if (c >= '\u0900' && c <= '\u097F') neCount++;
            else if ((c >= '\u3040' && c <= '\u30FF') ||
                     (c >= '\u3400' && c <= '\u4DBF') ||
                     (c >= '\u4E00' && c <= '\u9FFF') ||
                     (c >= '\uFF66' && c <= '\uFF9F') ||
                     c == '\u3005') jaCount++;
            else if ((c >= '\u0102' && c <= '\u01B0') || (c >= '\u1EA0' && c <= '\u1EF9')) viStrongCount++;
            else if (c >= '\u00C0' && c <= '\u00FD' && c != '\u00D7' && c != '\u00F7') latinAccentCount++;
        }

        if (_targetLang == "ne" && neCount > 0 && neCount >= jaCount) return ("ne", "ja");
        if (_targetLang == "vi" && viStrongCount > 0 && viStrongCount >= jaCount) return ("vi", "ja");
        if (jaCount == 0)
        {
            if (neCount > 0 && _targetLang == "ne") return ("ne", "ja");
            if (viStrongCount > 0 && _targetLang == "vi") return ("vi", "ja");
            // Vietnamese often uses only Latin-1 accents (Tôi khát, Bác sĩ có...):
            // with the vi pair selected and no Japanese, that is Vietnamese.
            if (latinAccentCount > 0 && _targetLang == "vi") return ("vi", "ja");
            if (IsAsciiOnly(text))
            {
                if (_targetLang == "vi" && LooksLikeAsciiVietnamese(text)) return ("vi", "ja");
                if (_targetLang == "ne" && LooksLikeAsciiNepali(text)) return ("ne", "ja");
            }
        }
        return ("ja", _targetLang);
    }

    private void MicJa_Click(object s, RoutedEventArgs e)
    {
        if (!_engineReady) return;
        if (NativeMethods.magi_start_listening("ja", _targetLang) == 0) SetMicHighlight("ja");
        else { SetMicHighlight("none"); StatusText.Text = "\u30DE\u30A4\u30AF\u958B\u59CB\u5931\u6557\uFF08\u63A5\u7D9A\u30FB\u6A29\u9650\u3092\u78BA\u8A8D\uFF09"; }
    }


    private async void MicTarget_Click(object s, RoutedEventArgs e)
    {
        if (!_engineReady) return;
        if (NativeMethods.magi_has_whisper() != 1)
        {
            // The staff microphone may still be on: leave its highlight as it is.
            StatusText.Text = "\u76F8\u624B\u97F3\u58F0\u306B\u306FWhisper\u30E2\u30C7\u30EB\u304C\u5FC5\u8981\u3067\u3059";
            var toGet = ModelDownloader.MissingFiles(_settings.ModelDir, ModelDownloader.GroupWhisper);
            if (toGet.Count == 0) return;   // files present but not loadable: keep the message
            string q = "\u76F8\u624B\u306E\u97F3\u58F0\u5165\u529B\u306B\u4F7F\u3046 Whisper \u30E2\u30C7\u30EB\u3092\u81EA\u52D5\u30C0\u30A6\u30F3\u30ED\u30FC\u30C9\u3057\u307E\u3059\u304B\uFF1F" +
                       $"\uFF08\u7D04 {ModelDownloader.TotalBytes(toGet) / 1e9:F1} GB\uFF09";
            if (MessageBox.Show(q, "MagiTranslator", MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
            if (_isInitializing || _isLoraBusy) return;
            _isInitializing = true;
            SetControlsEnabled(false);
            string? dir;
            try { dir = await DownloadModelsAsync(_settings.ModelDir, ModelDownloader.GroupWhisper); }
            finally { _isInitializing = false; }
            if (dir == null || _isClosing) { if (!_isClosing) SetControlsEnabled(_engineReady); return; }
            await InitializeEngineAsync(dir);
            return;
        }
        if (NativeMethods.magi_start_listening(_targetLang, "ja") == 0) SetMicHighlight("target");
        else { SetMicHighlight("none"); StatusText.Text = "\u30DE\u30A4\u30AF\u958B\u59CB\u5931\u6557\uFF08\u63A5\u7D9A\u30FB\u6A29\u9650\u3092\u78BA\u8A8D\uFF09"; }
    }

    private void MicStop_Click(object s, RoutedEventArgs e) { SetMicHighlight("none"); NativeMethods.magi_stop_listening(); }

    private void ToggleTextDir_Click(object s, RoutedEventArgs e)
    {
        _textDirMode = (_textDirMode + 1) % 3;
        UpdateTargetLabels();
    }

    private void SendText_Click(object s, RoutedEventArgs e)
    {
        string t = InputBox.Text.Trim();
        if (t.Length == 0 || !_engineReady) return;
        var (src, dst) = ResolveTextPair(t);
        long uttId = NativeMethods.magi_translate_text(t, src, dst);
        if (uttId > 0)
        {
            _pendingRawTexts[uttId] = t;
            // Show the sent text at once; the translation fills in when ready.
            bool isJa = src == "ja";
            var bubble = new ChatBubble
            {
                Original = t,
                Translated = "\u7FFB\u8A33\u4E2D...",
                IsFinal = true,
                Align = isJa ? HorizontalAlignment.Left : HorizontalAlignment.Right,
                BubbleMargin = isJa ? new Thickness(0, 6, 44, 6) : new Thickness(44, 6, 0, 6),
                BubbleBrush = new SolidColorBrush(isJa ? Color.FromRgb(0xD6, 0xEF, 0xFF) : Color.FromRgb(0xFF, 0xF0, 0xC2)),
                MainFontSize = 18 * _fontScale,
                SubFontSize = 13 * _fontScale
            };
            _pendingBubbles[uttId] = bubble;
            AddBubble(bubble);
            ScrollToBottom();
            _inputHistory.Add(t);
            if (_inputHistory.Count > 100) _inputHistory.RemoveAt(0);
            _historyIdx = _inputHistory.Count;
            _draftInput = "";
            InputBox.Clear();
        }
        else
        {
            StatusText.Text = "\u7FFB\u8A33\u53D7\u4ED8\u5931\u6557";
        }
        InputBox.Focus();
    }

    private void InputBox_PreviewKeyDown(object s, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && Keyboard.Modifiers == ModifierKeys.None)
        {
            e.Handled = true;
            SendText_Click(s, e);
        }
        else if (e.Key == Key.Up && InputBox.LineCount <= 1 && _inputHistory.Count > 0)
        {
            // No.42: preserve current unsent draft before stepping into history.
            if (_historyIdx == _inputHistory.Count || _historyIdx < 0)
            {
                _draftInput = InputBox.Text;
                _historyIdx = _inputHistory.Count;
            }
            _historyIdx = Math.Max(0, _historyIdx - 1);
            InputBox.Text = _inputHistory[_historyIdx];
            InputBox.CaretIndex = InputBox.Text.Length;
            e.Handled = true;
        }
        else if (e.Key == Key.Down && InputBox.LineCount <= 1 && _inputHistory.Count > 0)
        {
            if (_historyIdx < 0) return;
            _historyIdx = Math.Min(_inputHistory.Count, _historyIdx + 1);
            InputBox.Text = _historyIdx < _inputHistory.Count ? _inputHistory[_historyIdx] : _draftInput;
            InputBox.CaretIndex = InputBox.Text.Length;
            e.Handled = true;
        }
    }

    private void PasteInput_Click(object s, RoutedEventArgs e)
    {
        try
        {
            if (Clipboard.ContainsText())
            {
                string clip = Clipboard.GetText();
                int avail = InputBox.MaxLength - (InputBox.Text.Length - InputBox.SelectionLength);
                if (avail <= 0) return;
                if (clip.Length > avail) clip = clip.Substring(0, avail);
                InputBox.SelectedText = clip;
                InputBox.SelectionLength = 0;
                InputBox.CaretIndex = InputBox.SelectionStart + clip.Length;
                InputBox.Focus();
            }
        }
        catch { StatusText.Text = "\u8CBC\u4ED8\u306B\u5931\u6557\u3057\u307E\u3057\u305F"; }
    }

    private void CopyOriginal_Click(object s, RoutedEventArgs e)
    {
        if (s is Button btn && btn.Tag is string text && !string.IsNullOrEmpty(text))
        {
            StatusText.Text = TrySetClipboardText(text)
                ? "\u539F\u6587\u3092\u30B3\u30D4\u30FC\u3057\u307E\u3057\u305F"
                : "\u30B3\u30D4\u30FC\u306B\u5931\u6557\u3057\u307E\u3057\u305F";
        }
    }

    private void CopyBubble_Click(object s, RoutedEventArgs e)
    {
        if (s is Button btn && btn.Tag is string text && !string.IsNullOrEmpty(text) &&
            text != "\u8A8D\u8B58\u4E2D..." && text != "\u7FFB\u8A33\u4E2D..." && text != "(\u30B9\u30AD\u30C3\u30D7)")
        {
            StatusText.Text = TrySetClipboardText(text)
                ? "\u7FFB\u8A33\u7D50\u679C\u3092\u30B3\u30D4\u30FC\u3057\u307E\u3057\u305F"
                : "\u30B3\u30D4\u30FC\u306B\u5931\u6557\u3057\u307E\u3057\u305F";
        }
    }

    private void ClearHistory_Click(object s, RoutedEventArgs e)
    {
        _bubbles.Clear();
        _pendingBubbles.Clear();
        _pendingRawTexts.Clear();
        if (_engineReady) _minValidUttId = NativeMethods.magi_clear_history();
        StatusText.Text = "\u5C65\u6B74\u3092\u6D88\u53BB\u3057\u307E\u3057\u305F";
    }

    private void ToggleFontSize_Click(object s, RoutedEventArgs e)
    {
        _fontScale = _fontScale >= 1.7 ? 1.0 : Math.Round(_fontScale + 0.25, 2);
        _settings.FontScale = _fontScale; _settings.Save();
        foreach (var b in _bubbles) { b.MainFontSize = 18 * _fontScale; b.SubFontSize = 13 * _fontScale; }
    }

    private void PairCombo_Changed(object s, SelectionChangedEventArgs e)
    {
        if (!IsLoaded || _suppressPairChanged) return;
        if (PairCombo.SelectedItem is ComboBoxItem item && item.Tag is string tag)
        {
            _targetLang = tag; _settings.TargetLang = tag; _settings.Save();
            UpdateTargetLabels();
            if (!_engineReady) return;
            if (_activeMic == "ja")
            {
                if (NativeMethods.magi_start_listening("ja", _targetLang) != 0)
                {
                    SetMicHighlight("none");
                    StatusText.Text = "\u30DE\u30A4\u30AF\u958B\u59CB\u5931\u6557\uFF08\u63A5\u7D9A\u30FB\u6A29\u9650\u3092\u78BA\u8A8D\uFF09";
                }
            }
            else if (_activeMic == "target")
            {
                if (NativeMethods.magi_has_whisper() != 1)
                {
                    // No.38: stop first, then queue the status message at lower priority so no sticky flag is needed.
                    NativeMethods.magi_stop_listening();
                    SetMicHighlight("none");
                    Dispatcher.InvokeAsync(() =>
                    {
                        if (!_isClosing) StatusText.Text = "\u76F8\u624B\u97F3\u58F0\u306B\u306FWhisper\u30E2\u30C7\u30EB\u304C\u5FC5\u8981\u3067\u3059";
                    }, DispatcherPriority.Background);
                }
                else if (NativeMethods.magi_start_listening(_targetLang, "ja") != 0)
                {
                    SetMicHighlight("none");
                    StatusText.Text = "\u30DE\u30A4\u30AF\u958B\u59CB\u5931\u6557\uFF08\u63A5\u7D9A\u30FB\u6A29\u9650\u3092\u78BA\u8A8D\uFF09";
                }
            }
        }
    }

    private async void LoadLora_Click(object s, RoutedEventArgs e)
    {
        if (!_engineReady || _isInitializing || _isLoraBusy) return;
        var dlg = new OpenFileDialog { Filter = "GGUF LoRA (*.gguf)|*.gguf" };
        if (dlg.ShowDialog() == true)
        {
            _isLoraBusy = true;
            SetControlsEnabled(false);
            StatusText.Text = "LoRA\u8AAD\u8FBC\u4E2D...";
            string path = dlg.FileName;
            int rc = await Task.Run(() => NativeMethods.magi_load_lora(path));
            _isLoraBusy = false;
            if (!_isClosing) SetControlsEnabled(_engineReady);
            if (rc == 0)
            {
                _settings.LoraPath = path; _settings.LoraDisabled = false; _settings.Save();
                UpdateLoraButton(path);
                StatusText.Text = "LoRA\u9069\u7528\u5B8C\u4E86";
            }
            else
            {
                StatusText.Text = "LoRA\u8AAD\u8FBC\u5931\u6557\uFF08\u65E7LoRA\u3092\u7DAD\u6301\uFF09";
            }
        }
    }

    private async void UnloadLora_Click(object s, MouseButtonEventArgs e)
    {
        e.Handled = true;
        if (!_engineReady || _isInitializing || _isLoraBusy) return;
        _isLoraBusy = true;
        SetControlsEnabled(false);
        StatusText.Text = "LoRA\u89E3\u9664\u4E2D...";
        int rc = await Task.Run(() => NativeMethods.magi_load_lora(""));
        _isLoraBusy = false;
        if (!_isClosing) SetControlsEnabled(_engineReady);
        if (rc == 0)
        {
            _settings.LoraPath = null; _settings.LoraDisabled = true; _settings.Save();
            UpdateLoraButton(null);
            StatusText.Text = "LoRA\u89E3\u9664\uFF08\u30D9\u30FC\u30B9\u30E2\u30C7\u30EB\uFF09";
        }
        else
        {
            StatusText.Text = "LoRA\u89E3\u9664\u5931\u6557";
        }
    }
}