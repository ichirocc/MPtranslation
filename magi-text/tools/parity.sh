#!/bin/sh
# The same lines (tools/corpus.py, about half a million) through the app's Java and through Rust: parity.sh.
# Prints what differs and fails on it. JDK 17 or later, Rust, Python 3; about 40 minutes on four cores.
# parity.sh 2 4: only the second of four parts of the lines (CI gives each part a machine of its own); all parts together
# are all the lines.
# The Java side runs as the app does with the setting rustTextCompare on (-Dmagi.compare, tools/jni-host): every rule that
# the app asks of the Rust is asked here too, by the fields the app's own code gives, and a difference there fails as well.
# Left out on purpose: 錠=viên for a counted tablet in ja -> vi (glossary.rs, from the Windows version; the app has it for Nepali only).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
android=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
java=$android/app/src/main/java
cp -r "$android/app/src/main/resources/." "$work/"
cp -r "$android/app/src/main/assets/jane/." "$work/jane/"
javac -nowarn -encoding UTF-8 -d "$work" -sourcepath "$java" "$here/Parity.java" \
    $(find "$java/nie/translator/rtranslator/jane" -name '*.java')
(cd "$here/.." && cargo build --release --locked --example parity)
(cd "$here/jni-host" && cargo build --release --locked)
app="-Dmagi.compare=1 -Dstderr.encoding=UTF-8 -Djava.library.path=$here/jni-host/target/release"
(cd "$android" && python3 "$here/corpus.py" "$work/in.tsv" "$work/flow.tsv")
part=${1:-1}
parts=${2:-1}
[ "$part" -ge 1 ] && [ "$part" -le "$parts" ]
for lines in in flow; do
    awk -v n="$parts" -v k="$((part - 1))" '(NR - 1) % n == k' "$work/$lines.tsv" > "$work/part.tsv"
    echo "$lines: $(wc -l < "$work/part.tsv") of $(wc -l < "$work/$lines.tsv") lines, part $part of $parts"
    mv "$work/part.tsv" "$work/$lines.tsv"
done

