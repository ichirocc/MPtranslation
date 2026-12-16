using System.Collections.Generic;
using System.Text;
using System.Text.RegularExpressions;

namespace MagiCheck
{
    /// <summary>Everyday, OJT, care-floor and seasonal reversal traps (jane.ir.Traps).</summary>
    public static class Traps
    {
        private static readonly Regex JA_MORE = JRegex.P("もう少し|もうちょっと|あと少し|もう一度|もういちど");
        private static readonly Regex JA_DONE = JRegex.P("終わ|済|完了|しまい|ました");
        private static readonly Regex NE_DONE = JRegex.P("सकियो|सकिएको|सकिसक्यो|सकिसकेको");
        private static readonly Regex JA_LEND_REQ = JRegex.P("貸して(ください|下さい|もらえ|くれ|いただけ)");
        private static readonly Regex JA_BORROW = JRegex.P("借り(て|ます|たい|る|ても)");
        private static readonly Regex NE_TAKE_IMP = JRegex.P("सापटी\\s*लिनुहोस्");
        private static readonly Regex NE_GIVE_SELF = JRegex.P("सापटी\\s*दि(न्छु|न्छौं|एँ|एको छु)");
        private static readonly Regex JA_MEDICINE = JRegex.P("薬[^。]*飲");
        private static readonly Regex NE_DRINK_MEDICINE = JRegex.P("औषधि[^।]{0,15}पि(उ|औं|ए|इ|यो)");

        public static bool AdverbReversed(string ja, string ne) => JA_MORE.IsMatch(ja) && !JA_DONE.IsMatch(ja) && NE_DONE.IsMatch(ne);

        public static bool DirectionReversed(string ja, string ne)
        {
            if (JA_LEND_REQ.IsMatch(ja)) return NE_TAKE_IMP.IsMatch(ne);
            return JA_BORROW.IsMatch(ja) && NE_GIVE_SELF.IsMatch(ne);
        }

        public static bool MedicineDrink(string ja, string ne) => JA_MEDICINE.IsMatch(ja) && NE_DRINK_MEDICINE.IsMatch(ne);

        private static readonly Regex JA_ALONE = JRegex.P("一人で|ひとりで|自分で");
        private static readonly Regex JA_SELFWILL = JRegex.P("勝手|好き");
        private static readonly Regex NE_SELFWILL = JRegex.P("आफूखुसी|मनपरी");
        private static readonly Regex JA_USED_TO = JRegex.P("慣れ");
        private static readonly Regex JA_CARELESS = JRegex.P("油断|不注意|雑");
        private static readonly Regex NE_CARELESS = JRegex.P("लापरवाही|हेलचेक्र्याइँ");
        private static readonly Regex JA_ADVISED = JRegex.P("注意され|注意した|注意を受け|指導され");
        private static readonly Regex JA_ANGER = JRegex.P("怒|叱");
        private static readonly Regex NE_ANGER = JRegex.P("रिसा|रिस उठ|गाली");
        private static readonly Regex JA_WATCH_OVER = JRegex.P("見守");
        private static readonly Regex NE_WATCH_OVER = JRegex.P("निगरानी|रेखदेख|छेउ|नजिक|साथ|सहयोग|ध्यान|सुरक्षा");

        public static bool GuidanceReversed(string ja, string ne)
        {
            if (JA_ALONE.IsMatch(ja) && !JA_SELFWILL.IsMatch(ja) && NE_SELFWILL.IsMatch(ne)) return true;
            if (JA_USED_TO.IsMatch(ja) && !JA_CARELESS.IsMatch(ja) && NE_CARELESS.IsMatch(ne)) return true;
            return JA_ADVISED.IsMatch(ja) && !JA_ANGER.IsMatch(ja) && NE_ANGER.IsMatch(ne);
        }

        public static bool WatchOverLost(string ja, string ne) => JA_WATCH_OVER.IsMatch(ja) && !NE_WATCH_OVER.IsMatch(ne);

