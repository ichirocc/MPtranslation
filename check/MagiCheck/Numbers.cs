using System.Collections.Generic;
using System.Numerics;
using System.Text;
using System.Text.RegularExpressions;

namespace MagiCheck
{
    /// <summary>Number extraction (jane.text.Numbers).</summary>
    public static class Numbers
    {
        private static readonly Regex NUMBER = JRegex.P("\\d+(?:\\.\\d+)?");
        private static readonly Regex NE_NUMBER_WORD = JRegex.P("(?<![\\u0900-\\u0963\\u0966-\\u097F])(उन्नाइस|पन्ध्र|पच्चीस|सत्तरी|बाह्र|तेह्र|सोह्र|चालीस|नब्बे|पाँच|एघार|अठार|पचास|साठी|दुई|तीन|चार|सात|चौध|बीस|तीस|असी|एक्लै|(?<![-‑])एक(?!\\s*(?:छिन|पटक|चोटि|चोटी|गाँस|किसिम|प्रकार|दम|साथ|-|‑))|आठ|नौ|दश|दस)(?![\\u0900-\\u0963\\u0966-\\u097F])");
        private static readonly Dictionary<string, string> NE_NUMBER_VALUE = new Dictionary<string, string>();
        private static readonly Regex NE_MULTIPLIED = JRegex.P("(\\d+)\\s*(सय|हजार|लाख|करोड)(?![\\u0900-\\u0963\\u0966-\\u097F])");
        private static readonly Regex THOUSANDS = JRegex.P("(?<=\\d),(?=\\d{3})");
        private static readonly Regex LEADING_ZEROS = JRegex.P("^0+(?=\\d)");

        static Numbers()
        {
            string[] w = {"एक", "एक्लै", "दुई", "तीन", "चार", "पाँच", "सात", "आठ", "नौ", "दश", "दस", "एघार", "बाह्र", "तेह्र", "चौध", "पन्ध्र", "सोह्र", "अठार", "उन्नाइस", "बीस", "पच्चीस", "तीस", "चालीस", "पचास", "साठी", "सत्तरी", "असी", "नब्बे"};
            string[] v = {"1", "1", "2", "3", "4", "5", "7", "8", "9", "10", "10", "11", "12", "13", "14", "15", "16", "18", "19", "20", "25", "30", "40", "50", "60", "70", "80", "90"};
            for (int i = 0; i < w.Length; i++) NE_NUMBER_VALUE[w[i]] = v[i];
        }

        /// <summary>Numbers as canonical ASCII strings ("1,000" / "१,०००" -> "1000", decimals kept).</summary>
        public static List<string> Of(string s)
        {
            var output = new List<string>();
            if (s == null) return output;
            string t = s.Normalize(NormalizationForm.FormKC);
            var ascii = new StringBuilder(t.Length);
            foreach (char c in t) ascii.Append(c >= 0x0966 && c <= 0x096F ? (char)('0' + (c - 0x0966)) : c);
            string a = THOUSANDS.Replace(ascii.ToString(), "");
            a = NE_NUMBER_WORD.Replace(a, m => NE_NUMBER_VALUE[m.Groups[1].Value]);
            a = NE_MULTIPLIED.Replace(a, m =>
            {
                if (m.Groups[1].Value.Length > 12) return m.Value;
                var b = BigInteger.Parse(m.Groups[1].Value);
                string u = m.Groups[2].Value;
                long mult = u == "सय" ? 100 : u == "हजार" ? 1000 : u == "लाख" ? 100000 : 10000000;
                return (b * mult).ToString();
            });
            foreach (Match m in NUMBER.Matches(a)) output.Add(LEADING_ZEROS.Replace(m.Value, "", 1));
            return output;
        }
    }

