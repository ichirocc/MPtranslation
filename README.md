# MagiTranslator Windows (x64 AVX2)


介護現場向けのオフライン音声・テキスト翻訳アプリ（Windows 11 x64 / Intel Core i3 第9世代以降 AVX2 / RAM 8GB）。


## 対応言語
- 日本語 ↔ ネパール語 (`ja` ↔ `ne`)
- 日本語 ↔ ベトナム語 (`ja` ↔ `vi`)


## モデルと外部ライブラリ（自動取得）
モデルは `model_manifest.json` に記載した URL（リビジョン固定）から自動で取得し、サイズと SHA-256 を検証します。

| ファイル (`models/`) | 取得元 | サイズ | ライセンス |
|---|---|---|---|
| `plamo-3-translate-0.8b-Q4_K_M.gguf`（翻訳・必須） | [pfnet/plamo-3-translate-0.8b-GGUF](https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF) | 573 MB | PLaMo Community License |
| `encoder.int8.onnx`, `decoder_joint.int8.onnx`, `tokens.txt`（日本語音声認識・必須） | [OpenVoiceOS-Model-Exports/nvidia-parakeet-tdt_ctc-0.6b-ja-onnx](https://huggingface.co/OpenVoiceOS-Model-Exports/nvidia-parakeet-tdt_ctc-0.6b-ja-onnx)（[nvidia/parakeet-tdt_ctc-0.6b-ja](https://huggingface.co/nvidia/parakeet-tdt_ctc-0.6b-ja) の ONNX 版） | 664 MB | CC-BY-4.0 |
| `Whisper_encoder.onnx`, `Whisper_decoder.onnx`, `whisper_tokens.txt`（相手側音声認識・任意） | [onnx-community/whisper-large-v3-turbo](https://huggingface.co/onnx-community/whisper-large-v3-turbo)（int8） | 1.1 GB | MIT |

- **ビルド時:** `build_all_in_one.ps1` が `download_models.ps1` を呼んでモデルを取得し、インストーラ／ポータブル ZIP に同梱します。取得済みのファイルは再取得せず、途中で止まった場合は続きから再開します。
- **アプリの初回起動時:** モデルが無ければ自動ダウンロードを提案します。Whisper が無い状態で「相手」マイクを押した場合も同様です。モデルフォルダに書き込めない場合は `%LOCALAPPDATA%\MagiTranslator\models` に保存します。
- **外部ライブラリ:** llama.cpp（`b13263` に固定）、ONNX Runtime 1.32.0、miniaudio、VC++ ランタイムは、ビルド時に自動で取得します。


## 文脈校正（日本語の聞き取り）

「文脈校正」をオンにすると、日本語の認識候補を直近3分の会話と介護用語で選び直します。否定・数値・カタカナの固有名が変わる候補は選びません。選び直した発言には「校正」マークが付き、マウスを重ねると元の認識結果が見られます。仕様は [docs/spec_ja_context_refine.md](docs/spec_ja_context_refine.md) を参照してください。

施設ごとの語（利用者名・薬品名など）は、モデルフォルダ（`tokens.txt` と同じ場所）に `care_lexicon_ja.txt` を置くと追加できます。UTF-8 で1行1語、`#` で始まる行はコメントです（最大2,000語）。

## Windows 11 セットアップの作成（GitHub Actions）

Actions の「Build MagiTranslator Windows All-in-One」を手動実行（Run workflow）すると、モデル同梱のセットアップ一式ができます。

- アーティファクト `MagiTranslator-Setup-Win11-x64`: セットアップ本体（容量が大きいときは `.bin` に分割）、`INSTALL.txt`（インストール手順）、`SHA256SUMS.txt`
- アーティファクト `MagiTranslator-Portable-Win11-x64`: インストール不要のポータブル版 ZIP
- `release_tag` に `v3.1.0` などを入れると、セットアップ一式を GitHub Release としても公開します
- ビルドのたびに、ランナー上でサイレントインストール → DLL 読み込み → 翻訳1文 → アンインストールを自動確認します

## ビルド手順
```powershell
# 外部ライブラリとモデルを自動取得してビルド（モデルはインストーラに同梱）
.\build_all_in_one.ps1

# モデルを同梱しない（アプリが初回起動時にダウンロード）
.\build_all_in_one.ps1 -SkipModelDownload -AllowIncompleteModels

# モデルだけを取得
.\download_models.ps1 -ModelsDir models
```

ビルドには Visual Studio（C++ ワークロード）、CMake、.NET 8 SDK、Git、Inno Setup 6 が必要です。GitHub Actions では、push 時はモデルなしでビルドし、手動実行（`workflow_dispatch`）では既定でモデルを同梱します。
