# Android 版（MagiTranslator）との同期

最後の同期：2026-12-24、Android 版 `2d56c926`（magi.453）。その前は `ea963a57`（magi.441）、 `4f3df1ee`（magi.440）、`39546333`（magi.393）。

## 手順

1. 規則の表を書き出す：`tools/android/sync_rules.sh <MagiTranslator のチェックアウト>`（JDK 17 以降）
2. 用語集と定型文を写す：`terms_builtin_ja_ne.tsv` → `core/data/glossary_ja_ne.tsv`、`terms_extra_ne_ja.tsv` → `core/data/glossary_ne_ja_extra.tsv`、`phrases_builtin.tsv` → `core-rs/src/phrases/builtin.tsv`、`phrases_ja_vi.tsv` → `core-rs/src/phrases/builtin_ja_vi.tsv`（この版の見出しのコメントは残す）
3. Java のコードの変更を読む：`git diff <前回の同期> HEAD -- app/src/main/java/nie/translator/rtranslator/jane`
4. 同じ行を Java（`tools/android/Parity.java`）と Rust（`prep_tsv`・`check_tsv`）に通し、差がないことを確かめる
5. モデルに渡す文が変わる規則は、この版のモデルで測ってから入れる（`tools/eval/rules.py`）。Android 版のモデルは介護用に調整済みで、この版は公開モデルのまま

`Parity.java` は、定型文帳を引く種類（`book`・`vibook`）を使うときだけ `-Dassets=<MagiTranslator>/app/src/main/assets/jane` が要ります。`sync_rules.sh` は人名の表（`person_names.tsv`）も写します。

Java と Rust の正規表現の違いは `core-rs/src/check/jregex.rs` で吸収します。写したパターンがすべて読めることは、試験 `every_pattern_compiles`・`every_copied_pattern_compiles` が確かめます。

## この版に入れていないもの

| Android 版 | 理由 |
|---|---|
| HintSkip（用語集の一部を渡さない） | 日→ネ 80 文で差なし、ネ→日 21 文で良 6・悪 0 と小さい差だけ。`Rules::hint_skip` で試せる |
| NumberRepair・JaBelowZero・CountingNumbers.followNe | Android 版でも既定でオフ |
| 長い発話を先に 1 文ずつ訳す（longTurn） | スマホの待ち時間のための変更。この版では未測定 |
| 聞き取った音からの用語の直し（sound_repair、`asr_sound_*`） | 音声認識側の変更。未検討 |
| magi.454 以降（訳し直しを重大な問題 1 つのときだけにする、など） | 次の同期で取り込む |
| 画面・設定・端末の処理 | Android 専用 |

## この版から Android 版へ

例文は日本語→ネパール語だけ、否定の依頼の検査と修復、薬の剤形の用語は、すでに Android 版に入っています。`own.tsv` にあった短い定型文 5 行（大丈夫ですか、痛いですか、お水、トイレ、पानी।）は Android 版の PR 153 で `phrases_builtin.tsv` に移しました。今、残りはありません。

## 両方の版に残っていること

- 「एक」を言わない百の端数は、数字のとき（सय १८）だけ 118 になります。言葉のとき（सय अठार）は直りません。直すなら Android 版の `NeNumberNormalizer` が先です。
