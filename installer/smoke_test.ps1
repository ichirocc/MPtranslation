# Installs the built setup silently (per-user), starts the installed app with
# --smoke (it loads the bundled models, checks the Nepali model and Whisper and
# translates one sentence, then exits), and uninstalls again. Used by the GitHub Actions workflow.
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

foreach ($f in @("MagiTranslator.exe")) {
    if (!(Test-Path (Join-Path $InstallDir $f))) { throw "Missing after install: $f" }
}
# The networks run in the exe: no ONNX Runtime may be shipped or left behind.
if (Test-Path (Join-Path $InstallDir "onnxruntime.dll")) { throw "onnxruntime.dll is still installed" }
Write-Host "Installed files OK"

$exe = Join-Path $InstallDir "MagiTranslator.exe"
$out = Join-Path ([System.IO.Path]::GetTempPath()) "magi_smoke.txt"
if (Test-Path $out) { Remove-Item $out -Force }
$env:MAGI_SMOKE_OUT = $out
$app = Start-Process -FilePath $exe -ArgumentList "--smoke" -PassThru
if (!$app.WaitForExit(600000)) {
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    throw "MagiTranslator --smoke timed out"
}
$line = if (Test-Path $out) { (Get-Content $out -Raw -Encoding utf8).Trim() } else { "" }
Write-Host "App smoke: exit=$($app.ExitCode) $line"
$appLog = Join-Path $env:LOCALAPPDATA "MagiTranslator\magi.log"
if ($app.ExitCode -ne 0 -or !$line.StartsWith("OK")) {
    if (Test-Path $appLog) { Get-Content $appLog -Tail 40 }
    Get-ChildItem (Join-Path $env:LOCALAPPDATA "MagiTranslator\logs") -Filter *.log -ErrorAction SilentlyContinue | Get-Content -Tail 40
    throw "MagiTranslator --smoke failed (exit $($app.ExitCode)): $line"
}
# the log of the day is there, and this start of the app stands in it
$day = Get-ChildItem (Join-Path $env:LOCALAPPDATA "MagiTranslator\logs") -Filter "magi-*.log" -ErrorAction SilentlyContinue
if (!$day -or !($day | Get-Content -Encoding utf8 | Select-String -SimpleMatch "smoke: ")) { throw "The app wrote no log" }
Write-Host "Log OK: $($day.Name -join ', ')"
$summary = @("### Install smoke test", "", "- Silent per-user install: OK", "- MagiTranslator.exe --smoke: ``$line``")

