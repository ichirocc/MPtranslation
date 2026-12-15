param(
    [string]$ModelsDir = "models",
    [string]$Manifest = (Join-Path $PSScriptRoot "model_manifest.json"),
    # translation + asr-ja are required by the app; whisper enables the partner's microphone.
    [string[]]$Groups = @("translation", "asr-ja", "whisper")
)


# Downloads the models listed in model_manifest.json into $ModelsDir.
# Files already present with the right size and sha256 are skipped; partial
# downloads (*.part) are resumed. Works in Windows PowerShell 5.1 and pwsh 7.


$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12


function Get-Sha256([string]$Path) {
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}


function Test-ModelFile([string]$Path, $Entry) {
    if (!(Test-Path -LiteralPath $Path)) { return $false }
    if ((Get-Item -LiteralPath $Path).Length -ne [long]$Entry.size) { return $false }
    return (Get-Sha256 $Path) -eq $Entry.sha256.ToLowerInvariant()
}


function Save-ModelFile([string]$Path, $Entry) {
    $part = "$Path.part"
    $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            $have = if (Test-Path -LiteralPath $part) { (Get-Item -LiteralPath $part).Length } else { 0 }
            if ($have -gt [long]$Entry.size) { Remove-Item -LiteralPath $part -Force; $have = 0 }
            if ($have -eq [long]$Entry.size) {
                # Already complete (a run stopped before the move): resuming would get HTTP 416.
            } elseif ($curl) {
                # curl.exe ships with Windows 10+; -C - resumes a partial download.
                # --speed-limit/--speed-time: a connection stuck below 1 KB/s for 60 s fails and is retried.
                & $curl.Source -L --fail --silent --show-error --retry 5 --retry-delay 5 --connect-timeout 30 --speed-limit 1024 --speed-time 60 -C - -o $part $Entry.url
                if ($LASTEXITCODE -ne 0) { throw "curl exit $LASTEXITCODE" }
            } else {
                if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Force }
                Invoke-WebRequest -Uri $Entry.url -OutFile $part -UseBasicParsing
            }
            $len = (Get-Item -LiteralPath $part).Length
            if ($len -ne [long]$Entry.size) { throw "size $len, expected $($Entry.size)" }
            $hash = Get-Sha256 $part
            if ($hash -ne $Entry.sha256.ToLowerInvariant()) {
                Remove-Item -LiteralPath $part -Force
                throw "sha256 mismatch ($hash)"
            }
            Move-Item -LiteralPath $part -Destination $Path -Force
            return
        } catch {
            Write-Warning "  $($Entry.target): attempt $attempt failed: $($_.Exception.Message)"
            if ($attempt -eq 3) { throw "Download failed: $($Entry.url)" }
            Start-Sleep -Seconds 5
        }
    }
}


# whisper_tokens.txt ("token id" per line) from the HF tokenizer's vocab.json
# and added_tokens.json. Parsed with a regex: the vocab has keys that differ
# only in case, which ConvertFrom-Json rejects.
function Write-WhisperTokens([string]$VocabPath, [string]$AddedPath, [string]$OutPath) {
    $map = New-Object 'System.Collections.Generic.SortedDictionary[int,string]'
    $rx = [regex]'"((?:[^"\\]|\\.)*)"\s*:\s*(\d+)'
    foreach ($p in @($VocabPath, $AddedPath)) {
        $text = [System.IO.File]::ReadAllText($p, [System.Text.Encoding]::UTF8)
        foreach ($m in $rx.Matches($text)) {
            $map[[int]$m.Groups[2].Value] = [regex]::Unescape($m.Groups[1].Value)
        }
    }
    $sb = New-Object System.Text.StringBuilder
    foreach ($kv in $map.GetEnumerator()) { [void]$sb.Append($kv.Value).Append(' ').Append($kv.Key).Append("`n") }
    [System.IO.File]::WriteAllText($OutPath, $sb.ToString(), (New-Object System.Text.UTF8Encoding($false)))
}


$man = Get-Content -LiteralPath $Manifest -Raw -Encoding UTF8 | ConvertFrom-Json
New-Item -ItemType Directory -Path $ModelsDir -Force | Out-Null
$entries = @($man.files | Where-Object { $Groups -contains $_.group })
$totalMB = [math]::Round((($entries | Measure-Object -Property size -Sum).Sum) / 1MB)
Write-Host "Models: $($entries.Count) files, $totalMB MB in total -> $ModelsDir"


foreach ($e in $entries) {
    $dst = Join-Path $ModelsDir $e.target
    if (Test-ModelFile $dst $e) {
        Write-Host "  ok        $($e.target)"
        continue
    }
    Write-Host ("  download  {0} ({1} MB)" -f $e.target, [math]::Round($e.size / 1MB))
    Save-ModelFile $dst $e
}


$wt = $man.whisper_tokens
if ($wt -and ($Groups -contains "whisper")) {
    $v = Join-Path $ModelsDir $wt.vocab
    $a = Join-Path $ModelsDir $wt.added_tokens
    $o = Join-Path $ModelsDir $wt.target
    if ((Test-Path -LiteralPath $v) -and (Test-Path -LiteralPath $a)) {
        Write-WhisperTokens $v $a $o
        Write-Host "  generated $($wt.target)"
    }
}
Write-Host "Models ready."
