# MagiTranslator Windows (x64)


介護現場向けのオフライン音声・テキスト翻訳アプリ（Windows 11 x64 / Intel Core i3 第9世代以降を推奨、AVX2 のない CPU でも動作（低速） / RAM 8GB）。


## 対応言語
- 日本語 ↔ ネパール語 (`ja` ↔ `ne`)
- 日本語 ↔ ベトナム語 (`ja` ↔ `vi`)


## モデルと外部ライブラリ（自動取得）
モデルは `model_manifest.json` に記載した URL（リビジョン固定）から自動で取得し、サイズと SHA-256 を検証します。

| ファイル (`models/`) | 取得元 | サイズ | ライセンス |
|---|---|---|---|
| `plamo-3-translate-0.8b-Q4_K_M.gguf`（翻訳・必須） | [pfnet/plamo-3-translate-0.8b-GGUF](https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF) | 573 MB | PLaMo Community License |
| `encoder.int8.onnx`, `decoder_joint.int8.onnx`, `tokens.txt`（日本語音声認識・必須） | [OpenVoiceOS-Model-Exports/nvidia-parakeet-tdt_ctc-0.6b-ja-onnx](https://huggingface.co/OpenVoiceOS-Model-Exports/nvidia-parakeet-tdt_ctc-0.6b-ja-onnx)（[nvidia/parakeet-tdt_ctc-0.6b-ja](https://huggingface.co/nvidia/parakeet-tdt_ctc-0.6b-ja) の ONNX 版） | 664 MB | CC-BY-4.0 |
| `Parakeet_ne_v1.zip`（ネパール語音声認識・任意） | [ichirocc/ColabMagi の parakeet-ne-v1](https://github.com/ichirocc/ColabMagi/releases/tag/parakeet-ne-v1)（AI4Bharat の [IndicConformer](https://github.com/AI4Bharat/IndicConformerASR) を介護の言葉で学習し直したもの。MagiTranslator〈Android 版〉と同じファイル） | 153 MB | MIT |
| `Whisper_encoder.onnx`, `Whisper_decoder.onnx`, `whisper_tokens.txt`（ベトナム語音声認識・任意） | [onnx-community/whisper-large-v3-turbo](https://huggingface.co/onnx-community/whisper-large-v3-turbo)（int8） | 1.1 GB | MIT |

- **ビルド時:** `build_all_in_one.ps1` がビルドした `MagiTranslator.exe --download-models` でモデルを取得し（3ファイルずつ並列）、インストーラ／ポータブル ZIP に同梱します。取得済みのファイルは SHA-256 で確かめて再取得せず、途中で止まった場合は続きから再開します。
- **アプリの初回起動時:** モデルが無ければ自動ダウンロードを提案します。相手の言葉のモデル（ネパール語は `Parakeet_ne_v1.zip`、ベトナム語は Whisper）が無い状態で「相手」マイクを押した場合も同様です。ネパール語は、ダウンロードを断っても Whisper があればそれで聞き取ります。モデルフォルダに書き込めない場合は `%LOCALAPPDATA%\MagiTranslator\models` に保存します。
- **外部ライブラリ:** VC++ ランタイムは、ビルド時に自動で取得します。Rust のライブラリ（`cpal` など）は `core-rs/Cargo.lock` で版を固定しています。ONNX Runtime と llama.cpp は使いません（下記）。
- 3.1 以前が取得した `Whisper_decoder_with_past.onnx`（427 MB）は使わなくなりました。インストーラとアプリが、以前に取得したものだけを消します。


## 文脈校正（日本語の聞き取り）

「文脈校正」をオンにすると、日本語の認識候補を直近3分の会話と介護用語で選び直します。否定・数値・カタカナの固有名が変わる候補は選びません。選び直した発言には「校正」マークが付き、マウスを重ねると元の認識結果が見られます。仕様は [docs/spec_ja_context_refine.md](docs/spec_ja_context_refine.md) を参照してください。

施設ごとの語（利用者名・薬品名など）は、モデルフォルダ（`tokens.txt` と同じ場所）に `care_lexicon_ja.txt` を置くと追加できます。UTF-8 で1行1語、`#` で始まる行はコメントです（最大2,000語）。

## 介護・医療用語集（日本語↔ネパール語）

日本語→ネパール語・日本語→ベトナム語・ネパール語→日本語の翻訳では、文中に出てきた介護・医療用語を PLaMo 3 Translate に用語集（PFML3 の glossary）として渡します。一覧は `core/data/glossary_ja_ne.tsv`・`glossary_ne_ja.tsv`・`glossary_ja_vi.tsv` で、MagiTranslator（Android 版）の main と同じものです（薬の剤形〈粉薬・塗り薬など〉はこちらから Android 版に移し、介護・バイタル用語〈SpO2・とろみ剤・おむつ交換など〉は Android 版から移しました）。ネパール語→日本語には、蒸留データの誤訳から作った補助の一覧 `glossary_ne_ja_extra.tsv` も使い、主の一覧で当たらなかった部分だけに適用します。「2錠」のような数字の直後の「錠」は剤形として渡し、「施錠」には当てません。ネパール語・ベトナム語を母語とする介護職員の確認はまだ受けていません。

- 一覧はビルド時にコアへ埋め込まれます（`core-rs/src/glossary.rs` の `include_str!`）。編集したら再ビルドするだけで反映されます。
- 施設ごとの語は、モデルフォルダ（`tokens.txt` と同じ場所）に `glossary_ja_ne.tsv`（日本語<TAB>ネパール語）・`glossary_ne_ja.tsv`（ネパール語<TAB>日本語）・`glossary_ja_vi.tsv`（日本語<TAB>ベトナム語）を置くと追加・上書きできます。UTF-8 で1行1語、`#` で始まる行はコメントです。ネパール語の動詞は語幹の末尾に `~` を付けると活用形すべてに当たります（例：`सर्कि~	むせる`）。
- 用語集を入れた翻訳が途中で切れたり空になったりした場合は、用語集なしでもう一度翻訳します。
- ベトナム語には用語集はありません。

## 入力の前処理と訳文の仕上げ（Android 版と同じ）

- 日本語の入力：フィラー（えーと）・長音・全角半角を整え、助数詞の前の漢数字を数字にします（三時半→3時30分、37度2分→37.2度）。直前の質問への短い返事は、質問から補って訳します（「痛くないですか？」への「はい」は「はい、痛くありません」）。方言や古い言い方は今の言い方にします（えらい→しんどい）。
- ネパール語の入力：音声認識が書いたヒンディー語の語をネパール語にします。文頭の呼びかけ（दिदी, / ए बाबु,）は外して訳し、訳文の頭に「すみません、」（年上の同僚へ）か「ねえ、」を付けます。「के हेर्ने?」は「何を見ればいいですか」と読みます。
- ネパール語の訳文：句点（।）と空白を整え、モデルの繰り返しを畳み、ヒンディー語の語を直し、日本語の「ね」に है を付けます。介護研修の言い方はオーナーの NG/OK 表に合わせます（目を合わせる→आँखा जुधाउनु など。日本語にその表現があるときだけ）。「10時半」が「१० बजे」になったら「१०:३० बजे」に戻します。
- 日本語の訳文：空白・行頭の記号・繰り返しを除き、性別のない敬称 उहाँ に当てずっぽうで付いた「彼」「彼女」を外します。
- どれも MagiTranslator（Android 版）の Java と同じパターンを Rust に移したもので（`core-rs/src/prep`・`core-rs/src/post`）、同じ文で Java と出力が一致することを確かめています（前処理 220 万行、仕上げ 70 万行）。

## 訳し直しと生成の打ち切り（Android 版と同じ）

- 日本語の訳文は丁寧体で頼みます（PLaMo の `form=polite`）。ネパール語→日本語の日常会話 300 文で、chrF が 44.1 から 52.9 に上がり、検査で問題の出た訳は 10 文から 9 文に減りました。
- 用語集の訳語の括弧書き（「शय्याघाउ (बेडसोर)」の「(बेडसोर)」）はモデルに渡しません。渡すと訳文に写されました。
- 会話の履歴つきの訳が、前の発話の訳をそのまま返したときは（聞き取れなかった短い発話が「もう眠くなります。」になった）、その訳を捨てて履歴なしで訳し直します。
- 原文が2文以上あるのに訳文の文が足りないときは、1文ずつ訳して比べ、悪くなければそちらを使います（両方向）。
- 日本語の文末で動作する人が決まる（「〜ていただけますか」は相手、「伺います」は自分）のに、ネパール語の訳が別の人になったときは、「あなたが」「私が」を補って訳し直します。
- 主語のないネパール語の一人称過去（「लेखें」書いた）が依頼や現在形に訳されたときは、「मैले」を補って訳し直します（例：「दिसा जाँच तालिकामा लेखें।」→「排便チェック表に書きました。」）。
- 生成中に同じ1〜4語が3回続いたら（日本語の原文がその語を繰り返している回数より1回多く）、そこで生成を止めて最初の分だけ残します。出力の長さの上限も原文に合わせます（48＋原文の文字数×3トークン）。ループした訳を上限まで生成し続けて捨てる時間がなくなります。
- 判定に使う関数（`core-rs/src/retry.rs`）は、Java と同じ文で結果が一致することを確かめています（86 万行）。採用された訳の作り方は、結果の `steps`（`history`・`plain`・`+noterms`・`+looped`・`+by-sentence`・`subject`）でわかります。

## 定型文帳と例文（Android 版と同じ）

- 定型文帳にある文（句点などの違いは無視）は、モデルを使わずにその訳を出します。日本語↔ネパール語は `core-rs/src/phrases/builtin.tsv`（Android 版の `phrases_builtin.tsv` と同じもの。出典は各節の見出しにあります）と、この版で足した `own.tsv` です。ベトナム語は短い定型文の表のほか、日本語→ベトナム語の文を組み込みの `core-rs/src/phrases/builtin_ja_vi.tsv`（Android 版の `phrases_ja_vi.tsv`）から引きます。
- 施設ごとの定型文は、モデルフォルダに `phrases.tsv`（日本語<TAB>ネパール語、行末に `ja>ne`・`ne>ja` で向きを限定可）と `phrases_ja_vi.tsv`（日本語<TAB>ベトナム語）を置くと、組み込みより先に引きます（8 MiB まで）。
- 日本語→ネパール語では、入力に似た定型文を最大 3 件（文字の 2-gram の類似度 0.3 以上）、会話の履歴のあとに例文としてモデルに渡します。ネパール語→日本語では使いません（原文にない医療の言葉が訳に入ることがありました）。
- 例文を使った訳に重大な問題が出たとき、または「〜しないでください」と頼む文の訳が否定の依頼でなくなったとき（`core-rs/src/neg_request.rs`、この版だけの検査）は、例文なしで訳し直します。否定の依頼が残る方を採り、どちらも同じなら良い方（同点なら例文あり）を採ります。結果の `steps` に `+examples`・`+examples-dropped` が付きます。
- 否定の「न」が動詞の前でなく文末の念押し（「〜してね」）になった訳（謝らないでください → माफी माग्नुहोला न「謝ってね」）は、例文の有無にかかわらず出ます。日本語が「〜しないで」と頼んでいて訳に否定の依頼がないときに限り、この文末を否定の依頼に書き直します（माफी नमाग्नुहोस्）。`steps` に `+neg-repair` が付きます。
- 測定（定型文帳からの直接の訳なし、日本語→ネパール語、chrF++、参照 1 つ、`.github/workflows/eval-examples.yml`）：

| 文の組 | 例文なし | 例文あり | 否定の依頼が消えた訳（例文なし → あり） |
|---|---|---|---|
| 日常（Android 版の dev、120 文） | 35.3 | 36.6 | 0 → 0 |
| 介護の職員会話（80 文） | 45.8 | 49.4 | 0 → 0（依頼の文 3） |
| 「〜しないでください」の文（98 文） | 42.1 | 46.3 | 4 → 1 |

## Windows 11 セットアップの作成（GitHub Actions）

Actions の「Build MagiTranslator Windows All-in-One」を手動実行（Run workflow）すると、モデル同梱のセットアップ一式ができます。

- アーティファクト `MagiTranslator-Setup-Win11-x64`: セットアップ本体（容量が大きいときは `.bin` に分割）、`INSTALL.txt`（インストール手順）、`SHA256SUMS.txt`
- アーティファクト `MagiTranslator-Portable-Win11-x64`: インストール不要のポータブル版 ZIP
- `release_tag` に `v3.2.0` などを入れると、セットアップ一式を GitHub Release としても公開します
- ビルドのたびに、ランナー上でサイレントインストール → `MagiTranslator.exe --smoke`（モデル読み込み・ネパール語モデルと Whisper の確認・翻訳1文）→ アンインストールを自動確認します

## プログラム（すべて Rust）

画面（`app-rs/`、Win32 + Direct2D/DirectWrite）と、翻訳・音声認識・マイク入力・翻訳チェックのコア（`core-rs/`）は、どちらも Rust です。コアは exe に組み込まれ、.NET ランタイムは要りません。コアの C の関数の形は `core/include/magi_core.h` のとおりで、`cargo build --lib` で `magi_core.dll` としても作れます。

| スレッド | 役割 |
|---|---|
| UI スレッド | 画面の状態を1か所（`App`）で持つ。ほかのスレッドは結果をキューに入れて知らせるだけで、画面の状態には触れない |
| 準備・ダウンロード・LoRA スレッド | モデルの確認と読み込み、ダウンロード（再開・SHA-256 確認つき）、LoRA の切り替え。終わったらキューで知らせる |
| 録音スレッド | マイク（WASAPI / `cpal`）→ 16 kHz 変換 → 発話区間の検出。音声コールバックとの受け渡しはロックなしのリングバッファ |
| 音声認識スレッド | Parakeet（日本語）・IndicConformer（ネパール語）・Whisper（ベトナム語）（Rust 実装、`core-rs/src/nn`）。確定した発話を優先し、途中表示は翻訳が空いているときだけ |
| 翻訳スレッド | PLaMo 3 Translate（Rust 実装、`core-rs/src/plamo`）。空いている間に、翻訳の方向ごとに次のプロンプトの先頭（会話の履歴）を計算してキャッシュに入れておく。新しい翻訳・確定した発話の認識・LoRA の切り替え・履歴の消去・終了が来たら、層の切れ目で手を止めて譲る |
| 計算チーム | 翻訳と音声認識はそれぞれ専用のスレッドチーム（`core-rs/src/team.rs`）で行列計算を分担。待機中のスレッドは短く回ってから眠るので、細かい並列計算を次々に始められる |

- 起動時は PLaMo と音声認識モデルを並列で読み込み、音声の特徴量（メル）も複数スレッドで計算します。
- 履歴の消去や停止は世代番号で管理し、古い会話の結果は表示しません。履歴の消去は翻訳スレッドが次の翻訳の前に行うので、翻訳チェックのコールバックの中から `magi_clear_history` を呼んでも止まりません。コールバックの中から `magi_init`・`magi_shutdown`・`magi_load_lora` を呼んだ場合は何もせずに失敗を返します。
- コールバックはコアのロックを持たない状態で呼ぶので、コールバックの中から他の関数を呼んでも止まりません（例外は `core/include/magi_core.h` に記載）。
- C API のどの関数でも、Rust 側のパニックは外に出しません。
- ベトナム語の音声認識（Whisper large-v3-turbo）は、雑音から「Hãy subscribe cho kênh…」のような動画の締めの言葉を作ることがあります。このモデルでは「無音らしさ」の確率が使えないため、声の周期（60〜400 Hz）がほとんど無い音声は認識せず、こうした定型句や確信度の低い結果（平均対数確率 −1.0 未満）は捨てます。
- ネパール語の音声認識（IndicConformer）は、雑音や日本語の声には何も書かないように学習してあるので、声の有無の検査を通しません（通すと、数を 1 つだけ言う短い声の 1 割が捨てられました）。句読点は書かず、数はデーヴァナーガリーの数字か数の言葉で書きます。平均対数確率が −0.5 未満の文の訳は、日本語の聞き取りの文脈に使いません。
- 公開の本物の声 1,960 本で Android 版の基準の実装と比べると、語の誤り率は読み上げで 20.3%（Android 版 20.3%）、ふだんの会話で 42.9%（42.8%）、0〜100 の数の正答は 75.7%（76.1%）です。違いは 8 bit の計算の丸めだけです。これまでの Whisper large-v3-turbo は、同じ読み上げで 88.4% でした（AI Lab が公開した結果を同じ数え方で数えたもの）。ふだんの会話では、いまのモデルは 5 本に 1 本で何も書きません（ColabMagi で直しています）。
- 音声認識のネットワーク（Parakeet と IndicConformer の Conformer エンコーダとトランスデューサのデコーダ、Whisper のエンコーダと KV キャッシュ付きデコーダ）は `core-rs/src/nn` の Rust 実装で、`.onnx` から重みだけを読みます（ネパール語の ZIP は、展開せずに中の `.onnx` を読みます）。int8 の行列積は整数のまま正確に計算し、AVX-512 VNNI・AVX2 を実行時に選びます。ONNX Runtime は要りません。
- Whisper のデコーダは自分で KV キャッシュを持つので、1語ごとに前の語を計算し直しません。
- 翻訳の履歴は方向ごとに直近 3 件です。4 件目からは一番古い履歴が押し出されるので、プロンプトの先頭が毎回変わり、履歴全体（約 170 トークン）を計算し直すことになります。これを翻訳スレッドの空き時間に済ませておくので、翻訳を待つ間に計算するのは新しい入力の分だけです。訳文は、プロンプトを一度に計算した場合とビットまで同じです。

開発用：

```sh
cd core-rs
cargo test --release   # 単体テスト
MAGI_CHECK_ONLY=1 cargo check --target x86_64-pc-windows-msvc  # Linux から Windows 向けの型チェック
```

## ビルド手順
```powershell
# 外部ライブラリとモデルを自動取得してビルド（モデルはインストーラに同梱）
.\build_all_in_one.ps1

# モデルを同梱しない（アプリが初回起動時にダウンロード）
.\build_all_in_one.ps1 -SkipModelDownload -AllowIncompleteModels

# モデルだけを取得
.\MagiTranslator.exe --download-models models   # 群を絞る例: ... models translation asr-ja
```

ビルドには Rust（stable、`x86_64-pc-windows-msvc`）、Visual Studio（C++ ワークロード）、Git、Inno Setup 6 が必要です。GitHub Actions では、push 時はモデルなしでビルドし、手動実行（`workflow_dispatch`）では既定でモデルを同梱します。
