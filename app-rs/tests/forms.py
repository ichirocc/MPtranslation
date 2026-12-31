"""An invented look-alike of a care program's screen (no real record, no real name): module buttons, a list of
names with their numbers, pink buttons that touch, and a sheet of questions with boxes to tick, its lines of print
as close as they can be."""
from PIL import Image, ImageDraw, ImageFont


def questions(path):
    """The picture and what must be read of it."""
    F, S, M = (ImageFont.truetype(path, n) for n in (14, 11, 12))
    W,H=1366,768
    im=Image.new('RGB',(W,H),(240,240,250));d=ImageDraw.Draw(im)
    L=(110,120,140);G=(170,180,200)
    T=lambda x,y,s,f=F,c=(20,20,30):d.text((x,y),s,font=f,fill=c)
    def C(x,y,w,h,s,f=F,fill=None,c=(20,20,30),o=L):
        if fill:d.rectangle((x,y,x+w,y+h),fill=fill,outline=o)
        l=s.split('\n')
        for i,t in enumerate(l):T(x+(w-d.textlength(t,font=f))/2,y+(h-len(l)*(f.size+1))/2+i*(f.size+1),t,f,c)
    T(20,6,'けあ記録',M)
    d.rectangle((0,24,W,42),fill=(60,100,210))
    for i,s in enumerate(['表示(V)','切替(C)','編集(E)','設定(O)','ツール(T)','ヘルプ(H)']):T(10+50*i,27,s,M)
    C(30,44,130,22,'24Hシート',fill=(200,225,250));C(240,44,210,22,'見本の家',F,(200,225,250));T(490,48,'見本 太郎');T(700,48,'R 8/ 4/ 2')
    mods=['トップ','総合進捗\n管理','入居判定','利用者\n管理','利用状況','ケアマネ','個別計画','リハビリ','口腔ケア','栄養ケア','褥瘡ケア','24Hシート','実施記録','請求','国保請求','本部','預り金','事業所\n情報管理','連携']
    for i,s in enumerate(mods):C(4+64*i,70,62,40,s,M,(205,225,250))
    tabs=['聞き取りシート','24Hシート','24Hシート一覧表','ケース記録','ケース履歴','日報','排泄データ測定表','統計'];x=170
    for s in tabs:
        w=d.textlength(s,font=M)+22;C(x,118,w,20,s,M,(250,250,255));x+=w+3
    T(60,124,'見本 一子');d.rectangle((62,148,166,196),fill=(250,250,255),outline=G);T(70,150,'90001',M);T(80,162,'80歳(S21/ 5/ 5)',M);T(66,178,'要介護度2',M);T(150,178,'－',M)
    T(196,148,'見本の家')
    for i,(s,c) in enumerate([('新規',(60,150,240)),('複写',(70,200,90)),('保存',(230,140,220)),('',(190,205,230)),('',(190,205,230)),('',(190,205,230)),('',(190,205,230)),('',(190,205,230)),('印刷',(240,120,40)),('削除',(190,205,230))]):C(350+54*i,143,48,24,s,F,c)
    C(172,180,48,24,'計画対象\n期間',S,(230,210,90));T(226,186,'R 8/10/ 1~');T(406,186,'2 / 3');T(484,186,'作成日');T(534,186,'R 8/ 4/ 2');C(630,182,42,20,'作成者',F,(230,210,90));T(676,186,'見本 太郎');C(776,182,34,20,'履歴',F,(230,210,90));T(850,186,'1 / 1')
    co=[['本人の状況','めざめ','カーテン・電','ベッドから起','排泄','着替え(朝)','整容(朝)','食事(朝)','10時のおやつ','食事(昼)'],['昼寝','入浴','3時のおやつ','食事(夕)','整容(夕)','着替え(夕)','ベッドに入る','眠る・夜中']]
    d.rectangle((172,214,200,266),fill=(150,235,245));T(173,220,'全て')
    for r,c in enumerate(co):
        for i,s in enumerate(c):C(201+84*i,214+26*r,84,26,s,F,(245,220,230))
    fx,fx2,fx4=172,432,1070
    d.rectangle((fx,276,fx4,740),fill=(253,253,253))
    C(fx,276,fx2-fx,20,'聞き取り項目',F,(140,190,240));C(fx2,276,fx4-fx2,20,'聞き取り内容',F,(140,190,240))
    qs=[(296,'持病はありますか？',None,46),(342,'どうやって移動しますか？例）一人で・\n手すり・つえ・押し車・車いす',None,46),(388,'身長はいくつですか？','cm',32),(420,'食べてはいけない物はありますか？',None,46),(466,'受けている処置はどれですか？例）点滴\n・胃ろう・酸素・たんの吸引・インスリ\nン注射・床ずれの手当て・その他',None,46),
    (512,'目の見え方はどうですか？',['普通','やや悪い','明るさだけが分\nかる程度','ほとんど見えな\nい'],32),(544,'耳の聞こえ方はどうですか？',['普通','やや悪い','近くの声なら分\nかる','ほとんど聞こえ\nない'],32),(576,'痛む所はありますか？（場所）',None,46),(622,'話は伝わりますか？',['普通','ほぼ出来る','やや出来る','出来ない'],32),(654,'お酒を飲みますか？',['する','しない'],32)]
    for y,q,o,h in qs:
        d.line((fx,y+h,fx4,y+h),fill=L)
        for i,s in enumerate(q.split('\n')):T(fx+4,y+2+15*i,s)
        if isinstance(o,list):
            for i,s in enumerate(o):
                x=fx2+12+120*i;d.rectangle((x,y+10,x+12,y+22),outline=(60,60,70),fill=(255,255,255));l=s.split('\n')
                for k,t in enumerate(l):T(x+16,y+(9 if len(l)==1 else 2+15*k),t)
        elif o:d.rectangle((fx2+2,y+3,fx2+96,y+22),outline=G);T(fx2+102,y+5,o)
        else:
            d.rectangle((fx2+2,y+3,fx2+36,y+h-3),fill=(245,245,190),outline=G);d.rectangle((fx2+40,y+1,fx4-6,y+h-1),outline=G)
    for x in (fx,fx2,fx4):d.line((x,276,x,686),fill=L)
    N=[('全','見本 一子','90001'),('あ','例田 二郎','90008'),('か','試野 三奈','90015'),('さ','仮山 四葉','90022'),('た','作本 五平','90029'),('な','架谷 六美','90036'),('は','見田 七海','90043'),('ま','例川 八重','90050'),('や','試原 九太','90057'),('ら','仮村 十和','90064')]
    for r,(k,n,i) in enumerate(N):
        y=212+40*r;C(4,y,26,34,k,F,(200,225,250));d.rectangle((32,y,156,y+39),fill=(253,253,253));T(34,y+4,n);T(148-6*len(i),y+26,i,S);d.line((32,y+39,170,y+39),fill=(40,40,50))
        d.line((32,y+25,156,y+25),fill=G)
        for j in range(6):d.line((44+12*j,y+25,44+12*j,y+38),fill=G)

    d.rectangle((0,745,W,H),fill=(40,70,150));T(4,732,'Ready',M)
    for r,c in enumerate(co):
        for i,_ in enumerate(c):
            x,y=201+84*i,214+26*r;d.line((x+1,y+1,x+83,y+1),fill=(255,250,252));d.line((x+1,y+1,x+1,y+25),fill=(255,250,252));d.line((x,y+26,x+84,y+26),fill=(40,40,60));d.line((x+84,y,x+84,y+26),fill=(40,40,60))
    want = [t for c in co for t in c]
    for _, q, o, _ in qs:
        if len(q) < 25:
            want.append(q)
        want += ["□" + t.replace("\n", "") for t in o] if isinstance(o, list) else []
    return im, want
