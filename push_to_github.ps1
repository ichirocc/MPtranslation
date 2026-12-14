$ErrorActionPreference = "Stop"
$RepoUrl = "https://github.com/ichirocc/MPtranslation.git"

if (!(Test-Path ".git")) {
    git init -b main
} else {
    git checkout -B main
}

$hasOrigin = (git remote) -contains "origin"
if ($hasOrigin) {
    git remote set-url origin $RepoUrl
} else {
    git remote add origin $RepoUrl
}

git add -A
git diff --cached --quiet
if ($LASTEXITCODE -ne 0) {
    git commit -m "Merge MagiTranslator Windows v11 (x64 AVX2)"
} else {
    Write-Host "No new changes to commit."
}

git push -u origin main
Write-Host "Done: pushed to $RepoUrl (branch: main)" -ForegroundColor Green
