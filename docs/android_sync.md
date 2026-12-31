# Android 版（MagiTranslator）との同期

**2026-12-28 から**：訳の規則（`rewrite`・`check`・`prep`・`post`・`retry`・`phrases`・`glossary`・`word_table`・`neg_request`・`alternatives`・`text_util`・`replace`・`script`）と規則の表は、スマホ版の repo の `magi-text`（Rust の crate）に移りました。パソコン版は その写しを `magi-text/` に置き、元のコミットを `magi-text.rev` に書いています（スマホの repo は約 2 GB あり、ビルドのたびに取るには大きすぎるため）。スマホ版の規則が変わったら、`tools/update_magi_text.sh <コミット>` で写し直すだけです。手で直さないでください。CI（`magi-text.yml`）が、写しが元と同じかを毎回確かめます。表を Java から書き出す `sync_rules.sh`・`DumpRules.java`・`Parity.java` も `magi-text/tools/` にあります。下は、それより前の記録です。

最後の同期：2026-12-28、Android 版 `ad44256a`（magi.565 まで：目薬の左右、酸素の流量、薬・吐いたもの・転倒の主語、`JaSubject.watched` は `subject.rs` の `watched`、聞き取りの `asr_care_fix.tsv`、用語集の読みの直し `my_words.rs`・`sound_repair.rs`）。`java_parity.tsv` の `whone`・`whovi` は、翻訳が呼ぶのと同じ全部の流れ（`subject::who` と `bans` まで）を Java の `phrne`・`phrvi` と比べます。その前は 2026-12-27、Android 版 `61a49daa`（magi.550 まで、依頼 39。`mayHappen` は `source_words.rs` の `may_happen`）。その前は `647ed2e2`（magi.547、依頼 34・36・37 の言い回し・38）。`ViNormalizer` の数と年（magi.539・543）は PR 146、ネパール語の数字の形（`NeDigits`、magi.544、依頼 35）は `core-rs/src/post/ne_digits.rs`（PR 151）。その前は `af313c80`（magi.528）、`fad756d8`（magi.495、依頼 20・21）、`ed27fb47`（magi.486、依頼 18）、`48f902df`（magi.485、依頼 17）、`2d41d5e2`（magi.482）、`d6733d8b`（magi.480）、`9d60a8f3`（magi.477）、`746c41ad`（magi.473）、`8b5240d9`（magi.460）、`24bf82f3`（magi.456 と PR 162）、`ad64669d`（magi.454）、`ea963a57`（magi.441）、`4f3df1ee`（magi.440）、`39546333`（magi.393）。

日本語の聞き取りの用語の直し（PR 159・164）は、Android 版 magi.482（PR 180：片仮名の言葉の途中を用語にしない）と同じです。日本語の音声モデル（`Parakeet_ja_v5.zip`、2026-12-26）と、「臥位」のつく言葉・フットレストの直し（`asr_care_fix.tsv`）は、Android 版の PR と同時に入れます。`core-rs/src/terms/` は `rtranslator-native/src/` の `sound_repair.rs`・`sentence_repair.rs`・`my_words.rs`・`char_model.rs`・`sound_reader.rs`、`core/data/` の `asr_sentence_terms.bin`・`asr_sound_*`・`kanji_yomi.tsv` は `rtranslator-native/data/` の写しです。

口調を引き継ぐ直し（`JaTone.java`、magi.495、依頼 21）は `core-rs/src/post/ja_tone.rs`、信州の言葉と関西の語尾（`ShinshuDialect.java`）は `source_words.tsv` の `ja-dialect` です。定型文の日本語から作った 8,377 行を `Parity.java` と `prep_tsv`（`tone`・`dialect`・`day`）に通し、差はありませんでした。口調は、出す訳だけに付けます。会話の履歴と、短い答えの読み取りには「です・ます」の訳を使います。代案（`Alternatives.java`）は、依頼が出てからにします。

