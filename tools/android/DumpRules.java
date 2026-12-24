package nie.translator.rtranslator.jane;

import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import java.util.regex.Pattern;

/**
 * Writes the rule tables of the Android app's jane package as the TSV files in core-rs/src/rules
 * (see tools/android/sync_rules.sh). The tables are read by reflection, so nothing is copied by hand.
 */
public final class DumpRules {
    private static final String[] CLASSES = {"HintWords", "JaNumberPhrases", "JaRequests", "NeRequests", "NeNumberNormalizer", "NeSpelling", "NePunctuation",
            "ViNormalizer", "ViRequests", "NeCalls", "NeQuotes", "NeStops", "NeVerbHint", "JaSubject", "ViCapitals", "PersonNames", "PhraseBook", "JaNormalizer", "JaIdioms"};

    private static String esc(String s) { return s.replace("\t", "\\t").replace("\n", "\\n"); }

    private static Field open(Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private static String regex(Pattern p) { return ((p.flags() & Pattern.CASE_INSENSITIVE) != 0 ? "(?i)" : "") + esc(p.pattern()); }

    private static String str(Class<?> c, Object o, String name) throws Exception {
        Object v = open(c, name).get(o);
        return v == null ? "" : esc((String) v);
    }

    private static Class<?> jane(String name) throws Exception { return Class.forName("nie.translator.rtranslator.jane." + name); }

    public static void main(String[] a) throws Exception {
        Path dir = Paths.get(a[0]);
        String head = "# Written by tools/android/DumpRules.java from MagiTranslator " + a[1] + "; do not edit by hand.";
        List<String> out = new ArrayList<>();

        Class<?> rule = jane("FixedTerms$Rule");
        out.add(head);
        out.add("# from\tto\tpattern\ttranslation ($1: the digits of group 1)\tnot when this is in the text");
        for (Object r : (Object[]) open(jane("FixedTerms"), "RULES").get(null))
            out.add(String.join("\t", str(rule, r, "src"), str(rule, r, "tgt"), str(rule, r, "regex"), str(rule, r, "out"), str(rule, r, "unlessRegex")));
        write(dir, "fixed_terms.tsv", out);

        Class<?> row = jane("HintSkip$Row");
        out.add(head);
        out.add("# way\tterm\ttranslation\tthe hint stays when this is in the text");
        for (Object r : (Object[]) open(jane("HintSkip"), "ROWS").get(null))
            out.add(String.join("\t", str(row, r, "way"), str(row, r, "word"), str(row, r, "target"), str(row, r, "unlessRegex")));
        write(dir, "hint_skip.tsv", out);

        out.add(head);
        out.add("# language\tpattern\treplacement");
        for (String lang : new String[]{"JA", "NE", "VI"})
            for (Object[] r : (Object[][]) open(jane("SourceWords"), lang).get(null))
                out.add(lang.toLowerCase() + "\t" + regex((Pattern) r[0]) + "\t" + esc((String) r[1]));
        // the dialects of Vietnamese, and Nepali spellings that depend on the words beside them
        for (String[] t : new String[][]{{"vi-dialect", "ViDialect", "RULES"}, {"ne-spelling", "NeSpelling", "SENTENCE"}})
            for (Object[] r : (Object[][]) open(jane(t[1]), t[2]).get(null))
                out.add(t[0] + "\t" + regex((Pattern) r[0]) + "\t" + esc((String) r[1]));
        write(dir, "source_words.tsv", out);

        out.add(head);
        out.add("# name\tkind (p: pattern, w: words, m: key => value)\tvalue(s)");
        for (String name : CLASSES)
            for (Field f : jane(name).getDeclaredFields()) {
                if (!Modifier.isStatic(f.getModifiers())) continue;
                // read from ne_spelling.tsv
                if (name.equals("NeSpelling") && (f.getName().equals("TABLE") || f.getName().equals("ALONE"))) continue;
                f.setAccessible(true);
                Object v = f.get(null);
                String line = null;
                if (v instanceof Pattern) line = "p\t" + regex((Pattern) v);
                else if (v instanceof String[]) line = "w\t" + String.join("\t", (String[]) v);
                else if (v instanceof String[][]) {
                    StringBuilder b = new StringBuilder("m");
                    for (String[] p : (String[][]) v) b.append('\t').append(esc(p[0])).append(" => ").append(esc(p[1]));
                    line = b.toString();
                } else if (v instanceof Collection) {
                    TreeSet<String> words = new TreeSet<>();
                    for (Object x : (Collection<?>) v) words.add((String) x);
                    line = "w\t" + String.join("\t", words);
                } else if (v instanceof Map) {
                    TreeSet<String> pairs = new TreeSet<>();
                    for (Map.Entry<?, ?> e : ((Map<?, ?>) v).entrySet())
                        pairs.add(e.getKey() + " => " + esc(e.getValue() instanceof String[] ? String.join(" ", (String[]) e.getValue()) : e.getValue().toString()));
                    line = "m\t" + String.join("\t", pairs);
                }
                if (line != null) out.add(name + "." + f.getName() + "\t" + line);
            }
        // the patterns ViCapitals builds from the names of people
        Method names = jane("ViCapitals").getDeclaredMethod("names");
        names.setAccessible(true);
        Pattern[] built = (Pattern[]) names.invoke(null);
        for (int i = 0; i < built.length; i++) out.add("ViCapitals.NAMES" + i + "\tp\t" + regex(built[i]));
        write(dir, "tables.tsv", out);
    }

    private static void write(Path dir, String name, List<String> lines) throws Exception {
        try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(dir.resolve(name), StandardCharsets.UTF_8))) {
            for (String l : lines) w.print(l + "\n");
        }
        System.out.println(name + ": " + lines.size() + " lines");
        lines.clear();
    }
}
