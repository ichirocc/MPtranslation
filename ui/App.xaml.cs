using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;


namespace MagiTranslator.Win;


public partial class App : Application
{
    private static Mutex? _mutex;
    private static bool _ownsMutex;


    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindow(string? lpClassName, string lpWindowName);


    [DllImport("user32.dll")]
    private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);


    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(IntPtr hWnd);


    [DllImport("user32.dll")]
    private static extern bool IsIconic(IntPtr hWnd);


    protected override void OnStartup(StartupEventArgs e)
    {
        _mutex = new Mutex(true, "MagiTranslator_Win_SingleInstance_8E74A2D1", out bool createdNew);
        _ownsMutex = createdNew;
        if (!createdNew)
        {
            IntPtr hWnd = FindWindow(null, "MagiTranslator Windows");
            if (hWnd == IntPtr.Zero)
            {
                using var self = Process.GetCurrentProcess();
                foreach (var p in Process.GetProcessesByName(self.ProcessName))
                {
                    if (p.Id != self.Id && p.MainWindowHandle != IntPtr.Zero)
                    {
                        hWnd = p.MainWindowHandle;
                        break;
                    }
                }
            }
            if (hWnd != IntPtr.Zero)
            {
                if (IsIconic(hWnd)) ShowWindow(hWnd, 9);
                SetForegroundWindow(hWnd);
            }
            else
            {
                MessageBox.Show("MagiTranslator \u306F\u3059\u3067\u306B\u8D77\u52D5\u3057\u3066\u3044\u307E\u3059\u3002", "MagiTranslator", MessageBoxButton.OK, MessageBoxImage.Information);
            }
            Shutdown();
            return;
        }
        // Unexpected errors are logged (magi.log) instead of closing the app silently.
        DispatcherUnhandledException += (_, args) =>
        {
            AppSettings.Log($"Unhandled UI exception: {args.Exception}");
            MessageBox.Show("\u4E88\u671F\u3057\u306A\u3044\u30A8\u30E9\u30FC\u304C\u767A\u751F\u3057\u307E\u3057\u305F\u3002\u7D9A\u884C\u3057\u307E\u3059\u3002\n" + args.Exception.Message,
                            "MagiTranslator", MessageBoxButton.OK, MessageBoxImage.Warning);
            args.Handled = true;
        };
        AppDomain.CurrentDomain.UnhandledException += (_, args) =>
            AppSettings.Log($"Unhandled exception (terminating={args.IsTerminating}): {args.ExceptionObject}");
        TaskScheduler.UnobservedTaskException += (_, args) =>
        {
            AppSettings.Log($"Unobserved task exception: {args.Exception}");
            args.SetObserved();
        };
        base.OnStartup(e);
    }


    protected override void OnExit(ExitEventArgs e)
    {
        if (_ownsMutex)
        {
            _mutex?.ReleaseMutex();
            _ownsMutex = false;
        }
        _mutex?.Dispose();
        base.OnExit(e);
    }
}