用語集（`my_words.tsv`、magi.492、依頼 20）は `UserGlossary.java` の写しで、`core-rs/src/word_table.rs` にあります。違いは 2 つ：括弧の中の注は「訳に無い」の判定で数えない（モデルにも渡していないため）、1 文字の言葉は聞き取りの優先語に入れない。公開モデルでの測定（作り物の 12 語、192 文、`tools/eval/word_table.py`）：決めた訳がそのまま出た文は、表なし 9〜14／48、表ありは 4 つの向きとも 48／48。

文の終わりの見分けと聞き取りの試し 3 つ（magi.496、PR 213・214、依頼 22）も写しました。どれも既定はオフです。写すのは音声の担当です。

- 文の終わりの見分け：`core-rs/src/sentence_end.rs` は `SentenceEnd.java`、`core/data/sentence_end.tsv` は `app/src/main/resources/jane/` の写し（中身は変えない）。
- 定型文の仮訳（`DraftPhrases`）：転倒、身体拘束と権利、看取りの 84 文は、訳の下に「仮訳（母語話者は未確認）」と出します（`core-rs/src/drafts.rs`、状態 `phrase_draft`）。短い禁止と緊急の言い方は、前の文を待たずに出します（`ready.rs` の `ORDER`）。
- 先頭の文が定型文のとき（`PhraseBook.leading`）：その訳を答えの書き出しとしてモデルに渡し、残りだけを訳させます（`translator.rs` の `lead`、手順の記録は `+lead`）。
- 打ち消しの前で切れた文（`CutDenial`）：「便が出ています。」のすぐ後に「せん。」が来たら、つないで訳し直し、前の訳を「この訳は間違いです」の印に替えます（`core-rs/src/cut_denial.rs`、状態 `taken_back:番号`）。この版の区切りは重ならないので、語の途中から始まる「せん」「ません」だけをつなぎます。「食べます」「食べません」は、2 人の会話かもしれないので、つなぎません。
- 話の途中で切らない（`Recorder.holdForVoice`）：大きさの線を下回っても、声の高さがあって部屋の音より 2 dB 大きい間は、最大 1 秒、区切りを続けます（`vad.rs` の `SOFT_VOICE_MS`、`room.rs` の `above_room`）。公開の録音 34 文の後ろ半分を 8〜12 dB 小さくすると、消えた声は 18〜22% から 7〜12% になりました。声の高さは音の大きさに関係なく調べるので、Android 版の「調べる音だけ 24 dB 大きくする」は要りません。
- 文が終わったらすぐ訳す（`EndAtSentence`）：この版には 1 フレーム 32 ms の声の検出器が無く、100 ms ごとの大きさで見ているので、声がとだえて 0.3 秒で先に聞き取ります（`vad.rs` の `PAUSE_MS`。Android 版は検出器の 0.3 秒＋0.1 秒）。区切るときと同じ音を渡すので、後で同じ所で終わったら、その結果をそのまま使います。
- 話す人ごとに分ける（`SpeakerSplit`）：`speaker.rs` の決まりと数は同じ。CAM++ の計算は `nn/campplus.rs` に書き直しました（ONNX Runtime との差は 1 要素で 0.00001 以下。同じ印を渡すと、試した 50 本すべてで Android 版の決まりと同じ所で切れます）。声の検出器の代わりに、声の高さのある所を話している所とします（`voice::speech`）。
- 用語集の読みで直す（`WordsBySound`）：`terms/my_words.rs` は `my_words.rs`、`core/data/asr_katakana_guard.txt` は `resources/jane/` の写し。

聞き取った介護の言葉を、前後の言葉で決める直し（`JaCareAsrFix`・`CareFrameFix`）は、2026-12-29 から `magi-text/src/heard.rs` と `magi-text/src/rules/` の表を直接使います。`core/data/` の写しと `core-rs/src/terms/heard.rs` は消しました（写しが遅れていたため）。`tools/update_magi_text.sh` で一緒に新しくなります。`core/data/` に残る表（`asr_sound_*`・`asr_sentence_terms.bin`・`asr_katakana_guard.txt`・`kanji_yomi.tsv`・`sentence_end.tsv`）も同じ道具が写し、CI が元と同じかを毎回確かめます。

