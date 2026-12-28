# magi-text

The text rules shared by the phone app and the Windows version (ichirocc/MPtranslation `core-rs`):
what is rewritten before and after the translation model, the glossary hints, the number and
negation checks. Pure Rust (fancy-regex, unicode-normalization).

- Began as the Windows version's copy of `app/src/main/java/nie/translator/rtranslator/jane`
  (MPtranslation main 93819ad, magi.565 + the narrowed `ONLY_HERE` of PR 332).
- `src/rules/*.tsv` are written from the Java by `tools/sync_rules.sh` while the Java is still
  the source. One difference today: `JaRequests.ONLY_HERE` is already PR 332's form.
- `src/rewrite/java_parity.tsv`, `src/check/java_parity.tsv`: the same lines through the Java
  (`tools/Parity.java`) and through Rust; `cargo test` fails on any difference. The kinds of
  Parity.java are the entry points the app will call through JNI.
- The Windows version uses this crate by a git dependency fixed to a commit.
