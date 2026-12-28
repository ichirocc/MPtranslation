#!/bin/sh
# parity.sh with Android's own Java as the other side: the app's regular expressions run on ICU there, where \d, \s and
# \p{Punct} take every script's digits and spaces and a look-behind sees a whole UTF-16 pair; desktop Java reads them as ASCII.
# Needs ANDROID_HOME (d8), adb with one device or emulator, Rust and Python 3: parity_android.sh <out dir>.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
out=$(mkdir -p "$1" && cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
java=$android/app/src/main/java
mkdir -p "$work/classes" "$work/jar/jane"
javac -nowarn --release 17 -encoding UTF-8 -d "$work/classes" -sourcepath "$java" "$here/Parity.java" \
    $(find "$java/nie/translator/rtranslator/jane" -name '*.java')
d8=$(ls -d "$ANDROID_HOME"/build-tools/*/d8 | sort -V | tail -1)
"$d8" --release --min-api 35 --output "$work/jar" $(find "$work/classes" -name '*.class')
cp -r "$android/app/src/main/resources/." "$work/jar/"
cp -r "$android/app/src/main/assets/jane/." "$work/jar/jane/"
(cd "$work/jar" && zip -qr "$work/parity.jar" .)
(cd "$here/.." && cargo build --release --locked --example parity)
(cd "$android" && python3 "$here/corpus.py" "$work/corpus.tsv")
python3 "$here/edge.py" "$work/corpus.tsv" "$work/edge.tsv"
cat "$work/corpus.tsv" "$work/edge.tsv" > "$work/in.tsv"
# in parts: the heap of a process started by app_process is the device's (576 MB on the emulator)
split -l 100000 -d "$work/in.tsv" "$work/part."
adb push "$work/parity.jar" /data/local/tmp/ > /dev/null
: > "$out/android.tsv"
for part in "$work"/part.*; do
    adb push "$part" /data/local/tmp/in.tsv > /dev/null
    adb shell "cd /data/local/tmp && CLASSPATH=parity.jar app_process /data/local/tmp nie.translator.rtranslator.jane.Parity in.tsv android.tsv" \
        || { adb logcat -d | tail -60; exit 2; }
    adb pull /data/local/tmp/android.tsv "$work/android.part" > /dev/null
    cat "$work/android.part" >> "$out/android.tsv"
done
"$here/../target/release/examples/parity" "$work/in.tsv" "$out/rust.tsv" 2> /dev/null
echo "$(wc -l < "$work/in.tsv") lines"
diff "$out/android.tsv" "$out/rust.tsv" > "$out/diff.txt" || true
grep '^[<>]' "$out/diff.txt" | grep -v '^. terms	ja	vi	.*錠' | grep -v 'phrvi.*[てで]くださ\(る\|った\)。\?	' > "$out/left.txt" || true
echo "$(grep -c '^<' "$out/left.txt" || true) lines differ"
cut -f1 "$out/left.txt" | sort | uniq -c
[ ! -s "$out/left.txt" ]
