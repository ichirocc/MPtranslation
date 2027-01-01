package nie.translator.rtranslator.jane;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.concurrent.atomic.AtomicLong;
import java.util.stream.Collectors;
import java.util.stream.IntStream;

/**
 * Made-up conversations through PlamoTranslator, once in Java and once in Rust (RustPlamo): every call of the model with its
 * prompt, slot, draft and token cap, every log line, every answer and the notes after it must be the same (plamo_parity.sh).
 * The model is made up too: mostly the right translation of the pair, else something wrong in one of the ways the rules
 * are there for (a lost sentence, an earlier turn again, a loop, another number, nothing, a prompt too long, a cancel).
 * The Nepali texts of the repository with a number said in words are each said once as well: the pairs hold too few of them.
 * Then sentences of Japanese and Vietnamese the same way through JaViTranslator (RustPlamo, src/plamo/vi.rs).
 */
public final class PlamoParity {
    private static final List<String[]> PAIRS = new ArrayList<>();
    private static final Map<String, String> RIGHT = new HashMap<>();
    /** Nepali texts the number rules change (NeNumberNormalizer.forNeJa), those of the rules' own tests among them */
    private static final List<String> NUMBERS = new ArrayList<>();
    private static final int STEPS = 30;
    private static final ThreadLocal<Session> NOW = new ThreadLocal<>();
    private static final AtomicLong SENTENCES = new AtomicLong(), CALLS = new AtomicLong();
    private static final Map<String, AtomicLong> LABELS = new java.util.concurrent.ConcurrentSkipListMap<>();

    /** one conversation; the same seed gives the same one as long as it asks the same */
    private static final class Session implements TextCompletion {
        final Random say, model;
        final boolean far, unread, ahead, wild, count;
        final List<String> log = new ArrayList<>();
        final PlamoTranslator pt;
        long clock = 1_000_000;
        String spoken = "";
        /** what is said first, in Nepali, before anything made up */
        final java.util.ArrayDeque<String> given = new java.util.ArrayDeque<>();

        Session(long seed, Glossary glossary, PhraseBook phrases, boolean count) {
            say = new Random(seed);
            model = new Random(seed + 7);
            this.count = count;
            far = say.nextInt(4) == 0;
            unread = say.nextInt(3) > 0;
            ahead = say.nextInt(3) == 0;
            wild = say.nextInt(3) == 0;
            pt = new PlamoTranslator(this, glossary);
            pt.setPhraseBook(phrases);
            pt.setTightJaCap(say.nextBoolean());
            pt.setReadAhead(say.nextInt(3) == 0);
            pt.setColdNoHistory(say.nextBoolean());
            pt.setCountingFix(say.nextBoolean());
            pt.setNumberRepair(say.nextBoolean());
            pt.setOneExample(say.nextBoolean());
            pt.setShortHistory(say.nextInt(4) == 0);
            pt.setExamples(say.nextInt(8) > 0);
            pt.setPolite(say.nextInt(8) > 0);
            pt.setUserNames(say.nextBoolean() ? "" : "東=ひがし、優＝ユウ/ゆう，花子=はなこ, =x、空=");
            if (say.nextInt(4) > 0) pt.setBacklog(() -> { boolean b = model.nextInt(4) == 0; log.add("backlog " + b); return b; });
            if (say.nextBoolean()) pt.setRescue(this::rescue);
        }

        private String rescue(String text, String src, String tgt) throws Exception {
            log.add("rescue " + text + " " + src);
            switch (model.nextInt(8)) {
                case 0: return null;
                case 1: throw new java.io.IOException("no memory");
                case 2: throw new IllegalStateException("x");
                case 3: throw new java.io.IOException(model.nextInt(4) == 0 ? "cancelled" : "gone");
                default: return " " + RIGHT.getOrDefault(text, "");
            }
        }

        String far(String src, String tgt, String text, List<PlamoPrompt.Turn> conversation) {
            if (!far) return null;
            log.add("far " + src + tgt + text + conversation.stream().map(t -> t.source + "=" + t.translation).collect(Collectors.toList()));
            int k = model.nextInt(6);
            if (k == 0) throw new IllegalStateException("x");
            return k == 1 ? null : k == 2 ? " " : answer(text, "");
        }

