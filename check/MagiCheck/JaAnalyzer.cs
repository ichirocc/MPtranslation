using System.Collections.Generic;
using System.Text.RegularExpressions;

namespace MagiCheck
{
    /// <summary>Japanese Stage 1 analyzer: rules over the surface string (jane.ir.JaAnalyzer).</summary>
    public static class JaAnalyzer
    {
        internal static readonly Regex NEG = JRegex.P(
            "(ない|なかった|なくて|ないで|ません|ませんでした|(?:では|じゃ)なく|ず(?=[、。に]|$)|ぬ(?=[、。]|$))");
        internal static readonly Regex NOT_NEGATION = JRegex.P(
            "((?:少|すく|危|あぶ|切|せつ|だらし|つまら|くだら|もったい|勿体|仕方が?|しかたが?|間違い|違い|半端|きた|おさ|はか|儚|ぎこち|情け|なさけ|頼り|たより|物足り|もの足り|ものたり|申し訳|申しわけ|そっけ|素っ気|あどけ|あっけ|呆気|味気|あじけ)な(?:い|く|かっ|さ|け)|汚い|幼い|すみません|すいません|申し訳(あり|ござい)ません|かもしれ(ない|ません)|なければ(なら|なり|いけ)(ない|ません)|なくては(なら|なり|いけ)(ない|ません)|ないと(いけ|だめ|ダメ)(ない|ません)?|ませんか(?!ら)|(?:じゃ|では)ない(?:です|でしょう)?か|ないか(?=[、]?[^。！？]{0,6}?(?:確認|見|観察|チェック|調べ|伸ばし|直し|点検|検査))|ないうちに|手が離せ(?:ない|ません)|変わり(?:は)?(?:ない|ありません)|まず|はず|ずつ|ずっと|(?:し)?なきゃ(?:いけ|なら)(?:ない|ません)|ないかどうか|なかったか(?=[、]?(?:どうか|確認|見|調べ))|ないか(?=[、]?考え))");
        internal static readonly Regex QUESTION = JRegex.P("(か[。？]?$|？|\\?)");

        private static readonly (WhConcept, Regex)[] WH = {
            (WhConcept.TIME_OCLOCK, JRegex.P("何時(?![間代])")),
            (WhConcept.COUNT_PERSON, JRegex.P("何人")),
            (WhConcept.PRICE, JRegex.P("いくら")),
            (WhConcept.WHO, JRegex.P("(?:誰|だれ|どなた)(?![かも])")),
            (WhConcept.WHERE, JRegex.P("どこ(?![かも])")),
            (WhConcept.WHEN, JRegex.P("いつ(?![かも])")),
            (WhConcept.WHY, JRegex.P("(?:なぜ|どうして(?!も)|なんで(?!す|しょう))")),
            (WhConcept.HOW, JRegex.P("(?:どうやって|どのように|どうすれば)")),
            (WhConcept.WHICH, JRegex.P("(?:どれ|どの|どちら|どっち)(?![かも])")),
        };
        private static readonly (WhConcept, Regex)[] WH_COVER = {
            (WhConcept.QUANTITY, JRegex.P("いくら|幾ら|いくつ|幾つ|どれ(くらい|ぐらい|位)|どの(くらい|ぐらい|位)|何[人個歳回時日本枚台度分秒年月週円階番件杯匹冊着名]|なん(にん|こ|さい|かい|じ|にち|ぼん|まい|だい|ど|ぷん|ふん|ねん)")),
            (WhConcept.WHY, JRegex.P("なぜ|何故|どうして|なんで|何で|理由")),
            (WhConcept.WHERE, JRegex.P("どこ|何処|どちら|どっち")),
            (WhConcept.WHEN, JRegex.P("いつ|何時|何日|何曜")),
            (WhConcept.HOW, JRegex.P("どう|どのよう|どうやって|如何")),
            (WhConcept.WHO, JRegex.P("誰|だれ|どなた|どちら様|どの方")),
            (WhConcept.WHICH, JRegex.P("どれ|どの|どちら|どっち|何|どこ|どう")),
        };

