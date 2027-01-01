package nie.translator.rtranslator.voice_translation._text_translation;

import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import nie.translator.rtranslator.jane.MagiText;
import nie.translator.rtranslator.jane.RustPhoto;

/**
 * Made-up photos through PhotoPage in Java and through magi-text src/photo: tables read column by column or row by row,
 * two columns of text, a side panel, vertical writing in tiers, words crossed out and corrected, furigana, ruled lines,
 * all of it askew. No text of anybody. PhotoParity [pages] [first seed]; ends with 1 on a difference.
 */
public final class PhotoParity {
    private static final String[] WORDS = {"朝食", "7:30", "12/29 08:40", "13：05", "血圧", "138/82", "うがいをする。", "席へ移動する", "ベッドに入る", "利用者さんは", "お茶を飲まれたので",
            "36.5℃", "(2)薬", "・手洗い", "①入浴", "1. 食事", "例）散歩", "Q.熱は", "100 ml", "TEL 0120-000-000", "|3:15", "｜田中", "メモ│", "ご案内", "500円", "ふりがな", "テーブル", "山", "が", "。",
            "夕方にもう一度確かめて、変わりがあれば看護師へ伝えてください", "脈拍は変わりなく過ごされているので様子を見ている", "おやつを半分召し上がり、お茶を", "open daily", "till 5 pm", "々〆ヶ", "ｶﾀｶﾅ", "10時", "①", "𠮷野"};
    private static final String KANA = "あいうえおかきくけこさしすせそ", KANJI = "漢字介護食事入浴体温";

    private final Random r;
    private int block = 0;
    private final List<PhotoMarks.Row> rows = new ArrayList<>();

    private PhotoParity(long seed) { r = new Random(seed); }

    private String word() { return WORDS[r.nextInt(WORDS.length)]; }

    private String text(int least) {
        StringBuilder b = new StringBuilder(word());
        while (b.length() < least) b.append(r.nextInt(6) == 0 ? " " : "").append(word());
        return b.toString();
    }

    private static List<String> characters(String text) {
        List<String> out = new ArrayList<>();
        text.codePoints().forEach(c -> out.add(new String(Character.toChars(c))));
        return out;
    }

    /** a line of characters {@code size} wide and high, now and then with wide gaps */
    private void line(String text, double left, double top, double size, boolean vertical, double gaps) {
        List<PhotoFix.Char> chars = new ArrayList<>();
        double at = vertical ? top : left;
        StringBuilder written = new StringBuilder();
        for (String c : characters(text)) {
            if (c.equals(" ")) { at += size / 2; written.append(c); continue; }
            if (written.length() > 0 && r.nextDouble() < gaps) {
                at += size * (0.6 + 3 * r.nextDouble());
                if (r.nextBoolean()) written.append(' ');
            }
            double one = c.charAt(0) < 0x80 ? size * 0.6 : size, j = r.nextInt(3) - 1;
            chars.add(vertical ? character(c, left + j, at, left + size, at + one) : character(c, at, top + j, at + one, top + size));
            at += one;
            written.append(c);
        }
        PhotoLines.Line l = vertical ? new PhotoLines.Line(written.toString(), i(left), i(top), i(left + size), i(at)) : new PhotoLines.Line(written.toString(), i(left), i(top), i(at), i(top + size));
        PhotoMarks.Row row = new PhotoMarks.Row(block, l, r.nextInt(80) == 0 ? new ArrayList<>() : chars);
        if (r.nextInt(8) == 0 && !row.chars.isEmpty()) {
            int from = r.nextInt(row.chars.size()), to = Math.min(row.chars.size(), from + 1 + r.nextInt(5));
            boolean sure = r.nextInt(3) > 0;
            for (int k = from; k < to; k++) if (sure) row.struck[k] = true; else row.maybe[k] = true;
            PhotoFix.Char a = row.chars.get(from), b = row.chars.get(to - 1);
            double small = size * (0.4 + 0.5 * r.nextDouble()), off = size * r.nextDouble() * 0.7;
            rows.add(row);
            if (r.nextInt(3) > 0) note(text(1), vertical ? a.right + off : a.left, vertical ? a.top : r.nextBoolean() ? a.top - small - off : a.bottom + off, small, vertical);
            return;
        }
        rows.add(row);
        if (r.nextInt(10) == 0 && !row.chars.isEmpty()) {
            PhotoFix.Char a = row.chars.get(r.nextInt(row.chars.size()));
            StringBuilder reading = new StringBuilder();
            for (int n = 1 + r.nextInt(4); n > 0; n--) reading.append(KANA.charAt(r.nextInt(KANA.length())));
            double small = size * (0.3 + 0.35 * r.nextDouble());
            note(reading.toString(), vertical ? a.right + 1 : a.left, vertical ? a.top : a.top - small, small, vertical);
        }
    }

