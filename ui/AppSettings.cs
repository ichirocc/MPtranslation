using System;
using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace MagiTranslator.Win;

public class AppSettings
{
    private static readonly object _saveLock = new();
    public string ModelDir { get; set; } = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "models");
    public string? LoraPath { get; set; }
    public bool LoraDisabled { get; set; }
    public bool JaRefineEnabled { get; set; } = false;
    public string TargetLang { get; set; } = "ne";
    public double FontScale { get; set; } = 1.25;
    [JsonIgnore] public bool ModelDirFallbackUsed { get; set; }

    private static string AppDataDir => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MagiTranslator");

    private static string SettingsPath => Path.Combine(AppDataDir, "settings.json");
    private static string LogPath => Path.Combine(AppDataDir, "magi.log");
    private static string LogBackupPath => Path.Combine(AppDataDir, "magi.log.1");

    public static void Log(string msg)
    {
        lock (_saveLock)
        {
            try
            {
                Directory.CreateDirectory(AppDataDir);
                // No.43: rotate log to magi.log.1 instead of deleting all history.
                if (File.Exists(LogPath) && new FileInfo(LogPath).Length > 1024 * 1024)
                {
                    File.Move(LogPath, LogBackupPath, overwrite: true);
                }
                File.AppendAllText(LogPath, $"[{DateTime.Now:yyyy-MM-dd HH:mm:ss}] {msg}{Environment.NewLine}");
            }
            catch { }
        }
    }

    public static AppSettings Load()
    {
        string bundled = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "models");
        try
        {
            if (File.Exists(SettingsPath))
            {
                var s = JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(SettingsPath)) ?? new();
                if (double.IsNaN(s.FontScale) || double.IsInfinity(s.FontScale) || s.FontScale < 0.75 || s.FontScale > 2.0)
                    s.FontScale = 1.25;
                if (s.TargetLang != "ne" && s.TargetLang != "vi")
                    s.TargetLang = "ne";
                if (string.IsNullOrWhiteSpace(s.ModelDir) || !Directory.Exists(s.ModelDir))
                {
                    if (!string.IsNullOrWhiteSpace(s.ModelDir))
                    {
                        Log($"Configured ModelDir missing ({s.ModelDir}), falling back to bundled.");
                        s.ModelDirFallbackUsed = true;
                    }
                    s.ModelDir = bundled;
                }
                return s;
            }
        }
        catch (Exception ex)
        {
            Log($"Settings Load error: {ex.Message}");
            // Keep the unreadable file for inspection; the next Save writes defaults.
            try { File.Copy(SettingsPath, SettingsPath + ".bad", overwrite: true); } catch { }
        }
        return new AppSettings { ModelDir = bundled };
    }

    public bool Save()
    {
        lock (_saveLock)
        {
            try
            {
                Directory.CreateDirectory(AppDataDir);
                // No.44: write to temporary file and replace atomically.
                string tmpPath = SettingsPath + ".tmp";
                string json = JsonSerializer.Serialize(this, new JsonSerializerOptions { WriteIndented = true });
                File.WriteAllText(tmpPath, json);
                File.Move(tmpPath, SettingsPath, overwrite: true);
                return true;
            }
            catch (Exception ex) { Log($"Settings Save error: {ex.Message}"); return false; }
        }
    }
}