## 手順

1. 規則の表を書き出す：`tools/android/sync_rules.sh <MagiTranslator のチェックアウト>`（JDK 17 以降）
2. 用語集と定型文を写す：`terms_builtin_ja_ne.tsv` → `core/data/glossary_ja_ne.tsv`、`terms_extra_ne_ja.tsv` → `core/data/glossary_ne_ja_extra.tsv`、`phrases_builtin.tsv` → `core-rs/src/phrases/builtin.tsv`、`phrases_ja_vi.tsv` → `core-rs/src/phrases/builtin_ja_vi.tsv`（この版の見出しのコメントは残す）
3. Java のコードの変更を読む：`git diff <前回の同期> HEAD -- app/src/main/java/nie/translator/rtranslator/jane`
4. 同じ行を Java（`tools/android/Parity.java`）と Rust（`prep_tsv`・`check_tsv`）に通し、差がないことを確かめる
5. モデルに渡す文が変わる規則は、この版のモデルで測ってから入れる（`tools/eval/rules.py`）。Android 版のモデルは介護用に調整済みで、この版は公開モデルのまま

## この版に入れていないもの

| Android 版 | 理由 |
|---|---|
| HintSkip（用語集の一部を渡さない）の日→越の分 | ネ→日と日→ネは 2026-12-31 から入れた：「पसल बन्दा हुन्छ」が「店はキャベツです」、「प्रकाश कम छ」が「プラカシュが少ない」になっていた（作った 14 文で、違った 8 文のうち 7 文が良くなった。12-28 に測ったときより表の行が増えている）。日→越は、公開モデルが「とろみをつけて」を「薄めて」（pha loãng）と訳すので、今も手がかりを渡す |
| 発話の中にそのまま入っている例文だけを渡す（`jane.exampleContains`） | 公開モデルでは訳が悪くなった（README の測定）。コードは写してあり、`Rules::whole_examples` で試せる。既定はオフ（2026-12-24、本人の決定） |
| `Glossary.longestHints`（日→越の用語はいちばん長いものだけ） | 前から同じ動き（`terms_ja`）。違いは並びだけで、この版は文に出る順、Android 版は表の順 |
| 大きな数を数字だけでモデルに渡す（`KanjiNumber`、2億5千万円 → 250000000円） | 数え方は写したが、モデルに渡す文では「2億5000万円」に戻す（`numbers::large`）。公開モデルは桁をまちがえた：ネ 8/24・越 10/24 → どちらも 24/24（2026-12-25） |
| 日↔越の訳の検査（`NanoViCheck`） | Gemini Nano の答えを確かめるためのもので、この版に同じ検査がない |
| JaBelowZero・CountingNumbers.followNe と、NumberRepair の 5 桁より小さい数 | Android 版でも既定でオフ。NumberRepair の 5 桁以上は `core-rs/src/check/zeros.rs`（magi.503・511、依頼 24） |
| 長い発話を先に 1 文ずつ訳す（longTurn） | スマホの待ち時間のための変更。この版では未測定 |
| 内蔵の辞書を行ごとに直す画面（DictOverlay）と、その名前の表への反映 | 自分の言葉は設定の「言葉」で足せる（依頼 15）。内蔵の行は、同じ言葉を足して上書きする |
| ネパール語の複数の文を 1 文ずつ訳す（TextParts） | この版の貼り付けの処理（`app-rs/src/paste.rs` の `pieces`）がもと。同じ動き |
| 写真の読む順番（PhotoOrder） | この版は枠と行の読み取り（`app-rs/src/page.rs`）が別にある |
| 画面・設定・端末の処理、写真、端末での訳し直し（`JaNeTranslator.worst`） | Android 専用 |
| 雑音の対策のうち、場面の切り替え（sceneControl。車の中では低い音を 150 Hz まで切る）と gateDenoised | Android 版でも既定でオフ。低い音の多い場所は、80 Hz の切り取りだけで足りた（`core-rs/src/room.rs`、2026-12-25） |