    private void note(String text, double left, double top, double size, boolean vertical) {
        List<PhotoFix.Char> chars = new ArrayList<>();
        int n = 0;
        for (String c : characters(text)) {
            chars.add(vertical ? character(c, left, top + n * size, left + size, top + (n + 1) * size) : character(c, left + n * size, top, left + (n + 1) * size, top + size));
            n++;
        }
        rows.add(new PhotoMarks.Row(r.nextBoolean() ? block : ++block, new PhotoLines.Line(text, i(left), i(top), i(left + (vertical ? 1 : n) * size), i(top + (vertical ? n : 1) * size)), chars));
    }

    private PhotoFix.Char character(String c, double left, double top, double right, double bottom) {
        return new PhotoFix.Char(c, 0, i(left), i(top), i(right), i(bottom), r.nextInt(101) / 100f);
    }

    private static int i(double x) { return (int) Math.round(x); }

    /** a table; read by the recogniser column by column, row by row, or in blocks of its own */
    private void table(double left, double top, int[] widths, int n, double size, List<Integer> across) {
        int way = r.nextInt(3), start = rows.size();
        double[] tops = new double[n + 1];
        String[][] cells = new String[n][widths.length];
        tops[0] = top;
        for (int y = 0; y < n; y++) {
            int most = 1;
            for (int x = 0; x < widths.length; x++) {
                cells[y][x] = r.nextInt(7) == 0 ? null : x == 0 && r.nextInt(3) > 0 ? (6 + y) + ":" + (10 + r.nextInt(49)) : text(1);
                int fit = Math.max(1, (int) (widths[x] / size) - 1);
                if (cells[y][x] != null) most = Math.max(most, Math.min(4, 1 + cells[y][x].length() / fit));
            }
            tops[y + 1] = tops[y] + most * size * 1.2 + size * (0.2 + r.nextDouble() * 0.6);
        }
        for (double t : tops) across.add(i(t - size * 0.2));
        for (int a = 0; a < (way == 1 ? n : widths.length); a++) {
            block++;
            for (int b = 0; b < (way == 1 ? widths.length : n); b++) {
                int y = way == 1 ? a : b, x = way == 1 ? b : a;
                if (cells[y][x] == null) continue;
                if (way != 0 && r.nextInt(4) > 0) block++;
                double l = left + 8;
                for (int k = 0; k < x; k++) l += widths[k];
                int fit = Math.max(1, (int) (widths[x] / size) - 1);
                String t = cells[y][x];
                for (int k = 0, from = 0; from < t.length() && k < 4; k++, from += fit) line(t.substring(from, Math.min(t.length(), from + fit)).replaceAll("[\ud800-\udfff]", "字"), l, tops[y] + k * size * 1.2, size, false, 0);
            }
        }
        if (r.nextInt(4) == 0) java.util.Collections.shuffle(rows.subList(start, rows.size()), r);
    }

    private void prose(double left, double top, int lines, int width, double size) {
        block++;
        for (int k = 0; k < lines; k++) {
            if (r.nextInt(6) == 0) block++;
            String t = text(width);
            t = r.nextInt(5) == 0 ? t.substring(0, 1 + r.nextInt(t.length() - 1)) : t.substring(0, Math.min(t.length(), width));
            line(t.replaceAll("[\ud800-\udfff]", "字"), left, top + k * size * (1.1 + 0.3 * r.nextDouble()), size, false, r.nextInt(6) == 0 ? 0.1 : 0);
        }
    }