        private static readonly Regex JA_ITCH = JRegex.P("かゆ|痒");
        private static readonly Regex JA_PAIN = JRegex.P("痛");
        private static readonly Regex NE_PAIN = JRegex.P("दुख");
        private static readonly Regex NE_ITCH = JRegex.P("चिला");
        private static readonly Regex JA_CAUSATIVE = JRegex.P("飲ませ|食べさせ");
        private static readonly Regex NE_SELF_EAT = JRegex.P("खानुहोस्|पिउनुहोस्");
        private static readonly Regex NE_CAUSATIVE = JRegex.P("खुवा|पिला|लगाउ");
        private static readonly Regex JA_BREAK = JRegex.P("休憩");
        private static readonly Regex JA_DAY_OFF = JRegex.P("休み|休暇|有給");
        private static readonly Regex NE_DAY_OFF = JRegex.P("बिदा");

        public static bool CareWordSwapped(string ja, string ne)
        {
            if (JA_ITCH.IsMatch(ja) && !JA_PAIN.IsMatch(ja) && NE_PAIN.IsMatch(ne) && !NE_ITCH.IsMatch(ne)) return true;
            if (JA_CAUSATIVE.IsMatch(ja) && NE_SELF_EAT.IsMatch(ne) && !NE_CAUSATIVE.IsMatch(ne)) return true;
            return JA_BREAK.IsMatch(ja) && !JA_DAY_OFF.IsMatch(ja) && NE_DAY_OFF.IsMatch(ne);
        }

        private static readonly Regex NE_CAN_OR_NOT = JRegex.P("सक्छु कि सक्दिनँ|सक्छु कि सक्दिन");
        private static readonly Regex JA_WHETHER = JRegex.P("かどうか|か不安|か心配|か分から|自信|務まるか|できるか");

        public static bool AlternativeLost(string ne, string ja) => NE_CAN_OR_NOT.IsMatch(ne) && !JA_WHETHER.IsMatch(ja);

        private static readonly Regex JA_HEATSTROKE = JRegex.P("熱中症");
        private static readonly Regex NE_FEVER = JRegex.P("ज्वरो");
        private static readonly Regex NE_HEAT = JRegex.P("हिट|गर्मी|लु ");
        private static readonly Regex JA_SWITCH_OFF = JRegex.P("(スイッチ|電源|暖房|ヒーター)[^。]*(切|消)");
        private static readonly Regex NE_TURN_ON = JRegex.P("चलाउनुहोस्|अन गर्नुहोस्");
        private static readonly Regex NE_TURN_OFF = JRegex.P("बन्द|अफ");
        private static readonly Regex JA_GETS_COLD = JRegex.P("冷える|冷えない|冷え込");
        private static readonly Regex NE_MAKE_COLD = JRegex.P("चिसो बनाउनुहोस्|चिसो पार्नुहोस्");

        public static bool SeasonalReversed(string ja, string ne)
        {
            if (JA_HEATSTROKE.IsMatch(ja) && NE_FEVER.IsMatch(ne) && !NE_HEAT.IsMatch(ne)) return true;
            if (JA_SWITCH_OFF.IsMatch(ja) && NE_TURN_ON.IsMatch(ne) && !NE_TURN_OFF.IsMatch(ne)) return true;
            return JA_GETS_COLD.IsMatch(ja) && NE_MAKE_COLD.IsMatch(ne);
        }

