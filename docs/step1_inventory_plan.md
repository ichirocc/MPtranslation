# ステップ1：使用ファイルの全数調査、デコーダのボトルネック分析、全体計画

調査日：2026-12-17。対象：MPtranslation（Windows 版、main `ead6d19`）と、相互水平展開先の MagiTranslator（アンドロイド版、main `f9520f9c`）。

## 1. ファイルの全数

### 1.1 MPtranslation のリポジトリ：69 ファイル

プログラム本体はすべて Rust です（C / C++ / C# のファイルは 0 個）。

| 区分 | 数 | ファイル |
|---|---:|---|
| 画面（exe、`app-rs`） | 9 | `src/main.rs`（起動・コマンド）, `src/engine.rs`（コアの呼び出し）, `src/logic.rs`（表示用の文言・判定）, `src/models.rs`（モデルの取得と検証）, `src/net.rs`（WinHTTP）, `src/settings.rs`（設定）, `src/ui/mod.rs`（ウィンドウ・操作）, `src/ui/chat.rs`（吹き出しの描画）, `build.rs`（マニフェスト埋め込み） |
| コア：全体 | 15 | `lib.rs`（C ABI）, `runtime.rs`（スレッド・キュー・世代管理）, `capture.rs`（マイク）, `ring.rs`（ロックフリーのリングバッファ）, `vad.rs`（発話区間）, `fbank.rs`（log-mel）, `asr.rs`（音声認識の制御）, `script.rs`（Whisper の文字種フィルタ）, `refine.rs`（文脈校正）, `translator.rs`（翻訳の制御・履歴）, `glossary.rs`（用語集）, `text_util.rs`, `voice.rs`, `platform.rs`（コア数）, `team.rs`（計算用スレッドチーム） |
| コア：翻訳チェック（`check/`） | 9 | `mod.rs`, `ir.rs`, `ja.rs`, `ne.rs`, `numbers.rs`, `person.rs`, `traps.rs`, `jregex.rs`, `tests.rs` |
| コア：ニューラルネット（`nn/`） | 6 | `mod.rs`, `onnx.rs`（ONNX の重み読み込み）, `qgemm.rs`（int8 行列積：VNNI / AVX2 / 汎用）, `ops.rs`（LayerNorm・Softmax・GELU など）, `whisper.rs`（エンコーダ・デコーダ）, `parakeet.rs`（FastConformer・TDT） |
| コア：PLaMo（`plamo/`） | 6 | `mod.rs`, `model.rs`（順伝播）, `quant.rs`（Q4_K / Q6_K / Q8 の積）, `attn.rs`（f16 KV キャッシュ）, `gguf.rs`, `tokenizer.rs` |
| 開発用の計測・照合（`core-rs/examples`） | 4 | `asr_check.rs`, `nn_check.rs`, `plamo_bench.rs`, `plamo_check.rs` |
| exe に埋め込むデータ | 5 | `core/data/glossary_ja_ne.tsv`, `glossary_ne_ja.tsv`, `glossary_ne_ja_extra.tsv`, `glossary_ja_vi.tsv`, `model_manifest.json` |
| テスト用データ | 1 | `core-rs/src/check/java_parity.tsv` |
| C ABI の宣言 | 1 | `core/include/magi_core.h`（`magi_core.dll` として作る場合の宣言。exe のビルドでは使わない） |
| ビルド設定 | 6 | `Cargo.toml`×2, `Cargo.lock`×2, `rust-toolchain.toml`×2 |
| ビルド・インストーラ（実行時には使わない） | 4 | `build_all_in_one.ps1`, `installer/MagiTranslator.iss`, `installer/smoke_test.ps1`, `.github/workflows/build-windows.yml` |
| 文書ほか | 3 | `README.md`, `docs/spec_ja_context_refine.md`, `.gitignore` |

Rust のソースは 49 ファイル、約 2 万行です。

### 1.2 アプリが実行時に読むモデル：8 ファイル（2.32 GB）