    private void tiers(double size) {
        int tiers = 1 + r.nextInt(3), columns = 3 + r.nextInt(7);
        double right = 60 + columns * size * 1.6;
        if (r.nextBoolean()) { block++; line(text(3), 40, 10, size, false, 0); }
        for (int c = 0; c < columns; c++) {
            if (r.nextInt(3) == 0) block++;
            double left = right - c * size * 1.6;
            if (r.nextBoolean()) {
                //the tiers of a column as one line, a gap at each
                StringBuilder t = new StringBuilder();
                List<PhotoFix.Char> chars = new ArrayList<>();
                double at = 80;
                for (int k = 0; k < tiers; k++) {
                    int n = 1 + r.nextInt(12);
                    at = 80 + k * size * 14;
                    for (int q = 0; q < n; q++, at += size) {
                        String one = "" + (r.nextBoolean() ? KANJI : KANA).charAt(r.nextInt(10));
                        t.append(one);
                        chars.add(character(one, left, at, left + size, at + size));
                    }
                }
                rows.add(new PhotoMarks.Row(block, new PhotoLines.Line(t.toString(), i(left), 80, i(left + size), i(at)), chars));
            } else for (int k = 0; k < tiers; k++) line(text(1 + r.nextInt(9)), left, 80 + k * size * 14, size, true, 0.05);
        }
        if (r.nextInt(3) == 0) java.util.Collections.shuffle(rows, r);
    }

    /** the page turned by {@code slope} */
    private void turn(double slope) {
        double a = Math.atan(slope), cos = Math.cos(a), sin = Math.sin(a);
        for (int n = 0; n < rows.size(); n++) {
            PhotoMarks.Row row = rows.get(n);
            float[] corners = new float[8];
            int[] l = turned(row.line.left, row.line.top, row.line.right, row.line.bottom, cos, sin, corners);
            List<PhotoFix.Char> chars = new ArrayList<>();
            for (PhotoFix.Char c : row.chars) {
                int[] b = turned(c.left, c.top, c.right, c.bottom, cos, sin, new float[8]);
                chars.add(new PhotoFix.Char(c.text, 0, b[0], b[1], b[2], b[3], c.sure));
            }
            PhotoMarks.Row t = new PhotoMarks.Row(row.block, new PhotoLines.Line(row.line.text, l[0], l[1], l[2], l[3]), chars, PhotoLevel.alongLine(corners, row.vertical()));
            System.arraycopy(row.struck, 0, t.struck, 0, t.struck.length);
            System.arraycopy(row.maybe, 0, t.maybe, 0, t.maybe.length);
            rows.set(n, t);
        }
    }

    private static int[] turned(int left, int top, int right, int bottom, double cos, double sin, float[] corners) {
        int[] x = {left, right, right, left}, y = {top, top, bottom, bottom};
        double l = 1e9, t = 1e9, r = -1e9, b = -1e9;
        for (int i = 0; i < 4; i++) {
            double px = x[i] * cos - y[i] * sin, py = x[i] * sin + y[i] * cos;
            corners[2 * i] = (float) px;
            corners[2 * i + 1] = (float) py;
            l = Math.min(l, px);
            r = Math.max(r, px);
            t = Math.min(t, py);
            b = Math.max(b, py);
        }
        return new int[]{i(l), i(t), i(r), i(b)};
    }

    /** the picture of ruled lines, with writing-like specks and noise */
    private int[] picture(int w, int h, List<Integer> across, List<Integer> down, double slope) {
        int[] g = new int[w * h];
        int paper = 200 + r.nextInt(50), ink = r.nextInt(150), noise = 1 + r.nextInt(6);
        double breaks = r.nextInt(3) == 0 ? 0.1 : 0;
        for (int k = 0; k < g.length; k++) g[k] = Math.max(0, Math.min(255, paper + r.nextInt(2 * noise + 1) - noise));
        int thick = 1 + r.nextInt(3), pattern = r.nextInt(6) == 0 ? 7 + r.nextInt(6) : 0;
        if (pattern > 0) for (int y = 0; y < h; y += pattern) for (int x = 0; x < w; x++) g[y * w + x] = Math.max(0, g[y * w + x] - 25);
        for (int a : across) for (int x = down.get(0); x < Math.min(w, down.get(down.size() - 1)); x++) if (r.nextDouble() >= breaks) for (int d = 0; d < thick; d++) dot(g, w, h, x, i(a + slope * x) + d, ink);
        for (int a : down) for (int y = across.get(0); y < Math.min(h, across.get(across.size() - 1)); y++) if (r.nextDouble() >= breaks) for (int d = 0; d < thick; d++) dot(g, w, h, i(a - slope * y) + d, y, ink);
        for (PhotoMarks.Row row : rows) for (PhotoFix.Char c : row.chars) for (int n = 0; n < 6; n++) {
            int x = c.left + r.nextInt(Math.max(1, c.right - c.left)), y = c.top + r.nextInt(Math.max(1, c.bottom - c.top));
            for (int d = 0; d < 8; d++) dot(g, w, h, n % 2 == 0 ? x + d : x, n % 2 == 0 ? y : y + d, 40);
        }
        return g;
    }

