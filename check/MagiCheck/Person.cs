using System.Text.RegularExpressions;

namespace MagiCheck
{
    /// <summary>Speaker/listener reversal checks (jane.ir.Person).</summary>
    public static class Person
    {
        private static readonly Regex JA_SELF = JRegex.P(
            "(します|いたします|致します|てきます|でてきます|ていきます|ておきます|てあげます|てみます|てまいります|まいります|伺います|[いきしちにびみりぎ]ます)(ね|よ|ね。|よ。)?[。！!]?$");
        private static readonly Regex JA_BLOCK = JRegex.P(
            "(ください|下さい|お願い|ませんか|ましょう|でしょう|か[。？?]?$|？|\\?|[^私僕]が[^、]*ます[。！]?$|さんは|様は|方は|者は|ご家族は|看護師[がは]|先生[がは]|医師[がは]|失礼します)");
        private static readonly Regex JA_STRONG = JRegex.P(
            "(私|僕|わたし|わたくし|自分)[がはも]|ますね[。！]?$|(てきます|でてきます|てまいります|てきますね)[。！]?$");
        private static readonly Regex NE_IMPERATIVE_END = JRegex.P("(नुहोस्|नुहोला|नुस्)[!।\\s]*$");
        private static readonly Regex NE_FIRST = JRegex.P("(छु|छौं|छौँ|एँ|यौं|औं|औँ|उँला|ौंला|ुँला|थें|थिएँ)(?![\\u0900-\\u097F])");
        private static readonly Regex JA_SPLIT = JRegex.P("(?<=[。！!？?])");
        private static readonly Regex NE_SPLIT = JRegex.P("(?<=[।!?])\\s*");

        internal static string LastJa(string s)
        {
            string[] p = JRegex.Split(JRegex.Trim(s), JA_SPLIT);
            for (int i = p.Length - 1; i >= 0; i--) if (!JRegex.Blank(p[i])) return JRegex.Trim(p[i]);
            return JRegex.Trim(s);
        }

        internal static string LastNe(string s)
        {
            string[] p = JRegex.Split(JRegex.Trim(s), NE_SPLIT);
            for (int i = p.Length - 1; i >= 0; i--) if (!JRegex.Blank(p[i])) return JRegex.Trim(p[i]);
            return JRegex.Trim(s);
        }

        /// <summary>the Japanese text's last sentence clearly states the speaker's own action</summary>
        public static bool JaStatesOwnAction(string ja)
        {
            if (ja == null) return false;
            string l = LastJa(ja);
            return JA_SELF.IsMatch(l) && !JA_BLOCK.IsMatch(l) && JA_STRONG.IsMatch(l);
        }

        /// <summary>the Nepali text's last sentence only tells the listener to act</summary>
        public static bool NeOnlyListenerImperative(string ne)
        {
            if (ne == null) return false;
            string l = LastNe(ne);
            return NE_IMPERATIVE_END.IsMatch(l) && !NE_FIRST.IsMatch(l);
        }

        private static readonly Regex NE_THIRD_HONORIFIC_SUBJECT = JRegex.P("(ज्यू|जी|ज्यु|आमाजु|बुबाजु|उहाँ)(ले)?\\s");
        private static readonly Regex NE_HONORIFIC_VERB = JRegex.P("नुभयो|नुहुन्छ|नुभएको");
        private static readonly Regex NE_FIRST_PRONOUN = JRegex.P("(^|[\\s,।])(म|मैले|मलाई|मेरो|हामी|हामीले)(?=[\\s,।])");
        private static readonly Regex JA_FIRST_PRONOUN = JRegex.P("私|僕|わたし");

        /// <summary>a resident's action reported as the speaker's (सुजुकीज्यूले चिया पिउनुभयो -> 私が飲みました)</summary>
        public static bool NeThirdPersonAsFirst(string ne, string ja)
        {
            if (ne == null || ja == null) return false;
            return NE_THIRD_HONORIFIC_SUBJECT.IsMatch(ne) && NE_HONORIFIC_VERB.IsMatch(ne)
                && !NE_FIRST_PRONOUN.IsMatch(ne) && JA_FIRST_PRONOUN.IsMatch(ja);
        }
    }
}