        /** the translation of `text` by a model that is sometimes wrong */
        private String answer(String text, String prompt) {
            String right = RIGHT.get(text);
            if (right == null) {   // a text the rules have rewritten, or several sentences
                StringBuilder b = new StringBuilder();
                for (String s : text.split("(?<=[。।？?！!])")) b.append(RIGHT.getOrDefault(s.trim(), "")).append(' ');
                right = b.toString().trim();
                if (right.isEmpty()) {
                    boolean ja = text.chars().anyMatch(c -> c >= 0x3040 && c <= 0x9FFF);
                    String[] p = PAIRS.get(Math.floorMod(text.hashCode(), PAIRS.size()));
                    right = ja ? p[1] : p[0];
                }
            }
            int k = model.nextInt(wild ? 24 : 60);
            switch (k) {
                case 0: return "";
                case 1: { String[] s = right.split("(?<=[。।？?！!])"); return s[0]; }
                case 2: return right + " " + right.split(" ")[0] + " " + right.split(" ")[0] + " " + right.split(" ")[0] + " " + right.split(" ")[0];
                case 3: return right.replaceFirst("([0-9])", "$1\\0").replaceFirst("([०-९])", "$1०");   // each in its own script: a digit is ASCII only here, every script's on Android
                case 4: return right.replaceFirst("[0-9]+", "9").replaceFirst("[०-९]+", "९");
                case 5: { String[] p = PAIRS.get(model.nextInt(PAIRS.size())); return text.chars().anyMatch(c -> c >= 0x3040 && c <= 0x9FFF) ? p[1] : p[0]; }
                case 6: case 7: {   // an earlier turn again
                    int at = prompt.indexOf("output"), msg = at < 0 ? -1 : prompt.indexOf("<|plamo:msg|>", at), end = msg < 0 ? -1 : prompt.indexOf("<|plamo:tag|>", msg);
                    return end < 0 ? right : prompt.substring(msg + 13, end);
                }
                case 8: return "<|plamo:tag|> " + right + " ";
                case 9: return "私は" + right;
                case 10: return right.replace("ाउनुहोस्", "ाउनुहोला न").replace("ません", "ます").replace("न", "");
                case 11: return right.replaceAll("[।。]", "");
                case 12: return "म " + right;
                case 13: return null;
                default: return right;
            }
        }

        @Override public String complete(String prompt, int most, String... stops) { throw new IllegalStateException(); }
        @Override public String complete(int slot, String prompt, int most, String... stops) {
            log.add("warm " + slot + " " + most + " " + prompt);
            return "";
        }
        @Override public String complete(int slot, String prompt, int most, java.util.function.Consumer<String> draft, int repeats, String... stops) throws Exception {
            log.add("complete " + slot + " " + most + " " + repeats + " " + (draft != null) + " " + prompt);
            if (count) CALLS.incrementAndGet();
            clock += 100 + model.nextInt(900);
            int k = model.nextInt(wild ? 25 : 80);
            if (k == 0) throw new java.io.IOException("prompt too long");
            if (k == 1 && model.nextInt(3) == 0) throw new java.io.IOException(model.nextBoolean() ? "cancelled" : "cancel asked");
            if (k == 2 && model.nextInt(4) == 0) throw new IllegalStateException("closed");
            String out = answer(PlamoPrompt.source(prompt), prompt);
            if (draft != null && out != null) { draft.accept(out.substring(0, out.length() / 2)); draft.accept(out); }
            return out;
        }
        @Override public int unread(int slot, String prefix) {
            log.add("unread " + slot + " " + prefix);
            return unread ? model.nextInt(4) == 0 ? 0 : model.nextInt(160) : -1;
        }
        @Override public boolean readAhead(int slot, String prefix, java.util.function.BooleanSupplier stop) {
            log.add("ahead " + slot + " " + prefix + stop.getAsBoolean());
            return ahead;
        }

        private String sentence(boolean ja) {
            String[] p = PAIRS.get(say.nextInt(PAIRS.size()));
            return ja ? p[0] : p[1];
        }

        /** a line of the phrase book with a name (NamedPhrase) */
        private String named(String name) {
            String ja = PAIRS.get(say.nextInt(PAIRS.size()))[0];
            return ja.contains("利用者さん") ? ja.replace("利用者さん", name) : name + "、" + ja;
        }

