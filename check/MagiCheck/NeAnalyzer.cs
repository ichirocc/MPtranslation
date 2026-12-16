using System.Collections.Generic;
using System.Text.RegularExpressions;
using static MagiCheck.IrText;

namespace MagiCheck
{
    /// <summary>Nepali Stage 1 analyzer: word-level rules over NFC Devanagari (jane.ir.NeAnalyzer).</summary>
    public static class NeAnalyzer
    {
        private static readonly Regex NEG_WORD = JRegex.P(
            "(छैन|छैनन्|छैनौं|होइन|होइनन्|हुँदैन|हुन्न|दैन|दैनन्|दैनौं|दैनौ|दिनँ|दिनौं|हुन्नँ|न्नँ)[ँं]?(?:थ्यो|थे|थिन्|थ्यौं)?$");
        private static readonly Regex NEG_NN = JRegex.P("[\\u093E-\\u094C\\u0901\\u0902]न्नँ?$");
        private static readonly List<string> NN_NOT_NEGATION = new List<string> { "भिन्न", "विभिन्न", "खिन्न", "छिन्न", "छिन्नभिन्न",
            "सुन्न", "किन्न", "बुन्न", "चिन्न", "थुन्न" };
        private static readonly Regex TAG_QUESTION = JRegex.P("[,،]?\\s*(?:होइन|हैन)\\s*(?:र|त|नि)?\\s*[?？]");
        private static readonly Regex ALTERNATIVE = JRegex.P("(\\S+)\\s+कि\\s+\\S+");
        private static readonly Regex NEG_PAST = JRegex.P("(?:[एइ]न|ेन|िनँ|िनन्|िनौं|िनौ)(?:ँ|न्|ौं|ौँ|ौ)?(?:छ)?$");
        private static readonly List<string> NEG_PAST_NOT = new List<string> { "येन", "ट्रेन", "प्लेन", "ब्रेन", "स्पेन", "चेन", "लेन", "सेन", "मेन", "जेन", "डेन", "केन", "पेन", "टेन", "हेन", "क्रेन", "भेन", "सुमिमासेन", "ब्योउइन" };
        private static readonly Regex NEG_PREFIX = JRegex.P("^न(?:[क-ह]|[अआइईउऊएऐओऔ])");
        private static readonly string[] NOT_NEGATION = {"नमस्ते", "नमस्कार", "नयाँ", "नजिक", "नदी", "नक्सा", "नक्शा", "नम्बर", "नरम", "नर्स", "नवीकरण", "नलको", "नलमा", "नलबाट", "नलका", "नलले", "नसा", "नक्कली", "नतिजा", "नर्सरी",
            "नगरपालिका", "नगरमा", "नगरको", "नगरका", "नगरले", "नगरबाट", "नगरवासी", "नगद", "नमुना", "नम्र", "नजर", "नरक", "नमन", "नशा", "नकल", "नरिवल", "नवीन", "नवम्बर",
            "नब्बे", "नहर", "नवजात", "नक्सली", "नमक", "नवौं", "नरेन्द्र", "नरेश", "नवराज", "नकारात्मक", "नक्षत्र", "नक्कल", "नवशिशु", "नङ"};
        private static readonly Regex WORD = JRegex.P("[\\u0900-\\u0963\\u0966-\\u097F]+");
        internal static readonly Regex QUESTION = JRegex.P(
            "(\\?|？|को हो|(?<![\\u0900-\\u0963\\u0966-\\u097F])(?:के|किन|कसरी|कस्तो|कस्ती|कस्ता|कुन|कुनचाहिँ|कुनचाहिं|कहाँ\\S*|कति(?!पय)\\S*|कहिले(?!काहीं|काहीँ|काहिँ|काहिं))(?![\\u0900-\\u0963\\u0966-\\u097F]))");

