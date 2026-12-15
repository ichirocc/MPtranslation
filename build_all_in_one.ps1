param(
    [string]$ModelsDir = "models",
    [string]$LlamaRef = "b13263",
    [string]$MiniaudioRef = "0.11.21",
    [string]$Generator = "",
    # Version shown by the installer and in INSTALL.txt.
    [string]$AppVersion = "3.1.0",
    [switch]$AllowIncompleteModels,
    # Do not download models (download_models.ps1); use whatever is in $ModelsDir.
    [switch]$SkipModelDownload,
    [switch]$CleanBuild
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

function Invoke-Checked {
    param([scriptblock]$Cmd, [string]$ErrMsg)
    & $Cmd
    if ($LASTEXITCODE -ne 0) { throw "$ErrMsg (exit=$LASTEXITCODE)" }
}

function Download-Checked {
    param([string]$Uri, [string]$OutFile, [long]$MinBytes)
    $tmp = "$OutFile.tmp"
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            if (Test-Path $tmp) { Remove-Item $tmp -Force }
            Invoke-WebRequest -Uri $Uri -OutFile $tmp -UseBasicParsing
            if ((Test-Path $tmp) -and (Get-Item $tmp).Length -ge $MinBytes) {
                Move-Item $tmp $OutFile -Force
                return
            }
        } catch {
            if ($attempt -eq 3) { throw }
        }
        Start-Sleep -Seconds 3
    }
    if (Test-Path $tmp) { Remove-Item $tmp -Force }
    throw "Download failed or too small: $Uri"
}

Write-Host "=== MagiTranslator All-in-One Build & Package ===" -ForegroundColor Cyan


New-Item -ItemType Directory -Path "third_party", "dist/prereq", $ModelsDir -Force | Out-Null