    /// <summary>Kanji numerals before a counter into digits (jane.text.KanjiNumber).</summary>
    public static class KanjiNumber
    {
        private const string DIGITS = "〇一二三四五六七八九";
        private static readonly Regex NUM_COUNTER = JRegex.P(
            "([〇一二三四五六七八九十百千万億兆]+)(?=時|分|秒|円|人|名|日|月|年|歳|才|個|回|本|枚|階|週間|時間|ヶ月|か月|キロ|メートル)");
        private static readonly Regex HALF_HOUR = JRegex.P("(\\d+)時半");
        private static readonly string[] IDIOMS = {"一人前", "一人っ子", "一人ひとり", "一日中", "一時的", "一回り", "二人三脚", "一枚岩", "十人十色", "一年中",
            "三日月", "三日坊主", "万年筆", "万年床", "一時停止", "一時期", "一時帰国", "一時保存", "二日酔い", "百人一首", "五月雨", "五月蝿",
            "一時は", "一時の", "一時中断", "一時外出", "一時退院", "一時預かり"};
        private static readonly Regex JUPPUN_AFTER = JRegex.P("^分(?:間|後|前|以内|ほど|くらい|ぐらい|程度|おき|ごと)");

        public static string ToDigits(string text)
        {
            var saved = new List<string>();
            foreach (string idiom in IDIOMS)
            {
                if (text.Contains(idiom))
                {
                    saved.Add(idiom);
                    text = text.Replace(idiom, "" + (saved.Count - 1) + "");
                }
            }
            string converted = ToDigitsRaw(text);
            for (int i = 0; i < saved.Count; i++) converted = converted.Replace("" + i + "", saved[i]);
            return converted;
        }

        private static string ToDigitsRaw(string text)
        {
            string r = NUM_COUNTER.Replace(text, m =>
            {
                string k = m.Groups[1].Value;
                long v = IsQuantity(text, m) ? Parse(k) : -1;
                return v < 0 ? k : v.ToString();
            });
            return HALF_HOUR.Replace(r, "$1時30分");
        }

        private static bool IsQuantity(string text, Match m)
        {
            string k = m.Groups[1].Value;
            if (k == "万" || k == "億" || k == "兆") return false;
            int end = m.Index + m.Length;
            if (k == "十" && string.CompareOrdinal(text, end, "分", 0, 1) == 0)
            {
                bool afterHour = m.Index > 0 && text[m.Index - 1] == '時';
                return afterHour || JUPPUN_AFTER.IsMatch(text.Substring(end));
            }
            return true;
        }

        /// <summary>Parses 二千三百十五 -> 2315, 二〇二六 -> 2026; -1 when malformed.</summary>
        public static long Parse(string k)
        {
            bool positional = k.IndexOf('十') < 0 && k.IndexOf('百') < 0 && k.IndexOf('千') < 0 && k.IndexOf('万') < 0 && k.IndexOf('億') < 0 && k.IndexOf('兆') < 0;
            if (positional)
            {
                long v = 0;
                foreach (char c in k)
                {
                    int d = DIGITS.IndexOf(c);
                    if (d < 0) return -1;
                    v = unchecked(v * 10 + d);
                }
                return v;
            }
            long total = 0, man = 0, section = 0, num = 0;
            foreach (char c in k)
            {
                int d = DIGITS.IndexOf(c);
                if (d >= 0) { num = d; continue; }
                switch (c)
                {
                    case '十': section += (num == 0 ? 1 : num) * 10; num = 0; break;
                    case '百': section += (num == 0 ? 1 : num) * 100; num = 0; break;
                    case '千': section += (num == 0 ? 1 : num) * 1000; num = 0; break;
                    case '万': man += (section + num == 0 ? 1 : section + num) * 10000; section = 0; num = 0; break;
                    case '億': total += (man + section + num == 0 ? 1 : man + section + num) * 100000000L; man = 0; section = 0; num = 0; break;
                    case '兆': total += (man + section + num == 0 ? 1 : man + section + num) * 1000000000000L; man = 0; section = 0; num = 0; break;
                    default: return -1;
                }
            }
            return total + man + section + num;
        }
    }
}