        private static readonly (WhConcept, Regex)[] WH = {
            (WhConcept.QUANTITY, JRegex.P(NE_L + "कति(?!पय)\\S*")),
            (WhConcept.WHY, JRegex.P(NE_L + "किन" + NE_R)),
            (WhConcept.WHERE, JRegex.P(NE_L + "कह[ाँां]{2}\\S*")),
            (WhConcept.WHEN, JRegex.P(NE_L + "कहिले(?!काहीं|काहीँ|काहिँ|काहिं)" + NE_R)),
            (WhConcept.HOW, JRegex.P(NE_L + "कसरी" + NE_R)),
            (WhConcept.WHO, JRegex.P(NE_L + "(?:कसले|कसलाई|कसको|कसका|कसकी)" + NE_R)),
            (WhConcept.WHICH, JRegex.P(NE_L + "कुन" + NE_R + "(?=[^।]*[?？])")),
        };
        private static Regex Word(string alt) => JRegex.P("(?<![" + NE_CH + "])(?:" + alt + ")(?![" + NE_CH + "])");
        private static readonly (WhConcept, Regex)[] WH_COVER = {
            (WhConcept.TIME_OCLOCK, Word("बजे\\S*|बज्यो|बेला\\S*")),
            (WhConcept.COUNT_PERSON, Word("कति|कतिजना\\S*")),
            (WhConcept.PRICE, Word("कति\\S*|मूल्य|दाम|पैसा")),
            (WhConcept.WHO, Word("को|कसले|कसको|कसलाई|कोसँग|कोही")),
            (WhConcept.WHERE, Word("कहाँ\\S*|कता\\S*|कुन ठाउँ\\S*")),
            (WhConcept.WHEN, Word("कहिले\\S*|कुन दिन\\S*|कति बेला|कति बजे|कतिखेर\\S*|कुन बेला\\S*")),
            (WhConcept.WHY, Word("किन")),
            (WhConcept.HOW, Word("कसरी|के गर\\S*")),
            (WhConcept.WHICH, Word("कुन\\S*|कुनचाहिँ|कुनचाहिं|कि\\s.+\\sकि|कति\\S*|कस्तो\\S*|कता\\S*|कहाँ\\S*|के|\\S+\\sकि\\s.+[?？]")),
        };

        private static readonly Regex OBLIGATION = JRegex.P("(पर्छ|पर्छन्|पर्ने|पर्यो|पर्‍यो|पर्थ्यो|पर्दछ|पर्नेछ|पर्नुहुन्छ|नुपर|चाहिन्छ|अनिवार्य)");
        private static readonly Regex REQUEST = JRegex.P("(नुहोस्|नुस्|नुहोला|होस्|देऊ|देउ|दिनु|कृपया|अनुरोध|सक्नुहुन्छ|नुहुन्छ\\s*(?:कि\\s*)?\\?|सक्छौ|(?<=[" + NE_CH + "])ऊ(?![" + NE_CH + "])|(?<=[" + NE_CH + "])ओ(?![" + NE_CH + "]))");
        private static readonly Regex CONJECTURE = JRegex.P("(होला|ला(?![" + NE_CH + "])|सक्छ|सक्छन्|जस्तो|जस्तै|लाग्छ|लाग्यो|ठान्छु|सायद|शायद|पक्का|हुनुपर्छ|होइन र)");
        private static readonly Regex PERMISSION = JRegex.P("(हुन्छ|सकिन्छ|सक्नुहुन्छ|सक्छ|ठीक|ठिक|अनुमति|पाइन्छ|पर्दैन|मिल्छ)");
        private static readonly Regex PAST = Word("\\S*(?:थियो|थिए|थिइन्|थिएँ|थियौं|ेँ|ें|यौं|यौँ|थ्यो|यो|एको|एका|एकी|भयो|भएको|सक्यो|सके|इन्|इनँ|इनौं|ए|एँ|एन|एनन्|ेन|ेनन्|ेको|ेका|ेकी|्यो|‍यो)");
        private static readonly List<string> PAST_NOT = new List<string> { "यो", "त्यो", "जो", "उनको" };