$distFull = [System.IO.Path]::GetFullPath((Join-Path (Get-Location) "dist/MagiTranslator"))
$distPrefix = $distFull.TrimEnd('\', '/') + '\'
$modelsFull = if (Test-Path $ModelsDir) { [System.IO.Path]::GetFullPath((Resolve-Path $ModelsDir).Path) } else { "" }
if ($modelsFull) {
    $modelsPrefix = $modelsFull.TrimEnd('\', '/') + '\'
    if ($modelsPrefix.StartsWith($distPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "ModelsDir cannot be inside dist/MagiTranslator"
    }
}

$llamaOk = (Test-Path "third_party/llama.cpp/.git") -and (Test-Path "third_party/llama.cpp/CMakeLists.txt")
if ($llamaOk -and $LlamaRef) {
    $curTag = (& git -C third_party/llama.cpp describe --tags --exact-match 2>$null)
    if ($curTag -ne $LlamaRef) { $llamaOk = $false }
}
if (!$llamaOk) {
    if (Test-Path "third_party/llama.cpp") { Remove-Item "third_party/llama.cpp" -Recurse -Force }
    Write-Host "[1/6] Cloning llama.cpp ($LlamaRef)..."
    if ($LlamaRef) {
        Invoke-Checked { git clone --depth 1 --branch $LlamaRef https://github.com/ggml-org/llama.cpp third_party/llama.cpp } "llama.cpp clone failed"
    } else {
        Invoke-Checked { git clone --depth 1 https://github.com/ggml-org/llama.cpp third_party/llama.cpp } "llama.cpp clone failed"
    }
}

# No.47: pin miniaudio.h to a release tag instead of floating master.
$miniaudioMarker = "third_party/miniaudio/.ref"
$curMaRef = if (Test-Path $miniaudioMarker) { (Get-Content $miniaudioMarker -Raw).Trim() } else { "" }
if (!(Test-Path "third_party/miniaudio/miniaudio.h") -or $curMaRef -ne $MiniaudioRef) {
    Write-Host "[1/6] Downloading miniaudio.h ($MiniaudioRef)..."
    New-Item -ItemType Directory -Path "third_party/miniaudio" -Force | Out-Null
    Download-Checked -Uri "https://raw.githubusercontent.com/mackron/miniaudio/$MiniaudioRef/miniaudio.h" -OutFile "third_party/miniaudio/miniaudio.h" -MinBytes 100KB
    if ($MiniaudioRef -eq "0.11.21") {
        $maSha = "6b2029714f8634c4d7c70cc042f45074e0565766113fc064f20cd27c986be9c9"
        $gotSha = (Get-FileHash -Algorithm SHA256 "third_party/miniaudio/miniaudio.h").Hash.ToLowerInvariant()
        if ($gotSha -ne $maSha) { Remove-Item "third_party/miniaudio/miniaudio.h" -Force; throw "miniaudio.h sha256 mismatch ($gotSha)" }
    }
    Set-Content -Path $miniaudioMarker -Value $MiniaudioRef -NoNewline
}
# 1.32+ is needed for the int8 Parakeet encoder (ConvInteger with int8 weights).
$ortVer = "1.32.0"
$ortVerFile = "third_party/onnxruntime/VERSION_NUMBER"
$ortOk = (Test-Path "third_party/onnxruntime/lib/onnxruntime.dll") -and (Test-Path $ortVerFile) -and ((Get-Content $ortVerFile -Raw).Trim() -eq $ortVer)
if (!$ortOk) {
    Write-Host "[1/6] Downloading ONNX Runtime $ortVer..."
    Download-Checked -Uri "https://github.com/microsoft/onnxruntime/releases/download/v$ortVer/onnxruntime-win-x64-$ortVer.zip" -OutFile "ort.zip" -MinBytes 1MB
    # Pinned hash: a changed or corrupted archive stops the build.
    $ortSha = "aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127"
    $gotSha = (Get-FileHash -Algorithm SHA256 "ort.zip").Hash.ToLowerInvariant()
    if ($gotSha -ne $ortSha) { Remove-Item "ort.zip" -Force; throw "ONNX Runtime archive sha256 mismatch ($gotSha)" }
    Expand-Archive -Path "ort.zip" -DestinationPath "third_party" -Force
    if (Test-Path "third_party/onnxruntime") { Remove-Item "third_party/onnxruntime" -Recurse -Force }
    Rename-Item "third_party/onnxruntime-win-x64-$ortVer" "onnxruntime"
    Remove-Item "ort.zip" -Force
}
if (!(Test-Path "dist/prereq/vc_redist.x64.exe") -or (Get-Item "dist/prereq/vc_redist.x64.exe").Length -lt 1MB) {
    Write-Host "[1/6] Downloading vc_redist.x64.exe..."
    Download-Checked -Uri "https://aka.ms/vs/17/release/vc_redist.x64.exe" -OutFile "dist/prereq/vc_redist.x64.exe" -MinBytes 1MB
}


if (!$SkipModelDownload) {
    Write-Host "[1/6] Downloading models (model_manifest.json)..."
    & (Join-Path $PSScriptRoot "download_models.ps1") -ModelsDir $ModelsDir
}


$reqSpecs = @{
    "plamo-3-translate-0.8b-Q4_K_M.gguf" = 100MB
    "encoder.int8.onnx"                  = 10MB
    "decoder_joint.int8.onnx"            = 1MB
    "tokens.txt"                         = 1KB
}
$missing = @()
foreach ($k in $reqSpecs.Keys) {
    $p = Join-Path $ModelsDir $k
    if (!(Test-Path $p) -or (Get-Item $p).Length -lt $reqSpecs[$k]) { $missing += $k }
}
if ($missing.Count -gt 0 -and !$AllowIncompleteModels) {
    throw "Required models missing or invalid in '$ModelsDir': $($missing -join ', '). Use -AllowIncompleteModels for code-only build."
}

Write-Host "[2/6] Building magi_core.dll (x64 AVX2)..."
if ($CleanBuild -and (Test-Path "build")) { Remove-Item "build" -Recurse -Force }
if (Test-Path "build/CMakeCache.txt") {
    $cacheTime = (Get-Item "build/CMakeCache.txt").LastWriteTime
    $invalidate = (Get-Item "CMakeLists.txt").LastWriteTime -gt $cacheTime
    # No.48: also clear build cache when switching CMake generator.
    if ($Generator) {
        $genLine = Select-String -Path "build/CMakeCache.txt" -Pattern "^CMAKE_GENERATOR:INTERNAL=(.+)$" | Select-Object -First 1
        if ($genLine -and $genLine.Matches.Groups[1].Value.Trim() -ne $Generator) {
            $invalidate = $true
        }
    }
    if ($invalidate) { Remove-Item "build" -Recurse -Force }
}
if ($Generator) {
    Invoke-Checked { cmake -B build -G $Generator -A x64 } "CMake configure failed"
} else {
    Invoke-Checked { cmake -B build -A x64 } "CMake configure failed"
}
Invoke-Checked { cmake --build build --config Release --target magi_core } "CMake build failed"

Write-Host "[3/6] Publishing MagiTranslator.Win..."
if (Test-Path "dist/MagiTranslator") { Remove-Item "dist/MagiTranslator" -Recurse -Force }
Invoke-Checked { dotnet publish ui/MagiTranslator.Win.csproj -c Release -r win-x64 --self-contained -o dist/MagiTranslator } "dotnet publish failed"
Copy-Item "build/Release/magi_core.dll" "dist/MagiTranslator/" -Force
Copy-Item "build/Release/onnxruntime.dll" "dist/MagiTranslator/" -Force

# App-local Visual C++ runtime (CRT + OpenMP used by ggml), so a per-user
# install without admin rights still starts when vc_redist is not installed.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$crtCopied = 0
if (Test-Path $vswhere) {
    $vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($vsPath) {
        $redistRoot = Join-Path $vsPath "VC\Redist\MSVC"
        $redistVer = Get-ChildItem $redistRoot -Directory -ErrorAction SilentlyContinue |
            Where-Object { Test-Path (Join-Path $_.FullName "x64") } |
            Sort-Object { try { [version]$_.Name } catch { [version]"0.0" } } -Descending | Select-Object -First 1
        if ($redistVer) {
            Get-ChildItem (Join-Path $redistVer.FullName "x64") -Directory |
                Where-Object { $_.Name -like "Microsoft.VC*.CRT" -or $_.Name -like "Microsoft.VC*.OpenMP" } |
                ForEach-Object { Get-ChildItem $_.FullName -Filter *.dll } |
                ForEach-Object { Copy-Item $_.FullName "dist/MagiTranslator/" -Force; $crtCopied++ }
        }
    }
}
if ($crtCopied -eq 0) { Write-Warning "Visual C++ runtime DLLs not found; the installer's vc_redist step is then required." }
else { Write-Host "  App-local VC++ runtime: $crtCopied DLLs" }

Write-Host "[4/6] Bundling models from '$ModelsDir'..."
$destModels = "dist/MagiTranslator/models"
New-Item -ItemType Directory -Path $destModels -Force | Out-Null
if ($modelsFull) {
    $allowedExt = @(".gguf", ".onnx", ".onnx_data", ".data", ".bin", ".txt", ".json", ".model", ".vocab")
    Get-ChildItem -Path $modelsFull -Recurse -File | Where-Object {
        ($allowedExt -contains $_.Extension.ToLowerInvariant()) -or $_.Name.ToLowerInvariant().EndsWith(".onnx.data")
    } | ForEach-Object {
        $rel = $_.FullName.Substring($modelsFull.Length).TrimStart('\', '/')
        $target = Join-Path $destModels $rel
        $tdir = Split-Path -Parent $target
        if ($tdir -and !(Test-Path $tdir)) { New-Item -ItemType Directory -Path $tdir -Force | Out-Null }
        Copy-Item $_.FullName $target -Force
    }
}

Write-Host "[5/6] Creating Portable ZIP..."
$zipPath = [System.IO.Path]::GetFullPath((Join-Path (Get-Location) "dist/MagiTranslator-Win-x64-AllInOne-Portable.zip"))
if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($distFull, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $false)

Write-Host "[6/6] Building Inno Setup All-in-One Installer..."
$setupDir = "dist/setup"
if (Test-Path $setupDir) { Remove-Item $setupDir -Recurse -Force }
New-Item -ItemType Directory -Path $setupDir -Force | Out-Null
$totalPackageBytes = ((Get-ChildItem -Path $distFull -Recurse -File | Measure-Object -Property Length -Sum).Sum) + (Get-Item "dist/prereq/vc_redist.x64.exe").Length
$hasModels = Test-Path (Join-Path $distFull "models/plamo-3-translate-0.8b-Q4_K_M.gguf")
$iscc = @(
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if ($iscc) {
    $isccArgs = @("/DAppVer=$AppVersion")
    if ($totalPackageBytes -gt 1800MB) { $isccArgs += "/DDISK_SPAN=1" }
    Invoke-Checked { & $iscc @isccArgs "installer/MagiTranslator.iss" } "ISCC build failed"

    # Install notes and checksums next to the setup files.
    $setupFiles = Get-ChildItem -Path $setupDir -File | Sort-Object Name
    $modelNote = if ($hasModels) {
        "モデル同梱版です。インストール後はインターネット接続なしで使えます。"
    } else {
        "モデルは同梱していません。初回起動時に自動ダウンロードします（約2.3GB、インターネット接続が必要）。"
    }
    $spanNote = if ($setupFiles.Count -gt 1) {
        "`r`n※ .exe と .bin ファイルは必ず同じフォルダに置いてから .exe を実行してください。"
    } else { "" }
    $install = @"
MagiTranslator $AppVersion  Windows 11 (64bit) セットアップ

[動作環境]
- Windows 11 64bit（x64）
- AVX2 対応 CPU（Intel 第4世代 Core 以降 / AMD Ryzen 以降）
- メモリ 8GB 以上、空きディスク 6GB 以上

[インストール手順]
1. このフォルダのファイルをすべて同じフォルダに置きます。$spanNote
2. MagiTranslator-AllInOne-Setup-x64.exe を実行します。
   「Windows によって PC が保護されました」と表示された場合は、
   「詳細情報」→「実行」を選びます（コード署名をしていないためです）。
3. 「すべてのユーザー」（管理者）か「自分のみ」を選んでインストールします。
4. スタートメニューの MagiTranslator から起動します。

[モデル]
$modelNote

[アンインストール]
設定 → アプリ → インストールされているアプリ → MagiTranslator → アンインストール

[ファイルの確認]
SHA256SUMS.txt に各ファイルの SHA-256 を記載しています。
PowerShell: Get-FileHash .\MagiTranslator-AllInOne-Setup-x64.exe
"@
    [System.IO.File]::WriteAllText((Join-Path $setupDir "INSTALL.txt"), $install.Replace("`r`n", "`n").Replace("`n", "`r`n"), [System.Text.UTF8Encoding]::new($true))
    $sums = $setupFiles | ForEach-Object { "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant())  $($_.Name)" }
    [System.IO.File]::WriteAllLines((Join-Path $setupDir "SHA256SUMS.txt"), $sums, [System.Text.UTF8Encoding]::new($false))

    Write-Host "`nDone!" -ForegroundColor Green
    Get-ChildItem -Path $setupDir -File | ForEach-Object { Write-Host ("  Setup     : {0} ({1:N0} MB)" -f $_.FullName, ($_.Length / 1MB)) }
    Write-Host "  Portable  : $zipPath"
} else {
    Write-Warning "Inno Setup 6 (ISCC.exe) not found. Portable ZIP created at: $zipPath"
}
