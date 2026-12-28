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
$summary = @("### Install smoke test", "", "- Silent per-user install: OK", "- MagiTranslator.exe --smoke: ``$line``")

# With the models bundled: the speed check (--bench), on the AVX2 path that
# PCs without AVX-512 take (the runner has AVX-512).
if ($line -match "whisper=1" -or $line -match "vietnamese=1") {
    $bench = Join-Path ([System.IO.Path]::GetTempPath()) "magi_bench.txt"
    if (Test-Path $bench) { Remove-Item $bench -Force }
    $env:MAGI_NO_AVX512 = "1"
    $env:MAGI_NN_KERNEL = "avx2"
    if ($env:MAGI_BENCH_NO_KEEP_TOO -eq "1") {
        # trial: the same check without the kept memory first, to compare
        $env:MAGI_NO_KEEP = "1"
        $b0 = Start-Process -FilePath $exe -ArgumentList @("--bench", "`"$bench`"") -PassThru
        if ($b0.WaitForExit(1800000) -and (Test-Path $bench)) { Write-Host (Get-Content $bench -Raw -Encoding utf8).Trim() }
        Remove-Item Env:MAGI_NO_KEEP -ErrorAction SilentlyContinue
        if (Test-Path $bench) { Remove-Item $bench -Force }
    }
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

Write-Host "Uninstalling ..."
$unins = Join-Path $InstallDir "unins000.exe"
if (Test-Path $unins) {
    $u = Start-Process -FilePath $unins -Wait -PassThru -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")
    if ($u.ExitCode -ne 0) { throw "Uninstall exited with code $($u.ExitCode)" }
    $summary += "- Silent uninstall: OK"
}
if ($env:GITHUB_STEP_SUMMARY) { $summary -join "`n" | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8 }
Write-Host "Smoke test passed" -ForegroundColor Green
