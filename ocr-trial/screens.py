"""Made-up screens of a care-record program, in the shape of real ones (all names, IDs and
records invented; no logo, no facility): a plan with a list of residents, a daily record,
and a log of long notes. Each as a screenshot and as a phone photo of the monitor (seen
from below, moire stripes, light washed out at the top, a little blur and JPEG), and the
photo prepared in the steps of the design. screens.py <folder> <font>"""
import io, json, sys
import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFont

out, FONT = sys.argv[1], sys.argv[2]
truth = json.load(open(f"{out}/truth.json", encoding="utf-8"))
BLUE, BLUE2, YEL, ORA, GRID, BG = (40, 90, 200), (90, 150, 235), (250, 225, 110), (235, 120, 50), (120, 130, 170), (236, 238, 230)


def font(s):
    return ImageFont.truetype(FONT, s)


class Screen:
    def __init__(self, w, h):
        self.im = Image.new("RGB", (w, h), BG)
        self.d = ImageDraw.Draw(self.im)
        self.d.fontmode = "1"  # an old program: no smoothing of the letters
        self.rows = []

    def text(self, xy, t, size=16, fill="black"):
        self.d.text(xy, t, font=font(size), fill=fill)

    def para(self, x, y, w, t, size=16, gap=4):
        """wrapped at the cell's width, character by character, as such programs do
        (a 。 can be left alone at the start of a line)"""
        f, lines, cur = font(size), [], ""
        for ch in t:
            if ch == "\n":
                lines.append(cur); cur = ""; continue
            if f.getlength(cur + ch) > w:
                lines.append(cur); cur = ch
            else:
                cur += ch
        lines.append(cur)
        for i, l in enumerate(lines):
            self.text((x, y + i * (size + gap)), l, size)
        return y + len(lines) * (size + gap)

    def head(self, box, t, fill, ink="black", size=16):
        x0, y0, x1, y1 = box
        self.d.rectangle(box, fill=fill, outline=GRID)
        w = font(size).getlength(t)
        self.text(((x0 + x1 - w) / 2, (y0 + y1 - size) / 2 - 1), t, size, ink)


def plan():
    s = Screen(1280, 720)
    d = s.d
    # the list of residents on the left
    names = [("青木 はるえ", "2200100417"), ("森田 一郎", "2200100388"), ("加納 すみ子", "2200100512"),
             ("井出 とし", "2200100090"), ("早川 正夫", "2200100233"), ("内藤 きよ", "2200100701")]
    d.rectangle([0, 0, 170, 720], fill=(220, 222, 215))
    for i, (n, idn) in enumerate(names):
        y = 50 + i * 52
        if i == 0:
            d.rectangle([2, y - 4, 168, y + 44], fill=BLUE2)
        s.text((8, y), n, 18)
        s.text((70, y + 26), idn, 11, (60, 60, 60))
    # tool bar
    for i, b in enumerate(["行追加", "行挿入", "留意点", "行削除"]):
        x = 185 + i * 82
        d.rectangle([x, 8, x + 74, 36], fill=(200, 205, 210), outline=(110, 110, 110))
        s.text((x + 10, 13), b, 16)
    s.text((540, 13), "作成日 R8/12/20  作成者 林 直子", 16)
    cols = [("時間", 185, 255, YEL), ("生活リズム", 255, 360, YEL), ("種別", 360, 420, BLUE2), ("意向・好み", 420, 560, YEL),
            ("自分で出来ること", 560, 720, YEL), ("サポートが必要なこと", 720, 1080, YEL), ("医療情報", 1080, 1270, YEL)]
    for t, x0, x1, c in cols:
        s.head((x0, 50, x1, 76), t, c)
    rows = [("06:00", "めざめ", "", "", "居室のドアをノックしてから入る。"),
            ("", "カーテン・電気", "", "", "6時半に電気をつけ、カーテンを開ける。"),
            ("", "健康状態", "", "", "検温を行う。"),
            ("06:40", "ベッドから起きる", "", "手すりを持って座る", "杖を持ってもらい、横について歩いて洗面所まで行く。足元が暗いので、廊下の電気をつけてから声をかける。"),
            ("", "整容（朝）", "", "", "・眼鏡をふいて渡す\n・ひげそりは本人が行う。"),
            ("06:55", "リビングにいる", "テレビを見ること", "", "・好きな番組を一緒に選ぶ。")]
    y = 76
    for i, (tm, rh, pref, self_, sup) in enumerate(rows):
        h = 92 if len(sup) > 40 else 70
        if i == 0:
            d.rectangle([185, y, 1270, y + h], fill=BLUE2)
        for x in [185, 255, 360, 420, 560, 720, 1080, 1270]:
            d.line([(x, y), (x, y + h)], fill=GRID)
        d.line([(185, y + h), (1270, y + h)], fill=GRID)
        s.text((190, y + 4), tm, 18)
        s.para(260, y + 4, 95, rh, 16)
        for k, sym in enumerate("◎※△"):
            d.rectangle([370, y + 6 + k * 21, 384, y + 20 + k * 21], outline="black", fill="white")
            s.text((392, y + 4 + k * 21), sym, 15)
        s.para(425, y + 4, 130, pref)
        s.para(565, y + 4, 150, self_)
        s.para(725, y + 4, 350, sup)
        s.rows.append([c for c in (tm, rh, pref, self_, sup.replace("\n", "")) if c])
        y += h
    d.rectangle([0, 690, 1280, 720], fill=(30, 60, 110))
    return s, [[n] for n, _ in names] + [["行追加", "行挿入", "留意点", "行削除"], ["作成日 R8/12/20  作成者 林 直子"],
                                          [c[0] for c in cols]] + s.rows