# compare <lines> [the user's files dir]: the lines through both sides
compare() {
    if [ $# -gt 1 ]; then
        mkdir -p "$work/merged"
        java $app -Dfile.encoding=UTF-8 -cp "$work" nie.translator.rtranslator.jane.Parity "$1" "$work/java.tsv" "$2" "$work/merged" 2> "$work/app"
        "$here/../target/release/examples/parity" "$1" "$work/rust.tsv" "$work/merged"
    else
        java $app -Dfile.encoding=UTF-8 -cp "$work" nie.translator.rtranslator.jane.Parity "$1" "$work/java.tsv" 2> "$work/app" &
        "$here/../target/release/examples/parity" "$1" "$work/rust.tsv"
        wait $!
    fi
    echo "$(wc -l < "$1") lines"
    diff "$work/java.tsv" "$work/rust.tsv" > "$work/diff" || true
    grep '^[<>]' "$work/diff" | grep -v '^. terms	ja	vi	.*錠' >> "$work/left" || true
    # the app's entry: "compared" with the counts must be there, a "differs" line (the kind, the text) must not
    grep '^compared' "$work/app" || { cat "$work/app"; echo "the app's entry was not compared" >> "$work/left"; }
    grep '^differs' "$work/app" | sed 's/^/the app'"'"'s entry /' >> "$work/left" || true
}
: > "$work/left"
compare "$work/in.tsv"

# the dictionaries as a user may have changed them in the settings: a row changed, removed, added, a spelling of
# another row, a pattern that cannot be read
mkdir -p "$work/user/user_dict/overlay"
row() { grep -v '^#' "$work/jane/$1.tsv" | sed -n "$2p"; }
{
    printf '+%s\n' "$(row asr_care_fix 1 | cut -f1)	直した言葉"
    printf -- '-%s\n' "$(row asr_care_fix 2 | cut -f1)" "$(row asr_care_fix 40 | cut -f1)"
    printf '+(食事)を(お願い)	$2$1\n+(壊れた	x\n+です。	でした。\n'
} > "$work/user/user_dict/overlay/asr_care_fix.tsv"
{
    printf '+%s	पानी	nước	-	-	-\n' "$(row hint_words 1 | cut -f1)"
    printf '+お茶|水|薬|利用者さん	चिया	trà	-	-	-\n+-	-	-	お水	पानी|औषधि	nước|thuốc\n'
} > "$work/user/user_dict/overlay/hint_words.tsv"
{
    printf -- '-%s\n' "$(row person_names 1 | cut -f1,2)" "$(grep '^vi	' "$work/jane/person_names.tsv" | head -1 | cut -f1,2)"
    printf '+%s	ナオシタ\n' "$(row person_names 3 | cut -f1,2)"
    printf '+ne	दाइ|काम	カム\n+ne-family	घर	ガル	word\n+vi	Ăn|Nước	アン\n+vi-family	Nhà	ニャー\n+vi-word	Nước uống	-\n'
} > "$work/user/user_dict/overlay/person_names.tsv"
{
    printf '+%s	直名\n' "$(row name_kanji 1 | cut -f1)"
    printf -- '-%s\n' "$(row name_kanji 2 | cut -f1)" "$(row name_kanji 30 | cut -f1)"
    printf '+テストダ	試田$1\n+タト	田戸	hira\n+ミドリカワ	緑川	kata\n'
} > "$work/user/user_dict/overlay/name_kanji.tsv"
printf '+%s	直所\n-%s\n+ケア	毛屋	hira\n' "$(row place_kanji 1 | cut -f1)" "$(row place_kanji 2 | cut -f1)" \
    > "$work/user/user_dict/overlay/place_kanji.tsv"
printf -- '-%s\n+(利用)者	$2$1\n+(壊れた	x\n+椅子(?=に)	いす$1\n' "$(row name_fix 1 | cut -f1)" > "$work/user/user_dict/overlay/name_fix.tsv"
printf -- '-name	ビクラム\n+name	さくら\n+care	歩行器\n+place	東京\n+other	x\n' > "$work/user/user_dict/overlay/asr_hint_words.tsv"
printf '+田中=デンチュウ\n-佐藤\n+利用者=リヨウシャ\n' > "$work/user/user_dict/overlay/surnames.tsv"
printf '+和子=ワコ\n-幸子\n+優=ユウ\n' > "$work/user/user_dict/overlay/given_names.tsv"
for table in terms_builtin_ja_ne terms_builtin_ne_ja terms_builtin_ja_vi terms_extra_ne_ja phrases_builtin phrases_ja_vi; do
    {
        printf '+%s	पानी nước 水\n' "$(row $table 1 | cut -f1)"
        printf -- '-%s\n' "$(row $table 2 | cut -f1)" "$(row $table 30 | cut -f1)"
        case $table in
            *_ne_ja) printf '+पानी	お湯\n+खान~	たべもの\n' ;;
            *) printf '+お茶	चिया trà (note)\n+痛いです。	पानी nước\n' ;;
        esac
    } > "$work/user/user_dict/overlay/$table.tsv"
done
grep '^heard\|^names\|^own\|^terms\|^book\|^surname' "$work/in.tsv" > "$work/changed.tsv"
compare "$work/changed.tsv" "$work/user"

# sentences the whole way to the model (Parity.java's flow): each rule is asked with what the rules before it wrote
java $app -Dfile.encoding=UTF-8 -cp "$work" nie.translator.rtranslator.jane.Parity "$work/flow.tsv" "$work/flow.out" 2> "$work/app"
echo "$(wc -l < "$work/flow.tsv") sentences the whole way"
grep '^compared' "$work/app" || { cat "$work/app"; echo "the app's entry was not compared" >> "$work/left"; }
grep '^differs' "$work/app" | sed 's/^/the app'"'"'s entry /' >> "$work/left" || true
# and once more with the Rust's answers used, as the setting rustText does: the same text for the model, read back
java -Dmagi.rust=1 -Djava.library.path="$here/jni-host/target/release" -Dfile.encoding=UTF-8 -cp "$work" \
    nie.translator.rtranslator.jane.Parity "$work/flow.tsv" "$work/flow.rust" 2> /dev/null
diff "$work/flow.out" "$work/flow.rust" | grep '^[<>]' | sed 's/^/with the Rust in use /' >> "$work/left" || true
cat "$work/left"
[ ! -s "$work/left" ]
