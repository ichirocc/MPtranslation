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
        if (c[0].startsWith("app:")) return escaped(app(c[0].substring(4), java.util.Arrays.copyOfRange(c, 1, c.length)));
        if (c[0].equals("flow")) return flow(c[1], c[2], c[3]);
        switch (c[0]) {
            case "phr": return JaNumberPhrases.apply(c[1]);
            case "nenum": return NeNumberNormalizer.normalize(c[1]);
            case "nesaid": return NeNumberNormalizer.forNeJa(c[1]);
            case "spell": return NeSpelling.usual(c[1]);
            case "punct": return NePunctuation.restore(c[1]);
            case "nereq": return SourceWords.ne(NeRequests.rewrite(c[1]));
            case "viin": return ViNormalizer.normalize(c[1]);
            case "viam": return ViAmounts.toDigits(c[1]);
            case "visaid": return ViNormalizer.forViJa(c[1]);
            case "viread": return JaViTranslator.read(c[1], "vi");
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
            case "near": return NearPhrase.key(c[1]);
            case "heard": return nie.translator.rtranslator.voice_translation.neural_networks.voice.JaCareAsrFix.fix(c[1]);
            case "names": {
                String fixed = nie.translator.rtranslator.voice_translation.neural_networks.voice.NameHints.fix(c[1],
                        nie.translator.rtranslator.voice_translation.neural_networks.voice.NameHints.withDefaults(c[2]));
                return fixed + "|" + nie.translator.rtranslator.voice_translation.neural_networks.voice.NameHints.promptText(c[2], c[1], java.util.Arrays.asList(c[3].split("/")));
            }
            case "context": return nie.translator.rtranslator.voice_translation.neural_networks.voice.JaCareAsrFix.fixWithContext(c[1], c[2]);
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
            case "surname": return JapaneseSurnames.toKatakana(c[1], null) + "|" + PlamoTranslator.withSurnames(c[1], new ArrayList<>()).stream()
                    .map(x -> x.source + "=" + x.target).collect(java.util.stream.Collectors.joining("|"));
            case "kana": return orDash(KanaDevanagari.transliterate(c[1]));
            case "terms": return terms(c[1], c[2], c[3]);
            case "book": return orDash(c[1].equals("ne") ? Books.B.phrases.lookupNeJa(c[3]) : c[2].equals("vi") ? Books.B.vi.lookupJaVi(c[3]) : Books.B.phrases.lookupJaNe(c[3]));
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

    /** the glossaries and phrases as Translator loads them, without the user's own files; read after the overlay is set */
    private static final class Books {
        static final Books B = new Books();
        final Glossary glossary = new Glossary();
        final PhraseBook phrases = new PhraseBook();
        final List<String[]> jaVi = new ArrayList<>();
        final ViPhrases vi;

        Books() {
            try {
                UserDictionary.apply(UserDictionary.parse(open(DictOverlay.TERMS_JA_NE)), glossary, null);
                UserDictionary.apply(UserDictionary.parse(open(DictOverlay.TERMS_NE_JA)), glossary, null);
                for (UserDictionary.Entry e : UserDictionary.parse(open(DictOverlay.TERMS_EXTRA_NE_JA)).entries) glossary.putUserReverseIfAbsent(e.source, e.target);
                UserDictionary.apply(UserDictionary.parse(open(DictOverlay.PHRASES_JA_NE)), null, phrases);
                vi = ViPhrases.load(open(DictOverlay.PHRASES_JA_VI));
                for (String l : new java.io.BufferedReader(open(DictOverlay.TERMS_JA_VI)).lines().toArray(String[]::new)) {
                    String[] f = l.split("\t");
                    if (!l.startsWith("#") && f.length >= 2 && !f[0].trim().isEmpty() && !f[1].trim().isEmpty()) jaVi.add(new String[]{f[0].trim(), f[1].trim()});
                }
            } catch (java.io.IOException e) { throw new java.io.UncheckedIOException(e); }
        }
    }

    private static java.io.Reader open(DictOverlay.Dict d) throws java.io.IOException {
        return DictOverlay.open(d.id, Parity.class.getResourceAsStream("/" + d.path));
    }

    /** in one order: ja -> vi is in the table's here, in the sentence's in Rust */
    private static String terms(String src, String tgt, String text) {
        List<Glossary.Term> t = src.equals("ne") ? Books.B.glossary.termsNeJa(text, 24)
                : tgt.equals("vi") ? Glossary.longestHints(text, Books.B.jaVi) : Books.B.glossary.termsJaNe(text, null, 24);
        return t.stream().sorted(java.util.Comparator.comparing((Glossary.Term x) -> x.source)).map(x -> x.source + "=" + x.target)
                .collect(java.util.stream.Collectors.joining("|"));
    }

    /**
     * A sentence as the app prepares it for the translation model, in the app's order (PlamoTranslator.jaToNe and neToJa,
     * Translator.jaViRead): the text the model reads, its hints, and the call taken off a Nepali sentence. Without the
     * conversation, the phrase book and the model. Before and after a change of the rules: tools/changed.sh.
     */
    private static String flow(String src, String tgt, String said) {
        String x = said, call = "";
        List<Glossary.Term> terms;
        if (src.equals("ja") && tgt.equals("ne")) {
            x = JaNormalizer.normalize(ShinshuDialect.toStandard(x));
            x = JaNumberPhrases.forNepali(JaBelowZero.apply(JaIdioms.rewrite(JaNormalizer.modernize(JaAnswer.declines(x)))));
            x = JaSubject.withoutBack(x);
            terms = FixedTerms.add("ja", "ne", x, PlamoTranslator.withSurnames(x, Books.B.glossary.termsJaNe(x, null, PlamoTranslator.MAX_TERMS)));
        } else if (src.equals("ja")) {
            x = JaNumberPhrases.forVietnamese(ShinshuDialect.toStandard(x));
            terms = FixedTerms.add("ja", "vi", x, Glossary.longestHints(x, Books.B.jaVi));
        } else if (src.equals("ne")) {
            x = JaIdioms.hindiToNe(java.text.Normalizer.normalize(x, java.text.Normalizer.Form.NFC).replace('|', '।').trim());
            String[] spokenTo = NeCalls.split(NeNumberNormalizer.forNeJa(PlamoTranslator.written(x)));
            call = spokenTo[0];
            x = NeQuotes.mark(SourceWords.neInput(PlamoTranslator.deliberative(spokenTo[1])));
            terms = FixedTerms.add("ne", "ja", x, Books.B.glossary.termsNeJa(x, PlamoTranslator.MAX_TERMS));
        } else {
            x = ViNormalizer.forViJa(x);
            terms = FixedTerms.add("vi", "ja", x, new ArrayList<>());
        }
        StringBuilder hints = new StringBuilder();
        for (Glossary.Term t : terms) hints.append(hints.length() > 0 ? ";" : "").append(t.source).append('=').append(t.target).append(t.required ? "!" : "");
        return escaped(x) + "\t" + escaped(hints.toString()) + "\t" + escaped(call);
    }

    private static String issues(List<TranslationValidator.Issue> v) {
        StringBuilder b = new StringBuilder();
        for (TranslationValidator.Issue i : v) b.append(i).append(';');
        return b.toString();
    }

    private static String orDash(String s) { return s == null ? "-" : s; }

    /**
     * The app's MagiText kinds (the rules the trial switches rustText / rustTextCompare send to the Rust), with the fields
     * and the output in the same form as MagiText.pick gives them to magi_text::parity::run.
     */
    private static String app(String kind, String[] f) {
        switch (kind) {
            case "care_ne": return CareRegister.fix(f[0], f[1]);
            case "idioms": return JaIdioms.rewrite(f[0]);
            case "hindi": return JaIdioms.hindiToNe(f[0]);
            case "particles": return JaIdioms.neParticles(f[0], f[1]);
            case "day": return AddedDay.without(f[1], f[0]);
            case "unsaid": return ViUnsaidSubject.drop(f[1], f[0]);
            case "unsaid_ja": return JaUnsaidPerson.drop(f[1], f[0]);
            case "unsaid_ne": return JaAboutPerson.say(f[1], f[0]);
            case "dialect": return ShinshuDialect.toStandard(f[0]);
            case "clarify": return JaAnswer.clarify(f[0], f[1]);
            case "pieces": return orDash(NePieces.lost(f[0], f[1]));
            case "pieces_in": return NePieces.forModel(f[0]);
            case "pieces_out": return NePieces.unnamed(f[0], f[1]);
            case "person": { JaPerson.Person p = JaPerson.of(f[0]); return p == null ? "-" : p.name(); }
            case "finish_ja": return JaNeTranslator.finishJa(f[0], f[1]);
            case "finish_ne": return JaNeTranslator.finishNe(f[0], f[1]);
            case "tone": return JaTone.fit(f[1], f[2], f[0]);
            case "norm": return JaNormalizer.normalize(f[0]);
            case "modern": return JaNormalizer.modernize(f[0]);
            case "deliberative": return PlamoTranslator.deliberative(f[0]);
            case "not_without": return NeRequests.notWithout(f[0]);
            case "asks_ja": return yes(PlamoTranslator.isQuestionJa(f[0]));
            case "first_past": return yes(PlamoTranslator.firstPersonPastWithoutSubject(f[0]));
            case "tense_lost": return yes(PlamoTranslator.tenseLost(f[0], f[1]));
            case "fragment": return yes(PlamoTranslator.fragmentJa(f[0]));
            case "dropped": return yes(PlamoTranslator.droppedSentence(f[0], f[1], f[2].equals("ja")));
            case "contradicts": return yes(JaPerson.contradicts(JaPerson.Person.valueOf(f[0]), f[1]));
            case "with_subject": return JaPerson.withSubject(f[1], JaPerson.Person.valueOf(f[0]));
            case "copied": { Integer at = PlamoTranslator.copiedTurn(f[0], f[1], turns(f)); return at == null ? "-" : at.toString(); }
            case "copied_short": return yes(PlamoTranslator.repeatsLastShort(f[0], f[1], turns(f)));
            case "chrf": return Long.toHexString(Double.doubleToLongBits(QualityScorer.chrF(f[0], f[1])));
            case "score": return Long.toHexString(Double.doubleToLongBits(QualityScorer.score(f[0], f[1], f[2], java.util.Arrays.asList(f).subList(3, f.length))));
            case "alt_word": { Alternatives.WordProblem w = Alternatives.wordProblem(f[0], f[1], f[2], f[3]); return w == null ? "-" : w.name(); }
            case "alt_numbers": return yes(Alternatives.numbersKept(f[0], f[1], f[2], f[3]));
            case "alt_i": return yes(Alternatives.newlyI(f[0], f[1], f[2]));
            case "alt_agrees": return yes(Alternatives.agrees(f[0], java.util.Arrays.asList(f).subList(1, f.length)));
            case "flipped": return yes(TranslationValidator.answerDirection(JaAnswer.Kind.valueOf(f[0]), f[1], f[2]) != null);
            case "my_first": {
                List<Glossary.Term> given = new ArrayList<>();
                for (int i = 4; i + 2 < f.length; i += 3) given.add(new Glossary.Term(f[i], f[i + 1], f[i + 2].equals("1")));
                StringBuilder b = new StringBuilder();
                for (Glossary.Term t : UserGlossary.first(f[1], f[2], f[3], given)) b.append(t.source).append('\t').append(t.target).append('\t').append(t.required ? "1" : "").append('\n');
                return b.toString();
            }
            case "my_whole": { String w = UserGlossary.whole(f[1], f[2], f[3]); return w == null ? "-" : w; }
            case "my_missing": return String.valueOf(UserGlossary.missing(f[1], f[2], f[3], f[4]));
            case "zeros": {
                List<TranslationValidator.Issue> issues = new ArrayList<>();
                for (int i = 2; i + 2 < f.length; i += 3) issues.add(new TranslationValidator.Issue(
                        f[i].equals("lost") ? TranslationValidator.Kind.NUMBER_LOST : TranslationValidator.Kind.NUMBER_ADDED, f[i + 1].equals("1"), f[i + 2]));
                String out = NumberRepair.repair(f[0], issues, f[1].equals("1"));
                return out == null ? "-" : out;
            }
            case "over": return yes(SentenceEnd.complete(f[0], f[1]));
            case "alt_order": return yes(Alternatives.reordered(f[0], f[1]));
            case "check_ne": return checked(TranslationValidator.validateJaToNe(f[0], f[1], new ArrayList<>()));
            case "check_ja": return checked(TranslationValidator.validateNeToJa(f[0], f[1]));
            default: return "?";
        }
    }

    private static String yes(boolean b) { return b ? "1" : ""; }

    /** The user's own words for the my_ kinds: made-up rows, the same as MY_WORDS of examples/parity.rs (stamp "t"). */
    private static final String[][] MY_WORDS = {
            {"申し送り", "もうしおくり", "हस्तान्तरण", "bàn giao"},
            {"レク", "れく", "मनोरञ्जन", "giải trí"},
            {"目", "め", "आँखा", "mắt"},
            {"おはよう", "", "शुभ प्रभात", "chào buổi sáng"},
            {"家族会議", "かぞくかいぎ", "परिवार बैठक", "buổi họp gia đình"},
    };

    /** the turns after the input and the output, as source and translation; an unfinished turn has neither */
    private static List<PlamoPrompt.Turn> turns(String[] f) {
        List<PlamoPrompt.Turn> t = new ArrayList<>();
        for (int i = 2; i + 1 < f.length; i += 2) t.add(f[i].isEmpty() ? new PlamoPrompt.Turn(null, null) : new PlamoPrompt.Turn(f[i], f[i + 1]));
        return t;
    }

    /** as TranslationValidator.check writes the issues for the Rust */
    private static String checked(List<TranslationValidator.Issue> v) {
        StringBuilder b = new StringBuilder();
        for (TranslationValidator.Issue i : v) b.append(i.kind).append('\t').append(i.hard ? "1" : "").append('\t').append(i.detail == null ? "" : "+" + i.detail).append('\n');
        return b.toString();
    }

    /** one line: a line break and a tab of the output written as \\n and \\t */
    private static String escaped(String s) { return s == null ? "null" : s.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t"); }

    /** in, out[, a files dir with user_dict/overlay, where to write the dictionaries with those changes in them] */
    public static void main(String[] a) throws Exception {
        // -Dmagi.compare: every rule also through the app's own Rust entry (MagiText, the mode of the setting rustTextCompare), by
        // the fields the app's code gives it; needs the library of tools/jni-host on java.library.path
        boolean compare = System.getProperty("magi.compare") != null;
        // -Dmagi.rust: the Rust's answers are the ones used (the setting rustText): the output of this run against a run
        // without it shows what the switch would change, the reading back of an answer included
        if (System.getProperty("magi.rust") != null) {
            MagiText.configure(MagiText.ON);
            if (MagiText.mode() != MagiText.ON) throw new IllegalStateException("not on: " + MagiText.line());
        }
        if (compare) {
            MagiText.onDiff = (kind, in) -> System.err.println("differs\t" + kind + "\t" + in.replace("\n", "\\n"));
            MagiText.configure(MagiText.COMPARE);
            if (MagiText.mode() != MagiText.COMPARE) throw new IllegalStateException("not compared: " + MagiText.line());
        }
        List<UserGlossary.Row> mine = new ArrayList<>();
        for (String[] r : MY_WORDS) mine.add(new UserGlossary.Row(r[0], r[1], r[2], r[3]));
        UserGlossary.set(mine);
        if (a.length > 3) {
            DictOverlay.init(new java.io.File(a[2]));
            for (DictOverlay.Dict d : new DictOverlay.Dict[]{DictOverlay.ASR_CARE_FIX, DictOverlay.HINT_WORDS, DictOverlay.NAME_KANJI, DictOverlay.PLACE_KANJI, DictOverlay.NAME_FIX,
                    DictOverlay.ASR_HINT_WORDS, DictOverlay.PERSON_NAMES, DictOverlay.SURNAMES, DictOverlay.GIVEN_NAMES,
                    DictOverlay.TERMS_JA_NE, DictOverlay.TERMS_NE_JA, DictOverlay.TERMS_JA_VI, DictOverlay.TERMS_EXTRA_NE_JA, DictOverlay.PHRASES_JA_NE, DictOverlay.PHRASES_JA_VI})
                try (java.io.BufferedReader r = new java.io.BufferedReader(open(d))) {
                    Files.write(Paths.get(a[3], d.id + ".tsv"), r.lines().collect(java.util.stream.Collectors.toList()), StandardCharsets.UTF_8);
                }
        }
        List<String> out = java.util.Arrays.stream(new String(Files.readAllBytes(Paths.get(a[0])), StandardCharsets.UTF_8).split("\n")).parallel()
                .filter(l -> !l.isEmpty()).map(l -> l + "\t" + run(l)).collect(java.util.stream.Collectors.toList());
        Files.write(Paths.get(a[1]), out, StandardCharsets.UTF_8);
        if (compare || MagiText.mode() == MagiText.ON) System.err.println("compared\t" + MagiText.line());
    }
}
