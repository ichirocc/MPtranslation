# magi-text

The text rules shared by the phone app and the Windows version (ichirocc/MPtranslation `core-rs`):
what is rewritten before and after the translation model, the glossary hints, the number and
negation checks. Pure Rust (fancy-regex, unicode-normalization).

- Began as the Windows version's copy of `app/src/main/java/nie/translator/rtranslator/jane`
  (MPtranslation main 93819ad, magi.565 + the narrowed `ONLY_HERE` of PR 332).
- `src/rules/*.tsv` are written from the Java by `tools/sync_rules.sh` while the Java is still
  the source.
- `use_table` gives a rule, name, glossary or phrase table as the user changed it in the app's settings
  (`DictOverlay`). Not here yet: the tables of `NameHints`.
- `tools/parity.sh` puts every text of the repository (about half a million lines) through both sides
  and fails on a difference; 錠=viên (ja -> vi, 2錠) is in the Rust's built-in glossary only
  (the lists the app gives through `given_terms` have it for Nepali, as the Java).
- The app's Java runs on Android, whose regular expressions are ICU's: `\d` and `\s` take every script's digits and
  every Unicode space (desktop Java: ASCII), a look-behind sees a whole UTF-16 pair. `src/check/jregex.rs` reads the
  patterns as Android does. `tools/parity_android.sh` (workflow `magi-text-android.yml`) runs Parity.java on an Android
  emulator against Rust, over the corpus and `tools/edge.py` (the same lines with such characters); `parity.sh` on
  desktop Java differs from Rust only on those characters.
- `src/rewrite/java_parity.tsv`, `src/check/java_parity.tsv`: the same lines through the Java
  (`tools/Parity.java`) and through Rust; `cargo test` fails on any difference. The kinds of
  Parity.java are the entry points the app will call through JNI.
- The Windows version uses this crate by a git dependency fixed to a commit.

## Changing a rule

While the Java is still the source (until the app's default is the Rust, issue 338):

1. Change the rule in the Java (`app/src/main/java/.../jane`, `app/src/main/resources/jane`), with its JUnit test.
2. `sh magi-text/tools/sync_rules.sh` writes the tables (`src/rules/*.tsv`, the glossaries, the phrases) again: a rule
   that lives in a table needs nothing more.
3. A rule written as code (ViNormalizer, NeNumberNormalizer, JaRequests, the checks ...) is changed by hand in the
   Rust file of the same name (`src/rewrite`, `src/check`, `src/prep`, `src/post`), with the same sentences in its test.
4. `sh magi-text/tools/parity.sh` (desktop Java, about 40 minutes; `parity.sh 1 20` takes a twentieth of the lines, CI runs four parts side by side) shows the lines that differ; the workflow
   "magi-text on Android" does the same against Android's Java on every pull request that touches a rule and fails on
   a difference. Sentences of a new rule belong in a JUnit test or a table, where `tools/corpus.py` finds them.
5. `\s` and `\d` are Unicode on the phone: a no-break or ideographic space is a space, ०-९ and ０-９ are digits.
   `tools/space_check.sh` (in CI) fails on spaces written as ASCII by hand; write `j::space`.
6. `tools/parity.sh` also runs the Java as the app does with the setting rustTextCompare on (`-Dmagi.compare`, the
   app's JNI entry built for the desktop in `tools/jni-host`): each rule is asked of the Rust by the fields the app's
   own code gives, and `MagiText` counts the differences. A new `MagiText.pick` / `test` call needs its kind in
   `src/parity.rs` and a line in `tools/Parity.java` that reaches it.
7. `tools/parity.sh` then takes whole sentences through the app's order (the kind `flow` of `tools/Parity.java`: the
   text for the model, the hints, the call), once comparing each rule and once with the Rust's answers in use
   (`-Dmagi.rust`, the setting rustText): the two outputs must be equal. Sentences of a direction go in
   `tools/sentences/<src>-<tgt>.tsv` (made-up sentences only).
8. `sh magi-text/tools/changed.sh [table ...]` lists the sentences whose text for the model, hints or call differ
   between `origin/main` and this checkout (`BASE=<ref>` for another commit). A table is lines of src, tgt, sentence;
   sentences that may not be in the repository are given this way and stay outside it.

## The way of a sentence (src/plamo)

`plamo` is jane/PlamoTranslator for Japanese and Nepali: the phrase book, the conversation, the examples, the prompts,
the second tries and the choice between the answers. The app keeps the conversation and gives it with each sentence
(jane/RustPlamo.java); the model, the clock and the high-accuracy mode are asked through one function.

`plamo::vi` is jane/JaViTranslator, Japanese and Vietnamese: a sentence without a conversation.

- The setting rustPlamo (always on) uses it; what it cannot take goes the Java's way.
- With rustTextCompare the Java's answer is used and the Rust goes the same way beside it by what the model answered the
  Java: the model does not run twice. Differences are counted under the kinds `plamo` and
  `plamo_vi`.
- A change to PlamoTranslator.java or JaViTranslator.java needs the same in `src/plamo/run.rs` or `vi.rs`; `sh magi-text/tools/plamo_parity.sh` runs
  made-up conversations through both and prints the first call, prompt or answer that differs.

## A photo in order (src/photo)

`photo` is the phone's PhotoLines, PhotoMarks, PhotoOrder and PhotoGrid: from the rows of the recogniser to the lines to
translate (tables row by row, vertical writing in its tiers, what was crossed out left out). PhotoPage.java is the one
door: `photo_page` for a page, `photo_cells` for its table, and jane/RustPhoto.java for the ruled lines of the picture.
`photo::fix`, `second` and `shapes` are PhotoFix, PhotoSecond and PhotoShapes: what is likely misread and offered to the
user (`photo_ask`, `photo_answer`, `photo_second`, `photo_shapes`, `photo_phrases`, `photo_doubtful`; PhotoRepair.java writes the fields).

- The setting rustPhoto (always on) uses it; what it cannot take goes the Java's way. With rustTextCompare both run and
  differences are counted under these kinds and `photo_grid`.
- A change to one of these Java files needs the same here; `sh magi-text/tools/photo_parity.sh` runs made-up photos
  through both. The Windows version has its own order (its recogniser gives other boxes) and does not use this module.
