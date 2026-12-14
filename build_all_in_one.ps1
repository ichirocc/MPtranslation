param(
    [string]$ModelsDir = "models",
    [string]$LlamaRef = "b13263",
    [string]$MiniaudioRef = "0.11.21",
    [string]$Generator = "",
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
    Set-Content -Path $miniaudioMarker -Value $MiniaudioRef -NoNewline
}
# 1.32+ is needed for the int8 Parakeet encoder (ConvInteger with int8 weights).
$ortVer = "1.32.0"
$ortVerFile = "third_party/onnxruntime/VERSION_NUMBER"
$ortOk = (Test-Path "third_party/onnxruntime/lib/onnxruntime.dll") -and (Test-Path $ortVerFile) -and ((Get-Content $ortVerFile -Raw).Trim() -eq $ortVer)
if (!$ortOk) {
    Write-Host "[1/6] Downloading ONNX Runtime $ortVer..."
    Download-Checked -Uri "https://github.com/microsoft/onnxruntime/releases/download/v$ortVer/onnxruntime-win-x64-$ortVer.zip" -OutFile "ort.zip" -MinBytes 1MB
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
Get-ChildItem -Path "dist" -Filter "MagiTranslator-AllInOne-Setup-x64*" -File | Remove-Item -Force
$totalPackageBytes = ((Get-ChildItem -Path $distFull -Recurse -File | Measure-Object -Property Length -Sum).Sum) + (Get-Item "dist/prereq/vc_redist.x64.exe").Length
$iscc = @(
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if ($iscc) {
    if ($totalPackageBytes -gt 1800MB) {
        Invoke-Checked { & $iscc "/DDISK_SPAN=1" "installer/MagiTranslator.iss" } "ISCC build failed"
        Write-Host "`nDone (Disk Spanning enabled for >1.8GB package)!" -ForegroundColor Green
        Get-ChildItem -Path "dist" -Filter "MagiTranslator-AllInOne-Setup-x64*" | ForEach-Object { Write-Host "  Installer : dist/$($_.Name)" }
    } else {
        Invoke-Checked { & $iscc "installer/MagiTranslator.iss" } "ISCC build failed"
        Write-Host "`nDone!" -ForegroundColor Green
        Write-Host "  Installer : dist/MagiTranslator-AllInOne-Setup-x64.exe"
    }
    Write-Host "  Portable  : $zipPath"
} else {
    Write-Warning "Inno Setup 6 (ISCC.exe) not found. Portable ZIP created at: $zipPath"
}