「ほかの言い方」（`Alternatives.java`、magi.500、依頼 23）は `core-rs/src/alternatives.rs` に写しました。試験の文も同じです。違いは 3 つ：言葉を選び直して文を書き直す `withWord` は画面が無いので写していません。口調を引き継ぐ設定が「入」なら、ほかの言い方にも同じ口調を付けます。自分の用語集の言葉が消えた言い方は出しません。

「逆翻訳」（`Alternatives.backTranslation`、magi.596、PR 405）は `Translator::back_translation`（2026-12-29）。違い：200 字を超える行は、断らずに文ごとに戻す。会話を渡さないこと、数字だけの行をそのまま残すことは同じ。公開モデルで 1 文 約 0.5 秒。正しい訳でも違う文に戻ることがある（「水を飲ませないで」が「流さないで」に）ので、画面では「目安」と書く。

「言葉を選び直す」（`Alternatives.withWord` と `WordChoiceDialog.java`、magi.510）は `core-rs/src/alternatives.rs`・`Translator::with_word`・`app-rs/src/ui/pick.rs` に写しました。違い：元の文をなぞると言葉の欄に入り、書き直した文は同じ窓の中に出ます。

正しい訳に付く「要確認」を減らす直し（`SameMeaning.java`、magi.508・512）は `core-rs/src/check/same_meaning.rs`、薬の個数が日数や回数になった訳の検査（`NePieces.lost`、magi.506）は `core-rs/src/check/pieces.rs` に写しました。会話集とその組み替え、両方の試験の文の 20,713 行に、大きな位の言葉（मिलियन、अर्ब など、magi.511）と「変わりなく」の組み合わせ 10,870 行を足して Java と `check_tsv` に通し、差はありませんでした。違いは 1 つ：個数を数字で書き直すのは、この版では訳す前にいつも行います（Android 版は誤った訳のときだけ）。公開モデルで測った結果に合わせたためです。大きな数（३ लाख ५० हजार）の読み方は、もとからこの版にありました。

日↔越の安全の確認（`SafetyCheck`、スマホ版は常に「入」）は 2026-12-31 から同じ `check/safety.rs` を使う：「〜しないで」「まだ〜ない」や単位が消えた訳は 1 回だけ訳し直し、直らなければ「⚠ 訳文の「否定」を確認してください」を出す。スマホ版と違い、数が消えただけの訳は捨てずに、いままでどおり印を出す（この版には代わりの翻訳エンジンが無い）。

## この版だけにあるもの

