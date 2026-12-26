"""Made-up notices photographed badly, each with many sentences that turn round when a "ない" is lost.
notices.py <folder> <font>... ; <name>.txt beside each picture: 0, then the lines as printed."""
import random, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont
import cv2

SAY = ["入浴後は一人で歩かないでください。", "熱があるときは入浴しないでください。", "お薬は自分で飲まないようにしてください。",
 "この部屋には入らないこと。", "ベッドの柵は外さないでください。", "食後すぐに横にならないでください。", "痛みがないときは飲まなくてもよい。",
 "手すりにつかまらずに立たないこと。", "夜間は水分を多くとらないように。", "面会は予約がないとできません。", "食べ物の持ち込みはできません。",
 "車いすのブレーキをかけ忘れないこと。", "傷口は水でぬらさないでください。", "廊下に物を置かないでください。", "検査の前は何も食べないでください。",
 "異常がなければ連絡は要りません。", "窓を開けたままにしないでください。", "薬の量は変えてはいけません。", "コードを踏まないよう注意してください。", "使った手袋は再び使わない。"]

# not looked at while the rules of negation.rs were written
FRESH = ["廊下を走らないでください。", "食べ残しは捨てないこと。", "体を起こすときは引っぱらないでください。", "許可なく外に出ないでください。",
 "血圧が低い日は運動をしない。", "ナースコールを手の届かない所に置かないこと。", "とろみのない飲み物は出さないでください。", "左腕で血圧を測らないでください。",
 "本人の同意なしに写真を撮らないこと。", "眠っているときは起こさなくてよい。", "熱い湯を使わないよう気をつけてください。", "消灯後は電話をかけないでください。",
 "むせるときは無理に食べさせない。", "洗剤を混ぜてはいけません。", "鍵がないと開きません。", "床がぬれているときは通らない。",
 "点滴の管を引っかけないように。", "名前の書いていない荷物は預かりません。", "アレルギーのある人には卵を出さないこと。", "用がなければ入らないでください。"]
if "--fresh" in sys.argv:
    sys.argv.remove("--fresh")
    SAY, SEED = FRESH, 100
else:
    SEED = 0


def wrap(t, n):
    return [t[i:i+n] for i in range(0, len(t), n)]

def sheet(rng, font, size, n):
    say = SAY[:]; rng.shuffle(say)
    rows = []
    for i, t in enumerate(say[:9]):
        rows += wrap(f"{i+1}．{t}", n)
    W, p = int(size*(n+4)), int(size*1.6)
    im = Image.new("RGB", (W, p*len(rows)+size*3), "white"); d = ImageDraw.Draw(im)
    f = ImageFont.truetype(font, size)
    for i, r in enumerate(rows): d.text((size*2, size*1.5+i*p), r, font=f, fill=(25,25,25))
    return im, rows

def photo(im, rng, size, kind):
    a = np.asarray(im).astype(np.float32); h, w = a.shape[:2]; k = size/36
    m = int(60*k)
    a = cv2.copyMakeBorder(a, m, m, m, m, cv2.BORDER_CONSTANT, value=(150,140,130)); h, w = a.shape[:2]
    if kind in ("slant", "all", "blur"):
        j = lambda s: rng.uniform(0, s)
        s = np.float32([[0,0],[w,0],[w,h],[0,h]]); e = .07 if kind != "blur" else .02
        t = np.float32([[j(e*w),j(e*h)],[w-j(e*w),j(e*h)],[w-j(e*w),h-j(e*h)],[j(e*w),h-j(e*h)]])
        a = cv2.warpPerspective(a, cv2.getPerspectiveTransform(s, t), (w, h), borderValue=(150,140,130), flags=cv2.INTER_AREA)
    if kind in ("curl", "all"):
        y, x = np.mgrid[0:h,0:w].astype(np.float32)
        a = cv2.remap(a, x, y+np.sin(x/w*np.pi)*size*1.1, cv2.INTER_LINEAR, borderValue=(150,140,130))
    if kind in ("shade", "all"):
        y, x = np.mgrid[0:h,0:w].astype(np.float32)
        a *= (0.45+.55/(1+np.exp((x/w-.72)*14)))[...,None]
    if kind == "glare":
        y, x = np.mgrid[0:h,0:w].astype(np.float32)
        g = np.exp(-(((x-w*.78)/(w*.12))**2+((y-h*.45)/(h*.3))**2))[...,None]
        a = a*(1-g*.8)+255*g*.8
    b = {"blur":.055,"all":.035}.get(kind,.015)*size
    a = cv2.GaussianBlur(a, (0,0), max(b,.3))
    a += np.random.default_rng(rng.randrange(9999)).normal(0, 5, a.shape)
    a = np.clip(a,0,255).astype(np.uint8)
    a = cv2.imdecode(cv2.imencode(".jpg", a[...,::-1], [1, 70])[1], 1)
    return a

if __name__ == "__main__":
    out, fonts = sys.argv[1], sys.argv[2:]
    for i in range(48):
        rng = random.Random(SEED + i); size = [18, 24, 36, 48][i%4]; kind = ["flat","slant","curl","shade","glare","blur","all","all"][i//4%8]
        im, rows = sheet(rng, fonts[i%len(fonts)], size, rng.choice([11,13,15,17,20]))
        cv2.imwrite(f"{out}/{chr(110 if SEED else 109)}{i:02}_{kind}_{size}.png", photo(im, rng, size, kind))
        open(f"{out}/{chr(110 if SEED else 109)}{i:02}_{kind}_{size}.txt","w",encoding="utf-8").write("0\n"+"\n".join(rows))