| 用途 | ファイル | 大きさ |
|---|---|---:|
| 翻訳 | `plamo-3-translate-0.8b-Q4_K_M.gguf` | 573 MB |
| 日本語の認識（Parakeet） | `encoder.int8.onnx`, `decoder_joint.int8.onnx`, `tokens.txt` | 652 MB, 11.6 MB, 29 KB |
| ネパール語・ベトナム語の認識（Whisper large-v3-turbo） | `Whisper_encoder.onnx`, `Whisper_decoder.onnx`, `whisper_vocab.json`, `whisper_added_tokens.json` | 645 MB, 440 MB, 1.0 MB, 35 KB |

### 1.3 外部ライブラリ：45 クレート、1,849 ファイル、約 269 万行（すべて Rust）

Windows 向けビルドで実際にコンパイルされるものです。行数の 81% は Windows API の宣言（`windows` 693 ファイル・183 万行、`windows-sys` 249 ファイル・33 万行）です。
そのほかは `cpal`（マイク）、`fancy-regex` と `regex-automata`（翻訳チェックの正規表現）、`unicode-normalization`、`memmap2`（モデルの読み込み）、`serde` と `serde_json`、`sha2`（モデルの検証）、`embed-manifest`（ビルド時）と、それらの依存です。

Rust 以外の部品は、Visual C++ ランタイム（`vcruntime140.dll` など）だけが残っています。インストーラが `vc_redist.x64.exe` を同梱しています。

### 1.4 アンドロイド版（MagiTranslator）：9,535 ファイル

| 区分 | 数 |
|---|---:|
| Java（画面・サービス・制御） | 208 ファイル（約 4.6 万行）＋ Kotlin 10 |
| Rust（`rtranslator-native/src`：ONNX 実行、Whisper デコード、Parakeet、PLaMo、SentencePiece、fastText、Bergamot など） | 56 ファイル（約 2.1 万行）＋ 計測・照合 43 |
| Java から Rust を呼ぶ層（`rtranslator-native/java`） | 11 |
| リソース（res / assets / resources） | 165 |
| テスト（Java） | 66 |
| ビルドされていない旧 C++（`app/src/main/cpp`） | 8,606 |

重い計算はすでに Rust です。Java の画面とサービスは Android の仕組みの上で動くため、Rust にはしません（理由は 4 章）。

## 2. 処理時間の内訳（計測）

計測環境：このクラウド環境（Xeon 2.3 GHz・4 コア、AVX-512 VNNI、メモリ読み出し 50 GB/s）、4 スレッド。音声は FLEURS のネパール語 6 秒。Core i3 では全体に遅くなりますが、比率はおおむね同じ見込みです。

| 処理 | 時間 | 内訳 |
|---|---:|---|
| Whisper エンコーダ（ネパール語・ベトナム語） | 3.7〜4.7 秒 / 発話 | int8 行列積 1.7 秒、f32 の注意計算 1.65 秒（44%）、量子化 0.18 秒、GELU 0.13 秒。発話の長さにかかわらず 30 秒分を計算する |
| Whisper デコーダ | 14〜16 ms / トークン | 4 層 6〜8 ms、**f32 の出力層 7.7〜8.7 ms**（毎トークン 265 MB を読む） |
| PLaMo の入力処理（プリフィル） | 4.7 ms / トークン | |
| PLaMo の生成（デコード） | 18.7 ms / トークン | gate・up 6.0、down 4.5、**出力層 4.3（23%、語彙 107,520）**、qkv 1.6、wo 1.4、注意 0.16 ms。重み 477 MB / トークンを 25 GB/s で読んでおり、メモリ帯域（50 GB/s）の半分しか使っていない |
| Parakeet エンコーダ（日本語） | 0.17 秒 / 6 秒の音声 | |

ネパール語の 1 文（約 50 トークン）では、エンコーダ約 4 秒＋デコーダ約 0.8 秒です。翻訳 1 文（約 30 トークン）は約 0.6 秒です。

