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
            case "count": return orDash(CountingNumbers.toNe(c[1]));
            case "neg": return orDash(NegRequest.repair(c[1], c[2]));
            case "hint": {
                StringBuilder b = new StringBuilder();
                for (Glossary.Term t : FixedTerms.add(c[1], c[2], c[3], new ArrayList<>()))
                    b.append(b.length() == 0 ? "" : "|").append(t.source).append('=').append(t.target);
                return b.toString();
            }
            case "modern": return JaNormalizer.modernize(c[1]);
            case "idioms": return JaIdioms.rewrite(c[1]);
            case "javi": return JaNumberPhrases.forVietnamese(c[1]);
            case "necall": { String[] r = NeCalls.split(c[1]); return r[0] + "|" + r[1]; }
            case "nelast": return NeCalls.withoutLast(c[1]);
            case "nequote": return NeQuotes.mark(c[1]);
            case "jasubj": return JaSubject.add(JaSubject.withoutBack(c[1]), null, null);
            case "names": {
                StringBuilder b = new StringBuilder();
                for (Glossary.Term t : PersonNames.add(c[1], c[2], c[3], new ArrayList<>()))
                    b.append(b.length() == 0 ? "" : "|").append(t.source).append('=').append(t.target);
                return b.toString();
            }
            case "jarep": return String.valueOf(nie.translator.rtranslator.jane.ir.Traps.jaRepeats(c[1]));
            case "keyja": return PhraseBook.keyJa(c[1]);
            case "pkey": return PhraseBook.phraseKey(c[1]);
            case "book": return orDash(Books.JA_NE.lookupJaNe(c[1]));
            case "vibook": return orDash(Books.JA_VI.lookupJaVi(c[1]));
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

    /** the built-in phrase books of the app (-Dassets=app/src/main/assets/jane) */
    private static final class Books {
        static final PhraseBook JA_NE = new PhraseBook();
        static final ViPhrases JA_VI;
        static {
            try {
                String dir = System.getProperty("assets");
                UserDictionary.Parsed p = UserDictionary.parse(Files.newBufferedReader(Paths.get(dir, "phrases_builtin.tsv"), StandardCharsets.UTF_8));
                for (UserDictionary.Entry e : p.entries) JA_NE.add(e.source, e.target, e.jaToNeOnly, e.neToJaOnly, !e.wholeOnly);
                JA_VI = ViPhrases.load(Files.newBufferedReader(Paths.get(dir, "phrases_ja_vi.tsv"), StandardCharsets.UTF_8));
            } catch (java.io.IOException e) {
                throw new IllegalStateException(e);
            }
        }
    }

    private static String orDash(String s) { return s == null ? "-" : s; }

    public static void main(String[] a) throws Exception {
        List<String> out = new ArrayList<>();
        for (String l : new String(Files.readAllBytes(Paths.get(a[0])), StandardCharsets.UTF_8).split("\n"))
            if (!l.isEmpty()) out.add(l + "\t" + run(l));
        Files.write(Paths.get(a[1]), out, StandardCharsets.UTF_8);
    }
}
