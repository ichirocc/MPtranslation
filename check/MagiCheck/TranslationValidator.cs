using System;
using System.Collections.Generic;
using System.Text.RegularExpressions;

namespace MagiCheck
{
    public enum Kind
    {
        NUMBER_LOST, NUMBER_ADDED, NUMBER_ORDER_CHANGED, COUNTER_MISMATCH, NEGATION_LOST, NEGATION_ADDED, TERM_MISSING, UNTRANSLATED_SOURCE_SCRIPT, EMPTY, QUESTION_LOST, REPETITION,
        QUESTION_WORD_LOST, CURRENCY_MISMATCH, PLACE_MISSING, PLACE_ADDED,
        WH_LOST, OBLIGATION_LOST, REQUEST_LOST, PAST_LOST, CONJECTURE_LOST, PERMISSION_LOST, NAME_EXTRA_VOWEL,
        PERSON_REVERSED,
        ADVERB_REVERSED, DIRECTION_REVERSED, MEDICINE_VERB,
        GUIDANCE_REVERSED, WATCH_OVER_LOST,
        CARE_WORD_SWAPPED,
        WORD_SENSE,
        ANTONYM_SWAPPED,
        ALTERNATIVE_LOST,
        SEASONAL_REVERSED
    }

    public sealed class Issue
    {
        public readonly Kind Kind;
        public readonly bool Hard;
        public readonly string Detail;
        public Issue(Kind kind, bool hard, string detail) { Kind = kind; Hard = hard; Detail = detail; }
        public override string ToString() => (Hard ? "HARD " : "soft ") + Kind + (Detail == null ? "" : "(" + Detail + ")");
    }

    /// <summary>
    /// Meaning errors that string similarity cannot see (MagiTranslator jane/TranslationValidator). Each issue is
    /// "hard" (the translation is very likely wrong) or "soft". Only ja &lt;-&gt; ne.
    /// </summary>
    public static class TranslationValidator
    {
        internal static readonly Regex JA_NEG_MEANING = JRegex.P("だめ|ダメ|駄目|いいえ|^いえ|[、。\\s]いえ[、。]|けっこう|結構|まだ(?:です|[。]|$)|嫌い|きらい|防[ぐぎ]|避け|づらい|にくい|違[いうっ]|おかしい|悪い|わるい|不在|無意識|残念|大丈夫|ゆっくりで|[るぐむぶつすくう]な[！!]|[るぐむぶつすく]なって|せず(?![っつ])|でなく|いやです");
        internal static readonly Regex NE_DIRECTION = JRegex.P("उत्तर|दक्षिण|पूर्व|पश्चिम");
        private static readonly Regex NE_ANSWER_NO = JRegex.P("^\\s*(?:होइन|हैन|अहँ|अँह|अहं)\\s*[,،।]?\\s*");
        private static readonly Regex JA_ANSWER_NO = JRegex.P("^\\s*(?:いいえ|いえ|いや)\\s*[、,。]?\\s*");
        private static readonly Regex JA_SCRIPT = JRegex.P("[\\u3040-\\u30FF\\u4E00-\\u9FFF]");
        private static readonly Regex NE_SCRIPT = JRegex.P("[\\u0900-\\u097F]");
        private static readonly Regex NE_YUAN = JRegex.P("युआन|युवान|चिनियाँ\\s*युआन");
        private static readonly Dictionary<string, Regex> DIR_CACHE = new Dictionary<string, Regex>();

        static TranslationValidator()
        {
            foreach (string place in Places.Keys()) DIR_CACHE[place] = JRegex.P("[北南東西]" + JRegex.Quote(place));
        }

        internal static string JaForNegCover(string ne, string ja)
        {
            string rest = NE_ANSWER_NO.Replace(ne, "", 1);
            if (rest != ne && NeAnalyzer.HasNegation(rest)) return JA_ANSWER_NO.Replace(ja, "", 1);
            return ja;
        }

        /// <summary>ja -> ne</summary>
        public static List<Issue> ValidateJaToNe(string sourceJa, string ne, IList<string> requiredTargets = null)
        {
            var issues = new List<Issue>();
            if (ne == null || JRegex.Blank(ne)) { issues.Add(new Issue(Kind.EMPTY, true, null)); return issues; }
            return CompareJaToNe(JaAnalyzer.Analyze(sourceJa), NeAnalyzer.Analyze(ne), requiredTargets, issues);
        }