# With the models bundled: the speed check (--bench), on the AVX2 path that
# PCs without AVX-512 take (the runner has AVX-512).
if ($line -match "whisper=1" -or $line -match "vietnamese=1") {
    $bench = Join-Path ([System.IO.Path]::GetTempPath()) "magi_bench.txt"
    if (Test-Path $bench) { Remove-Item $bench -Force }
    $env:MAGI_NO_AVX512 = "1"
    $env:MAGI_NN_KERNEL = "avx2"
    $b = Start-Process -FilePath $exe -ArgumentList @("--bench", "`"$bench`"") -PassThru
    if (!$b.WaitForExit(1800000)) {
        Stop-Process -Id $b.Id -Force -ErrorAction SilentlyContinue
        Write-Warning "MagiTranslator --bench timed out"
    } elseif ($b.ExitCode -ne 0 -or !(Test-Path $bench)) {
        throw "MagiTranslator --bench failed (exit $($b.ExitCode))"
    } else {
        $report = (Get-Content $bench -Raw -Encoding utf8).Trim()
        Write-Host $report
        $summary += @("", "### Speed check (--bench, AVX2 path)", "", '```', $report, '```')
    }
    Remove-Item Env:MAGI_NO_AVX512, Env:MAGI_NN_KERNEL -ErrorAction SilentlyContinue
}

# The app's own update (app-rs/src/update.rs), with this same setup standing in for a newer one:
# at the start the app runs the setup that waits and is started again by it; when it is closed,
# it runs it once more. Each time a file taken away from the installation must come back, in the
# same folder, without a question. Only for a build with a number (a build without one never updates).
$own = 0
# The setup with the models is no update: the app takes none over 400 MB (update.rs, MAX_BYTES), and only the
# setup without models is published as one. The same code is tested by the build without models.
if ((Get-Item $setup).Length -gt 400MB) {
    Write-Host "Update test: left out (a setup with models, $([math]::Round((Get-Item $setup).Length / 1MB)) MB, is never an update)"
    $summary += "- Update test: left out (setup with models)"
} elseif ([int]::TryParse($env:GITHUB_RUN_NUMBER, [ref]$own) -and $own -gt 0) {
    Add-Type -Namespace Magi -Name Win -MemberDefinition @"
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
"@
    $upd = Join-Path $env:LOCALAPPDATA "MagiTranslator\update"
    New-Item -ItemType Directory -Force $upd | Out-Null
    $next = $own + 1
    $name = "MagiTranslator-Update-b$next.exe"
    Copy-Item $setup (Join-Path $upd $name) -Force
    $offer = @{ build = $next; file = $name; size = (Get-Item $setup).Length; sha256 = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower() }
    [System.IO.File]::WriteAllText((Join-Path $upd "ready.json"), ($offer | ConvertTo-Json -Compress))
    $probe = Get-ChildItem $InstallDir -File -Recurse |
        Where-Object { $_.Name -notmatch '^(MagiTranslator\.exe|unins)' -and $_.Length -lt 5MB } | Select-Object -First 1
    if (!$probe) { throw "Update test: no file to take away in $InstallDir" }
    function Wait-Back([string]$what) {
        for ($i = 0; $i -lt 180 -and !(Test-Path $probe.FullName); $i++) { Start-Sleep -Seconds 1 }
        if (!(Test-Path $probe.FullName)) {
            Get-ChildItem (Join-Path $env:LOCALAPPDATA "MagiTranslator\logs") -Filter *.log -ErrorAction SilentlyContinue | Get-Content -Tail 20
            throw "Update test ($what): the setup did not run ($($probe.Name) did not come back)"
        }
        # until the setup is done
        for ($i = 0; $i -lt 180 -and (Get-Process | Where-Object { $_.Name -like "MagiTranslator-Update-*" }); $i++) { Start-Sleep -Seconds 1 }
    }
    function Running { Get-Process -Name "MagiTranslator" -ErrorAction SilentlyContinue }

    # 1. at the start
    Remove-Item $probe.FullName -Force
    Remove-Item Env:MAGI_SMOKE_OUT -ErrorAction SilentlyContinue
    $first = Start-Process -FilePath $exe -PassThru
    if (!$first.WaitForExit(60000)) {
        Stop-Process -Id $first.Id -Force -ErrorAction SilentlyContinue
        throw "Update test (start): the app did not give way to the setup"
    }
    Wait-Back "start"
    for ($i = 0; $i -lt 60 -and !(Running); $i++) { Start-Sleep -Seconds 1 }
    $again = Running
    if (!$again) { throw "Update test (start): the setup did not start the app again" }
    if ((Get-Content (Join-Path $upd "start_tried") -Raw).Trim() -ne "$next") { throw "Update test (start): no mark of the try" }
    Write-Host "Update at the start: OK (setup ran in $InstallDir, app started again)"
    $summary += "- Update at the start (same setup as a newer build): OK"

    # 2. when the app is closed (the mark keeps this start from running the setup again)
    # without the models the app fetches them by itself, without a question
    $from = @((Join-Path $InstallDir "models"), (Join-Path $env:LOCALAPPDATA "MagiTranslator\models"))
    $got = 0
    for ($i = 0; $i -lt 60 -and $got -lt 20MB; $i++) {
        Start-Sleep -Seconds 1
        $got = [long](Get-ChildItem $from -File -Recurse -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "*.part" -or $_.Length -gt 5MB } | Measure-Object Length -Sum).Sum
    }
    if ($got -lt 20MB) {
        Get-ChildItem (Join-Path $env:LOCALAPPDATA "MagiTranslator\logs") -Filter *.log -ErrorAction SilentlyContinue | Get-Content -Tail 20
        throw "The app does not fetch its models by itself ($got bytes)"
    }
    Write-Host "Models fetched without a question: OK ($([math]::Round($got / 1MB)) MB so far)"
    $summary += "- Models fetched without a question: OK"
    $again = Running
    if (!$again) { throw "Update test (close): the app that was started again is gone" }
    Remove-Item $probe.FullName -Force
    foreach ($a in $again) {
        if ($a.MainWindowHandle -ne [IntPtr]::Zero) { [Magi.Win]::PostMessage($a.MainWindowHandle, 0x0010, [IntPtr]1, [IntPtr]::Zero) | Out-Null }
    }
    for ($i = 0; $i -lt 60 -and (Running); $i++) { Start-Sleep -Seconds 1 }
    if (Running) {
        Running | Stop-Process -Force -ErrorAction SilentlyContinue
        throw "Update test (close): the app did not close"
    }
    Wait-Back "close"
    Start-Sleep -Seconds 5
    if (Running) { Running | Stop-Process -Force; throw "Update test (close): the setup started the app, which only the start's setup may do" }
    Write-Host "Update when closed: OK"
    $summary += "- Update when the app is closed: OK"
    Remove-Item $upd -Recurse -Force -ErrorAction SilentlyContinue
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