        private String text(boolean ja) {
            String last = spoken;
            switch (say.nextInt(20)) {
                case 0: return ja ? List.of("はい。", "いいえ、結構です。", "大丈夫です", "お願いします。", "元気です。あなたは？").get(say.nextInt(5)) : List.of("हो।", "दिदी!", "दाइ, नमस्ते।", "राम जी, " + sentence(false), "धन्यवाद").get(say.nextInt(5));
                case 1: return ja ? List.of("一、二、三。", "十五十六十七", "三。", "に。", "よん。", "じゅうはち。", "さん。").get(say.nextInt(7)) : "एक, दुई, तीन";
                case 2: return sentence(ja) + "\n" + sentence(ja) + (say.nextBoolean() ? "\r\n\n```\n12\n" : "\n") + "・" + sentence(ja);
                case 3: return say.nextInt(20) + ". " + sentence(ja);
                case 4: case 5: { StringBuilder b = new StringBuilder(); for (int i = 2 + say.nextInt(3); i > 0; i--) b.append(sentence(ja)).append(ja ? "。" : "। "); return b.toString(); }
                case 6: { StringBuilder b = new StringBuilder(); for (int i = 6 + say.nextInt(6); i > 0; i--) b.append(sentence(ja)).append(ja ? "、" : ", "); return b.toString(); }
                case 7: return ja ? "マカオ、マニラ、トマト、ピザ。" : sentence(false);
                case 8: return last.isEmpty() ? sentence(ja) : last;
                case 9: return ja ? List.of("東さんは氷点下5度です", "優くんが来ました。", "佐藤さん、花子ちゃん、三人です。", "売上は8億5000万円です。", "食べないでください。", named("田中さん"), named("アシャさん"), named("東様"), "ほかの" + named("佐藤さん")).get(say.nextInt(9)) : "ब्रेक लगाउन बिर्सें।";
                case 10: return ja ? "「" + sentence(true) + "」" : " " + sentence(false) + " | ";
                case 11: return "";
                case 12: return "??";
                default: return sentence(ja);
            }
        }

        void step() {
            clock += List.of(300, 2_000, 8_000, 20_000, 45_000, 400_000).get(Math.min(5, (int) Math.abs(say.nextGaussian() * 2)));
            switch (say.nextInt(24)) {
                case 0: pt.clearConversation(); return;
                case 1: { String[] p = PAIRS.get(say.nextInt(PAIRS.size())); pt.addTurnJaNe(p[0], p[1]); return; }
                case 2: pt.setShortHistory(say.nextBoolean()); return;
                case 3: pt.setReadAhead(say.nextBoolean()); return;
                case 4: case 5: case 6: case 7: case 8:
                    try { pt.warmUp(() -> { boolean b = model.nextInt(6) == 0; log.add("stop " + b); return b; }); } catch (Exception e) { log.add("warm " + e); }
                    log.add(pt.warmSkips() + " " + pt.readsAhead() + " " + pt.restsWhenHot());
                    return;
                default:
            }
            boolean ja = given.isEmpty() && say.nextInt(5) > 1;
            String text = given.isEmpty() ? text(ja) : given.poll();
            switch (say.nextInt(12)) {
                case 0: pt.noHistoryNext(); break;
                case 1: pt.lastTurnNext(); break;
                case 2: pt.lastTurnNext(); pt.noExamplesNext(); break;
                case 3: pt.fallbackAfterNano(); break;
                case 4: pt.apartNext(); break;
                default:
            }
            boolean alone = say.nextInt(25) == 0;
            if (alone) PlamoTranslator.only.set((s, t, x, c) -> { log.add("alone " + x); return model.nextInt(5) == 0 ? " " : answer(x, ""); });
            boolean drafts = say.nextInt(3) > 0;
            pt.setDraftListener(drafts ? d -> log.add("draft " + d) : null);
            log.add("say " + text);
            String how = "=";
            JaNeTranslator.Result r = null;
            try {
                r = pt.translate(text, ja ? "ja" : "ne", ja ? "ne" : "ja");
                spoken = text;
            } catch (Exception e) {
                how = RustPlamo.failed(e);
            } finally {
                PlamoTranslator.only.remove();
            }
            if (count) {
                SENTENCES.incrementAndGet();
                LABELS.computeIfAbsent(r == null ? how : r.candidates.isEmpty() ? "nothing" : r.candidates.get(0).label, k -> new AtomicLong()).incrementAndGet();
            }
            log.add(RustPlamo.describe(how, r, List.of()) + pt.historyExpired + " " + pt.historyUnread + " " + pt.retrySkipped + " " + pt.historyCopied + " " + pt.numberRepaired + " " + pt.historySize());
        }

