#!/bin/sh
# Takes the rule tables over from the Android app: sync_rules.sh <MagiTranslator checkout>
# (JDK 17 or later). Then: cargo test, and compare with Java (docs/android_sync.md).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$1" && pwd)
rules="$here/../../core-rs/src/rules"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
javac -nowarn -encoding UTF-8 -d "$work" \
    $(find "$android/app/src/main/java/nie/translator/rtranslator/jane" -name '*.java') "$here/DumpRules.java"
cp "$android/app/src/main/resources/jane/hint_words.tsv" "$android/app/src/main/resources/jane/ne_spelling.tsv" \
    "$android/app/src/main/resources/jane/person_names.tsv" "$rules/"
java -Dfile.encoding=UTF-8 -cp "$work:$android/app/src/main/resources" \
    nie.translator.rtranslator.jane.DumpRules "$rules" "$(git -C "$android" rev-parse --short=8 HEAD)"
