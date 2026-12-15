using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;


namespace MagiTranslator.Win;


public record ModelFile(string Group, bool Required, string Target, string Url, long Size, string Sha256);


public record DownloadProgress(string File, int Index, int Count, long Done, long Total);


/// <summary>
/// Downloads the models listed in model_manifest.json (embedded in the exe),
/// the same list build_all_in_one.ps1 / download_models.ps1 use.
/// </summary>
public static class ModelDownloader
{
    public const string GroupTranslation = "translation";
    public const string GroupAsrJa = "asr-ja";
    public const string GroupWhisper = "whisper";


    private static readonly HttpClient Http = CreateClient();
    // A download that receives nothing for this long is retried (stalled connection).
    private static readonly TimeSpan StallTimeout = TimeSpan.FromSeconds(60);
    private static List<ModelFile>? _files;
    private static (string Vocab, string Added, string Target)? _whisperTokens;


    private static HttpClient CreateClient()
    {
        var c = new HttpClient(new SocketsHttpHandler { AllowAutoRedirect = true, MaxAutomaticRedirections = 10 })
        {
            Timeout = Timeout.InfiniteTimeSpan   // large files; cancellation is via the token
        };
        c.DefaultRequestHeaders.UserAgent.ParseAdd("MagiTranslator/1.0");
        return c;
    }


    private static void LoadManifest()
    {
        if (_files != null) return;
        using var s = Assembly.GetExecutingAssembly().GetManifestResourceStream("model_manifest.json")
            ?? throw new InvalidOperationException("model_manifest.json is not embedded");
        using var doc = JsonDocument.Parse(s);
        var files = new List<ModelFile>();
        foreach (var f in doc.RootElement.GetProperty("files").EnumerateArray())
        {
            files.Add(new ModelFile(
                f.GetProperty("group").GetString()!,
                f.GetProperty("required").GetBoolean(),
                f.GetProperty("target").GetString()!,
                f.GetProperty("url").GetString()!,
                f.GetProperty("size").GetInt64(),
                f.GetProperty("sha256").GetString()!.ToLowerInvariant()));
        }
        if (doc.RootElement.TryGetProperty("whisper_tokens", out var wt))
        {
            _whisperTokens = (wt.GetProperty("vocab").GetString()!, wt.GetProperty("added_tokens").GetString()!,
                              wt.GetProperty("target").GetString()!);
        }
        _files = files;
    }


    /// <summary>Files of the given groups that are not in modelDir yet.</summary>
    public static List<ModelFile> MissingFiles(string modelDir, params string[] groups)
    {
        LoadManifest();
        // A file of the wrong size (copied halfway, truncated) counts as missing.
        return _files!.Where(f => groups.Contains(f.Group) && !IsComplete(Path.Combine(modelDir, f.Target), f)).ToList();
    }


    private static bool IsComplete(string path, ModelFile f)
    {
        try { return File.Exists(path) && new FileInfo(path).Length == f.Size; }
        catch { return false; }
    }


    public static long TotalBytes(IEnumerable<ModelFile> files) => files.Sum(f => f.Size);


    /// <summary>modelDir if we can write there, otherwise a per-user folder.</summary>
    public static string WritableModelDir(string modelDir)
    {
        try
        {
            Directory.CreateDirectory(modelDir);
            string probe = Path.Combine(modelDir, $".write_test_{Environment.ProcessId}");
            File.WriteAllText(probe, "");
            File.Delete(probe);
            return modelDir;
        }
        catch (Exception ex) when (ex is UnauthorizedAccessException or IOException)
        {
            string fallback = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MagiTranslator", "models");
            Directory.CreateDirectory(fallback);
            return fallback;
        }
    }


    public static bool HasFreeSpace(string dir, long bytes)
    {
        try
        {
            var root = Path.GetPathRoot(Path.GetFullPath(dir));
            if (string.IsNullOrEmpty(root)) return true;
            return new DriveInfo(root).AvailableFreeSpace > bytes + 200L * 1024 * 1024;
        }
        catch { return true; }
    }


    public static async Task DownloadAsync(string modelDir, IReadOnlyList<ModelFile> files,
                                           IProgress<DownloadProgress>? progress, CancellationToken ct)
    {
        Directory.CreateDirectory(modelDir);
        for (int i = 0; i < files.Count; i++)
        {
            var f = files[i];
            string target = Path.Combine(modelDir, f.Target);
            if (IsComplete(target, f)) continue;
            await DownloadOneAsync(f, target, i, files.Count, progress, ct);
        }
        // The models are in place; a failure here must not report the download as failed.
        try { WriteWhisperTokensIfPossible(modelDir); }
        catch (Exception ex) { AppSettings.Log($"whisper_tokens.txt not written: {ex.Message}"); }
    }