        public static List<Issue> CompareJaToNe(LanguageIR src, LanguageIR tgt, IList<string> requiredTargets, List<Issue> issues)
        {
            string ne = tgt.OriginalText;
            CheckNumbers(src.NumbersNormalized, tgt.NumbersNormalized, issues);
            if (src.Negated && !tgt.Negated) issues.Add(new Issue(Kind.NEGATION_LOST, true, null));
            if (!src.Negated && tgt.Negated) issues.Add(new Issue(Kind.NEGATION_ADDED, false, null));
            if (requiredTargets != null) foreach (string t in requiredTargets) if (!ContainsTerm(ne, t)) issues.Add(new Issue(Kind.TERM_MISSING, true, t));
            if (JA_SCRIPT.IsMatch(ne)) issues.Add(new Issue(Kind.UNTRANSLATED_SOURCE_SCRIPT, true, null));
            if (src.Question && !tgt.Question) issues.Add(new Issue(Kind.QUESTION_LOST, false, null));
            CheckAgreementJaToNe(src, tgt, issues);
            CheckCurrencyJaToNe(src, tgt, issues);
            return issues;
        }

        internal static void CheckCurrencyJaToNe(LanguageIR src, LanguageIR tgt, List<Issue> issues)
        {
            if (src.Currencies.Contains(Currency.YEN) && !tgt.Currencies.Contains(Currency.YEN)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "येन"));
            if (src.Currencies.Contains(Currency.RUPEE) && !tgt.Currencies.Contains(Currency.RUPEE)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "रुपैयाँ"));
            if (!src.Currencies.Contains(Currency.RUPEE) && tgt.Currencies.Contains(Currency.RUPEE)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "रुपैयाँ"));
            if (!src.Currencies.Contains(Currency.DOLLAR) && tgt.Currencies.Contains(Currency.DOLLAR)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "डलर"));
            if (src.Currencies.Contains(Currency.DOLLAR) && !tgt.Currencies.Contains(Currency.DOLLAR)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "डलर"));
            if (!src.Currencies.Contains(Currency.YEN) && tgt.Currencies.Contains(Currency.YEN)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "येन"));
            if (NE_YUAN.IsMatch(tgt.OriginalText)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "युआन"));
        }

        /// <summary>ne -> ja</summary>
        public static List<Issue> ValidateNeToJa(string sourceNe, string ja)
        {
            var issues = new List<Issue>();
            if (ja == null || JRegex.Blank(ja)) { issues.Add(new Issue(Kind.EMPTY, true, null)); return issues; }
            return CompareNeToJa(NeAnalyzer.Analyze(sourceNe), JaAnalyzer.Analyze(ja), issues);
        }

        public static List<Issue> CompareNeToJa(LanguageIR src, LanguageIR tgt, List<Issue> issues)
        {
            CheckNumbers(src.Numbers, tgt.NumbersNormalized, issues);
            if (src.Negated && !tgt.Negated && !JA_NEG_MEANING.IsMatch(JaForNegCover(src.OriginalText, tgt.OriginalText))) issues.Add(new Issue(Kind.NEGATION_LOST, true, null));
            if (!src.Negated && tgt.Negated) issues.Add(new Issue(Kind.NEGATION_ADDED, false, null));
            if (NE_SCRIPT.IsMatch(tgt.OriginalText)) issues.Add(new Issue(Kind.UNTRANSLATED_SOURCE_SCRIPT, true, null));
            if (tgt.DegenerateRepeat) issues.Add(new Issue(Kind.REPETITION, true, null));
            CheckNeToJaMeaning(src, tgt, issues);
            if (Person.NeThirdPersonAsFirst(src.OriginalText, tgt.OriginalText)) issues.Add(new Issue(Kind.PERSON_REVERSED, true, null));
            if (Traps.AlternativeLost(src.OriginalText, tgt.OriginalText)) issues.Add(new Issue(Kind.ALTERNATIVE_LOST, true, null));
            return issues;
        }

        internal static void CheckNeToJaMeaning(LanguageIR src, LanguageIR tgt, List<Issue> issues)
        {
            foreach (var w in src.WhWords)
                if (!tgt.WhCover.Contains(w.Key)) issues.Add(new Issue(Kind.QUESTION_WORD_LOST, true, w.Value));
            if (src.Currencies.Contains(Currency.RUPEE) && !tgt.Currencies.Contains(Currency.RUPEE)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "ルピー"));
            if (!src.Currencies.Contains(Currency.YEN) && tgt.Currencies.Contains(Currency.YEN)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "円"));
            if (!src.Currencies.Contains(Currency.DOLLAR) && tgt.Currencies.Contains(Currency.DOLLAR)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "ドル"));
            if (src.Currencies.Contains(Currency.YEN) && !tgt.Currencies.Contains(Currency.YEN)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "円"));
            if (src.Currencies.Contains(Currency.DOLLAR) && !tgt.Currencies.Contains(Currency.DOLLAR)) issues.Add(new Issue(Kind.CURRENCY_MISMATCH, true, "ドル"));
            foreach (string place in Places.Keys())
            {
                bool inSrc = src.Places.Contains(place);
                if (inSrc && !tgt.Places.Contains(place)) issues.Add(new Issue(Kind.PLACE_MISSING, true, place));
                if (!inSrc && tgt.PlacesAsPlace.Contains(place)) issues.Add(new Issue(Kind.PLACE_ADDED, true, place));
                Match dir = DIR_CACHE[place].Match(tgt.OriginalText);
                if (inSrc && dir.Success && !NE_DIRECTION.IsMatch(src.OriginalText)) issues.Add(new Issue(Kind.PLACE_ADDED, true, dir.Value));
            }
            string anto = Traps.AntonymSwapped(src.OriginalText, tgt.OriginalText, false);
            if (anto != null) issues.Add(new Issue(Kind.ANTONYM_SWAPPED, true, anto));
        }

        internal static void CheckAgreementJaToNe(LanguageIR src, LanguageIR tgt, List<Issue> issues)
        {
            if (src.Question)
            {
                foreach (var w in src.WhWords)
                    if (!tgt.WhCover.Contains(w.Key)) issues.Add(new Issue(Kind.WH_LOST, true, w.Value));
            }
            if (src.Modalities.Contains(Modality.OBLIGATION) && !tgt.ModalityCover.Contains(Modality.OBLIGATION)) issues.Add(new Issue(Kind.OBLIGATION_LOST, true, null));
            if (src.Modalities.Contains(Modality.REQUEST) && !tgt.ModalityCover.Contains(Modality.REQUEST)) issues.Add(new Issue(Kind.REQUEST_LOST, true, null));
            if (src.Modalities.Contains(Modality.CONJECTURE) && !tgt.ModalityCover.Contains(Modality.CONJECTURE)) issues.Add(new Issue(Kind.CONJECTURE_LOST, false, null));
            if (src.Modalities.Contains(Modality.PERMISSION) && !tgt.ModalityCover.Contains(Modality.PERMISSION)) issues.Add(new Issue(Kind.PERMISSION_LOST, false, null));
            if (src.Tense == Tense.PAST && tgt.Tense != Tense.PAST) issues.Add(new Issue(Kind.PAST_LOST, true, null));
            if (Person.JaStatesOwnAction(src.OriginalText) && Person.NeOnlyListenerImperative(tgt.OriginalText)) issues.Add(new Issue(Kind.PERSON_REVERSED, true, null));
            string sj = src.OriginalText, tn = tgt.OriginalText;
            if (Traps.AdverbReversed(sj, tn)) issues.Add(new Issue(Kind.ADVERB_REVERSED, true, null));
            if (Traps.DirectionReversed(sj, tn)) issues.Add(new Issue(Kind.DIRECTION_REVERSED, true, null));
            if (Traps.MedicineDrink(sj, tn)) issues.Add(new Issue(Kind.MEDICINE_VERB, false, null));
            if (Traps.GuidanceReversed(sj, tn)) issues.Add(new Issue(Kind.GUIDANCE_REVERSED, true, null));
            if (Traps.WatchOverLost(sj, tn)) issues.Add(new Issue(Kind.WATCH_OVER_LOST, false, null));
            if (Traps.CareWordSwapped(sj, tn)) issues.Add(new Issue(Kind.CARE_WORD_SWAPPED, true, null));
            string anto = Traps.AntonymSwapped(sj, tn, true);
            if (anto != null) issues.Add(new Issue(Kind.ANTONYM_SWAPPED, true, anto));
            string sense = Traps.WordSense(sj, tn);
            if (sense != null) issues.Add(new Issue(Kind.WORD_SENSE, false, sense));
            if (Traps.SeasonalReversed(sj, tn)) issues.Add(new Issue(Kind.SEASONAL_REVERSED, true, null));
            string cm = Traps.CounterMismatch(KanjiNumber.ToDigits(sj), tn);
            if (cm != null) issues.Add(new Issue(Kind.COUNTER_MISMATCH, false, cm));
            string loop = Traps.NeLoop(tn);
            if (loop != null) issues.Add(new Issue(Kind.REPETITION, true, loop));
        }

        private static void CheckNumbers(List<string> a, List<string> b, List<Issue> issues)
        {
            var rest = new List<string>(b);
            foreach (string n in a) if (!rest.Remove(n)) issues.Add(new Issue(Kind.NUMBER_LOST, true, n));
            foreach (string n in rest) issues.Add(new Issue(Kind.NUMBER_ADDED, false, n));
            if (a.Count >= 2 && rest.Count == 0 && a.Count == b.Count)
            {
                var sa = new List<string>(a); var sb = new List<string>(b);
                sa.Sort(StringComparer.Ordinal); sb.Sort(StringComparer.Ordinal);
                if (SeqEq(sa, sb) && !SeqEq(a, b)) issues.Add(new Issue(Kind.NUMBER_ORDER_CHANGED, false, null));
            }
        }

        private static bool SeqEq(List<string> x, List<string> y)
        {
            if (x.Count != y.Count) return false;
            for (int i = 0; i < x.Count; i++) if (x[i] != y[i]) return false;
            return true;
        }

        /// <summary>Term containment that ignores spelling variants (NFKC, candrabindu vs anusvara).</summary>
        public static bool ContainsTerm(string text, string term)
        {
            if (text == null || term == null) return false;
            return IrText.Canon(text).Contains(IrText.Canon(term));
        }

        public static int HardCount(List<Issue> issues)
        {
            int c = 0;
            foreach (var i in issues) if (i.Hard) c++;
            return c;
        }

        /// <summary>Weight of a hard issue (JaNeTranslator.severity): a lost number or negation outweighs two currency or place issues.</summary>
        public static int Severity(Kind k)
        {
            switch (k)
            {
                case Kind.EMPTY: return 1000;
                case Kind.NUMBER_LOST: case Kind.NEGATION_LOST: return 250;
                case Kind.CURRENCY_MISMATCH: case Kind.PLACE_ADDED: case Kind.PLACE_MISSING: return 100;
                case Kind.QUESTION_WORD_LOST: case Kind.WH_LOST: case Kind.REPETITION: case Kind.UNTRANSLATED_SOURCE_SCRIPT: case Kind.PERSON_REVERSED: case Kind.ADVERB_REVERSED: case Kind.DIRECTION_REVERSED: case Kind.GUIDANCE_REVERSED: case Kind.CARE_WORD_SWAPPED: case Kind.WORD_SENSE: case Kind.ANTONYM_SWAPPED: case Kind.ALTERNATIVE_LOST: case Kind.SEASONAL_REVERSED: return 60;
                case Kind.OBLIGATION_LOST: case Kind.REQUEST_LOST: case Kind.PAST_LOST: case Kind.QUESTION_LOST: return 40;
                case Kind.TERM_MISSING: return 30;
                case Kind.NAME_EXTRA_VOWEL: return 10;
                default: return 20;
            }
        }

        public static int Severity(List<Issue> issues)
        {
            int s = 0;
            foreach (var i in issues) if (i.Hard) s += Severity(i.Kind);
            return s;
        }

        /// <summary>Distinct kinds of the hard issues, comma-separated ("NEGATION_LOST,NUMBER_LOST").</summary>
        public static string HardKinds(List<Issue> issues)
        {
            var seen = new List<string>();
            if (issues != null) foreach (var i in issues) if (i.Hard && !seen.Contains(i.Kind.ToString())) seen.Add(i.Kind.ToString());
            return string.Join(",", seen);
        }

        /// <summary>
        /// One number for comparing two translations of the same source, lower is better (JaNeTranslator.better without
        /// a quality score): 0 = no hard issue; otherwise the severity sum, then the hard count. -1 when the pair is
        /// not checked (only ja -> ne and ne -> ja are).
        /// </summary>
        public static int Score(string source, string srcLang, string output, string dstLang, out List<Issue> issues)
        {
            issues = null;
            if (srcLang == "ja" && dstLang == "ne") issues = ValidateJaToNe(source, output);
            else if (srcLang == "ne" && dstLang == "ja") issues = ValidateNeToJa(source, output);
            else return -1;
            int hard = HardCount(issues);
            if (hard == 0) return 0;
            return Math.Min(Severity(issues), 2_000_000) * 1000 + Math.Min(hard, 999);
        }
    }
}
