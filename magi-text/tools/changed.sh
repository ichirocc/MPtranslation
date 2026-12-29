#!/bin/sh
# What a change of the rules does to the sentences: changed.sh [table ...]
# Every sentence of tools/corpus.py's flow lines (the pairs of the repository, tools/sentences/*.tsv, and the tables given
# here: lines of src, tgt, sentence, for sentences that may not be in the repository) is prepared for the translation
# model by the Java of origin/main and by the Java of this checkout. Prints the sentences whose text for the model, hints
# or call changed: "<" before, ">" after. No model runs; the translation of a changed line is read by whoever owns the rule.
# BASE=<ref> compares with another commit than origin/main.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
tables=""
for t in "$@"; do tables="$tables $(cd "$(dirname "$t")" && pwd)/$(basename "$t")"; done
work=$(mktemp -d)
trap 'git -C "$android" worktree remove -f "$work/base" 2>/dev/null || true; rm -rf "$work"' EXIT
git -C "$android" worktree add -f -q --detach "$work/base" "${BASE:-origin/main}"
(cd "$android" && python3 "$here/corpus.py" "$work/in.tsv" "$work/flow.tsv" $tables)
# the same sentences and the same Parity.java for both: only the rules differ
side() {
    mkdir -p "$work/$2"
    cp -r "$1/app/src/main/resources/." "$work/$2/"
    cp -r "$1/app/src/main/assets/jane/." "$work/$2/jane/"
    javac -nowarn -encoding UTF-8 -d "$work/$2" -sourcepath "$1/app/src/main/java" "$here/Parity.java" \
        $(find "$1/app/src/main/java/nie/translator/rtranslator/jane" -name '*.java')
    java -Dfile.encoding=UTF-8 -cp "$work/$2" nie.translator.rtranslator.jane.Parity "$work/flow.tsv" "$work/$2.tsv" 2> /dev/null
}
side "$work/base" before
side "$android" after
echo "$(wc -l < "$work/flow.tsv") sentences, changed: $(diff "$work/before.tsv" "$work/after.tsv" | grep -c '^>' || true)"
diff "$work/before.tsv" "$work/after.tsv" | grep '^[<>]' || true