def daily():
    s = Screen(1280, 720)
    d = s.d
    d.rectangle([0, 0, 1280, 22], fill=ORA)
    s.text((560, 2), "日々の暮らしの記録", 17, "white")
    cols = [("記録日", 0, 150), ("実日時", 150, 235), ("生活リズム", 235, 320), ("データ", 320, 470), ("その時の様子", 470, 1060),
            ("記録者", 1060, 1210), ("日報", 1210, 1280)]
    for t, x0, x1 in cols:
        s.head((x0, 22, x1, 46), t, ORA, "white")
    rows = [("12/20", "08:30", "口腔ケア", [], "うがいをして、口の中を確認する。", ("031207", "ﾀﾊﾞﾙ ｱﾆｽ")),
            ("12/20", "08:40", "ベッドに入る", [], "窓の近くの席へ移動し、日なたで新聞を読まれる。", ("031207", "ﾀﾊﾞﾙ ｱﾆｽ")),
            ("12/20", "08:45", "排泄", [("便性状", ""), ("便量", ""), ("尿性状", "○"), ("尿量", "")], "トイレへ誘導する。", ("h.kimura", "木村 遥")),
            ("12/20", "10:00", "リビングにいる", [], "体操に参加される。", ("h.kimura", "木村 遥")),
            ("12/20", "10:15", "おやつ", [("水分量", "180")], "ほうじ茶を飲みながら、折り紙で鶴を3羽折られる。午後の歌の会も楽しみにしている。", ("h.kimura", "木村 遥"))]
    y = 46
    for date, tm, rh, data, text, (rid, rname) in rows:
        h = 120 if data else 100
        for x in [150, 235, 320, 470, 1060, 1210]:
            d.line([(x, y), (x, y + h)], fill=GRID)
        d.line([(150, y + h), (1280, y + h)], fill=GRID)
        s.text((180, y + 4), date, 18)
        d.ellipse([155, y + 30, 171, y + 46], fill=BLUE2, outline=BLUE)
        d.rectangle([175, y + 28, 230, y + 50], fill=(215, 220, 235), outline=GRID)
        s.text((180, y + 30), tm, 18)
        d.rectangle([180, y + 62, 196, y + 78], outline="black", fill="white")
        s.para(240, y + 4, 78, rh, 16)
        for k, (lab, v) in enumerate(data):
            s.text((326, y + 4 + k * 26), lab, 16)
            d.rectangle([392, y + 6 + k * 26, 404, y + 18 + k * 26], fill=YEL)
            d.rectangle([408, y + 3 + k * 26, 466, y + 23 + k * 26], fill="white", outline=GRID)
            s.text((420, y + 4 + k * 26), v, 16)
        d.rectangle([476, y + 4, 486, y + h - 6], fill=YEL)
        s.para(492, y + 4, 560, text, 17)
        d.rectangle([1066, y + 4, 1076, y + h - 6], fill=YEL)
        d.rectangle([1080, y + 4, 1205, y + 26], fill="white", outline=GRID)
        s.text((1084, y + 6), rid, 17)
        s.text((1084, y + 34), rname, 17)
        d.rectangle([1236, y + 30, 1254, y + 48], outline=(200, 40, 40))
        s.rows.append([date, tm, rh] + [x for kv in data for x in kv if x] + [text, rid, rname])
        y += h
    return s, [["日々の暮らしの記録"], [c[0] for c in cols]] + s.rows