    private static void dot(int[] g, int w, int h, int x, int y, int grey) {
        if (x >= 0 && y >= 0 && x < w && y < h) g[y * w + x] = grey;
    }

    private static final int[] SEEN = new int[8];

    private void page() {
        double size = 14 + r.nextInt(30), slope = r.nextInt(3) == 0 ? 0 : (r.nextDouble() - 0.5) * (r.nextInt(5) == 0 ? 0.3 : 0.08);
        int kind = r.nextInt(6);
        List<Integer> across = new ArrayList<>(), down = new ArrayList<>();
        int[] widths = new int[2 + r.nextInt(4)];
        down.add(40);
        for (int k = 0; k < widths.length; k++) down.add(down.get(k) + (widths[k] = i(size * (3 + r.nextInt(12)))));
        if (r.nextInt(4) == 0) prose(40, 5, 1, 12, size);
        if (kind <= 2) table(40, 60 + 2 * size, widths, 2 + r.nextInt(8), size, across);
        if (kind == 2 || kind == 3) prose(kind == 2 ? down.get(widths.length) + size * 2 : 40, 60 + 2 * size, 4 + r.nextInt(12), 6 + r.nextInt(20), size);
        if (kind == 3) prose(40 + size * 30, 60 + 2 * size, 4 + r.nextInt(12), 6 + r.nextInt(20), size);
        if (kind == 4) tiers(size);
        if (kind == 5) prose(40, 60, 2 + r.nextInt(20), 4 + r.nextInt(30), size);
        if (slope != 0) turn(slope);
        boolean order = r.nextInt(8) > 0;
        PhotoGrid grid = null;
        double scale = 1;
        if (!across.isEmpty() && r.nextBoolean()) {
            int w = Math.min(1536, down.get(widths.length) + 120), h = Math.min(1536, across.get(across.size() - 1) + 100);
            int[] g = picture(w, h, across, down, slope);
            grid = PhotoPage.readGrid(RustPhoto.grid(g, w, h, () -> PhotoPage.grid(PhotoGrid.of(g, w, h))));
            if (r.nextInt(3) == 0) scale = 0.9 + r.nextDouble() * 0.2;
            SEEN[1]++;
            if (grid.table()) SEEN[2]++;
        }
        PhotoGrid of = grid;
        double at = scale;
        PhotoPage[] java = new PhotoPage[1];
        String answer = MagiText.pick("photo_page", () -> (java[0] = PhotoPage.of(rows, order, of, at)).write(), PhotoPage.fields(rows, order, of, at));
        if (!PhotoPage.read(answer).write().equals(answer)) throw new IllegalStateException("not read back");
        List<PhotoMarks.Row> all = java[0].all;
        String cells = MagiText.pick("photo_cells", () -> PhotoPage.writeCells(PhotoOrder.cells(all)), PhotoPage.rows(all));
        PhotoPage.Shown kept = java[0].kept;
        //a change of half of 𠮷 is offered by the Java only: left out here
        List<PhotoFix.Char> chars = new ArrayList<>();
        for (PhotoFix.Char c : PhotoMarks.chars(kept.rows)) chars.add(new PhotoFix.Char(c.text.replace("𠮷", "吉"), c.line, 0, 0, 0, 0, c.sure));
        repairs(kept.text.replace("𠮷", "吉"), chars, kept.rows.size(), PhotoPage.readCells(cells));
        repairs(shapes(), new ArrayList<>(), 0, null);
        SEEN[0]++;
        if (java[0].reordered) SEEN[3]++;
        if (!java[0].kept.removed.isEmpty()) SEEN[4]++;
        if (!cells.equals("-")) SEEN[5]++;
    }

