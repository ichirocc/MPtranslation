#!/usr/bin/env bash
set -euo pipefail
REPO_URL="https://github.com/ichirocc/MPtranslation.git"

if [ ! -d ".git" ]; then
  git init -b main
else
  git checkout -B main
fi

if git remote | grep -qx origin; then
  git remote set-url origin "$REPO_URL"
else
  git remote add origin "$REPO_URL"
fi

git add -A
if ! git diff --cached --quiet; then
  git commit -m "Merge MagiTranslator Windows v11 (x64 AVX2)"
fi

git push -u origin main
echo "Done: pushed to $REPO_URL (branch: main)"