## 3. 全体計画

方針：認識結果と訳文を変えない高速化を先に行います。整数演算の並べ替えはビットまで一致させます。浮動小数点の計算順を変えるものと語彙を絞るものは、評価セットで結果が同じか差を測って報告します。1 項目ずつ CI を通して main に入れます。

| 順 | 対象 | 内容 | 結果への影響 | 見込み |
|---|---|---|---|---|
| A1 | PLaMo 出力層 | 出力語彙を出力言語に限る（アンドロイド版で実装済み、40 文の訳が一致） | 評価セットで一致を確認 | 生成 −23%（ja→ne） |
| A2 | PLaMo 生成 | 辞書から下書きを作る投機的デコード（REST、アンドロイド版で実装済み） | 貪欲デコードと完全に同一 | 1 回の計算で約 1.7 トークン |
| A3 | PLaMo 行列ベクトル積 | Q4_K / Q6_K × Q8 の積を AVX-512 VNNI・AVX-VNNI・AVX2 で組み直し、帯域の限界に近づける | ビット一致 | 生成 −20〜40% |
| A4 | Whisper デコーダ出力層 | int8 で候補を絞り、候補だけ f32 で正確に計算。選ばれるトークンは f32 と同一 | 選ぶトークンは同一 | デコーダ −40% |
| A5 | Whisper エンコーダ | 注意計算を行列積の形のタイル計算（FMA のマイクロカーネル）にする。int8 行列積のタイルも詰める | f32 の丸め程度の差（評価セットで確認） | エンコーダ −25〜40% |
| A6 | スレッド配分 | 認識と翻訳が同じコアを取り合わないようにする（アンドロイド版 magi.224 の方式を比較） | なし | 混雑時の待ち時間を短縮 |
| A7 | PLaMo 履歴 | 翻訳スレッドの空き時間に、方向ごとの次のプロンプトの先頭（履歴 3 件）をキャッシュへ計算しておく。新しい仕事が来たら層の切れ目で譲る | ビット一致（会話 14 文で確認） | 履歴が 3 件そろった後の翻訳：ja→ne 2.7〜3.7 秒 → 1.1〜1.7 秒、ne→ja 1.5〜1.9 秒 → 0.5〜0.9 秒（翻訳 2 スレッド） |
| B1 | 外部ランタイム | Visual C++ ランタイムを exe に静的リンクし、`vc_redist.x64.exe` をインストーラから外す | なし | Rust 以外の実行時部品が 0 になる |
| C1 | アンドロイド版へ | Whisper のネパール語で UTF-8 が壊れない制約（作業中） | 文字化けをなくす | |
| C2 | アンドロイド版へ | A4・A5 の方式を NEON で展開。A1〜A3 の Windows 側の結果を照合 | 同上 | |
| C3 | 双方 | 照合の方法（ハッシュでのビット一致確認、評価セット）をそろえる | | |

### 3.1 進み具合（2026-12-24）

- 入ったもの：A2（下書きの検証、`f233312`）、A3 の一部（Q6_K の AVX-512、Q4_K の SIMD）、A4（`ad04571`）、A5 の注意計算のタイル化、A7（`88f0435`）。
- A6（スレッド配分）：翻訳と聞き取りの両チームに全コアぶんのスレッドを持たせ、相手が休んでいる間は全コア、両方が動く間は半分ずつにした。結果はビット一致。Core i5（4 コア、AVX-512 なし）を想定し、このクラウド環境で AVX2 の経路に固定して測った値：

| 処理 | 前（半分＝2 スレッド） | 後（全コア＝4） |
|---|---:|---:|
| 翻訳の生成 | 39〜41 ms / 語 | 20〜25 ms / 語 |
| 日本語の聞き取り（FLEURS 20 文） | 25.5 秒 | 18.4 秒 |
| ネパール語の聞き取り（同 20 文） | 18.3 秒 | 11.3 秒 |
| ベトナム語の聞き取り（Whisper、同 20 文） | 344 秒 | 173 秒 |
| 聞き取りと翻訳を同時に | 翻訳 46 ms / 語、日本語 0.83 秒 | 翻訳 33 ms / 語、日本語 0.89 秒 |

