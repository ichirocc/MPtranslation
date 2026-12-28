package nie.translator.rtranslator.jane;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;

/** The Android side of core-rs/examples/prep_tsv.rs and check_tsv.rs: the same lines, the same output format. */
public final class Parity {
    private static String run(String line) {
        String[] c = line.split("\t", -1);
        switch (c[0]) {
            case "phr": return JaNumberPhrases.apply(c[1]);
            case "nenum": return NeNumberNormalizer.normalize(c[1]);
            case "spell": return NeSpelling.usual(c[1]);
            case "punct": return NePunctuation.restore(c[1]);
            case "nereq": return SourceWords.ne(NeRequests.rewrite(c[1]));
            case "viin": return ViNormalizer.normalize(c[1]);
            case "call": return String.join("|", NeCalls.split(c[1]));
            case "last": return NeCalls.withoutLast(c[1]);
            case "quote": return NeQuotes.mark(c[1]);
            case "phrvi": return JaNumberPhrases.forVietnamese(c[1]);
            case "phrne": return JaNumberPhrases.forNepali(c[1]);
            case "withback": return JaSubject.withBack(c[1]);
            case "back": return JaSubject.withoutBack(c[1]);
            case "subj": {
                List<String[]> turns = new ArrayList<>();
                for (int i = 3; i + 1 < c.length; i += 2) turns.add(new String[]{c[i], c[i + 1]});
                return JaSubject.add(c[1], c[2].isEmpty() ? null : c[2], turns);
            }
            case "usual": return PhraseBook.phraseKey(c[1]);
            case "declines": return JaAnswer.declines(c[1]);
            case "count": return orDash(CountingNumbers.toNe(c[1]));
            case "neg": return orDash(NegRequest.repair(c[1], c[2]));
            case "hint": {
                StringBuilder b = new StringBuilder();
                for (Glossary.Term t : FixedTerms.add(c[1], c[2], c[3], new ArrayList<>()))
                    b.append(b.length() == 0 ? "" : "|").append(t.source).append('=').append(t.target);
                return b.toString();
            }
            case "own": { StringBuilder b = new StringBuilder(); for (Glossary.Term t : FixedTerms.add(c[1], c[2], c[3], new ArrayList<>())) b.append(b.length() == 0 ? "" : "|").append(t.source).append("=").append(t.target); return b.toString(); }
            case "jarep": return String.valueOf(nie.translator.rtranslator.jane.ir.Traps.jaRepeats(c[1]));
            case "tone": return JaTone.fit(c[2], c[1], c[3]);
            case "dialect": return ShinshuDialect.toStandard(c[1]);
            case "day": return AddedDay.without(c[1], c[2]);
            case "keyja": return PhraseBook.keyJa(c[1]);
            case "ja-ne": return issues(TranslationValidator.validateJaToNe(c[1], c[2], new ArrayList<>()));
            case "ne-ja": return issues(TranslationValidator.validateNeToJa(c[1], c[2]));
            default: return "?";
        }
    }

    private static String issues(List<TranslationValidator.Issue> v) {
        StringBuilder b = new StringBuilder();
        for (TranslationValidator.Issue i : v) b.append(i).append(';');
        return b.toString();
    }

    private static String orDash(String s) { return s == null ? "-" : s; }

    public static void main(String[] a) throws Exception {
        List<String> out = new ArrayList<>();
        for (String l : new String(Files.readAllBytes(Paths.get(a[0])), StandardCharsets.UTF_8).split("\n"))
            if (!l.isEmpty()) out.add(l + "\t" + run(l));
        Files.write(Paths.get(a[1]), out, StandardCharsets.UTF_8);
    }
}