def log():
    s = Screen(1280, 720)
    d = s.d
    d.rectangle([0, 0, 220, 720], fill=(225, 228, 222))
    d.rectangle([0, 30, 220, 50], fill=YEL)
    s.text((8, 32), "利用者", 16)
    d.rectangle([240, 8, 1110, 32], fill=BLUE)
    s.text((600, 10), "利用者の動き", 18, "white")
    for t, x0, x1 in (("利用者名", 240, 420), ("時間", 420, 540), ("内容", 540, 1110)):
        s.head((x0, 32, x1, 56), t, BLUE2, "black", 18)
    notes = [("岡部 ふみ", "11:00", "午前の様子。\n庭の花壇の水やりを手伝われる。チューリップの球根を植える話をして、春になったら見に来たいと話される。\n散歩のあと、自分で上着を掛けられる。"),
             ("坂上 とめ", "10:00", "書道クラブに参加される。「寿」の字を三枚書かれる。\n一枚目を見て「筆が古いから太くなる」と笑われ、二枚目からは墨を少なくして書かれる。\n仕上がった字を「これは部屋に飾りたい。」と言われ、職員と一緒に額を選ぶ。"),
             ("", "17:00", "夕食前、窓の外を見ながら「今日は雪が降りそうだね。」と話される。「温かいお茶を入れましょうか」と聞くと「熱いのがいいな。」と言われる。"),
             ("", "18:00", "夕食後、テレビで相撲を見られる。「この力士は小さいけど強いんだよ」と、職員に取組を説明してくださる。")]
    y = 56
    for name, tm, text in notes:
        y1 = s.para(545, y + 3, 560, text, 18, 6) + 4
        for x in (240, 420, 540, 1110):
            d.line([(x, y), (x, y1)], fill=(40, 40, 60))
        d.line([(420 if not name else 240, y1), (1110, y1)], fill=(40, 40, 60))
        s.text((245, y + 3), name.replace(" ", "　"), 18)
        s.text((440, y + 3), tm, 18)
        s.rows.append([c for c in (name, tm, text.replace("\n", "")) if c])
        y = y1
        if y > 690:
            break
    return s, [["利用者"], ["利用者の動き"], ["利用者名", "時間", "内容"]] + s.rows