        private static readonly Regex RUPEE = JRegex.P("रुपैयाँ|रुपैयां|रुपियाँ|रुपियां|" + NE_L + "(रु|रू)\\.?\\s*[0-9०-९]|NPR|Rs\\.?\\s*[0-9]");
        private static readonly Regex YEN = JRegex.P(NE_L + "(येन|जापानी येन)" + NE_R);
        private static readonly Regex DOLLAR = JRegex.P(NE_L + "डलर");

        private static bool LoanEnding(string w)
        {
            return w.EndsWith("ाइन", System.StringComparison.Ordinal) || w.EndsWith("ामेन", System.StringComparison.Ordinal)
                || w.EndsWith("ासेन", System.StringComparison.Ordinal) || w == "किनौँ" || w == "किनौं";
        }

        public static bool HasNegation(string ne)
        {
            string t = ALTERNATIVE.Replace(TAG_QUESTION.Replace(Nfc(ne), ""), "$1").Replace("काम नलाग्ने", "");
            foreach (Match m in WORD.Matches(t))
            {
                string w = m.Value;
                if (w == "दिन") continue;
                if (NEG_WORD.IsMatch(w)) return true;
                if (w.Length >= 3 && NEG_PAST.IsMatch(w) && !NEG_PAST_NOT.Contains(w) && !LoanEnding(w)) return true;
                if (NEG_NN.IsMatch(w) && !NN_NOT_NEGATION.Contains(w)) return true;
                if (w.Length >= 4 && w[0] == 'न' && (w.EndsWith("ईकन", System.StringComparison.Ordinal) || w.EndsWith("इकन", System.StringComparison.Ordinal) || w.EndsWith("ीकन", System.StringComparison.Ordinal))) return true;
                if (w.Length >= 3 && NEG_PREFIX.IsMatch(w))
                {
                    bool excluded = false;
                    foreach (string x in NOT_NEGATION) if (w.StartsWith(x, System.StringComparison.Ordinal)) { excluded = true; break; }
                    if (!excluded) return true;
                }
            }
            return false;
        }

        private static bool HasPast(string nfc)
        {
            foreach (Match m in PAST.Matches(nfc)) if (!PAST_NOT.Contains(m.Value)) return true;
            return false;
        }

        public static LanguageIR Analyze(string text)
        {
            string raw = text ?? "";
            string ne = Nfc(raw);
            var ir = new LanguageIR { Language = "ne", OriginalText = raw };

            foreach (var (c, r) in WH)
            {
                Match m = r.Match(ne);
                if (m.Success) ir.WhWords.Add(new KeyValuePair<WhConcept, string>(c, m.Value));
            }
            foreach (var (c, r) in WH_COVER) if (r.IsMatch(ne)) ir.WhCover.Add(c);

            if (OBLIGATION.IsMatch(ne)) ir.ModalityCover.Add(Modality.OBLIGATION);
            if (REQUEST.IsMatch(ne)) ir.ModalityCover.Add(Modality.REQUEST);
            if (CONJECTURE.IsMatch(ne)) ir.ModalityCover.Add(Modality.CONJECTURE);
            if (PERMISSION.IsMatch(ne)) ir.ModalityCover.Add(Modality.PERMISSION);

            if (RUPEE.IsMatch(ne)) ir.Currencies.Add(Currency.RUPEE);
            if (YEN.IsMatch(ne)) ir.Currencies.Add(Currency.YEN);
            if (DOLLAR.IsMatch(ne)) ir.Currencies.Add(Currency.DOLLAR);

            string canon = Canon(raw);
            foreach (var p in Places.TABLE)
            {
                for (int i = 1; i < p.Length; i++)
                {
                    if (JRegex.P(NE_L + JRegex.Quote(Canon(p[i])) + "(?!ी)").IsMatch(canon)) { if (!ir.Places.Contains(p[0])) ir.Places.Add(p[0]); break; }
                }
            }
            ir.Negated = HasNegation(raw);
            ir.Question = QUESTION.IsMatch(raw);
            ir.Tense = HasPast(ne) ? Tense.PAST : Tense.UNKNOWN;
            ir.Numbers = Numbers.Of(raw);
            ir.NumbersNormalized = new List<string>(ir.Numbers);
            return ir;
        }
    }
}
