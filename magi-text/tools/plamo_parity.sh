#!/bin/sh
# Made-up conversations through PlamoTranslator in Java and through src/plamo (tools/PlamoParity.java): the prompts, the
# calls, the answers and the notes after each sentence must be the same. Fails on a difference.
# plamo_parity.sh [conversations] [first seed]: about two minutes on four cores with 400 each.
# An odd seed: with JaBelowZero; a seed 4 above a multiple of 5: without the app's phrase book.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
java=$android/app/src/main/java
cp -r "$android/app/src/main/resources/." "$work/"
cp -r "$android/app/src/main/assets/jane/." "$work/jane/"
javac -nowarn -encoding UTF-8 -d "$work" -sourcepath "$java" "$here/PlamoParity.java" \
    $(find "$java/nie/translator/rtranslator/jane" -name '*.java')
(cd "$here/jni-host" && cargo build --release --locked)
(cd "$android" && python3 "$here/corpus.py" "$work/in.tsv" "$work/flow.tsv")
run() {
    java -Djava.library.path="$here/jni-host/target/release" -Dfile.encoding=UTF-8 -Dstdout.encoding=UTF-8 -cp "$work" \
        nie.translator.rtranslator.jane.PlamoParity "$work/in.tsv" "$1" "$2"
}
if [ $# -gt 0 ]; then
    run "$1" "${2:-0}"
else
    run 400 0
    run 400 10001
    run 100 20004
fi
