#!/bin/sh
# Writes magi-text/src/rules/*.tsv from the app's Java rules (JDK 17 or later), while the Java is
# still the source: sync_rules.sh. Then cargo test (java_parity) and compare with Java via Parity.java.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
rules="$here/../src/rules"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
javac -nowarn -encoding UTF-8 -d "$work" \
    $(find "$android/app/src/main/java/nie/translator/rtranslator/jane" -name '*.java') "$here/DumpRules.java"
cp "$android/app/src/main/resources/jane/hint_words.tsv" "$android/app/src/main/resources/jane/ne_spelling.tsv" "$rules/"
java -Dfile.encoding=UTF-8 -cp "$work:$android/app/src/main/resources" \
    nie.translator.rtranslator.jane.DumpRules "$rules" "$(git -C "$android" rev-parse --short=8 HEAD)"