- 数と物が離れている文、物の名前の無い文（`rewrite/pieces.rs` の `for_model`。スマホ版も magi.514 で同じ形を入れたが、訳が日数や回数になったときだけ訳し直す。この版は毎回書き直す）：「यो औषधि आमालाई दुईवटा दिनुहोस्」は「2日分」「2回」に、「दुईवटा दिनुहोस्」は「2日ください」になったので、モデルに渡す文でだけ、薬を数のすぐ前に移し、物の名前が無いときは सामान（品物）を足す。訳に出た「品物」は、もとの文に無ければ取る（`unnamed`）。会話の記録と検査は、言われたとおりの文を使う
- 薬や物のあとの個数を数字で渡す書き換え（`core-rs/src/rewrite/pieces.rs`）。公開モデルで「दुईवटा」が「2日分」になったためです。翻訳の担当が正しい形を決めたら、それに合わせます（`docs/coordination.md` の「学習とアプリの分担」）。
- 元の文に無い「1日」を日本語の訳から取る（同じファイルの `without_added_day`）。「चक्की एउटा दिनुहोस्」が「1日1錠投与してください」になったためです。
- 量の単位が変わった訳の印（`core-rs/src/check/units.rs`）。5 mg が 5 g になっても数は同じなので、数の検査では見つからないためです。4 つの言葉の mg・mcg・kg・g・ml・L を見比べ、同じ数に別の単位が付いていたら「⚠ 訳文の数字と単位を確認してください」を出します。訳し直しはしません。単位のない訳には出しません。（日→ネのインスリンが食べる・飲む言い方になった訳は、`check/traps.rs` が見つけます。magi.493 と同じ規則です。）
- 部屋の音の大きさの測り方（`core-rs/src/room.rs`）。Android 版の `HighPass` と `NoiseGate` がもとですが、そのまま写すと休みなく長く話したときに声が切れたため（公開の朗読で誤り 5% → 13%）、声の高さのある所を部屋の音に数えず、倍率も変えています。同期で上書きしないでください。
- 長く話し続けて上限（12 秒）に届いたときの切り方（`core-rs/src/vad.rs` の `quietest_cut`）は、Android 版の `PhraseSplit.quietestCut` と同じ決まりです。探すのは最後の 3 秒ですが、上限が短い設定のときは後ろ半分までにしています。
- 「〜しないでください」の否定が訳から消えたときの訳し直し（`Rules::keep_requests`）。
- 公開モデルのためのヒント（`core-rs/src/rules/fixed_terms_own.tsv`）。同期で上書きされません。スマホ版は magi.517 から同じ行を `fixed_terms_more.tsv` に持っています（直すときは両方をそろえる。2026-12-27 から行も順番も同じ。`java_parity.tsv` の `hint` はその表を外した Java、`own` は付けた Java で作る）。いまは越→日の「便」「血便が出る」、日→ネ・越の「ろれつが回らない」と体の言葉（首、口、足元、飲み込み、力など）です。mmHg と「飲ませて」、「曲がりません」の行は、スマホ版の表に入ったので外しました（過去の形、「曲がらないようです」、ネパール語の「あまり曲がりません」「ろれつが回りにくい」は、スマホ版に無いか、公開モデルでは形が崩れるので残しています）：Android 版の血便の言い換え（đi ngoài ra máu → phân có lẫn máu）を、公開モデルは「真空」「おなら」「お葬式」と訳したため（24 文、2026-12-24）。「ろれつが回らない」は、写したヒント（nói líu lưỡi、बोली लरबरिने）だと公開モデルが日本語の「ない」を重ねて「ろれつは回っている」と逆に訳すことがあったため、打ち消しを含む形（không nói rõ、बोली स्पष्ट छैन）にしました（2026-12-25）。
- 日→ネ・越の「一人で立ち上がるかもしれません」「一人で立ち上がらないとは限りません」に、「利用者さんが」を補ってモデルに渡す（`rewrite::subject::alone_may`、2026-12-27）。スマホ版の言い換え（「〜可能性があります」、magi.550）だけだと、公開モデルが「私は一人で立てます」と訳したため。だれかの名前や「私」がある文には付けない。
- 日→ネ・越の「廊下で倒れていました」「トイレの前に座り込んでいました」のように、場所で始まり、だれのことか言っていない報告に、「利用者さんが」を補ってモデルに渡す（`rewrite::subject::found_down`、2026-12-27）。公開モデルが「私は廊下に倒れていました」と訳したため。日→ネの「廊下で・に」「うずくまって」には、この版だけのヒントを付けた（`fixed_terms_own.tsv` の終わりの 2 行。スマホ版が同じ行を足したら、そちらに合わせる）。
- 日→越の「座り込んで」のヒントは「ngồi bệt」（スマホ版は「ngồi bệt dưới sàn」）。「dưới sàn」に場所の言葉がくっつき、「トイレの前」が「トイレの床」になったため。`fixed_terms_own.tsv` と `java_parity.tsv` の 1 行ずつが、スマホ版と違う。
- 日→ネの「部屋から出て行かないでください」「廊下に出ないでください」を、「部屋から外へ行かないで」「廊下に行かないで」にしてモデルに渡す（`rewrite::requests::do_not_leave`、2026-12-27）。「黙って出て行かないで」「黙って帰らないで」の「黙って」は「何も言わずに」にする（「静かにして、行かないで」になったため）。公開モデルが「部屋から出てください、どうかやめてください」と訳したため。場所の言葉があるときだけで、「電話に出ないで」「ベッドから出ないで」は変えない。
- 日→ネで、頼みとその禁止が並んだ訳（「सिँढीबाट तल ओर्लनुहोस्, नजानुहोस्」＝降りてください、行かないでください）を、1 つの禁止（「नओर्लनुहोस्」）に直す（`neg_request::do_then_not`、2026-12-27）。日本語が「座って、触らないで」のように 2 つ頼んでいるときは直さない。
- 介護の場面の「〜しないでください」110 文を日→ネ・越で測って直した（`rewrite::bans`、`neg_request::let_not`、2026-12-27）。
  - 日→ネの入力：「柵を外して行かないで」→「外したまま行かないで」、「手を洗わないで触らないで」→「手を洗う前に触らないで」。`do_not_leave` もここから呼ぶ。
  - 日→ネの出力：「छुन नदिनुहोस्」（触らせないで）→「नछुनुहोस्」、「खुवाउन नदिनुहोस्」→「नखुवाउनुहोस्」、二重の「ननखानुहोस्」→「नखानुहोस्」。
  - 日→越の入力：だれのことか言っていない「飲ませないで・食べさせないで」に「利用者さんに」、「入浴させないで・寝かせないで・行かせないで」に「利用者さんを」を補う。「他の人に触らないで」→「触れないで」。
  - ヒント 5 行（`fixed_terms_own.tsv` の終わり）：素手、転んだら…起こさないで、脇を持って、薬を混ぜないで、急かさないで。