    // ===== what is likely misread =====

    private static final String[] MISREAD = {"0645", "13|15", "13 15", "16F00", "217F45", "14F90", "12F10", "10:圓", "17:0口 入浴", "08:圓", "9.30", "13.15", "0.25 mg", "1265", "部屋", "居室番号", "No.", "7:30", "08:40",
            "体温36C", "体温 395", "KT 3６.5", "体温37.2℃", "血圧124779 mmHg", "血圧 12/3 128/76", "血圧 12/3 28/76", "138/82mmHg", "血圧100", "SpO2 9336", "Sp02：98%", "脈拍 640回", "脈 72", "9pO2 97", "脈拍64回7分", "|3:15",
            "138m1", "138し飲む", "200m [飲水", "5mq", "05mg", "05錠", "164.836円", "0.500円", "使わな", "置かなでください", "予約がなとできません", "洗わすに食べて", "見な", "平らなこと", "さかなでください", "行きませ", "できませ。", "痛みがなれば",
            "食べていなこと", "分からな", "飲まなし、", "使いませho", "ｶﾞｰｾﾞ", "ﾐﾎﾝ", "デ一タ", "お茶", "を飲む", "ことです", "ません", "。", "、", " ", "\t", "\t", "\n", "\n", "\n"};
    private static final String[] PHRASES = {"お薬を飲んでください", "お薬を飲まないでください", "左足をゆっくり上げてください。", "家族へすぐに連絡してください", "決めずに、管理者へ相談してください", "ベッドの柵を確認しました", "お風呂に入れますか？", "一人で立てますか",
            "二人で介助してください", "水分を100ml飲みました", "手すりを使うたびに拭いてください", "お疲れさまでした", "お茶です", "看護師に報告してください", "スプーンは正面から入れてください", "痛みはありません"};
    private static final String[] LIKE = {"待持", "末未", "士土", "はほ", "るろ", "ソン", "シツ", "ー一", "0O", "1l", "5S", "8B", "0８", "んな", "ない", "一二", ".:", ",.", "mｍ", "不入", "せん"};

    private String shapes() {
        StringBuilder b = new StringBuilder();
        for (int n = 1 + r.nextInt(16); n > 0; n--) b.append(r.nextInt(5) == 0 ? word() : MISREAD[r.nextInt(MISREAD.length)]).append(r.nextInt(3) == 0 ? "\n" : "");
        return b.toString().replace("𠮷", "吉");
    }

    /** the text with a few characters read as others, left out or added */
    private String another(String s, int one) {
        StringBuilder b = new StringBuilder();
        for (char c : s.toCharArray()) {
            if (r.nextInt(one) > 0 || c == '\n') { b.append(c); continue; }
            String like = LIKE[r.nextInt(LIKE.length)];
            for (String l : LIKE) if (l.indexOf(c) >= 0) like = l;
            int way = r.nextInt(4);
            if (way > 0) b.append(like.charAt(r.nextInt(like.length())));
            if (way > 1) b.append(way == 2 ? "" : c);
        }
        return b.toString();
    }

    private static List<PhotoFix.Candidate> pick(String kind, java.util.function.Supplier<List<PhotoFix.Candidate>> java, String... fields) {
        String s = MagiText.pick(kind, () -> PhotoRepair.candidates(java.get()), fields);
        SEEN[6]++;
        List<PhotoFix.Candidate> out = PhotoRepair.readCandidates(s);
        SEEN[7] += out.size();
        return out;
    }

