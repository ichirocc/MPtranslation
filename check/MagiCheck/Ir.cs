using System.Collections.Generic;
using System.Text;

namespace MagiCheck
{
    public enum Currency { RUPEE, YEN, DOLLAR }

    /// <summary>Speaker modality carried by the predicate.</summary>
    public enum Modality { OBLIGATION, REQUEST, CONJECTURE, PERMISSION }

    /// <summary>PAST / NON_PAST when the analyzer can decide; UNKNOWN when it only looks for past evidence.</summary>
    public enum Tense { PAST, NON_PAST, UNKNOWN }

    /// <summary>Question-word concepts shared by both languages.</summary>
    public enum WhConcept { TIME_OCLOCK, COUNT_PERSON, PRICE, QUANTITY, WHO, WHERE, WHEN, WHY, HOW, WHICH }

    /// <summary>Text helpers shared by the analyzers.</summary>
    public static class IrText
    {
        /// <summary>Devanagari letters and signs, without the danda । ॥</summary>
        public const string NE_CH = "\\u0900-\\u0963\\u0966-\\u097F";
        public const string NE_L = "(?<![" + NE_CH + "])";
        public const string NE_R = "(?![" + NE_CH + "])";

        /// <summary>Lenient key for containment: NFKC and candrabindu treated as anusvara.</summary>
        public static string Canon(string s) => s.Normalize(NormalizationForm.FormKC).Replace('ँ', 'ं');
        public static string Nfc(string s) => s.Normalize(NormalizationForm.FormC);
        public static string Nfkc(string s) => s.Normalize(NormalizationForm.FormKC);
    }

    /// <summary>Known place names: {Japanese, Nepali stems...}.</summary>
    public static class Places
    {
        internal static readonly string[][] TABLE = {
            new[] {"ネパール", "नेपाल"}, new[] {"カトマンズ", "काठमाडौं", "काठमाडौँ"}, new[] {"ポカラ", "पोखरा"}, new[] {"日本", "जापान"},
            new[] {"東京", "टोकियो", "तोक्यो"}, new[] {"大阪", "ओसाका"}, new[] {"インド", "भारत", "इन्डिया"}, new[] {"中国", "चीन"},
            new[] {"アメリカ", "अमेरिका"}, new[] {"ネバダ", "नेभाडा"}, new[] {"シアトル", "सियाटल"}, new[] {"カタルーニャ", "क्याटालोनिया"},
            new[] {"ルンビニ", "लुम्बिनी"}, new[] {"チトワン", "चितवन"}, new[] {"エベレスト", "सगरमाथा", "एभरेस्ट"},
        };

        public static List<string> Keys()
        {
            var k = new List<string>();
            foreach (var p in TABLE) k.Add(p[0]);
            return k;
        }
    }

    /// <summary>
    /// Stage 1 Language IR: evidence found in one text. Stated fields (WhWords, Modalities, Tense, Currencies, Places)
    /// are used when the text is the source; cover fields (WhCover, ModalityCover) when it is a candidate.
    /// </summary>
    public sealed class LanguageIR
    {
        public string Language;
        public string OriginalText;
        public bool Negated;
        public bool Question;
        /// <summary>stated question words with the matched surface, in rule order</summary>
        public List<KeyValuePair<WhConcept, string>> WhWords = new List<KeyValuePair<WhConcept, string>>();
        public HashSet<WhConcept> WhCover = new HashSet<WhConcept>();
        public HashSet<Modality> Modalities = new HashSet<Modality>();
        public HashSet<Modality> ModalityCover = new HashSet<Modality>();
        public Tense Tense;
        public List<string> Numbers = new List<string>();
        public List<string> NumbersNormalized = new List<string>();
        public HashSet<Currency> Currencies = new HashSet<Currency>();
        public List<string> Places = new List<string>();
        public List<string> PlacesAsPlace = new List<string>();
        public List<string> Names = new List<string>();
        public bool DegenerateRepeat;
    }
}