    private static async Task DownloadOneAsync(ModelFile f, string target, int index, int count,
                                               IProgress<DownloadProgress>? progress, CancellationToken ct)
    {
        string part = target + ".part";
        for (int attempt = 1; ; attempt++)
        {
            try
            {
                long have = File.Exists(part) ? new FileInfo(part).Length : 0;
                if (have > f.Size) { File.Delete(part); have = 0; }
                if (have < f.Size)
                {
                    using var req = new HttpRequestMessage(HttpMethod.Get, f.Url);
                    if (have > 0) req.Headers.Range = new RangeHeaderValue(have, null);
                    // stall is restarted before every network wait; when it fires
                    // (and the user did not cancel) the attempt fails with TimeoutException.
                    using var stall = CancellationTokenSource.CreateLinkedTokenSource(ct);
                    stall.CancelAfter(StallTimeout);
                    HttpResponseMessage respMsg;
                    try { respMsg = await Http.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, stall.Token); }
                    catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                    { throw new TimeoutException($"{f.Target}: no response for {StallTimeout.TotalSeconds:F0} s"); }
                    using var resp = respMsg;
                    if (have > 0 && resp.StatusCode != HttpStatusCode.PartialContent) have = 0;   // server ignored Range
                    resp.EnsureSuccessStatusCode();


                    using var src = await resp.Content.ReadAsStreamAsync(stall.Token);
                    using var dst = new FileStream(part, have > 0 ? FileMode.Append : FileMode.Create, FileAccess.Write,
                                                   FileShare.None, 1 << 20, useAsync: true);
                    var buf = new byte[1 << 20];
                    long done = have;
                    var lastReport = DateTime.MinValue;
                    int n;
                    while (true)
                    {
                        stall.CancelAfter(StallTimeout);
                        try { n = await src.ReadAsync(buf, stall.Token); }
                        catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                        { throw new TimeoutException($"{f.Target}: no data for {StallTimeout.TotalSeconds:F0} s"); }
                        if (n <= 0) break;
                        await dst.WriteAsync(buf.AsMemory(0, n), ct);
                        done += n;
                        if ((DateTime.UtcNow - lastReport).TotalMilliseconds > 250)
                        {
                            lastReport = DateTime.UtcNow;
                            progress?.Report(new DownloadProgress(f.Target, index, count, done, f.Size));
                        }
                    }
                }


                long len = new FileInfo(part).Length;
                if (len != f.Size) throw new IOException($"{f.Target}: size {len}, expected {f.Size}");
                progress?.Report(new DownloadProgress(f.Target, index, count, len, f.Size));
                string hash = await Task.Run(() => Sha256Of(part), ct);
                if (hash != f.Sha256)
                {
                    File.Delete(part);
                    throw new IOException($"{f.Target}: sha256 mismatch");
                }
                File.Move(part, target, overwrite: true);
                return;
            }
            catch (Exception ex) when (attempt < 3 && !ct.IsCancellationRequested &&
                                       ex is HttpRequestException or IOException or TimeoutException)
            {
                AppSettings.Log($"Model download retry {attempt} ({f.Target}): {ex.Message}");
                await Task.Delay(TimeSpan.FromSeconds(5 * attempt), ct);
            }
        }
    }


    private static string Sha256Of(string path)
    {
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read, 1 << 20);
        return Convert.ToHexString(SHA256.HashData(fs)).ToLowerInvariant();
    }


    /// <summary>
    /// whisper_tokens.txt ("token id" per line, as magi_core reads it) from the
    /// Hugging Face tokenizer's vocab.json and added_tokens.json.
    /// </summary>
    public static void WriteWhisperTokensIfPossible(string modelDir)
    {
        LoadManifest();
        if (_whisperTokens is not { } wt) return;
        string vocab = Path.Combine(modelDir, wt.Vocab), added = Path.Combine(modelDir, wt.Added);
        string target = Path.Combine(modelDir, wt.Target);
        if (!File.Exists(vocab) || !File.Exists(added)) return;
        if (File.Exists(target) && File.GetLastWriteTimeUtc(target) >= File.GetLastWriteTimeUtc(vocab)
                                && File.GetLastWriteTimeUtc(target) >= File.GetLastWriteTimeUtc(added)) return;


        var map = new SortedDictionary<int, string>();
        foreach (var p in new[] { vocab, added })
        {
            using var doc = JsonDocument.Parse(File.ReadAllBytes(p));
            foreach (var prop in doc.RootElement.EnumerateObject())
                map[prop.Value.GetInt32()] = prop.Name;
        }
        var sb = new StringBuilder();
        foreach (var kv in map) sb.Append(kv.Value).Append(' ').Append(kv.Key).Append('\n');
        string tmp = target + ".tmp";
        File.WriteAllText(tmp, sb.ToString(), new UTF8Encoding(false));
        File.Move(tmp, target, overwrite: true);
    }
}
