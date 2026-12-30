#!/bin/sh
# Made-up photos through PhotoPage in Java and through src/photo (tools/PhotoParity.java): the ruled lines, the order, what
# the writer crossed out, the text and what is offered as misread must be the same. Fails on a difference. photo_parity.sh [pages] [first seed]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
java=$android/app/src/main/java
javac -nowarn -encoding UTF-8 -d "$work" -sourcepath "$java" "$here/PhotoParity.java"
(cd "$here/jni-host" && cargo build --release --locked)
cp -r "$android/app/src/main/resources/." "$work/"
run() {
    java -Djava.library.path="$here/jni-host/target/release" -Dfile.encoding=UTF-8 -Dstdout.encoding=UTF-8 -cp "$work" \
        nie.translator.rtranslator.voice_translation._text_translation.PhotoParity "$1" "$2"
}
if [ $# -gt 0 ]; then
    run "$1" "${2:-0}"
    exit
fi
# a minute on four cores
for seed in 0 100000 200000 300000; do
    (run 1500 $seed >"$work/$seed.txt" 2>&1 || touch "$work/failed") &
done
wait
cat "$work"/*00.txt "$work/0.txt"
[ ! -e "$work/failed" ]