        internal static readonly Regex OBLIGATION = JRegex.P("(なければ(なら|なり|いけ)|なくては(なら|なり|いけ)|ないと(いけ|だめ|ダメ)|なきゃ|なくちゃ|べき)");
        internal static readonly Regex REQUEST = JRegex.P("(ください|下さい|[てで](くれ(?:ませんか|ますか|る[?？か]|ない[?？か]|るかな|ないかな|[。！!？?]|$)|ちょうだい|もらえ(?:ませんか|ますか|る[?？か]|ない[?？か]|るかな|ないかな)|いただけ(?:ませんか|ますか|る[?？か]|ない[?？か]|るかな|ないかな))|(?<!よろしく)お願い)");
        internal static readonly Regex CONJECTURE = JRegex.P("(でしょう(?!か)|だろう|かもしれ|と思い|と思う|みたい|らしい|はず)");
        internal static readonly Regex PERMISSION = JRegex.P("[てで]も(いい|良い|よい|大丈夫|かまわ|構わ)");
        internal static readonly Regex PAST_NOT = JRegex.P("(?:ありがとう(?:ございました)?|お疲れ(?:さま|様)でした|ご苦労(?:さま|様)でした|申し訳(?:あり|ござい)ませんでした|すみませんでした|失礼(?:いた)?しました|かしこまりました|承知(?:いた)?しました|(?:わか|分か)り?ました|(?:わか|分か)った|やった|お邪魔しました|お待たせ(?:いた)?しました|ごちそう(?:さま|様)でした|お世話になりました)(?:よ|ね|よね)?[。！!？?]?$|^(?:ありがとう(?:ございました)?|お疲れ(?:さま|様)でした|ご苦労(?:さま|様)でした|申し訳(?:あり|ござい)ませんでした|すみませんでした|失礼(?:いた)?しました|かしこまりました|承知(?:いた)?しました|(?:わか|分か)り?ました|(?:わか|分か)った|やった|お邪魔しました|お待たせ(?:いた)?しました|ごちそう(?:さま|様)でした|お世話になりました)|(?:な|る|う|く|す|つ|ぬ|む|い)んだ(?:よ|ね|よね|けど)?[。！!？?]?$");
        internal static readonly Regex PAST = JRegex.P("(ました|でした|かった(です)?|[っんいきしちにびみりえけせてねべめれげ]た|[っん]だ)(よ|ね|よね|か)?[。！!？?]?$");

        private static readonly Regex RUPEE = JRegex.P("ルピー");
        private static readonly Regex YEN = JRegex.P("[0-9０-９〇一二三四五六七八九十百千万億]\\s*円|円(?![滑満形熟周])");
        private static readonly Regex DOLLAR = JRegex.P("(?<![ァ-ヶー])ドル");
        private static readonly Regex DEMONYM = JRegex.P("(ネパール|日本|インド|中国|アメリカ)(語|人)");
        internal static readonly Regex KATAKANA_REPEAT = JRegex.P("([\\u30A1-\\u30FAー]{2,})\\1");
        private static readonly Regex KATAKANA_WORD = JRegex.P("[\\u30A1-\\u30FAー]{2,}");
        private static readonly Regex SENTENCE_END = JRegex.P("(?<=[。！!？?])");

        public static bool HasNegation(string ja)
        {
            string t = IrText.Nfkc(ja);
            t = NOT_NEGATION.Replace(t, "");
            return NEG.IsMatch(t);
        }

        internal static string LastSentence(string ja)
        {
            string t = JRegex.Trim(ja);
            string[] parts = JRegex.Split(t, SENTENCE_END);
            for (int i = parts.Length - 1; i >= 0; i--) if (JRegex.Trim(parts[i]).Length > 0) return JRegex.Trim(parts[i]);
            return t;
        }

        public static LanguageIR Analyze(string text)
        {
            string raw = text ?? "";
            string ja = IrText.Nfkc(raw);
            var ir = new LanguageIR { Language = "ja", OriginalText = raw };

            foreach (var (c, r) in WH)
            {
                Match m = r.Match(ja);
                if (m.Success) ir.WhWords.Add(new KeyValuePair<WhConcept, string>(c, m.Value));
            }
            foreach (var (c, r) in WH_COVER) if (r.IsMatch(ja)) ir.WhCover.Add(c);

            if (OBLIGATION.IsMatch(ja)) ir.Modalities.Add(Modality.OBLIGATION);
            if (REQUEST.IsMatch(ja)) ir.Modalities.Add(Modality.REQUEST);
            if (CONJECTURE.IsMatch(ja)) ir.Modalities.Add(Modality.CONJECTURE);
            if (PERMISSION.IsMatch(ja)) ir.Modalities.Add(Modality.PERMISSION);

            string last = LastSentence(ja);
            ir.Tense = PAST.IsMatch(last) && !PAST_NOT.IsMatch(last) ? Tense.PAST : Tense.NON_PAST;

            if (RUPEE.IsMatch(ja)) ir.Currencies.Add(Currency.RUPEE);
            if (YEN.IsMatch(ja)) ir.Currencies.Add(Currency.YEN);
            if (DOLLAR.IsMatch(ja)) ir.Currencies.Add(Currency.DOLLAR);

            string asPlaceText = DEMONYM.Replace(ja, "");
            foreach (var p in Places.TABLE)
            {
                if (ja.Contains(p[0]) && !ir.Places.Contains(p[0])) ir.Places.Add(p[0]);
                if (asPlaceText.Contains(p[0]) && !ir.PlacesAsPlace.Contains(p[0])) ir.PlacesAsPlace.Add(p[0]);
            }
            foreach (Match k in KATAKANA_WORD.Matches(ja))
                if (!ir.Places.Contains(k.Value) && !ir.Names.Contains(k.Value)) ir.Names.Add(k.Value);

            ir.Negated = HasNegation(raw);
            ir.Question = QUESTION.IsMatch(JRegex.Trim(ja));
            ir.Numbers = Numbers.Of(raw);
            ir.NumbersNormalized = Numbers.Of(KanjiNumber.ToDigits(raw));
            ir.DegenerateRepeat = KATAKANA_REPEAT.IsMatch(raw);
            return ir;
        }
    }
}
