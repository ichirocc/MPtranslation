using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using MagiCheck;

internal static class Program
{
    private static int fails;

    private static void Check(bool ok, string what)
    {
        if (!ok) { fails++; Console.WriteLine("FAIL " + what); }
    }

    private static string Issues(List<Issue> list) => string.Concat(list.Select(i => i + ";"));

    private static bool Has(List<Issue> list, Kind k, bool hard = true) => list.Any(i => i.Kind == k && i.Hard == hard);

    private static int Main(string[] args)
    {
        Console.OutputEncoding = Encoding.UTF8;
        if (args.Length == 3 && args[0] == "diff") return Diff(args[1], args[2]);
        if (args.Length == 1 && args[0] == "serve") return Serve();

        // Cases from MagiTranslator's validator tests and the failures it was built for.
        Check(Has(TranslationValidator.ValidateJaToNe("薬を飲まないでください。", "औषधि खानुहोस्।"), Kind.NEGATION_LOST), "ja-ne negation lost");
        Check(TranslationValidator.HardCount(TranslationValidator.ValidateJaToNe("薬を飲まないでください。", "औषधि नखानुहोस्।")) == 0, "ja-ne negation kept");
        Check(Has(TranslationValidator.ValidateJaToNe("3時に来てください。", "४ बजे आउनुहोस्।"), Kind.NUMBER_LOST), "ja-ne number lost");
        Check(Has(TranslationValidator.ValidateJaToNe("500円です。", "५०० युआन हो।"), Kind.CURRENCY_MISMATCH), "ja-ne yuan for yen");
        Check(Has(TranslationValidator.ValidateJaToNe("昨日行きました。", "भोलि गएँ।"), Kind.ANTONYM_SWAPPED), "ja-ne antonym");
        Check(Has(TranslationValidator.ValidateJaToNe("トイレはどこですか？", "शौचालय छ?"), Kind.WH_LOST), "ja-ne wh lost");
        Check(Has(TranslationValidator.ValidateJaToNe("かゆいですか？", "दुख्छ?"), Kind.CARE_WORD_SWAPPED), "ja-ne itch as pain");
        Check(Has(TranslationValidator.ValidateJaToNe("行きます", "पहिलो पहिलो पहिलो पहिलो"), Kind.REPETITION), "ja-ne loop");
        Check(Has(TranslationValidator.ValidateJaToNe("行きます", "  "), Kind.EMPTY), "ja-ne empty");
        Check(Has(TranslationValidator.ValidateJaToNe("行きます", "行きます"), Kind.UNTRANSLATED_SOURCE_SCRIPT), "ja-ne untranslated");
        Check(Has(TranslationValidator.ValidateNeToJa("औषधि नखानुहोस्।", "薬を飲んでください。"), Kind.NEGATION_LOST), "ne-ja negation lost");
        Check(TranslationValidator.HardCount(TranslationValidator.ValidateNeToJa("औषधि नखानुहोस्।", "薬を飲まないでください。")) == 0, "ne-ja negation kept");
        Check(Has(TranslationValidator.ValidateNeToJa("यो कति हो?", "これは何ですか？"), Kind.QUESTION_WORD_LOST), "ne-ja quantity as 何");
        Check(Has(TranslationValidator.ValidateNeToJa("नेपालबाट आएँ।", "インドから来ました。"), Kind.PLACE_MISSING), "ne-ja place");
        Check(Has(TranslationValidator.ValidateNeToJa("नेपालबाट आएँ।", "北ネパールから来ました。"), Kind.PLACE_ADDED), "ne-ja invented direction");
        Check(Has(TranslationValidator.ValidateNeToJa("१,००० रुपैयाँ छ।", "1000円です。"), Kind.CURRENCY_MISMATCH), "ne-ja rupee as yen");
        Check(TranslationValidator.HardCount(TranslationValidator.ValidateNeToJa("१,००० रुपैयाँ छ।", "1000ルピーです。")) == 0, "ne-ja rupee kept");
        Check(Has(TranslationValidator.ValidateNeToJa("तीन जना आए।", "2人来ました。"), Kind.NUMBER_LOST), "ne-ja number word");
        Check(Has(TranslationValidator.ValidateJaToNe("３人で行きます。", "३ पटक जान्छु।"), Kind.COUNTER_MISMATCH, false), "ja-ne counter swap (soft)");
        Check(Has(TranslationValidator.ValidateNeToJa("सुजुकीज्यूले चिया पिउनुभयो।", "私がお茶を飲みました。"), Kind.PERSON_REVERSED), "ne-ja person");

        // Parity with the Java original: each line is "direction TAB source TAB output TAB issues printed by Java".
        string fixture = Path.Combine(AppContext.BaseDirectory, "fixtures", "java_parity.tsv");
        int parity = 0;
        foreach (string line in File.ReadLines(fixture, Encoding.UTF8))
        {
            string[] c = line.Split('\t');
            var list = c[0] == "ja-ne" ? TranslationValidator.ValidateJaToNe(c[1], c[2]) : TranslationValidator.ValidateNeToJa(c[1], c[2]);
            Check(Issues(list) == c[3], "java parity: " + c[1] + " / " + c[2] + " -> " + Issues(list) + " (java " + c[3] + ")");
            parity++;
        }
        Check(parity >= 150, "java parity fixture read");

        // Score: lower is better, 0 = no hard issue, -1 = pair not checked.
        Check(TranslationValidator.Score("薬を飲まないでください。", "ja", "औषधि नखानुहोस्।", "ne", out _) == 0, "score clean");
        int lost = TranslationValidator.Score("薬を飲まないでください。", "ja", "औषधि खानुहोस्।", "ne", out _);
        int empty = TranslationValidator.Score("薬を飲まないでください。", "ja", "", "ne", out _);
        Check(lost > 0 && empty > lost, "score order");
        Check(TranslationValidator.Score("こんにちは", "ja", "Xin chào", "vi", out _) == -1, "vi not checked");

        // Java regex classes: \d is ASCII only (a Devanagari digit is converted first, not matched as \d).
        Check(Numbers.Of("१२ जना").SequenceEqual(new[] { "12" }), "devanagari digits");
        Check(Numbers.Of("１，０００円").SequenceEqual(new[] { "1000" }), "full-width thousands");
        Check(Numbers.Of("दुई सय").SequenceEqual(new[] { "200" }), "nepali multiplier");
        Check(KanjiNumber.ToDigits("三時半に十分休みます") == "3時30分に十分休みます", "kanji numbers");

        if (fails > 0) { Console.WriteLine(fails + " failure(s)"); return 1; }
        Console.WriteLine("MagiCheck tests passed");
        return 0;
    }

    // For test harnesses: each stdin line "src_lang TAB dst_lang TAB source TAB output" is answered with
    // "score TAB hard issue kinds" (score as the core's validator callback returns it).
    private static int Serve()
    {
        var stdin = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
        var stdout = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)) { AutoFlush = true };
        string line;
        while ((line = stdin.ReadLine()) != null)
        {
            string[] c = line.Split('\t');
            if (c.Length < 4) { stdout.WriteLine("-1\t"); continue; }
            int score = TranslationValidator.Score(c[2], c[0], c[3], c[1], out var issues);
            stdout.WriteLine(score + "\t" + TranslationValidator.HardKinds(issues));
        }
        return 0;
    }

    private static int Diff(string input, string output)
    {
        using var w = new StreamWriter(output, false, new UTF8Encoding(false));
        foreach (string line in File.ReadLines(input, Encoding.UTF8))
        {
            string[] c = line.Split('\t');
            var list = c[0] == "ja-ne" ? TranslationValidator.ValidateJaToNe(c[1], c[2]) : TranslationValidator.ValidateNeToJa(c[1], c[2]);
            w.WriteLine(Issues(list));
        }
        return 0;
    }
}