        private static readonly string[][] SENSES = {
            new[] {"下げる(熱・血圧)", "(熱|血圧|体温|熱さまし)[^。]{0,6}下げ", "लैजा|हटाउ", "घट|कम"},
            new[] {"下げる(食器)", "(食器|お皿|皿|お膳|トレー|下膳)[^。]{0,6}下げ|下膳", "घटाउ|कम गर", "लैजा|हटाउ|उठाउ|सफा"},
            new[] {"かける(声)", "声を?かけ|声かけ", "फोन", "बोला|कुरा|भन"},
            new[] {"かける(布団)", "(布団|毛布|タオルケット|ひざ掛け|膝掛け)[^。]{0,4}かけ", "फोन|बोला", "ओढा|ढाक|राख"},
            new[] {"上がる(熱)", "熱が上が", "माथि", "बढ|आयो|आउ"},
            new[] {"出る(便)", "(便|うんち|おしっこ|尿)が出", "बाहिर", "दिसा|पिसाब|मल|मूत्र"}
        };
        private static readonly Regex[][] SENSE_P = Compile(SENSES, 1, 3);

        private static Regex[][] Compile(string[][] table, int from, int to)
        {
            var r = new Regex[table.Length][];
            for (int i = 0; i < table.Length; i++)
            {
                r[i] = new Regex[to - from + 1];
                for (int j = from; j <= to; j++) r[i][j - from] = JRegex.P(table[i][j]);
            }
            return r;
        }

        /// <summary>the sense label when the Nepali carries only the wrong sense, else null</summary>
        public static string WordSense(string ja, string ne)
        {
            for (int i = 0; i < SENSES.Length; i++)
                if (SENSE_P[i][0].IsMatch(ja) && SENSE_P[i][1].IsMatch(ne) && !SENSE_P[i][2].IsMatch(ne)) return SENSES[i][0];
            return null;
        }

        private static readonly string[][] ANTONYMS = {
            new[] {"昨日/明日", "昨日|きのう", "हिजो", "明日|あした", "भोलि"},
            new[] {"右/左", "右", "दायाँ|दाहिने", "左", "बायाँ|देब्रे"},
            new[] {"朝/夜", "朝", "बिहान", "夜|晩|夕方", "बेलुका|राति|साँझ"},
            new[] {"熱/冷", "熱い|暑い|あつい", "तातो|गर्मी", "冷たい|寒い|つめたい|さむい", "चिसो|जाडो"}
        };
        private static readonly Regex[][] ANTONYM_P = Compile(ANTONYMS, 1, 4);

        /// <summary>srcIsJa true for ja -> ne; returns the pair label when swapped, else null</summary>
        public static string AntonymSwapped(string src, string hyp, bool srcIsJa)
        {
            for (int i = 0; i < ANTONYMS.Length; i++)
            {
                Regex ja1 = ANTONYM_P[i][0], ne1 = ANTONYM_P[i][1], ja2 = ANTONYM_P[i][2], ne2 = ANTONYM_P[i][3];
                Regex[][] sides = srcIsJa ? new[] { new[] { ja1, ne1, ja2, ne2 }, new[] { ja2, ne2, ja1, ne1 } }
                                          : new[] { new[] { ne1, ja1, ne2, ja2 }, new[] { ne2, ja2, ne1, ja1 } };
                foreach (var sd in sides)
                    if (sd[0].IsMatch(src) && !sd[2].IsMatch(src) && sd[3].IsMatch(hyp) && !sd[1].IsMatch(hyp))
                        return ANTONYMS[i][0];
            }
            return null;
        }

        private static readonly string[][] COUNTERS = {
            new[] {"PERSON", "人|名", "जना"}, new[] {"TIMES", "回|度", "पटक|चोटि|पल्ट"}, new[] {"DAY", "日|日間", "दिन|गते"},
            new[] {"HOUR", "時間", "घण्टा"}, new[] {"MINUTE", "分", "मिनेट"}, new[] {"YEN", "円", "येन"}, new[] {"KG", "キロ|kg", "किलो|केजी"},
            new[] {"TIME_OCLOCK", "時", "बजे|बज्यो"}, new[] {"AGE", "歳|才", "वर्ष|बर्ष|उमेर"},
            new[] {"MONTH", "月|ヶ月|か月", "महिना|महिने|मार्च|अप्रिल|जनवरी"}};
        private static readonly Regex JA_COUNTER = JRegex.P("([0-9０-９]+)\\s*(人|名|回|度|日間|日|時間|時|分|円|キロ|kg|歳|才|ヶ月|か月|月)");
        private static readonly Regex NE_COUNTER = JRegex.P("([0-9]+)\\s*(\\S+)");
        private static readonly Regex LEADING_ZEROS = JRegex.P("^0+(?=.)");
        private static readonly Regex[] COUNTER_JA_FULL = new Regex[COUNTERS.Length];
        private static readonly Regex[] COUNTER_NE_PREFIX = new Regex[COUNTERS.Length];

