# MagiTranslator Windows (x64 AVX2)


介護現場向けのオフライン音声・テキスト翻訳アプリ（Windows 11 x64 / Intel Core i3 第9世代以降 AVX2 / RAM 8GB）。


## 対応言語
- 日本語 ↔ ネパール語 (`ja` ↔ `ne`)
- 日本語 ↔ ベトナム語 (`ja` ↔ `vi`)


## 必要モデル (`models/` フォルダに配置)
- 必須: `plamo-3-translate-0.8b-Q4_K_M.gguf`, `encoder.int8.onnx`, `decoder_joint.int8.onnx`, `tokens.txt`
- 任意: `personal_lora.gguf`, `Whisper_encoder.onnx`, `Whisper_decoder.onnx` (非KV-cache 2入力形式), `whisper_tokens.txt`


## ビルド手順
```powershell
# モデルを models/ に配置した後
.\build_all_in_one.ps1


# コードのみビルドする場合
.\build_all_in_one.ps1 -AllowIncompleteModels
```