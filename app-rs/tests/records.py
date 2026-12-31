"""Made-up look-alikes of screens captured from an old care-record program (no real record, no real name), for
the layouts test: a small pixel font without smoothing and with wide letter spacing, rows so tight that the first
and the last line of a cell touch the ruled lines, text wrapped hard at the cell edge (a lone "。" at the start of a
line), blue bands; and a case-history screen with split time boxes, staff numbers, a red note, half-width kana and a
note cut off at its cell. Measured in docs/coordination.md, request 7."""
from PIL import Image, ImageDraw, ImageFont


def setup(path):
    global F, path_
    path_ = path
    F = ImageFont.truetype(path, SIZE)


SIZE = 16
PITCH = SIZE + 3   # line to line: the glyphs of two lines almost touch
SPACE = 2          # wide letter spacing of the old program

TITLE = "日中の様子"
HEAD = ["利用者名", "時間", "内容"]
ROWS = [
    ["見本　花子", "11:00", "入院中の様子。熱は下がっており、食欲も戻ってきている。本人からは早く帰りたいとの話あり。食事量が安定すれば来週退院となる見込み。"],
    ["例田　一郎", "10:00", "娘さまとお孫さまが来て下さる。10分程で帰られる。ご家族が帰られると「買っておいたみかんを冷蔵庫に入れて」と言い紙袋を渡される。「職員の分も取ってあるから持っていって。」と話される。夕方、居室を確認すると棚の上にみかんが残っていたので冷蔵庫に入れた。その事を遅番職員に伝えた"],
    ["", "17:00", "夕食後、職員を呼ばれ「明日の朝、これを娘に渡して。」とテーブルの上の袋を見せられる。「冷蔵庫に入れておきます」と伝えると「いいよ、自分で渡す。」と言われる。"],
]
WIDE = [150, 90, 520]
CHARS = 27  # characters per line in the content column, wrapped hard


def wrap(t, n):
    lines = []
    for part in t.split("\n"):
        while part:
            lines.append(part[:n])
            part = part[n:]
    return lines


def text(d, x, y, s, fill):
    for c in s:
        d.text((x, y), c, font=F, fill=fill)
        x += F.getlength(c) + SPACE