- メモリ：日本語のモデル（ZIP）のパスを語彙ファイルとしても読んでいた（アプリは同じパスを 3 回渡す）。565 MB の ZIP を文字列の行に分けて持ち、常時約 1.0 GB、読み込み中は約 1.8 GB 多く使っていた。直した後の聞き取りのモデル 3 つ（日本語・ネパール語・Whisper）は常時 2.1 GB、読み込み中の最大 3.4 GB（前 3.1 GB / 5.2 GB、Linux で計測）。
- ベトナム語の聞き取りを Whisper large-v3-turbo から VietASR 68M（Zipformer のトランスデューサ、int8、Android 版と同じモデル）に替えた（`core-rs/src/nn/zipformer.rs`、`core-rs/src/vietnamese.rs`）。ONNX Runtime を使わない手書きの Rust で、行列積・畳み込み・注意をスレッドのチームで分けて計算する（スレッド数を変えても結果は同じ）。AVX2 の経路・4 スレッドで測った値：
  - FLEURS の 857 文（10,814 秒）：804 文が元のプログラム（sherpa-onnx）と同じ文字、語の違いは 26,298 語のうち 72（0.27%、多くは外国の名前）。参照文との語の誤り率は 10.70%（元のプログラム 10.68%）。全部で 130 秒（元のプログラム 161 秒）。違いは int8 に量子化するときの丸めの差で、各部分の計算は元のプログラムと 1e-6 まで一致する。
  - 同じ 100 文で Whisper と比べた語の誤り率：数字を含まない 73 文で VietASR 5.6%、Whisper 11.3%。数字を含む文も入れると 11.2% と 11.2%（VietASR は数字を言葉で書くため。翻訳の前に数字に直す）。
  - 1 文（11 秒）の聞き取りが 0.6 秒（Whisper は約 8.6 秒）、38 秒の文で 1.4 秒。メモリは約 150〜210 MB（Whisper は約 1.1 GB）。
  - ネパール語と VietASR の両方があるときは Whisper を読み込まない。
- LoRA（`personal_lora.gguf`）を入れると翻訳が 2〜3 倍遅くなっていた。LoRA の差分の計算だけが 1 コア・1 値ずつ（AVX2 なし）で、計算量は全体の 2% なのに時間は本体と同じくらいかかっていた。足し算の順番を変えずに、8 個の和を AVX2 で並べて進め、本体の行列積と同じタスクに乗せてコアに分けた。重みは f16 のまま持つ（読む量が半分。f16 にちょうど戻る値のときだけ）。logits はビット一致（`plamo_bench` に `MAGI_LORA` を足して確認）。AVX2・4 スレッド：

| LoRA あり | 前 | 後 | LoRA なし（参考） |
|---|---:|---:|---:|
| 生成 | 37〜44 ms / 語 | 20〜23 ms / 語 | 19〜21 ms / 語 |
| プロンプト | 14〜16 ms / トークン | 6.3〜6.9 ms / トークン | 5.3〜6.1 ms / トークン |

- 実物のパソコンでの値は、スタートメニューの「速さの測定」で測る（README）。

## 4. Rust にしないもの（理由）

- `build_all_in_one.ps1`、`MagiTranslator.iss`、`smoke_test.ps1`、CI の YAML：ビルドとインストーラ作成の手順で、アプリの実行には使いません。Inno Setup の設定は Inno Setup でしか読めません。
- アンドロイド版の Java の画面とサービス：Android の Activity・Service・権限・録音 API は Java/Kotlin から使う仕組みです。重い計算はすでに Rust にあります。
- アンドロイド版の `app/src/main/cpp`（8,606 ファイル）：ビルドされていない旧コードです。削除するかは別にご判断ください。
