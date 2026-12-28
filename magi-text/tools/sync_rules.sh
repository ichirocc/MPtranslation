#!/bin/sh
# Writes magi-text/src/rules/*.tsv, the glossaries and the phrases from the app's Java rules (JDK 17 or later), while the Java is
# still the source: sync_rules.sh. Then cargo test (java_parity) and compare with Java via Parity.java.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
rules="$here/../src/rules"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
javac -nowarn -encoding UTF-8 -d "$work" \
    $(find "$android/app/src/main/java/nie/translator/rtranslator/jane" -name '*.java') "$here/DumpRules.java"
for table in hint_words ne_spelling asr_care_fix asr_care_context asr_context_fix care_frame_words person_names \
    name_kanji place_kanji name_fix asr_hint_words sentence_end; do
    cp "$android/app/src/main/resources/jane/$table.tsv" "$rules/"
done
cp "$android/app/src/main/resources/jane/surnames.txt" "$android/app/src/main/resources/jane/given_names.txt" "$rules/"
# the glossaries and phrases, under the names they have here
while read -r table here_as; do
    cp "$android/app/src/main/assets/jane/$table.tsv" "$here/../$here_as.tsv"
done <<TABLES
terms_builtin_ja_ne data/glossary_ja_ne
terms_builtin_ne_ja data/glossary_ne_ja
terms_builtin_ja_vi data/glossary_ja_vi
terms_extra_ne_ja data/glossary_ne_ja_extra
phrases_builtin src/phrases/builtin
phrases_ja_vi src/phrases/builtin_ja_vi
TABLES
java -Dfile.encoding=UTF-8 -cp "$work:$android/app/src/main/resources" \
    nie.translator.rtranslator.jane.DumpRules "$rules" "$(git -C "$android" rev-parse --short=8 HEAD)"
