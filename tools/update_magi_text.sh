#!/bin/sh
# magi-text/ is a copy of MagiTranslator's magi-text/ at the commit in magi-text.rev (the phone repo is
# the source; the whole repo is about 2 GB, too big to fetch at every build). To take a newer one:
#   tools/update_magi_text.sh <commit>      (then cargo test in core-rs)
# The tables of the care words put right by their sound (core/data) come from the same commit.
# Without a commit it checks that the copy is the one of magi-text.rev (CI does this).
set -eu
cd "$(dirname "$0")/.."
rev=${1:-$(cat magi-text.rev)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git -C "$work" init -q
git -C "$work" remote add origin https://github.com/ichirocc/MagiTranslator
jane=app/src/main/resources/jane
tables="$jane/asr_katakana_guard.txt $jane/asr_sentence_terms.bin $jane/asr_sound_context.tsv
$jane/asr_sound_guard.txt $jane/asr_sound_terms.tsv $jane/sentence_end.tsv rtranslator-native/data/kanji_yomi.tsv"
git -C "$work" sparse-checkout set --no-cone /magi-text/ $tables
git -C "$work" fetch -q --depth 1 --filter=blob:none origin "$rev"
git -C "$work" checkout -q FETCH_HEAD
if [ $# -eq 0 ]; then
    for t in $tables; do cmp "$work/$t" "core/data/${t##*/}"; done
    diff -r -x target "$work/magi-text" magi-text && echo "magi-text is MagiTranslator $rev"
else
    rm -rf magi-text && cp -r "$work/magi-text" magi-text && rm -rf magi-text/target
    for t in $tables; do cp "$work/$t" core/data/; done
    git -C "$work" rev-parse HEAD > magi-text.rev
    echo "magi-text taken from MagiTranslator $(cat magi-text.rev)"
fi