def picture():
    cells = [[wrap(c, CHARS if k == 2 else 99) for k, c in enumerate(r)] for r in ROWS]
    # the last row of the first resident ends with a lone "。"
    cells[1][2] = wrap(ROWS[1][2], CHARS) + ["。"]
    tall = [PITCH * max(len(c) for c in r) + 2 for r in cells]
    w = sum(WIDE) + 8
    h = 4 + 24 + 22 + sum(tall) + 4
    im = Image.new("RGB", (w, h), (236, 238, 240))
    d = ImageDraw.Draw(im, "RGB")
    d.fontmode = "1"  # no smoothing: a pixel font
    x0, y = 4, 4
    for k in range(24):  # title band: blue gradient
        c = (70 + 4 * k, 130 + 3 * k, 220)
        d.line([(x0, y + k), (x0 + sum(WIDE), y + k)], fill=c)
    text(d, x0 + sum(WIDE) // 2 - 40, y + 3, TITLE, (10, 20, 60))
    y += 24
    x = x0
    for k, (hd, wd) in enumerate(zip(HEAD, WIDE)):
        for j in range(22):
            d.line([(x, y + j), (x + wd, y + j)], fill=(90 + 3 * j, 150 + 2 * j, 230))
        text(d, x + wd // 2 - len(hd) * 9, y + 3, hd, (10, 20, 60))
        x += wd
    y += 22
    tops = [y]
    for r, t in zip(cells, tall):
        x = x0
        for c, wd in zip(r, WIDE):
            for i, l in enumerate(c):
                text(d, x + 3, y + 1 + i * PITCH, l, (0, 0, 0))
            x += wd
        y += t
        tops.append(y)
    # rules: around, between columns, between rows (the second row's name cell spans its two times)
    d.rectangle([x0, 4 + 24, x0 + sum(WIDE), y], outline=(40, 40, 60))
    xs = [x0]
    for wd in WIDE:
        xs.append(xs[-1] + wd)
        d.line([(xs[-1], 28), (xs[-1], y)], fill=(40, 40, 60))
    d.line([(x0, tops[0]), (xs[-1], tops[0])], fill=(40, 40, 60))
    d.line([(x0, tops[1]), (xs[-1], tops[1])], fill=(40, 40, 60))
    d.line([(xs[1], tops[2]), (xs[-1], tops[2])], fill=(40, 40, 60))
    truth = [TITLE, "\t".join(HEAD)]
    for r in ROWS:
        truth.append("\t".join(c for c in r if c) + ("。" if r is ROWS[1] else ""))
    return im, "\n".join(truth), xs, tops


ORA, YEL, GRID, BLUEROW = (235, 120, 50), (250, 225, 110), (120, 130, 170), (60, 140, 235)



def case():
    W, H = 1100, 640
    im = Image.new("RGB", (W, H), (236, 238, 230))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"
    f = lambda s: ImageFont.truetype(path_, s)

    def t(xy, s, size=15, fill="black"):
        d.text(xy, s, font=f(size), fill=fill)

    d.rectangle([0, 0, W, 20], fill=ORA)
    t((W // 2 - 70, 2), "日々の暮らしの記録", 15, "white")
    cols = [("記録日", 0, 80), ("実日時", 80, 160), ("生活リズム", 160, 250), ("データ", 250, 420), ("その時の様子", 420, 880),
            ("記録者", 880, 1040), ("日報", 1040, 1100)]
    for name, a, b in cols:
        d.rectangle([a, 20, b, 40], fill=ORA, outline=(150, 70, 30))
        t((a + 6, 22), name, 14, "white")
    rows = [
        ("12/ 3", "06", "45", "起床", [], "朝、自分で靴下を履かれる。足の指に赤みがないか確認し、看護師に伝える。", "black", ("004417", "見本　太郎"), True, 70),
        ("", "09", "30", "健康状態", [("体温", "36.5", "℃"), ("血圧(高/低)", "", ""), ("", "128/76", "mmHg"), ("SpO2", "97", "%"),
                                    ("血糖値", "", "mg/dl"), ("脈拍", "", "回/分")],
         "看護師より左足の小指の皮膚が乾燥していると連絡あり。保湿クリームを塗布し、ｶﾞｰｾﾞで保護する。入浴時に観察していく。", (210, 30, 30),
         ("013350", "例山　花代"), False, 160),
        ("12/ 4", "08", "00", "申し送り", [], "申し送り\n新しい車いすに変わっています。古い車いすは倉庫に戻しています。", "black", ("m.tanaka", "田中　例子"), False, 90),
        ("", "13", "15", "活動", [], "午後の体操に参加される。腕を上げる体操は痛みなくできている。歩く体操は途中で休みながら最後まで参加される。終わったあとお茶を一杯飲まれる。部屋に戻ってからは窓の外を見ながら歌を口ずさんでいる。", "black",
         ("004417", "見本　太郎"), False, 72),   # four lines of text, the cell shows three and a half
        ("12/ 5", "18", "15", "服薬", [], "ﾋﾞﾀﾐﾝ剤を1錠内服する。", "black", ("021904", "試験　一子"), False, 70),
    ]
    y = 40
    truth = ["日々の暮らしの記録", "\t".join(c[0] for c in cols)]
    for date, hh, mm, rhythm, data, note, ink, (sid, sname), selected, h in rows:
        if selected:
            d.rectangle([0, y, W, y + h], fill=BLUEROW)
        for x in [80, 160, 250, 420, 880, 1040]:
            d.line([(x, y), (x, y + h)], fill=GRID)
        d.line([(0, y + h), (W, y + h)], fill=GRID)
        if date:
            t((8, y + 4), date, 14)
        t((120, y + 4), date or "", 14) if False else None
        d.ellipse([84, y + 24, 98, y + 38], fill=(150, 190, 240), outline=(40, 90, 200))
        d.rectangle([102, y + 22, 156, y + 42], fill=(215, 220, 235), outline=GRID)
        t((106, y + 24), hh, 16)
        d.line([(127, y + 24), (127, y + 40)], fill=GRID)
        t((131, y + 24), mm, 16)
        d.rectangle([110, y + 48, 124, y + 62], outline="black", fill="white") if h > 64 else None
        for k, part in enumerate([rhythm[i:i + 5] for i in range(0, len(rhythm), 5)]):
            t((164, y + 4 + k * 18), part, 14)
        for k, (lab, v, unit) in enumerate(data):
            yy = y + 4 + k * 25
            t((254, yy), lab, 13)
            if lab.startswith("血圧"):
                continue
            d.rectangle([330, yy - 1, 372, yy + 18], fill="white", outline=GRID)
            t((334, yy + 1), v, 13)
            t((376, yy + 1), unit, 13)
        d.rectangle([424, y + 4, 432, y + h - 6], fill=YEL)
        # the note, wrapped hard at the cell edge, cut off at the bottom of its cell
        lines = []
        for part in note.split("\n"):
            while part:
                n = 1
                while n < len(part) and f(15).getlength(part[:n + 1]) <= 440:
                    n += 1
                lines.append(part[:n])
                part = part[n:]
        layer = Image.new("RGB", (450, len(lines) * 18 + 4), BLUEROW if selected else (236, 238, 230))
        ld = ImageDraw.Draw(layer)
        ld.fontmode = "1"
        for k, l in enumerate(lines):
            ld.text((0, k * 18), l, font=f(15), fill=ink)
        shown = layer.crop((0, 0, 450, min(layer.height, h - 6)))
        im.paste(shown, (436, y + 3))
        full = [l for k, l in enumerate(lines) if (k + 1) * 18 <= h - 6]
        d.rectangle([884, y + 4, 1036, y + 24], fill="white", outline=GRID)
        t((888, y + 6), sid, 14)
        t((888, y + 30), sname, 14)
        d.rectangle([1062, y + 22, 1078, y + 38], outline=(200, 40, 40))
        cells = [c for c in [date, f"{hh}:{mm}", rhythm] if c]
        for lab, v, unit in data:
            cells += [c for c in (lab, v, unit) if c]
        cells += ["".join(full), sid, sname]
        truth.append("\t".join(cells))
        y += h
    return im, "\n".join(truth)


CUT = [
    ["見本　花子", "07:15", "主食：10/10、副食：10/10、飲み物：180、汁：10/10\n食事の手伝いを行い、全部召し上がる。食後、残りの麦茶を出したが、いらないと言われたため、無理に勧めず片付ける。", False],
    ["", "17:45", "主食：10/10、副食：10/10、飲み物：100、汁：10/10\nご家族が来られ、一緒に写真を見て過ごされる。\n水分100cc\n780cc", False],
    ["例田　一子", "09:40", "ベテラン職員と体操を行う。\nベッドからソファーへ移動する時から「右の靴がきつい」の話が聞かれる。\nその後も何度か「靴がきつい。」「きついんだ。」の声がある。うっすら赤くなっており体操のあと担当の職員に見てもらう。", False],
    ["", "10:30", "体操のあと、靴の中が狭いと連絡あり確認する。右の靴（内側の縫い目あたりから）が少し縮んでいる。破れ・汚れはないが歩くとずれる。新しい靴を頼む。\n様子を見ていただき、足が赤くなるなどの変化があった場合は連絡していただく。", True],
]


PART = [
    ["", "10:00", "昨日ご家族より「眼鏡を置いた場所を忘れてしまうから名前を書く紙がほしい」と話があったとのことで、小さい名札をお渡しし、ご家族に書いていただくこととする。訪ねた時に名札を確認してください。", False],
    ["", "14:30", "現在眼鏡が緩くなっており、読書中も眼鏡がずれてきてしまうとのこと。\n棚に余っていたひもを試しに使用していただく。\n「今はこんなものがあるんだね。使ってみます」とのことで使い方をお伝えし使用していただく。\n午後の体操でも使用していた。読書の時の見守りお願いします。", False],
]


# a long cell with empty lines, headings and marked lines (True: on an orange ground); the last line is cut in half
LONG = [
    ("10:15", [("機械の部屋で体操される。\n手足に細かい汚れが目立つ。\n棚には青いクリームしか置いてなかったため、Ｎｓに確認する。\n「乾いていたり割れていなければ、青いクリームでいい」とお話があり、青いクリームを塗布しておく。", False)]),
    ("11:45", [("最近の様子を踏まえて、話し合いを実施。（施設長、見本係長、例田看護師、試験PT）\n\n現在の様子について\n生活等", False),
               ("落ち着かない様子（帽子をかぶらない、帽子をかぶっていただくための声かけが届かない、急に本を閉じる、いすを動かす、他の人の部屋を開ける）", True),
               ("夜間：洗面台や窓際での水やり。\n新聞を折るなどの、手作業。\n\n歩行の様子\n以前よりゆっくり。つえを使用せずに歩かれる場面も増え、休む回数が増えている。\n\n飲み物について", False),
               ("11月18日見本医院受診にて、ビタミン200㎎開始", True), ("12月12日の回診で100㎎増量の指示。", True),
               ("\n開始後、歩行状態に変化は出てきているが、上記の通りの様子は変わらず。\n他の人の部屋の名札の対応は継続しており、確認が必要な状況。", False)]),
]


def long(size=15, pitch=16, space=0):
    """Two rows of such a screen; paper to the right of the table, no line at the left and below."""
    chars, time = 27, 82
    f = ImageFont.truetype(path_, size)
    rows = [(t, [(l, m) for c, m in parts for p in c.split("\n") for l in (wrap(p, chars) or [""])]) for t, parts in LONG]
    right = time + (size + space) * chars + 8
    im = Image.new("RGB", (right + 22, sum(pitch * len(r) + 2 for _, r in rows) - pitch // 2), (245, 246, 248))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"
    y, truth = 1, []
    for t, lines in rows:
        d.line([(0, y - 1), (right, y - 1)], fill=(40, 40, 90))
        for i, (l, marked) in enumerate(lines):
            if marked:
                d.rectangle([time - 5, y + i * pitch, time + 4 + len(l) * (size + space), y + (i + 1) * pitch - 1], fill=(250, 214, 180))
        for x, s in [(14, t)]:
            d.text((x, y + 1), s, font=f, fill="black")
        for i, (l, _) in enumerate(lines):
            for k, c in enumerate(l):
                d.text((time + 2 + k * (size + space), y + 1 + i * pitch), c, font=f, fill="black")
        whole = lines if t != LONG[-1][0] else lines[:-1]
        truth.append(t + "\t" + "".join(l for l, _ in whole))
        y += pitch * len(lines) + 2
    for x in (time, right):
        d.line([(x, 0), (x, im.height)], fill=(40, 40, 90))
    return im, "\n".join(truth)


def cut(rows=CUT, names=True, space=1, size=15, pitch=16):
    """A part of such a screen cut out with the mouse: the last row has no line below it, and the text stands
    right beside the lines on both sides. `names`: with the column of the names. `space`: between the letters;
    from 2 on they stand further apart than the lines do, and a reader takes them for vertical writing."""
    chars = 27
    wide = [128 if names else 0, 82, (size + space) * chars + 6]
    f = ImageFont.truetype(path_, size)
    cells = [wrap(c, chars) for _, _, c, _ in rows]
    tall = [pitch * len(c) + 1 for c in cells]
    im = Image.new("RGB", (sum(wide) + 6, sum(tall) + 2), (245, 246, 248))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"

    def t(x, y, s, fill="black"):
        for c in s:
            d.text((x, y), c, font=f, fill=fill)
            x += f.getlength(c) + space

    y, tops, truth = 1, [], []
    for (name, time, note, red), c, h in zip(rows, cells, tall):
        if names:
            t(3, y + 1, name)
        t(wide[0] + 16, y + 1, time)
        for i, l in enumerate(c):
            t(sum(wide[:2]) + 2, y + 1 + i * pitch, l, (210, 60, 60) if red else "black")
        truth.append("\t".join(x for x in (name if names else "", time, note.replace("\n", "")) if x))
        tops.append((y - 1, 0 if name else wide[0]))
        y += h
    # cut out inside the first row: no line above it
    for top, left in tops if names else tops[1:]:
        d.line([(left, top), (im.width, top)], fill=(40, 40, 90))
    for x in (wide[0], sum(wide[:2]), sum(wide) + 2) if names else (wide[1],):
        d.line([(x, 0), (x, im.height)], fill=(40, 40, 90))
    return im, "\n".join(truth)


def scale(im, k):
    """the screen shown enlarged by the program and captured again"""
    return im.resize((int(im.width * k), int(im.height * k)), Image.BILINEAR)


BUTTONS = ["終了", "利用者", "計画", "体操", "食事", "排せつ", "日報", "集計"]
DAY = [
    ["見本　花子", "07:20", "主食：10/10、副食：9/10、飲み物：180、汁：10/10\n手伝いにて全部召し上がる。"],
    ["", "09:40", "部屋で麦茶200mlとゼリーを召し上がる。"],
    ["", "11:50", "主食：8/10、副食：6/10、飲み物：150、汁：4/10\n持ってこられたみかんジュース125mlを召し上がる。"],
    ["", "15:30", "ご家族と会われる。\n次は靴下を持って来て下さる。"],
    ["例田　一郎", "16:10", "ご家族と会われる。"],
    ["試験　一子", "14:10", "水分名：お茶、水分量：200\n部屋へ行くと明るい顔で過ごされている。お茶を飲みますかとお聞きすると「いいの、うれしいね」と笑われる。庭の花の話をされ、昔は畑で豆を作っていたとのこと。残りのお茶もゆっくり飲まれ、「また来てね」と話される。"],
]


def desk(size=14, pitch=16):
    """The whole screen of such a program: buttons, an empty table on the left, the day's records in the right half.
    No line of a table is longer than half the picture."""
    global F
    F = ImageFont.truetype(path_, size)
    im = Image.new("RGB", (1360, 768), (240, 243, 248))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"
    d.rectangle([0, 0, 1360, 26], fill=(40, 100, 220))
    text(d, 500, 6, "日々の記録", "white")
    truth = ["日々の記録", "\t".join(BUTTONS)]
    for k, b in enumerate(BUTTONS):
        d.rectangle([10 + 100 * k, 40, 100 + 100 * k, 66], fill=(215, 225, 245), outline=(110, 120, 150))
        text(d, 22 + 100 * k, 46, b, "black")
    line = (60, 60, 80)
    for y in (150, 172, 300, 430):
        d.line([(10, y), (560, y)], fill=line)
    for x in (10, 200, 270, 560):
        d.line([(x, 150), (x, 430)], fill=line)
    xs = [600, 710, 770, 1160]
    y = 150
    d.rectangle([600, y, 1160, y + 40], fill=(120, 170, 235))
    text(d, 850, y + 3, "利用者の様子", "black")
    for x, t in zip(xs, HEAD):
        text(d, x + 12, y + 23, t, "black")
    d.line([(600, y), (1160, y)], fill=line)
    d.line([(600, y + 20), (1160, y + 20)], fill=line)
    truth += ["利用者の様子", "\t".join(HEAD)]
    y += 40
    top = y
    for name, time, note in DAY:
        d.line([(600 if name else 710, y), (1160, y)], fill=line)
        lines = wrap(note, 23)
        text(d, 603, y + 2, name, "black")
        text(d, 714, y + 2, time, "black")
        for i, l in enumerate(lines):
            text(d, 773, y + 2 + i * pitch, l, "black")
        truth.append("\t".join(c for c in (name, time, note.replace("\n", " ")) if c))
        y += len(lines) * pitch + 3
    d.line([(600, y), (1160, y)], fill=line)
    for x in xs:
        d.line([(x, 170 if x not in (600, 1160) else 150), (x, y)], fill=line)
    F = ImageFont.truetype(path_, SIZE)
    return im, "\n".join(truth)


# rhythm, what to help with (left table), data, note (right table), height of the row
SHEET = [
    ("あいさつ", "・目を見て、ゆっくり声をかける。\n・返事を待ってから次の事を話す。\n・好きな歌の話をする。", [], "", 72),
    ("めざめ", "・ドアを軽くたたいてから部屋に入る。", [], "", 72),
    ("着替え\n・洗面", "・服を二つ出して選んでいただく。", [], "", 72),
    ("健康状態", "・顔色を見る。\n・体温と脈拍を測る。", [("体温", "36.4", "℃"), ("血圧(高/低)", "", ""), ("", "/", "mmHg"), ("SpO2", "", "%"),
     ("血糖値", "", "mg/dl"), ("脈拍", "62", "回/分"), ("呼吸", "", "回/分")], "体温と脈拍を測定する", 140),
    ("歩く", "・手すりを持って歩く。\n・廊下20m×2回", [], "", 72),
]


def program(line=(150, 160, 190), band=False):
    """The whole screen of the program at 1366 dots: a list of people, a plan on the left with a thick bar over it, the
    day's records on the right, their cells full of small boxes; thin light lines."""
    f = lambda s: ImageFont.truetype(path_, s)
    im = Image.new("RGB", (1366, 768), (238, 240, 244))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"

    def t(x, y, s, fill="black", size=14):
        for k, l in enumerate(s.split("\n")):
            d.text((x, y + k * (size + 1)), l, font=f(size), fill=fill)

    d.rectangle([0, 26, 1366, 48], fill=(40, 100, 220))
    t(480, 30, "見本の里", "white")
    truth = ["見本の里", "\t".join(BUTTONS)]
    # buttons that touch each other
    x = 200
    for k, b in enumerate(BUTTONS):
        w = 14 * len(b) + 14
        d.rectangle([x, 60, x + w, 84], fill=(215, 225, 245) if k % 3 else (190, 235, 205), outline=(110, 120, 150))
        t(x + 7, 65, b)
        x += w + 1
    people = ["見本　花子", "例田　一郎", "試験　一子", "例山　花代", "見本　太郎", "田中　例子"]
    for k, n in enumerate(people):
        y = 246 + 41 * k
        d.rectangle([22, y, 162, y + 40], fill="white" if k != 4 else (110, 175, 240), outline=line)
        t(26, y + 4, n)
    top, bottom = 246, 712
    # left: the plan
    L = [174, 230, 296, 588]
    d.rectangle([L[0], top, L[-1], bottom], fill="white", outline=line)
    for k in range(34):
        d.line([(L[0], top + k), (L[-1], top + k)], fill=(150 - 2 * k, 195 - 2 * k, 245 - k))
    t(466, top + 2, "私の一日の予定", (10, 20, 60))
    for x, s in zip(L, ("時間", "生活リズム", "手伝いの必要なこと")):
        t(x + 6 + 60 * (x == 296), top + 19, s, (10, 20, 60), 13)
    # right: the records
    R = [598, 670, 740, 865, 1162, 1258, 1290]
    d.rectangle([R[0], top - 10, R[-1], bottom], fill="white", outline=line)
    d.rectangle([R[0], top - 10, R[-1], top + 24], fill=ORA)
    t(880, top - 8, "日々の記録", size=14)
    for x, s in zip(R, ("実日時", "生活リズム", "データ", "その時の様子", "記録者", "日報")):
        t(x + (40 if x in (740, 865) else 3), top + 9, s, size=13)
    y, z = top + 34, top + 24
    left, right = [], []
    for k, (rhythm, plan, data, note, h) in enumerate(SHEET):
        if k == 0:
            d.rectangle([L[0], y, L[-1], y + h], fill=(110, 175, 240))
            d.rectangle([R[0], z, R[-1], z + h], fill=(110, 175, 240))
        d.line([(L[0], y), (L[-1], y)], fill=line)
        t(L[0] + 6, y + 4, "06:00")
        t(L[1] + 2, y + 4, rhythm)
        t(L[2] + 6, y + 4, plan)
        left.append("\t".join(["06:00", rhythm.replace("\n", " "), plan.replace("\n", " ")]))
        d.line([(R[0], z), (R[-1], z)], fill=line)
        d.rectangle([R[0] + 3, z + 3, R[0] + 68, z + 20], outline=GRID)
        d.rectangle([R[0] + 52, z + 4, R[0] + 67, z + 19], fill=(200, 205, 215), outline=GRID)
        t(R[0] + 6, z + 5, "12/ 5")
        d.rectangle([R[0] + 20, z + 23, R[0] + 68, z + 40], outline=GRID)
        t(R[0] + 23, z + 25, "06:00")
        d.rectangle([R[0] + 26, z + 48, R[0] + 44, z + 64], outline=(60, 60, 60))
        t(R[1] + 3, z + 4, rhythm)
        for i, (a, b, c) in enumerate(data):
            t(R[2] + 2, z + 5 + 18 * i, a, size=13)
            if c:
                d.rectangle([R[2] + 50, z + 4 + 18 * i, R[2] + 90, z + 20 + 18 * i], outline=GRID)
                t(R[2] + 54, z + 5 + 18 * i, b, size=13)
                t(R[2] + 92, z + 5 + 18 * i, c, size=13)
        x = R[3] if data else R[2] + 10
        d.rectangle([x + 2, z + 2, x + 16, z + h - 2], fill=YEL)
        t(R[3] + 20, z + 4, note)
        d.rectangle([R[4] + 2, z + 2, R[4] + 12, z + h - 2], fill=YEL)
        d.rectangle([R[4] + 14, z + 2, R[4] + 92, z + 17], outline=GRID)
        t(R[4] + 17, z + 3, "004417")
        d.rectangle([R[4] + 14, z + 19, R[4] + 92, z + 50], outline=GRID)
        t(R[4] + 17, z + 20, "ﾐﾎﾝ ﾀﾛｳ")
        d.rectangle([R[5] + 10, z + 28, R[5] + 22, z + 40], outline=(60, 60, 60))
        values = " ".join(" ".join(v for v in row if v) for row in data)
        right.append("\t".join(v for v in ("12/ 5 06:00", rhythm.replace("\n", " "), values, note, "004417 ﾐﾎﾝ ﾀﾛｳ") if v))
        y += h
        z += h
    for v, a in ((L, top + 17), (R, top + 7)):
        for x in v[1:-1]:
            d.line([(x, a), (x, bottom)], fill=line)
    d.rectangle([L[2] - 1, top, L[2] + 4, bottom], fill=(80, 85, 95))
    truth += ["私の一日の予定", "時間\t生活リズム\t手伝いの必要なこと"] + left
    truth += ["日々の記録", "実日時\t生活リズム\tデータ\tその時の様子\t記録者\t日報"] + right + people
    return im, "\n".join(truth)


DAYS = [
    ("06:00", "めざめ", ["・ノックをして部屋に入る。", "・朝が来たことを伝える。"], [], "", 72),
    ("06:00", "カーテン\n・電気", ["・カーテンと明かりの希望を聞く。", "・ラジオをつける（本人の希望）。"], [], "", 72),
    ("06:00", "健康状態", ["・顔色の確認", "・体温と脈拍の測定"],
     [("体温", "36.4", "℃"), ("血圧(高/低)", "", ""), ("", "/", "mmHg"), ("SPO2", "", "%"), ("血糖値", "", "mg/dl"),
      ("不整脈", "", "回/分"), ("脈拍", "62", "回/分"), ("呼吸", "", "回/分")],
     "体温と脈拍を測定する。あいさつをして\n「おはようございます。よく眠れましたか。」\nと声をかける。", 146),
    ("06:00", "体操", ["・いすに座って行う。　2分×1回", "・廊下　20歩×6回"], [], "", 74),
    ("06:30", "ベッドか\nら起きる", ["・ベッドの柵を持っていただく。", "・いすのひじ掛けをつかんでもらい、\n　ゆっくり移る。"],
     [], "手伝ってベッドから車いすに移る。", 72),
    ("06:35", "整容（\n朝）", ["・洗面台まで一緒に歩く。"], [], "寒いため、ひざ掛けを使っていただいた。", 40),
]
TABS = ["聞き取り", "シート", "シート一覧表", "記録", "記録の履歴", "日報", "測定表", "統計"]
WORK = ["保存", "絞込み", "印刷", "削除"]


def pale():
    """A whole screen as `program`, but its rows parted by very pale lines, its columns only by their headings; the
    yellow bar stands at the left of the note, which begins further left where a row has no data; buttons with
    bevelled edges and gaps between them; the same person's name in half-width kana under a number in each row."""
    f = lambda s: ImageFont.truetype(path_, s)
    im = Image.new("RGB", (1366, 768), (236, 233, 240))
    d = ImageDraw.Draw(im)
    d.fontmode = "1"
    faint, dark = (214, 221, 233), (70, 70, 80)

    def t(x, y, s, fill="black", size=14):
        for k, l in enumerate(s.split("\n")):
            d.text((x, y + k * (size + 1)), l, font=f(size), fill=fill)

    def button(x, y, w, s, ground):
        d.rectangle([x, y, x + w, y + 22], fill=ground, outline=(120, 120, 130))
        d.line([(x + 1, y + 1), (x + w - 1, y + 1)], fill="white")
        d.line([(x + 1, y + 1), (x + 1, y + 21)], fill="white")
        d.line([(x + 1, y + 21), (x + w - 1, y + 21)], fill=(160, 160, 170))
        t(x + 8, y + 5, s)

    d.rectangle([0, 0, 1366, 22], fill="white")
    t(8, 4, "見本ソフト Ver3.01.0112")
    d.rectangle([0, 23, 1366, 48], fill=(30, 60, 210))
    x = 220
    for k, b in enumerate(TABS):
        w = 14 * len(b) + 18
        button(x, 58, w, b, "white" if k != 3 else (130, 180, 240))
        x += w + 4
    x = 500
    for k, b in enumerate(WORK):
        w = 14 * len(b) + 18
        button(x, 86, w, b, [(240, 170, 210), (190, 225, 205), (245, 140, 60), (190, 190, 195)][k])
        x += w + 5
    truth = ["見本ソフト Ver3.01.0112", "\t".join(TABS), "\t".join(WORK)]
    top, bottom = 180, 700
    L, R = [174, 230, 296, 588], [598, 670, 740, 865, 1162, 1258, 1290]
    for (v, c, e) in ((L, (120, 175, 245), 588), (R, (240, 125, 60), 1290)):
        d.rectangle([v[0], top, e, bottom], fill="white")
        d.rectangle([v[0], top, e, top + 34], fill=c)
        d.line([(v[0], top + 17), (e, top + 17)], fill=dark)
        for x in v[1:-1]:
            d.line([(x, top + 17), (x, top + 34)], fill=dark)
    t(466, top + 1, "一日の予定")
    t(880, top + 1, "日々の記録")
    for v, names in ((L, ("時間", "リズム", "手伝いの必要なこと")), (R, ("実日時", "リズム", "データ", "その時の様子", "記録者", "日報"))):
        for x, n in zip(v, names):
            t(x + 3 + 40 * (n in ("手伝いの必要なこと", "データ", "その時の様子")), top + 19, n)
    y = top + 35
    left, right = [], []
    for k, (time, rhythm, plan, data, note, h) in enumerate(DAYS):
        ground = (70, 150, 240) if k == 0 else "white"
        d.rectangle([L[0], y, L[-1], y + h - 1], fill=ground)
        d.rectangle([R[0], y, R[-1], y + h - 1], fill=ground)
        d.line([(L[0], y + h - 1), (L[-1], y + h - 1)], fill=faint)
        d.line([(R[0], y + h - 1), (R[4], y + h - 1)], fill=faint)
        d.line([(R[4], y + h - 2), (R[-1], y + h - 2)], fill=faint)
        t(L[0] + 8, y + 3, time)
        t(L[1] + 2, y + 3, rhythm)
        t(L[2] + 6, y + 3, "\n".join(plan))
        t(R[0] + 4, y + 3, "12/29")
        d.rectangle([R[0] + 50, y + 3, R[0] + 64, y + 17], fill=(200, 205, 215))
        t(R[0] + 22, y + 21, time)
        if h > 60:
            d.rectangle([R[0] + 26, y + 46, R[0] + 40, y + 60], outline=(60, 60, 60))
        t(R[1] + 2, y + 3, rhythm)
        for i, (a, b, c) in enumerate(data):
            t(R[2] + 2, y + 3 + 17 * i, a)
            if c:
                d.rectangle([R[2] + 52, y + 2 + 17 * i, R[2] + 84, y + 17 + 17 * i], outline=faint)
                t(R[2] + 54, y + 3 + 17 * i, b)
                t(R[2] + 86, y + 3 + 17 * i, c)
        x = R[3] + 2 if data else R[2] + 10
        d.rectangle([x, y, x + 13, y + h - 3], fill=YEL)
        t(x + 17, y + 3, note)
        d.rectangle([R[4] + 2, y, R[4] + 11, y + h - 3], fill=YEL)
        t(R[4] + 16, y + 3, "004417")
        if h > 60:
            t(R[4] + 16, y + 20, "ﾐﾎﾝ\nﾋﾟﾉｷｵ")
            d.rectangle([R[5] + 10, y + 26, R[5] + 22, y + 38], outline=(60, 60, 60))
        one = lambda s: s.replace("\n", "")
        left.append("\t".join([time, one(rhythm), " ".join(one(p) for p in plan)]))
        values = "\n".join("".join(r) for r in data)
        who = "004417 ﾐﾎﾝ ﾋﾟﾉｷｵ" if h > 60 else "004417"
        right.append("\t".join(v for v in ("12/29 " + time, one(rhythm), values, one(note), who) if v))
        y += h
    truth += ["一日の予定", "時間\tリズム\t手伝いの必要なこと"] + left
    truth += ["日々の記録", "実日時\tリズム\tデータ\tその時の様子\t記録者\t日報"] + right
    return im, "\n".join(truth)


# A cell cut out alone, the lines wrapped wherever the cell ended, even inside a word.
NOTE = ["体温：36℃、血圧（上/下）：120/70、酸素飽和度：98%、脈", "拍：60回/分",
        "夕食の後に少し咳が出たため、水分にとろみを付けてお出しする", "。食後は座って過ごされる。明日の朝も様子を見る。次女様に連",
        "絡済み。また同じ事があれば病院へ行くことを希望すると次", "女様が話される。"]


def cell_alone(size=28, ink=(200, 60, 60)):
    f = ImageFont.truetype(path_, size)
    im = Image.new("RGB", (int(max(f.getlength(l) for l in NOTE)) + 30, len(NOTE) * (size + 4) + 6), (246, 247, 249))
    d = ImageDraw.Draw(im)
    for i, l in enumerate(NOTE):
        d.text((4, 3 + i * (size + 4)), l, font=f, fill=ink)
    return im, "".join(NOTE[:2]) + "\n" + "".join(NOTE[2:])


def strip(size=28):
    """Two lines out of a row of the table: the name, the time, and a note that goes on past the right edge."""
    f = ImageFont.truetype(path_, size)
    im = Image.new("RGB", (920, 2 * size + 8), (246, 247, 249))
    d = ImageDraw.Draw(im)
    d.text((10, 3), "例田", font=f, fill="black")
    d.text((10 + 3 * size, 3), "一郎", font=f, fill="black")
    d.text((222, 3), "15:30", font=f, fill="black")
    d.text((326, 3), "娘様が来られ、居室にて約20分間お話しに", font=f, fill="black")
    d.text((326, 5 + size), "なる。娘様より手作りのいちごジャムを頂", font=f, fill="black")
    for x in (194, 318):
        d.line([(x, 0), (x, im.height)], fill=(40, 40, 90), width=2)
    return im, "例田 一郎\t15:30\t娘様が来られ、居室にて約20分間お話しになる。娘様より手作りのいちごジャムを頂"