def photo(im, seed):
    """a phone photo of the monitor: seen from below and a little from the side, the top
    washed out, moire stripes, soft and grainy, JPEG"""
    rnd = np.random.default_rng(seed)
    a = cv2.resize(cv2.cvtColor(np.asarray(im), cv2.COLOR_RGB2BGR), None, fx=1.6, fy=1.6, interpolation=cv2.INTER_NEAREST)
    h, w = a.shape[:2]
    m = 120
    big = np.full((h + 2 * m, w + 2 * m, 3), 25, np.uint8)
    big[m:m + h, m:m + w] = a
    H, W = big.shape[:2]
    src = np.float32([[0, 0], [W, 0], [W, H], [0, H]])
    dst = np.float32([[W * .05, H * .02], [W * .97, H * .06], [W * 1.0, H * .97], [W * .0, H * .99]])
    big = cv2.warpPerspective(big, cv2.getPerspectiveTransform(src, dst), (W, H), borderValue=(25, 25, 25))
    f = big.astype(np.float32)
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    wash = 1 + 0.35 * np.clip(1 - yy / (0.6 * H), 0, 1)[..., None]
    f = 255 - (255 - f) / wash  # light, low contrast at the top
    phase = 2 * np.pi * (xx * 0.006 + yy * 0.004 + 9e-6 * ((xx - W * .7) ** 2 + (yy - H * .3) ** 2))
    moire = 1 + 0.06 * np.stack([np.sin(phase), np.sin(phase + 2.1), np.sin(phase + 4.2)], -1)
    f = f * moire
    f = cv2.GaussianBlur(f, (0, 0), 1.1)
    f += rnd.normal(0, 5, f.shape)
    ok, j = cv2.imencode(".jpg", np.clip(f, 0, 255).astype(np.uint8), [cv2.IMWRITE_JPEG_QUALITY, 80])
    return cv2.imdecode(j, cv2.IMREAD_COLOR)


def screen_quad(img):
    """the four corners of the lit screen (the brightest large shape) -> upright"""
    g = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    _, b = cv2.threshold(cv2.GaussianBlur(g, (0, 0), 3), 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)
    cs, _ = cv2.findContours(b, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
    c = max(cs, key=cv2.contourArea)
    q = cv2.approxPolyDP(cv2.convexHull(c), 0.02 * cv2.arcLength(c, True), True)
    if len(q) != 4 or cv2.contourArea(q) < 0.3 * g.size:
        return img
    q = q.reshape(4, 2).astype(np.float32)
    s, df = q.sum(1), np.diff(q, axis=1).ravel()
    q = np.float32([q[s.argmin()], q[df.argmin()], q[s.argmax()], q[df.argmax()]])
    W = int(max(np.linalg.norm(q[0] - q[1]), np.linalg.norm(q[3] - q[2])))
    H = int(max(np.linalg.norm(q[0] - q[3]), np.linalg.norm(q[1] - q[2])))
    M = cv2.getPerspectiveTransform(q, np.float32([[0, 0], [W, 0], [W, H], [0, H]]))
    return cv2.warpPerspective(img, M, (W, H))


def flatten(img):
    """moire and uneven light out: the background measured on a coarse scale and divided
    out (as PhotoLight does), the stripes taken out with a median of the right size"""
    g = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY).astype(np.float32)
    k = max(31, (min(g.shape) // 20) | 1)
    bg = cv2.dilate(g, cv2.getStructuringElement(cv2.MORPH_RECT, (k, k)))
    bg = cv2.GaussianBlur(bg, (0, 0), k / 2)
    n = np.clip(g / np.maximum(bg, 1) * 255, 0, 255).astype(np.uint8)
    n = cv2.medianBlur(n, 3)
    return cv2.cvtColor(n, cv2.COLOR_GRAY2BGR)


for i, fn in enumerate((plan, daily, log)):
    s, rows = fn()
    name = f"care{i}"
    truth[name] = rows
    s.im.save(f"{out}/{name}__shot.png")
    s.im.resize((s.im.width * 2, s.im.height * 2), Image.NEAREST).save(f"{out}/{name}__shot_x2.png")
    ph = photo(s.im, i)
    cv2.imwrite(f"{out}/{name}__photo.png", ph)
    up = screen_quad(ph)
    cv2.imwrite(f"{out}/{name}__photo_quad.png", up)
    cv2.imwrite(f"{out}/{name}__photo_quad_flat.png", flatten(up))
    cv2.imwrite(f"{out}/{name}__photo_flat.png", flatten(ph))
json.dump(truth, open(f"{out}/truth.json", "w", encoding="utf-8"), ensure_ascii=False, indent=1)
print("screens done")