        List<String> all(int steps) {
            NOW.set(this);
            for (int i = 0; i < steps || !given.isEmpty(); i++) step();
            NOW.remove();
            return log;
        }
    }

    /** conversation i of a run: the first n are made up, those after them say the numbers */
    private static List<String> session(int i, int n, long first, Glossary glossary, PhraseBook phrases, boolean count) {
        Session s = new Session(first + i, glossary, phrases, count);
        if (i >= n) s.given.addAll(NUMBERS.subList((i - n) * STEPS, Math.min(NUMBERS.size(), (i - n + 1) * STEPS)));
        return s.all(i < n ? STEPS : 0);
    }

    /** Japanese, Vietnamese: sentences said, and those a translation is made up of */
    private static final List<List<String>> SAID = List.of(new ArrayList<>(), new ArrayList<>()), PARTS = List.of(new ArrayList<>(), new ArrayList<>());

    /** one sentence of Japanese <-> Vietnamese (JaViTranslator) with a made-up model, and all that was asked and shown */
    private static List<String> vietnamese(long seed, List<String[]> terms) {
        Random r = new Random(seed * 1_000_003L);
        List<String> log = new ArrayList<>();
        boolean ja = r.nextInt(5) > 0;
        List<String> said = SAID.get(ja ? 0 : 1), parts = PARTS.get(ja ? 1 : 0);
        int many = r.nextInt(6) == 0 ? 2 + r.nextInt(2) : 1;
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < many; i++) b.append(said.get(r.nextInt(said.size()))).append(many == 1 ? "" : ja ? "。" : ". ");
        String text = r.nextInt(30) == 0 ? List.of("", "??", "マカオ、マニラ、トマト。", "りす、テスト、ケーキ、パン。", "?? 薬は1日3回、1錠ずつです。").get(r.nextInt(5)) : b.toString();
        TextCompletion model = new TextCompletion() {
            String answer() {
                int k = r.nextInt(14);
                if (k == 0) return r.nextBoolean() ? "" : null;
                StringBuilder a = new StringBuilder(" ");
                for (int i = k == 1 ? 1 : JaViTranslator.sentences(text); i > 0; i--) a.append(parts.get(r.nextInt(parts.size()))).append(ja ? ". " : "。");
                if (k == 2) return a.toString().replace("không ", "").replace("đừng ", "").replace("ない", "る").replace("ません", "ます");
                if (k == 3) return "A, B" + a;
                if (k == 4) return ja ? "một ngày 3 lần, 1.500.000" : "1日1錠" + a;
                if (k == 5) return ja ? "A, B và C, D" : "150万";
                return a + (k == 6 ? "" : text.replaceAll("[^0-9.]+", " "));   // the numbers of the source
            }
            @Override public String complete(String prompt, int most, String... stops) { throw new IllegalStateException(); }
            @Override public String complete(int slot, String prompt, int most, java.util.function.Consumer<String> draft, int repeats, String... stops) throws Exception {
                log.add("complete " + slot + " " + most + " " + repeats + " " + (draft != null) + " " + prompt);
                if (r.nextInt(40) == 0) throw new java.io.IOException("cancelled");
                if (r.nextInt(40) == 0) throw new IllegalStateException("closed");
                String out = answer();
                if (draft != null && out != null) draft.accept(out.substring(0, out.length() / 2));
                return out;
            }
            @Override public String draw(int slot, String prompt, int most, float temperature, long s, String... stops) throws Exception {
                log.add("draw " + slot + " " + most + " " + temperature + " " + s + " " + prompt);
                if (r.nextInt(20) == 0) throw new java.io.IOException("gone");
                return answer();
            }
            /** the larger model */
            String far(String src, String tgt, String x) {
                log.add("far " + src + tgt + x);
                if (r.nextInt(10) == 0) throw new IllegalStateException("x");
                return answer();
            }
            { FAR.set((s, t, x, c) -> far(s, t, x)); }
        };
        JaViTranslator jv = new JaViTranslator(model, () -> terms, log::add);
        jv.tightJaCap = r.nextBoolean();
        jv.keepShorter = r.nextBoolean();
        jv.safetyCheck = r.nextInt(4) > 0;
        int who = r.nextInt(8);
        if (who > 1) FAR.remove();
        if (who == 0) PlamoTranslator.only.set(FAR.get());
        log.add("say " + text);
        try {
            log.add("=" + jv.translate(text, ja ? "ja" : "vi", ja ? "vi" : "ja", r.nextBoolean() ? d -> log.add("draft " + d) : null));
        } catch (Exception e) {
            log.add(RustPlamo.failed(e));
        } finally {
            PlamoTranslator.only.remove();
            FAR.remove();
        }
        return log;
    }
    private static final ThreadLocal<PlamoTranslator.Remote> FAR = new ThreadLocal<>();

    /** @return how many sentences differ */
    private static long vietnamese(int n, long first) throws Exception {
        List<String[]> terms = new ArrayList<>();
        try (java.io.BufferedReader in = new java.io.BufferedReader(open(DictOverlay.TERMS_JA_VI))) {
            for (String l; (l = in.readLine()) != null; ) {
                String[] f = l.split("\t");
                if (!l.startsWith("#") && f.length >= 2 && !f[0].trim().isEmpty() && !f[1].trim().isEmpty()) terms.add(new String[]{f[0].trim(), f[1].trim()});
            }
        }
        try (java.io.BufferedReader in = new java.io.BufferedReader(new java.io.InputStreamReader(PlamoParity.class.getResourceAsStream("/jane/phrases_ja_vi.tsv"), StandardCharsets.UTF_8))) {
            for (String l; (l = in.readLine()) != null; ) {
                String[] f = l.split("\t");
                if (l.startsWith("#") || f.length < 2) continue;
                for (int k = 0; k < 2; k++) { PARTS.get(k).add(f[k]); SAID.get(k).add(f[k]); }
            }
        }
        PlamoTranslator.Remote before = PlamoTranslator.remote;
        PlamoTranslator.remote = (s, t, x, c) -> FAR.get() == null ? null : FAR.get().complete(s, t, x, c);
        MagiText.configure(MagiText.OFF);
        List<List<String>> java = IntStream.range(0, n).parallel().mapToObj(i -> vietnamese(first + i, terms)).collect(Collectors.toList());
        AtomicLong different = new AtomicLong();
        Map<String, AtomicLong> ends = new java.util.concurrent.ConcurrentSkipListMap<>();
        for (List<String> j : java) for (String l : j)
            ends.computeIfAbsent(l.equals("=null") ? "for another engine" : l.startsWith("=") ? "translated" : l.matches("(?s)(?:the larger|sentence dropped|rejected|list item|safety).*") ? l.replaceAll("number [0-9]+", "number") : l.split(" ")[0], k -> new AtomicLong()).incrementAndGet();
        for (int mode : new int[]{MagiText.ON, MagiText.COMPARE}) {
            MagiText.configure(mode);
            PlamoTranslator.setRust(mode == MagiText.ON);
            IntStream.range(0, n).parallel().forEach(i -> {
                List<String> j = java.get(i), r = vietnamese(first + i, terms);
                if (!j.equals(r) && different.incrementAndGet() <= 20) System.out.println("differs, sentence " + (first + i) + "\n  java: " + j + "\n  rust: " + r);
            });
        }
        PlamoTranslator.setRust(false);
        PlamoTranslator.remote = before;
        System.out.println("compared " + n + " sentences of Japanese and Vietnamese: " + different + " different; " + ends);
        return different.get();
    }

    /** in (the lines of corpus.py), conversations, the first seed */
    public static void main(String[] a) throws Exception {
        for (String l : Files.readAllLines(Paths.get(a[0]), StandardCharsets.UTF_8)) {
            String[] c = l.split("\t", -1);
            if (c[0].equals("nenum") && !NeNumberNormalizer.forNeJa(c[1]).equals(c[1])) NUMBERS.add(c[1]);
            if (c[0].equals("phrvi") || c[0].equals("viin")) SAID.get(c[0].equals("viin") ? 1 : 0).add(c[1]);
            if (!c[0].equals("app:check_ne")) continue;
            PAIRS.add(new String[]{c[1], c[2]});
            RIGHT.putIfAbsent(c[1], c[2]);
            RIGHT.putIfAbsent(c[2], c[1]);
        }
        int n = Integer.parseInt(a[1]);
        long first = Long.parseLong(a[2]);
        Glossary glossary = new Glossary();
        PhraseBook phrases = new PhraseBook();
        UserDictionary.apply(UserDictionary.parse(open(DictOverlay.TERMS_JA_NE)), glossary, null);
        UserDictionary.apply(UserDictionary.parse(open(DictOverlay.TERMS_NE_JA)), glossary, null);
        // the Rust has one book at a time: every fifth run without the app's
        if (first % 5 != 4) UserDictionary.apply(UserDictionary.parse(open(DictOverlay.PHRASES_JA_NE)), null, phrases);
        UserGlossary.set(List.of(new UserGlossary.Row("申し送り", "もうしおくり", "हस्तान्तरण", "bàn giao"), new UserGlossary.Row("目", "め", "आँखा", "mắt")));
        PlamoTranslator.clock = () -> NOW.get().clock;
        PlamoTranslator.partsLog = l -> NOW.get().log.add(l);
        PlamoTranslator.remote = (s, t, x, c) -> NOW.get().far(s, t, x, c);
        JaBelowZero.enabled = first % 2 == 1;

        int all = n + (NUMBERS.size() + STEPS - 1) / STEPS;
        List<List<String>> java = IntStream.range(0, all).parallel().mapToObj(i -> session(i, n, first, glossary, phrases, true)).collect(Collectors.toList());
        MagiText.configure(MagiText.ON);
        if (MagiText.mode() != MagiText.ON) throw new IllegalStateException("not on: " + MagiText.line());
        PlamoTranslator.setRust(true);
        AtomicLong different = new AtomicLong();
        IntStream.range(0, all).parallel().forEach(i -> {
            List<String> j = java.get(i), r = session(i, n, first, glossary, phrases, false);
            if (j.equals(r)) return;
            int at = 0;
            while (at < j.size() && at < r.size() && j.get(at).equals(r.get(at))) at++;
            int said = at;
            while (said > 0 && !(said < j.size() && j.get(said).startsWith("say "))) said--;
            if (different.incrementAndGet() <= 20) System.out.println("differs in conversation " + (first + i) + "\n  " + j.get(said) + "\n  java: " + (at < j.size() ? j.get(at) : "-") + "\n  rust: " + (at < r.size() ? r.get(at) : "-"));
        });
        PlamoTranslator.setRust(false);

        // the comparison the app makes with rustTextCompare: the Rust beside the Java, by what the model answered it
        AtomicLong beside = new AtomicLong();
        MagiText.onDiff = (kind, in) -> { if (beside.incrementAndGet() <= 20) System.out.println("beside the Java: differs " + kind + " " + in); };
        MagiText.configure(MagiText.COMPARE);
        IntStream.range(0, n / 4).parallel().forEach(i -> {
            if (!java.get(i).equals(session(i, n, first, glossary, phrases, false))) { beside.incrementAndGet(); System.out.println("another answer with the comparison on: " + (first + i)); }
        });
        System.out.println("compared " + n + " conversations and " + NUMBERS.size() + " Nepali texts with numbers, " + SENTENCES + " sentences, " + CALLS + " calls: " + different + " different, " + RustPlamo.LEFT + " left to the Java; beside the Java: " + MagiText.line());
        System.out.println(LABELS);
        different.addAndGet(vietnamese(n * 20, first));
        System.exit(different.get() + beside.get() + RustPlamo.LEFT.get() == 0 ? 0 : 1);
    }

    private static java.io.Reader open(DictOverlay.Dict d) throws java.io.IOException {
        return DictOverlay.open(d.id, PlamoParity.class.getResourceAsStream("/" + d.path));
    }
}