        static Traps()
        {
            for (int i = 0; i < COUNTERS.Length; i++)
            {
                COUNTER_JA_FULL[i] = JRegex.P("\\A(?:" + COUNTERS[i][1] + ")\\z");   // String.matches
                COUNTER_NE_PREFIX[i] = JRegex.P("^(?:" + COUNTERS[i][2] + ")");
            }
        }

        private static Dictionary<string, HashSet<string>> Units(string t, bool ja)
        {
            var output = new Dictionary<string, HashSet<string>>();
            foreach (Match m in (ja ? JA_COUNTER : NE_COUNTER).Matches(t))
            {
                string d = m.Groups[1].Value;
                var sb = new StringBuilder();
                foreach (char c in d) sb.Append(c >= '０' && c <= '９' ? (char)('0' + c - '０') : c);
                string n = LEADING_ZEROS.Replace(sb.ToString(), "", 1);
                for (int i = 0; i < COUNTERS.Length; i++)
                {
                    bool hit = ja ? COUNTER_JA_FULL[i].IsMatch(m.Groups[2].Value) : COUNTER_NE_PREFIX[i].IsMatch(m.Groups[2].Value);
                    if (hit)
                    {
                        if (!output.TryGetValue(n, out var set)) output[n] = set = new HashSet<string>();
                        set.Add(COUNTERS[i][0]);
                    }
                }
            }
            return output;
        }

        /// <summary>"3" when 3人 became ३ पटक etc., else null. jaDigits is the kanji-to-digits form of the source.</summary>
        public static string CounterMismatch(string jaDigits, string ne)
        {
            var t = new StringBuilder();
            foreach (char c in ne) t.Append(c >= '०' && c <= '९' ? (char)('0' + c - 0x966) : c);
            Dictionary<string, HashSet<string>> a = Units(jaDigits, true), b = Units(t.ToString(), false);
            // Java iterates a HashMap: the order of keys is not defined there either; any mismatching key is reported
            var keys = new List<string>(a.Keys);
            keys.Sort(System.StringComparer.Ordinal);
            foreach (string k in keys)
            {
                if (b.TryGetValue(k, out var nb) && !a[k].Overlaps(nb)) return k;
            }
            return null;
        }

        private static readonly Regex NE_LOOP_SPLIT = JRegex.P("[\\s।॥,.!?;:\"“”()…\\-]+");

        /// <summary>the same 1-4 word group three times in a row, at least 4 letters long</summary>
        public static string NeLoop(string ne)
        {
            if (ne == null) return null;
            var w = new List<string>();
            foreach (string x in JRegex.Split(ne, NE_LOOP_SPLIT)) if (x.Length > 0) w.Add(x);
            for (int n = 1; n <= 4; n++)
            {
                for (int i = 0; i + 3 * n <= w.Count; i++)
                {
                    var g = w.GetRange(i, n);
                    if (string.Join("", g).Length < 4) continue;
                    if (Same(w, i + n, g) && Same(w, i + 2 * n, g)) return string.Join(" ", g);
                }
            }
            return null;
        }

        private static bool Same(List<string> w, int at, List<string> g)
        {
            for (int k = 0; k < g.Count; k++) if (w[at + k] != g[k]) return false;
            return true;
        }
    }
}