- 1 桁ずつ読み上げたベトナム語の番号（`core-rs/src/rewrite/vi_told.rs`、2026-12-26）は、スマホ版の `ViNormalizer.toldNumber`（magi.533）と同じ動き。この版は「mã số」「số đt」「là số」も読み、うしろに来たら番号につなげない言葉に薬の量（gói、ống、giọt、liều、mũi、ml、mg など）も入れている（「302 号室、2 錠」が 3022 号室になったため、2026-12-27）。

## 足したヒントの測定（magi.485・486 の分、2026-12-25）

公開モデルで、足した言葉の入った文を、ヒントなしとありで訳した（`tools/eval/hints.py`、CI の `hints`）。ヒントの言葉がそのままの形で訳に入った文の数です。活用した形は数えていません。訳が自然かどうかは、話者の確認がまだです。

| 向き | 文 | なし | あり |
|---|---|---|---|
| 日→ネ | 75 | 3 | 55 |
| 日→越 | 56 | 3 | 52 |
| ネ→日 | 40 | 0 | 36 |
| 越→日 | 54 | 7 | 48 |

ヒントで意味が逆になったのは「ろれつが回らない」だけで（日→ネ・越）、上の自分用のヒントに替えました。日→ネで時制が変わる文が 2 つ残っています：「尻もちをつきました」（検査が見つける）、「腰が曲がっています」（未来の形になる。検査は見つけない）。

## この版から Android 版へ

例文は日本語→ネパール語だけ、否定の依頼の検査と修復、薬の剤形の用語は、すでに Android 版に入っています。`own.tsv` にあった短い定型文 5 行（大丈夫ですか、痛いですか、お水、トイレ、पानी।）は Android 版の PR 153 で `phrases_builtin.tsv` に移しました。今、残りはありません。

## 両方の版に残っていること

ここに書いていた 2 つ（「सय अठार」、「転びそうになったら」）は直しました。今、残りはありません。