    private void repairs(String text, List<PhotoFix.Char> chars, int rows, List<List<String>> cells) {
        if (r.nextInt(40) == 0) text = String.join(r.nextBoolean() ? "" : "。", java.util.Collections.nCopies(1 + r.nextInt(12), text.replace('\n', 'の')));
        String all = text;
        String asks = MagiText.pick("photo_ask", () -> { List<PhotoFix.Chunk> c = PhotoFix.chunks(all); return PhotoRepair.chunks(c, PhotoFix.cutShort(all, c)); }, all);
        List<PhotoFix.Candidate> shown = new ArrayList<>();
        for (PhotoFix.Chunk c : PhotoRepair.readChunks(asks)) {
            StringBuilder answer = new StringBuilder();
            int number = 0;
            for (String line : another(c.prompt.substring(c.prompt.indexOf("文章:\n") + 4), 14).split("\n")) {
                number++;
                String own = line.replaceFirst("^[^ ]* ", "");
                int way = r.nextInt(12);
                if (way == 0) continue;
                answer.append(way == 1 ? own : way == 2 ? "- **" + number + ":** " + own : way == 3 ? "(" + (number + 1) + ") " + own : way == 4 ? number + ". " + own : line).append(r.nextInt(9) == 0 ? "\n\n" : "\n");
            }
            shown.addAll(pick("photo_answer", () -> PhotoFix.candidates(all, c, answer.toString()), all, "" + c.from, "" + c.to, answer.toString()));
        }
        if (shown.size() > 12) shown = new ArrayList<>(shown.subList(0, 12));
        List<PhotoFix.Candidate> offered = shown;
        List<String> books = new ArrayList<>();
        StringBuilder known = new StringBuilder();
        for (int n = 2 + r.nextInt(8); n > 0; n--) {
            String phrase = PHRASES[r.nextInt(PHRASES.length)];
            books.add(phrase);
            if (r.nextInt(4) > 0) known.append(r.nextInt(3) == 0 ? "・" : r.nextInt(6) == 0 ? "① " : "").append(another(phrase, 9)).append(r.nextInt(3) == 0 ? "。" : "\n");
        }
        pick("photo_phrases", () -> PhotoPhrases.find(known + all, books), known + all, String.join("\n", books));
        int[] places = PhotoFix.places(all, chars);
        if (rows > 0) {
            String[] reads = new String[rows];
            StringBuilder[] of = new StringBuilder[rows];
            for (PhotoFix.Char c : chars) (of[c.line - 1] == null ? of[c.line - 1] = new StringBuilder() : of[c.line - 1]).append(c.text);
            for (int i = 0; i < rows; i++) if (of[i] != null && r.nextInt(8) > 0) reads[i] = another(of[i].toString(), 10);
            offered.addAll(pick("photo_second", () -> PhotoSecond.find(all, chars, places, reads, offered), all, PhotoRepair.chars(chars), PhotoRepair.reads(reads), PhotoRepair.candidates(offered)));
        }
        offered.addAll(pick("photo_shapes", () -> PhotoShapes.find(all, offered, cells), all, PhotoRepair.candidates(offered), PhotoPage.writeCells(cells)));
        pick("photo_doubtful", () -> PhotoFix.doubtful(all, chars, places, offered), all, PhotoRepair.chars(chars), PhotoRepair.candidates(offered));
    }

    public static void main(String[] a) {
        int pages = a.length > 0 ? Integer.parseInt(a[0]) : 20000;
        long seed = a.length > 1 ? Long.parseLong(a[1]) : 0;
        MagiText.configure(MagiText.COMPARE);
        if (MagiText.mode() != MagiText.COMPARE) throw new IllegalStateException(MagiText.line());
        long[] now = {0};
        int[] shown = {0};
        MagiText.onDiff = (kind, text) -> {
            if (shown[0]++ < 10) System.out.println("DIFFERENT " + kind + " seed " + now[0]);
        };
        for (long s = seed; s < seed + pages; s++) {
            now[0] = s;
            new PhotoParity(s).page();
        }
        System.out.printf("%d pages: %d with a picture, %d of them a ruled table; %d put in order, %d with words crossed out, %d with a table to copy; %d changes offered in %d answers%n", SEEN[0], SEEN[1], SEEN[2], SEEN[3], SEEN[4], SEEN[5], SEEN[7], SEEN[6]);
        System.out.println(MagiText.line());
        if (MagiText.differences() > 0 || !MagiText.line().contains("no_output=0")) System.exit(1);
    }
}
