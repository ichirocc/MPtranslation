//! Casual requests in the form the model reads as a request: JaRequests (〜てもらっていい？
//! was read as "may I ...?", タオルを取って as "take the towel away") and NeRequests (झ्याल
//! खोलिदिनु पर्‍यो "open the window, please" was read as something past).
use super::tables;
use crate::check::jregex as j;
use crate::check::numbers::parse;
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

struct Ja {
    may: Regex,
    want: Regex,
    hand: Regex,
    other: Regex,
    unsure: Regex,
    clause: Regex,
    offer: Regex,
    together: Regex,
    warning: Regex,
    bathe: Regex,
    kind: Regex,
    feed: Regex,
    may_take_off: Regex,
    stop_it: Regex,
    you_may: Regex,
    own: Regex,
    rest: Regex,
    late: Regex,
    patient: Regex,
    beside: Regex,
    alone: Regex,
    called: Regex,
    woken: Regex,
    leave: Regex,
    so_that_not: Regex,
    quit: Regex,
    wait: Regex,
    not_but_do: Regex,
    you_may_ne: Regex,
    i_do: Regex,
    without: Regex,
    lock: Regex,
    left_alone: Regex,
    left_there: Regex,
    shock: Regex,
    decline: Regex,
    calls: Regex,
    called_by: Regex,
    told_by: Regex,
    named_to: Regex,
    said: Regex,
    have_done: Regex,
    words: Vec<(Regex, &'static str)>,
    birds: Regex,
}

static JA: LazyLock<Ja> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("JaRequests.{n}"));
    Ja {
        may: p("MAY"),
        want: p("WANT"),
        hand: p("HAND"),
        other: p("OTHER"),
        unsure: p("UNSURE"),
        clause: p("CLAUSE"),
        offer: p("OFFER"),
        together: p("TOGETHER"),
        warning: p("WARNING"),
        bathe: p("BATHE"),
        kind: p("KIND"),
        feed: p("FEED"),
        may_take_off: p("MAY_TAKE_OFF"),
        stop_it: p("STOP_IT"),
        you_may: p("YOU_MAY"),
        own: p("SELF"),
        rest: p("REST"),
        late: p("LATE"),
        patient: p("PATIENT"),
        beside: p("BESIDE"),
        alone: p("ALONE"),
        called: p("CALLED"),
        woken: p("WOKEN"),
        leave: p("LEAVE"),
        so_that_not: p("SO_THAT_NOT"),
        quit: p("QUIT"),
        wait: p("WAIT"),
        not_but_do: p("NOT_BUT_DO"),
        you_may_ne: p("YOU_MAY_NE"),
        i_do: p("I_DO"),
        without: p("WITHOUT"),
        lock: p("LOCK"),
        left_alone: p("LEFT_ALONE"),
        left_there: p("LEFT_THERE"),
        shock: p("SHOCK"),
        decline: p("DECLINE"),
        calls: p("CALLS"),
        called_by: p("CALLED_BY"),
        told_by: p("TOLD_BY"),
        named_to: j::p("(?:様|さま|さん|方|人|者|族)に[^、]{0,8}$"),
        said: p("SAID"),
        have_done: p("HAVE_DONE"),
        // everyday words that only Nepali gets wrong (JaRequests.WORDS): "is flowing", "the fifth
        // meat", "there is no place where snow fell"
        words: vec![
            // まだ飲んでいないのは、夜の薬だけです: "only the evening medicine was taken"
            (j::p(r"(?<=^|[。、！!？?])([^。、！!？?はがをもに]{1,10}(?:さん|さま|様|くん|君|ちゃん))が、?まだ(飲んで|食べて|さして|塗って|貼って|打って|測って|計って|はかって|書いて|記入して|閉めて|開けて)(?:い)?ない(?:の|もの)は、?([^。、！!？?はがをも]{0,8}(?:薬|くすり|クスリ|錠|剤|湿布|軟膏|インスリン|サプリ|水|お茶|牛乳|ジュース|汁|スープ|おかず|ご飯|ごはん|お粥|おかゆ|パン|野菜|魚|肉|果物|デザート|おやつ|主食|副食|主菜|副菜|血圧|体温|熱|脈|脈拍|体重|血糖値|名前|日付|時刻|記録|窓|ドア|鍵|カーテン))だけ(?:です|でした)(?=[。！!よね]|$|が、|ので|から)"), "$1は、$3だけまだ$2いません"),
            (j::p(r"(?<=^|[。、！!？?])まだ(飲んで|食べて|さして|塗って|貼って|打って|測って|計って|はかって|書いて|記入して|閉めて|開けて)(?:い)?ない(?:の|もの)は、?([^。、！!？?はがをも]{0,8}(?:薬|くすり|クスリ|錠|剤|湿布|軟膏|インスリン|サプリ|水|お茶|牛乳|ジュース|汁|スープ|おかず|ご飯|ごはん|お粥|おかゆ|パン|野菜|魚|肉|果物|デザート|おやつ|主食|副食|主菜|副菜|血圧|体温|熱|脈|脈拍|体重|血糖値|名前|日付|時刻|記録|窓|ドア|鍵|カーテン))だけ(?:です|でした)(?=[。！!よね]|$|が、|ので|から)"), "$2だけまだ$1いません"),
            (j::p(r"(?<=^|[。、！!？?])(飲め|食べられ)なかった(?:の|もの)は、?([^。、！!？?はがをも]{0,8}(?:薬|くすり|クスリ|錠|剤|湿布|軟膏|インスリン|サプリ|水|お茶|牛乳|ジュース|汁|スープ|おかず|ご飯|ごはん|お粥|おかゆ|パン|野菜|魚|肉|果物|デザート|おやつ|主食|副食|主菜|副菜|血圧|体温|熱|脈|脈拍|体重|血糖値|名前|日付|時刻|記録|窓|ドア|鍵|カーテン))だけ(?:です|でした)(?=[。！!よね]|$|が、|ので|から)"), "$2だけ$1ませんでした"),
            // written care records: a lost "not", 上肢 as the face, 腸骨 as the gut, 踵部 as the armpit
            (j::p(r"(?<=[はが])あるも、?(?=協力|同意|了承|理解|拒否|返答|返事|意欲|指示|自力|自発|発語|疎通|全介助)"), "ありますが、"),
            (j::p(r"(協力|同意|了承|許可|理解)[がはも]?得られず(?!に)、?(?=[^。])"), "$1が得られないため、"),
            (j::p(r"(?:姿勢変換|体位変換)(?=実施|介助)"), "体位変換の"),
            (j::p(r"(車椅子|車いす)(?:にて|で)移動して来られる(?=。|$)"), "$1に乗って来られました"),
            (j::p(r"(車椅子|車いす)(?:にて|で)移動して来られ"), "$1に乗って来られ"),
            (j::p(r"リフト(?:にて|で)継続(?:実施)?し、?"), "リフトを使って続け、"),
            (j::p(r"(?<=^|。)家族対応(?=。|$)"), "家族が対応します"),
            (j::p(r"上肢(?!帯|装具|機能)"), "腕"),
            (j::p(r"上後腸骨棘部?"), "腰の後ろの骨のあたり"),
            (j::p(r"(?<![前後下])腸骨(?:稜|部)部?"), "腰骨のあたり"),
            (j::p(r"大転子部?"), "足の付け根の外側の骨のあたり"),
            (j::p(r"(?:踵骨|踵|かかと)部"), "かかと"),
            // 眠剤は飲まれず。 at the end of a record came out as "was not given to drink", without 。 as "does not take"; before 、 it is right.
            // お飲みにならず、 came out as "do not take it" (an order). 両踵 as the toes (no hint inside a longer word); 朝食は抜きで as nonsense
            (j::p(r"(?<=[はもを])(飲ま|服用さ|内服さ)れず(?=。|$)"), "$1れませんでした"),
            (j::p(r"(?<=[薬剤])(飲ま|服用さ|内服さ)れず(?=。|$)"), "は$1れませんでした"),
            (j::p(r"お飲みにならず(?=、)"), "飲まれず"),
            (j::p(r"(左右|両|左|右)(?:の?踵|かかと)(?!骨)"), "$1のかかと"),
            (j::p(r"(?:左右|両)のかかと"), "両方のかかと"),
            (j::p(r"(朝食|昼食|夕食|朝ご飯|昼ご飯|夕ご飯|晩ご飯|朝ごはん|昼ごはん|夕ごはん|晩ごはん|おやつ)は?(?:抜き|なし)で(?=お願いします|お願いいたします)"), "$1は出さないで"),
            (j::p(r"(?<=(?:朝食|昼食|夕食|朝ご飯|昼ご飯|夕ご飯|晩ご飯|朝ごはん|昼ごはん|夕ごはん|晩ごはん|おやつ)は出さないで)お願い(?:し|いたし)ます"), "ください"),
            // The toilet: 失敗 is wetting or soiling oneself; 夜勤者 "children of the night shift";
            // 水分は1日1500ミリリットルまで lost "a day"
            (j::p(r"トイレの失敗は(?=ありませんでした|なかった|ありません)"), "トイレで服を汚すことは"),
            (j::p(r"(トイレ[^。！!？?]{0,14})失敗は(ありませんでした|なかった|ありません)"), "$1服を汚すことは$2"),
            (j::p(r"トイレの失敗(?=が)"), "便や尿を漏らすこと"),
            (j::p(r"(トイレに間に合わ(?:ず|なくて)、?)失敗(?=し)"), "$1漏ら"),
            (j::p(r"(?<=[夜日])勤者(?=[はがもにかの、])"), "勤の職員"),
            (j::p(r"(水分|お?水|塩分)は1日に?([0-9]{1,5}(?:\.[0-9])?(?:ml|mL|cc|ミリリットル|リットル|グラム|g))(?=まで)"), "1日の$1は$2"),
            (
                j::p(
                    r"(水|お湯|白湯|お?茶|水分|牛乳|ジュース|スープ|経口補水液)を([0-9０-９.]{1,6}(?:ml|mL|ｍｌ|cc|ミリリットル|ミリ))(?=飲ませて(?:あげて)?(?:ください|下さい))",
                ),
                "$2の$1を",
            ),
            // 10cc "10 centimetres", 2吸入 "breathe twice", 3錠に増えました "3 tablets more"
            (
                j::p(r"(?<=[0-9０-９])\s?(?:cc|CC|ｃｃ|ＣＣ|シーシー)(?![A-Za-zＡ-Ｚａ-ｚ])"),
                "ml",
            ),
            (
                j::p(
                    r"(?<![0-9０-９.．〇一二三四五六七八九十])([1-9１-９一二三四])吸入(?!器|薬|剤|口)",
                ),
                "$1回吸入",
            ),
            (
                j::p(
                    r"([0-9０-９]{1,3}(?:[.．][0-9０-９])?(?:錠|包|単位|カプセル|滴))に増え(?=ました|ます)",
                ),
                "増えて$1になり",
            ),
            // 酸素を3リットルに上げて "3 litres more"; まで is read right
            (
                j::p(
                    r"(?<=[0-9０-９一二三四五六七八九十]\s?(?:リットル|ml|mL|ｍｌ|ミリ|ミリリットル))に(?=上げ|下げ|増や|減ら|落と)",
                ),
                "まで",
            ),
            // 点滴は1時間に60ミリです "60 millimetres"; 水分 and 尿 are read right
            (
                j::p(
                    r"(?<=(?:点滴|輸液|経管栄養|栄養剤|流動食|注入|シロップ)[^。！!？?針管長太径幅厚ブ]{0,20}[0-9０-９何])ミリ(?!グラム|リットル|メートル|ｍ|m)",
                ),
                "ml",
            ),
            // 3日便が出なかったら "if there is no stool on the 3rd"
            (
                j::p(
                    r"(?<=(?<![0-9０-９月一二三四五六七八九十])[1-9１-９一二三四五六七八九十]日)(?=(?:お?便(?![がはも]、?[^。、！!？?]{0,8}(?:届|着|欠航|飛|遅|予約|満席|間に合))|お?通じ|排便|おしっこ|尿|排尿)[がはも]、?[^。、！!？?]{0,8}(?:な|ませ))",
                ),
                "間",
            ),
            (
                j::p(r"バグって(?=い?(?:る|ます|ない|ません|た|ました))|バグっちゃって"),
                "不具合が起きて",
            ),
            (
                j::p(r"バグ(?:った|りました)(?=[。、！!]|$|ので|から|みたい)"),
                "不具合が起きました",
            ),
            // left behind at a place ("forgot and brought it"): only a place and a thing.
            // 歌を忘れてきました, 家に帰る道を忘れてきた is a fading memory
            (
                j::p(&format!(
                    "(?<={PLACE}に|{PLACE}に{THING}を)忘れてき(?:てしまった|てしまいました|ちゃった|ちゃいました|た|ました)(?=[。、！!]|$|ので|から|けど|よ|みたい)"
                )),
                "置き忘れました",
            ),
            (
                j::p(
                    r"((?<=^|[。、！!？?])(?:[0-9０-９]{1,3}|[一二三四五六七八九十]{1,3}))匹目(?=です|[。、！!？?]|$)",
                ),
                "$1番目",
            ),
            (
                j::p(r"積雪[はが]?、?ゼロ(?:です)?(?=[。、！!？?]|$|ので|から)"),
                "雪は積もっていません",
            ),
            (
                j::p(r"(?<=^|[。、！!？?]|[はも])触らないよ(?=[。、！!]|ね|$)"),
                "触りませんよ",
            ),
            // which bag is for when: 薬は白い袋が朝、青い袋が夜です came out as "medicine morning blue
            // grinding night", the white bag left out (magi.563, fix_1 in the app's form)
            (
                j::p(
                    r"(?<=^|[。！!？?])(?:お?薬|くすり)は、?([^。、！!？?はが]{1,6}(?:袋|箱|包))が([^。、！!？?はが]{1,8})、([^。、！!？?はが]{1,6}(?:袋|箱|包))が",
                ),
                "$1の薬は$2、$3の薬は",
            ),
            // うがい薬は飲み込まないで、吐き出してください: "do not take it off" (न on the second verb)
            (
                j::p(r"(?<=(?:飲み込ま|のみこま|飲ま)(?:ないで|ずに)、?)吐き出して"),
                "口から出して",
            ),
            // 歩く練習は1日2回、十分ずつ: "enough", the minutes lost. Not 十分間に合う
            (
                j::p(r"(?<![0-9０-９一二三四五六七八九十百千])十分(?=ずつ|おき|ごと|以内|程度|間(?!に合|にあ))"),
                "10分",
            ),
            // 息を吸うたびに: "in the hand" in 4 of 4 sentences
            (
                j::p(r"(?<=息を(?:吸|す|吐|は)う|息をする|呼吸する)たびに"),
                "とき",
            ),
            // お薬手帳を、ご家族に持ってきてもらってください: "bring it to the family"
            (
                j::p(
                    r"(?<=^|[。！!？?])([^。、！!？?]{1,12})[をは]、?((?:ご家族|家族|娘さん|息子さん|奥さん|ご主人|旦那さん|お嫁さん|お孫さん)に)、?(持ってきて|持って来て|届けて|用意して)もらってください",
                ),
                "$2、$1を$3くださいと頼んでください",
            ),
            // 呼んでもぼんやりしています: "restless" or "unconscious"; 呼んでも反応がはっきりしません is right
            (
                j::p(r"(?<=(?:呼んでも|声をかけても|話しかけても)、?)(?:意識が)?ぼんやりしています"),
                "反応がはっきりしません",
            ),
            (
                j::p(r"(?<=(?:呼んでも|声をかけても|話しかけても)、?)(?:意識が)?ぼんやりしていました"),
                "反応がはっきりしませんでした",
            ),
            // 足がむくんで、靴がはけなくなりました: "I could not put on"; 靴が入らなく is right
            (j::p(r"(?<=むくんで、?|むくみで、?)靴がはけなく"), "靴が入らなく"),
            // 一度も起きませんでした about sleep: "never slept" (the meaning reversed); not when the sentence has another subject before it (発作は, 痛みは, 転倒、)
            (j::p(r"((?:^|(?<=[。！？!?]))(?:(?:昨夜|今夜|夜間|夜中|夜勤の間|夜勤中|夜|朝まで|[^、。！？!?はがも]{1,8}さん|利用者|本人|方)[はがも]?、?|[^、。！？!?はがも]|(?<=[てでくにばらとず])、){0,40}?(?:^|(?<=[、はもてでに]|まで))(?:一度も|一回も|1度も|1回も))(?<=(?:夜|眠|寝|朝まで)[^。！!？?]{0,20}(?:一度も|一回も|1度も|1回も))起きませんでした"), "$1目を覚ましませんでした"),
            (j::p(r"((?:^|(?<=[。！？!?]))(?:(?:昨夜|今夜|夜間|夜中|夜勤の間|夜勤中|夜|朝まで|[^、。！？!?はがも]{1,8}さん|利用者|本人|方)[はがも]?、?|[^、。！？!?はがも]|(?<=[てでくにばらとず])、){0,40}?(?:^|(?<=[、はもてでに]|まで))(?:一度も|一回も|1度も|1回も))(?<=(?:夜|眠|寝|朝まで)[^。！!？?]{0,20}(?:一度も|一回も|1度も|1回も))起きなかった"), "$1目を覚まさなかった"),
            // 一人だけで、トイレには行かないで: "do not go alone; going to the toilet is not allowed"
            (
                j::p(r"(?:1人|一人)(?:だけ)?で、?(トイレ|お風呂|風呂|外|廊下)には行かないで"),
                "$1には1人で行かないで",
            ),
            // グレープフルーツジュースで飲まないで: the medicine dropped out
            (
                j::p(r"(?:^|(?<=[。！!？?]))グレープフルーツジュースで飲ま(?=ないで)"),
                "薬をグレープフルーツジュースと一緒に飲ま",
            ),
            (j::p(r"グレープフルーツジュースで飲(?=ま|む|み|ん)"), "グレープフルーツジュースと一緒に飲"),
            // 麦茶を2口飲まれる (two sips): 口 was read as a mouthful of food
            (
                j::p(r"(?<=(?:茶|(?:^|[^鼻])(?:水|汁)|ジュース|牛乳|ミルク|コーヒー|スープ|湯|ドリンク|飲み物)(?:を|は|も)?、?)(?:ひと|一)口(?=(?:ずつ|だけ|ほど|程|くらい|ぐらい)?(?:飲|すす|召し上が))"),
                "1口",
            ),
            (
                j::p(r"(?<=(?:茶|(?:^|[^鼻])(?:水|汁)|ジュース|牛乳|ミルク|コーヒー|スープ|湯|ドリンク|飲み物)(?:を|は|も)?、?)(?:ふた|二)口(?=(?:ずつ|だけ|ほど|程|くらい|ぐらい)?(?:飲|すす|召し上が))"),
                "2口",
            ),
            (
                j::p(r"(?<=(?:茶|(?:^|[^鼻])(?:水|汁)|ジュース|牛乳|ミルク|コーヒー|スープ|湯|ドリンク|飲み物)(?:を|は|も)?、?)(?:み|三)口(?=(?:ずつ|だけ|ほど|程|くらい|ぐらい)?(?:飲|すす|召し上が))"),
                "3口",
            ),
            (
                j::p(r"(?<=(?:茶|(?:^|[^鼻])(?:水|汁)|ジュース|牛乳|ミルク|コーヒー|スープ|湯|ドリンク|飲み物)(?:を|は|も)?、?)([0-9０-９]{1,2})口(?:ほど|程)(?=(?:飲|すす|召し上が))"),
                "約$1すすり",
            ),
            (
                j::p(r"(?<=(?:茶|(?:^|[^鼻])(?:水|汁)|ジュース|牛乳|ミルク|コーヒー|スープ|湯|ドリンク|飲み物)(?:を|は|も)?、?)([0-9０-９]{1,2})口ずつ(?=(?:飲|すす|召し上が))"),
                "$1すすり",
            ),
            (
                j::p(r"(?<=(?:茶|(?:^|[^鼻])(?:水|汁)|ジュース|牛乳|ミルク|コーヒー|スープ|湯|ドリンク|飲み物)(?:を|は|も)?、?)([0-9０-９]{1,2})口(?=(?:ずつ|だけ|ほど|程|くらい|ぐらい)?(?:飲|すす|召し上が))"),
                "$1すすり",
            ),
            // swallowing record (PC version photo, 2026-12-29): とろみA was read as "without thickening A", とろみあり as "melted water"; とろみ剤 (with its hint थिकनर) is read right
            (j::p(r"トロミ"), "とろみ"),
            (j::p(r"とろみ(?:剤)?(?:の段階)?([A-CＡ-Ｃ])(?![A-Za-zＡ-Ｚａ-ｚ])"), "とろみ剤$1段階"),
            (j::p(r"とろみ(?=なし|無し|あり|有り)"), "とろみ剤"),
            (j::p(r"とろみ(?:付き|つき)の"), "とろみ剤を入れた"),
            (j::p(r"とろみ(?:付き|つき)(?=で|に)"), "とろみ剤あり"),
            (j::p(r"とろみを(?:付け|つけ)(?=て|な|ま|る|た)"), "とろみ剤を入れ"),
            (j::p(r"とろみの(?=濃さ|量|強さ|具合|程度)"), "とろみ剤の"),
            // 髭もそれた was read as "the beard got attached"
            (j::p(r"(?<=(?:髭|ひげ|ヒゲ)[もをは]?)それ(?=た|まし|て)"), "剃れ"),
            // 残留音もクリア was read as "the remaining sound is also clear"
            (j::p(r"残留音([もは]?)クリアでした"), "残留音$1ありませんでした"),
            (j::p(r"残留音([もは]?)クリアです"), "残留音$1ありません"),
            (j::p(r"残留音([もは]?)クリア(?=。|、|$)"), "残留音$1なし"),
            // reading round 8 (2026-12-30): ふらつきがあります on standing was read as an unclear word; 足元がふらつきます (with its hint) is read right
            (j::p(r"(?<=(?:立ち上がる|立つ|歩く|歩行|起き上がる|移乗)[^。！!？?]{0,8})ふらつきがあります"), "足元がふらつきます"),
            (j::p(r"(?<=(?:立ち上がる|立つ|歩く|歩行|起き上がる|移乗)[^。！!？?]{0,8})ふらつきがある"), "足元がふらつく"),
            // 酸素は2リットルで続けて: "feed the oxygen"; のまま続けて is read right
            (j::p(r"(?<=酸素は[0-9.]{1,4}(?:リットル|L))で続け"), "のまま続け"),
            // 肩で息をしている: "breathing in the shoulder"
            (j::p(r"肩で息を(?=し|す)"), "肩を大きく動かして苦しそうに息を"),
            // 洗濯物を…戻してください: "change it"
            (j::p(r"(?<=洗濯物[^。！!？?]{0,30}[てら]、?)戻して(?=ください|下さい|ね|。)"), "元の場所に戻して"),
            // この方は…食べ過ぎないようにしてください: "you do not eat much" (fix_1), "do not forget to eat a lot" (public model)
            (j::p(r"(?<=(?:方|さん|利用者)[はがも][^。！!？?]{0,25})食べ過ぎないようにして(?=ください|下さい)"), "食べ過ぎさせないで"),
            // 勝手に薬を飲まないように注意して: "be careful not to take medicine yourself" (said to the carer)
            (j::p(r"(?<=^|[、。])勝手に薬を飲まないように注意して"), "利用者さんが勝手に薬を飲まないように気をつけて"),
            // 話がかみ合いません: an unclear phrase; つじつまが合いません is read right
            (j::p(r"話が(?:かみ|噛み)合(?=わ|い)"), "話のつじつまが合"),
            // OJT phrases (2026-12-31): 看護師に代わって (hand over to the nurse) was read as "speak in place of the nurse" on both models
            (j::p(r"電話を((?:看護師|ナース|リーダー|主任|先輩|上司|医師|先生)(?:さん)?)に代わって(?=ください|下さい)"), "電話を$1に渡して"),
            (j::p(r"(?<=(?:看護師|ナース|リーダー|主任|先輩|上司|医師|先生)(?:さん)?)に代わって(?=ください|下さい)"), "に答えてもらって"),
            // インスリンの前に: "before eating insulin"
            (j::p(r"(?<=インスリン)の前に(?!ある|あった|置)"), "を打つ前に"),
            // この方は糖尿病なので、甘いものは控えて: "please eat fewer sweets" (said to the carer)
            (
                j::p(r"(?<=(?:方|さん|利用者)は[^。！!？?]{0,15}ので、?)甘いもの([はを])控えて(?=ください|下さい|ね|ほしい|欲しい|もらえ|。|！|!|$)"),
                "甘いもの$1あまり食べさせないで",
            ),
            // この薬を飲むと、ふらつくことがあります: "may fall and get angry"
            (
                j::p(r"(?<=と、?|て、?)(?<!足元が)ふらつく(?=ことがあ|かもしれ|おそれ|可能性)"),
                "足元がふらつく",
            ),
            // 目薬と塗り薬を間違えないで: "do not forget the eye drops and the ointment"
            (j::p(r"(?<=と[^。、！!？?うくすつぬむるたいだ]{1,20}を、?)間違えない(?=で|よう)"), "取り違えない"),
            // reading round 9 (2026-12-30): 佐藤さんを担当してください was read as "give Sato the responsibility"
            (j::p(r"(?<=さん|様|さま)を担当して(?=ください|下さい|ね|。|$)"), "の担当をして"),
            // 粉薬は…水で飲んでもらってください: "drink it" (said to the carer)
            (j::p(r"((?:^|[。！!？?])(?:(?!自分|自身|一人|ひとり|独り|本人|家族|ご家族)[^。！!？?])*?薬(?:(?!自分|自身|一人|ひとり|独り|本人|家族|ご家族)[^。！!？?]){0,20})飲んでもらってください"), "$1飲ませてください"),
            // 夜は…トイレが近かった: "the toilet was near"; said of the night or sleep only, not of
            // a room or seat (部屋はトイレが近い)
            (
                j::p(r"((?:^|[。！!？?])(?![^。！!？?]*(?:部屋|席|便利|場所|階|ベッドの位置))[^。！!？?]{0,20}?(?:夜|眠|寝|最近|このところ)[^。！!？?]{0,20}?)トイレが近かった"),
                "$1何度もトイレに行きたくなった",
            ),
            (
                j::p(r"((?:^|[。！!？?])(?![^。！!？?]*(?:部屋|席|便利|場所|階|ベッドの位置))[^。！!？?]{0,20}?(?:夜|眠|寝|最近|このところ)[^。！!？?]{0,20}?)トイレが近くて"),
                "$1何度もトイレに行きたくなって",
            ),
            (
                j::p(r"((?:^|[。！!？?])(?![^。！!？?]*(?:部屋|席|便利|場所|階|ベッドの位置))[^。！!？?]{0,20}?(?:夜|眠|寝|最近|このところ)[^。！!？?]{0,20}?)トイレが近い"),
                "$1何度もトイレに行きたくなる",
            ),
            // お風呂から出てください came out as "please take a bath" (reversed), 浴室から出て is right (own sentences, 2027-01-01)
            (
                j::p(r"お?風呂場?から、?(?:上が|あが)り(?=ま|た[いくかが]|に|ながら|、)"),
                "浴室から出",
            ),
            (
                j::p(r"お?風呂場?から、?(?:上が|あが)っ(?=て|た)"),
                "浴室から出",
            ),
            (
                j::p(r"お?風呂場?から、?(?:上が|あが)る"),
                "浴室から出る",
            ),
            (
                j::p(r"お?風呂場?から、?出(?=て|ま|る|た|よう|ら)"),
                "浴室から出",
            ),
            // ろうそくは、本物を使わないで: "do not use the real thing for the candle"
            (
                j::p(r"(?<=^|[。、！!？?])([^、。！!？?はがをも]{1,8})は、?本物を使わ(?=ない|ず)"),
                "本物の$1は使わ",
            ),
            // 折り返し電話してほしいそうです: "wants to call again"; もっとゆっくり話してほしいそうです: "wants to be called slowly"
            (
                j::p(r"折り返し、?お?電話(?:を)?(?:し|かけ)(?=て(?:ほしい|欲しい))"),
                "こちらから電話をかけ直し",
            ),
            (
                j::p(r"(?<=(?:話し|しゃべっ|喋っ|言っ|説明し|教え)て(?:ほしい|欲しい))そうです(?=[。！!よ]|$|ので|が、)"),
                "と言っています",
            ),
            (
                j::p(r"(?<=^|[。、！!？?\s])(?=(?:ゆっくり(?:と)?|大きな声で|大きい声で|はっきり(?:と)?)、?(?:話し|しゃべっ|喋っ|言っ|説明し)て(?:ほしい|欲しい)と言っています)"),
                "もう少し",
            ),
            // お弁当を利用者さんに持たせました: "to a friend", ジュースを利用者さんに: "you carry it, to him"
            (
                j::p(r"((?:保険証|診察券|お薬手帳|薬手帳|着替え(?:の服)?|替えの服|水筒|お?弁当|連絡帳|連絡ノート|上着|ハンカチ|ティッシュ|傘|(?:ハンド)?タオル|荷物|お?薬|飲み物|お茶|お水|ジュース|ブドウ糖|ぶどう糖|おやつ|お菓子|手袋|帽子|マスク|(?:眼鏡|めがね|メガネ)|補聴器|杖|ナースコール|リモコン|ぬいぐるみ|携帯|スマホ|財布|お金|鍵|カギ|名札|書類|手紙|メモ|ペン|クッション|ボール|スプーン|お?箸|コップ)を)、?利用者さんに持たせ"),
                "利用者さんに$1持たせ",
            ),
            // 財布は預かれません: "my purse is not kept"
            (
                j::p(r"(?<!お)預かれ(?=ません)"),
                "お預かりでき",
            ),
            // 暖房をつけましょうか, 食器を下げましょうか: "will you"
            (
                j::p(r"(?<=^|[。！!？?\s]|そろそろ|そろそろ、|では、|じゃあ、)(?=(?:(?:暖房|冷房|エアコン|ヒーター|ストーブ|扇風機|電気毛布)を(?:つけ|付け)|(?:食器|お?皿|お?膳|お盆|コップ)を(?:下げ|片付け|片づけ)|(?:代わりに|かわりに)、?[^。、！!？?はが]{0,8}(?:書き|読み|やり|持ち|行き|押し)|もう(?:一|1)枚、?(?:毛布を|布団を)?(?:かけ|掛け))ましょうか(?!、?(?:一緒|いっしょ)))"),
                "私が",
            ),
            // 手荒れがひどいです: "scratched"
            (
                j::p(r"手荒れが、?ひどいです"),
                "手がひどく荒れています",
            ),
            (
                j::p(r"手荒れが、?ひどい(?=[。！!]|$|ので|から)"),
                "手がひどく荒れている",
            ),
            (
                j::p(r"手荒れが、?ひどく(?=なっ|なり|て)"),
                "手がひどく荒れるように",
            ),
        ],
        birds: p("BIRDS"),
    }
});

const PLACE: &str = "(?:会社|職場|事務所|家|自宅|実家|病院|部屋|居室|寮|車|店|食堂|トイレ|お?風呂場?|浴室|脱衣所|ロッカー|更衣室|休憩室|玄関|駅|バス|電車|タクシー|施設|学校|デイ|デイサービス|どこか)";
const THING: &str = r"(?!(?:お?歌|漢字|お?名前|言葉|顔|道|住所|場所|約束|番号|暗証番号|予定|時間|話|連絡|報告|予約|返事|相談|申請|申し送り)を)[\p{IsHan}ァ-ヶーA-Za-z]{1,8}";

/// JaRequests.forVietnamese: offers (〜ましょうか), permissions (〜てもいいです) and warnings that
/// the model turned round in Vietnamese, and whom a call for help speaks of (意識はあります: "I am
/// awake").
pub fn ja_for_vi(ja: &str) -> String {
    let r = &*JA;
    let mut t = ja.to_string();
    if t.contains("ましょ") {
        // 新聞を読みましょうか: "I read it, help me" (JaRequests.READ_OUT, SOUND)
        static SOUND: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaRequests.SOUND"));
        static READ_OUT: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaRequests.READ_OUT"));
        t = j::replace_all_with(&SOUND, &t, |c| {
            let less = j::group(c, 0).contains(['下', '小']);
            if less {
                "音を小さくしてあげ"
            } else {
                "音を大きくしてあげ"
            }
            .to_string()
        });
        t = j::replace_java(&READ_OUT, &t, "$1を読んであげ", 0);
    }
    if t.contains("までに") {
        // 来月の希望休は、十日までに出して: "on the 10th of next month" (JaRequests.MONTH_OF)
        static MONTH_OF: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaRequests.MONTH_OF"));
        t = j::replace_java(&MONTH_OF, &t, "$1の$2を、", 0);
        static WRITTEN_BY: LazyLock<Regex> =
            LazyLock::new(|| tables::pattern("JaRequests.WRITTEN_BY"));
        t = j::replace(&WRITTEN_BY, &t, "書き終えて", 0);
    }
    if t.contains("いらっしゃいます") {
        // 午後、ご家族がいらっしゃいます: "the family is here" (JaRequests.WILL_COME)
        static WILL_COME: LazyLock<Regex> =
            LazyLock::new(|| tables::pattern("JaRequests.WILL_COME"));
        t = j::replace(&WILL_COME, &t, "来られます", 0);
    }
    if t.contains("ましょ") {
        t = j::replace_all_with(&r.together, &t, |c| {
            let asks = j::group(c, 0).ends_with(['？', '?']);
            if asks {
                "ましょう。"
            } else {
                "ましょう"
            }
            .to_string()
        });
        t = j::replace(&r.offer, &t, "私が", 0);
    }
    if t.contains("ても") || t.contains("でも") {
        t = j::replace_all_with(&r.may_take_off, &t, |c| {
            let m = j::group(c, 0);
            let plain = ["い", "大丈夫", "だ"].iter().any(|e| m.ends_with(e));
            if plain { "いい" } else { "いいですよ" }.to_string()
        });
        t = j::replace(&r.stop_it, &t, "を中止しても", 0);
        t = j::replace_java(&r.late, &t, "$1来ても", 0);
        t = j::replace_java(&r.rest, &t, "$1かまいません", 0);
        if !j::is_match(&r.own, &t) {
            t = j::replace(&r.you_may, &t, "いいですよ", 0);
        }
    }
    if t.contains("ないで") {
        // ブレーキをかけないで、離れないでください came out as two bans ("do not lock the brake")
        t = j::replace_all_with(&r.without, &t, |c| match j::group(c, 1) {
            own if own.ends_with('し') => "手袋をせずに".to_string(),
            own => format!("{own}ずに"),
        });
        // 鍵をかけないで出かけないでください: "do not lock and go out"
        t = j::replace_java(&r.lock, &t, "$1てから$2て", 0);
        // 利用者さんを一人にしないで: "do not leave one resident", お風呂で一人にしないで: "do not leave me"
        t = j::replace_java(&r.left_alone, &t, "$1一人きりに", 0);
        t = j::replace_java(&r.left_there, &t, "$1利用者さんを一人きりに", 0);
    }
    t = j::replace(&r.patient, &t, "本人は", 0);
    t = j::replace(&r.beside, &t, "私は", 0);
    t = j::replace(&r.alone, &t, "この人を", 0);
    t = j::replace(&r.called, &t, "声をかけても", 0);
    t = j::replace_all_with(&r.woken, &t, |c| format!("{}たのが分かっ", j::group(c, 0)))
        .replace("離設", "無断外出");
    if t.contains("お願い") {
        t = j::replace(&r.bathe, &t, "をお風呂に入れてください", 0);
        t = j::replace(&r.feed, &t, "の食事介助をお願い", 0);
    }
    if t.contains("くださ") {
        // テーブル拭きを手伝ってくださる: the resident does it for us
        t = j::replace_all_with(&r.kind, &t, |c| {
            let did = if j::group(c, 2) == "る" {
                "くれます"
            } else {
                "くれました"
            };
            format!("ご本人が{}{did}", j::group(c, 1))
        });
    }
    if t.contains("いい") || t.contains("大丈夫") {
        // いい、自分でやるで (no thanks, I do it myself) came out as "do it for yourself"
        t = j::replace_all_with(&r.decline, &t, |c| {
            let at = if c.get(1).is_some() { 1 } else { 3 };
            let (how, verb) = (j::group(c, at), j::group(c, at + 1));
            format!("大丈夫です、私は{how}{}", polite(verb))
        });
    }
    if t.contains("電気ショック") {
        t = j::replace(&r.shock, &t, "患者さんに", 0);
    }
    t = fell(&t);
    if t.contains("と言") {
        // 息が苦しいと言ったら、すぐに私を呼んでください: "if you say" (JaRequests.SAYS_IF)
        static SAYS_IF: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaRequests.SAYS_IF"));
        t = j::replace_java(&SAYS_IF, &t, "利用者さんが$1", 0);
    }
    if t.contains("単位") {
        // 朝のインスリンは8単位です: "drink the insulin of the morning" (JaRequests.UNITS_ARE)
        static UNITS_ARE: LazyLock<Regex> =
            LazyLock::new(|| tables::pattern("JaRequests.UNITS_ARE"));
        t = j::replace(&UNITS_ARE, &t, "の量は", 0);
    }
    if t.contains("飲ませ") {
        // 何錠飲ませればいいですか: "... , right?" (JaRequests.HOW_MANY_GIVEN)
        static HOW_MANY_GIVEN: LazyLock<Regex> =
            LazyLock::new(|| tables::pattern("JaRequests.HOW_MANY_GIVEN"));
        t = j::replace(&HOW_MANY_GIVEN, &t, "るべき", 0);
    }
    if t.contains("十分ずつ") {
        // 足踏みを十分ずつ: "evenly", "bit by bit" (JaRequests.JUPPUN_EACH)
        static JUPPUN_EACH: LazyLock<Regex> =
            LazyLock::new(|| tables::pattern("JaRequests.JUPPUN_EACH"));
        t = j::replace(&JUPPUN_EACH, &t, "10分", 0);
    }
    t = doses_and_oxygen(&t);
    if t.contains("早く") || t.contains("気を") {
        t = j::replace(&r.warning, &t, "なかったら", 0);
    }
    t
}

/// JaRequests.forVietnamese, after `fell`: 坐薬は一回一個までです came out as "may be used once at
/// most" (一回に一個だけ使います is one at a time); 目薬は右目だけで、左目にはささないでください came out
/// reversed (右目だけです。 is read right); 酸素は二リットルで流しています as "every 2 litres" (the flow is
/// 酸素の流量は毎分二リットルです); 痛み止めは6時間あけないと次を飲めません garbled (6時間あけてから次を飲みます
/// is read right); 薬だけ飲んでいません as "not only the medicine" (薬だけは、飲んでいません);
/// エアコンを一度上げました as "turned it up once" (エアコンの温度を1度上げました).
fn doses_and_oxygen(t: &str) -> String {
    static P: LazyLock<[Regex; 7]> = LazyLock::new(|| {
        let p = |n: &str| tables::pattern(&format!("JaRequests.{n}"));
        [
            p("ONLY_NOT"),
            p("ONE_EACH"),
            p("ONLY_HERE"),
            p("OXYGEN_NOW"),
            p("OXYGEN_SET"),
            p("NEXT_DOSE"),
            p("AIRCON"),
        ]
    });
    let [only_not, one_each, only_here, oxygen_now, oxygen_set, next_dose, aircon] = &*P;
    let mut t = t.to_string();
    if t.contains("まで") {
        t = j::replace_java(one_each, &t, "$1回に$2$3だけ使います", 0);
    }
    if t.contains("だけで、") {
        t = j::replace(only_here, &t, "だけです。", 0);
    }
    if t.contains("だけ") {
        t = j::replace_all_with(only_not, &t, |c| match j::group(c, 1) {
            "" => "だけは、".to_string(),
            thing => format!("ただ{thing}だけは"),
        });
    }
    if t.contains("エアコンを") {
        t = j::replace_all_with(aircon, &t, |c| {
            let n = j::group(c, 1);
            let d = if "一1１".contains(n) {
                1
            } else if "二2２".contains(n) {
                2
            } else {
                3
            };
            format!("エアコンの温度を{d}度{}", j::group(c, 2))
        });
    }
    if t.contains("ないと") {
        t = j::replace_java(next_dose, &t, "$1あけてから次を飲みます", 0);
    }
    if t.contains("酸素") {
        t = j::replace_java(
            oxygen_set,
            &t,
            "酸素の流量は毎分$1リットルにしてください",
            0,
        );
        t = j::replace_java(oxygen_now, &t, "酸素の流量は毎分$1リットルです", 0);
    }
    t
}

/// JaRequests.fell: 廊下で転んで、膝を擦りむきました / 夜中にベッドから落ちていました / 昼ご飯は手をつけて
/// いません with nobody named came out as "Tôi" (I fell, I did not eat); with 利用者さんが (as
/// `subject::found_down` writes) it is the one in care. Only with a place in care (or a meal), not a
/// fall told of oneself in everyday talk (職場で転倒しまして, 駅に行く途中で転んで).
fn fell(t: &str) -> String {
    static P: LazyLock<[Regex; 7]> = LazyLock::new(|| {
        let p = |n: &str| tables::pattern(&format!("JaRequests.{n}"));
        [
            p("FELL"),
            p("WHERE"),
            p("MEAL"),
            p("NAMED"),
            p("CARED"),
            p("OWN_FALL"),
            p("DAY_OFF"),
        ]
    });
    let [fell, place, meal, named, cared, own_fall, day_off] = &*P;
    let off = j::is_match(day_off, t);
    let mut out = String::with_capacity(t.len() + 32);
    for s in t.split_inclusive(['。', '！', '!', '？', '?']) {
        let fallen = fell.find(s).ok().flatten().filter(|m| {
            let around = if m.as_str().starts_with('手') {
                meal
            } else {
                place
            };
            j::is_match(around, s)
        });
        // the same with what is told of the one in care (夕食は半分食べました, お風呂に入らず)
        let m = fallen.or_else(|| cared.find(s).ok().flatten());
        // ますが、 joins two clauses (田中さんが、 names one), 自分で is how the one in care does it,
        // うがい and 歯みがき have no subject
        let bare = s
            .replace("すが、", "す、")
            .replace("たが、", "た、")
            .replace("だが、", "だ、")
            .replace("るが、", "る、")
            .replace("いが、", "い、")
            .replace("自分で", "")
            .replace("うがい", "")
            .replace("みがき", "");
        let Some(m) = m.filter(|_| !off && !j::is_match(own_fall, s) && !j::is_match(named, &bare))
        else {
            out.push_str(s);
            continue;
        };
        let mut at = s[..m.start()]
            .rfind('、')
            .map_or(0, |i| i + '、'.len_utf8());
        while let Some(c) = s[at..]
            .chars()
            .next()
            .filter(|c| crate::retry::java_is_whitespace(*c))
        {
            at += c.len_utf8();
        }
        out.push_str(&s[..at]);
        out.push_str("利用者さんが");
        out.push_str(&s[at..]);
    }
    out
}

/// The verbs of DECLINE with ます: 立つ -> 立ちます, 食べる -> 食べます.
fn polite(verb: &str) -> String {
    let mut stem = verb.to_string();
    let i_row = match stem.pop() {
        _ if verb == "する" => return "します".to_string(),
        Some('う') => "い",
        Some('く') => "き",
        Some('ぐ') => "ぎ",
        Some('む') => "み",
        Some('つ') => "ち",
        // the only る verb of the list that takes り
        _ if verb == "やる" => "り",
        _ => "",
    };
    format!("{stem}{i_row}ます")
}

/// JaRequests.notButDo: 一人で立たず、呼んでください came out as "please stand alone, call me"; 〜ないで、
/// is read right. Only before a request, and not 必ず, まず, 思わず. Before `ja`, which puts
/// 立たないで、待って in its own order.
pub fn not_but_do(ja: &str) -> String {
    if ja.contains('ず') {
        j::replace(&JA.not_but_do, ja, "ないで、", 0)
    } else {
        ja.to_string()
    }
}

/// JaRequests.youMay: 〜てもいいです came out as "I can ..." or "can I ...?" in 17 of 30 sentences,
/// 〜てもかまいません in one (先に帰って, which keeps いいですよ).
fn you_may(ja: &str) -> String {
    if !ja.contains("いい") {
        return ja.to_string();
    }
    let r = &*JA;
    ja.split_inclusive(['。', '！', '!', '？', '?', '\n'])
        .map(|s| {
            if j::is_match(&r.i_do, s) {
                return s.to_string();
            }
            j::replace_all_with(&r.you_may_ne, s, |c| {
                let before = &s[..c.get(0).map_or(0, |m| m.start())];
                if before.ends_with("帰っても") || before.ends_with("帰って") {
                    "いいですよ"
                } else if before.ends_with('も') {
                    "かまいません"
                } else {
                    "もかまいません"
                }
                .to_string()
            })
        })
        .collect()
}

/// JaRequests.BIRDS: 六羽 came out as "six chicks"; right as 6羽の鳥, wrong as 六羽の鳥
fn birds(ja: &str) -> String {
    if !ja.contains('羽') {
        return ja.to_string();
    }
    j::replace_all_with(&JA.birds, ja, |c| {
        let n = j::group(c, 1);
        let digits = n.chars().all(|c| matches!(c, '0'..='9' | '０'..='９'));
        let n = if digits {
            n.to_string()
        } else {
            parse(n).to_string()
        };
        let end = c.get(0).map_or(0, |m| m.end());
        let more = if ja[end..].starts_with('い') {
            "が"
        } else {
            ""
        };
        format!("{n}羽の鳥{more}")
    })
}

/// ドアの前には立たないようにして: "do not become one who may stand"; 薬を机の上に置いたままにしないで: "do not
/// let them put it" (public model, 2026-12-28).
fn in_front_and_left_out(ja: &str) -> String {
    static P: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        ["NOT_IN_FRONT", "LEFT_OUT"].map(|n| tables::pattern(&format!("JaRequests.{n}")))
    });
    let [not_in_front, left_out] = &*P;
    let mut t = ja.to_string();
    if t.contains("立たないようにして") {
        t = j::replace(not_in_front, &t, "前に立たないで", 0);
    }
    if t.contains("置いたままにしないで") {
        t = j::replace_java(left_out, &t, "$1出しっぱなしにしないで", 0);
    }
    t
}

/// JaRequests.forNepali: what is left open or shut (閉めたままに was read as "not closed"),
/// 〜ないようにしてください, giving up a medicine ("do not swallow it").
pub fn ja_for_ne(ja: &str) -> String {
    let r = &*JA;
    let mut t = in_front_and_left_out(&you_may(ja));
    if t.contains("酸素") {
        // 酸素、2リットル流してます came out as "oxygen in plenty"
        static NOW: LazyLock<Regex> = LazyLock::new(|| tables::pattern("JaRequests.OXYGEN_NOW"));
        t = j::replace_java(&NOW, &t, "酸素の流量は毎分$1リットルです", 0);
    }
    for (from, to) in &r.words {
        t = j::replace_java(from, &t, to, 0);
    }
    t = birds(&t);
    if t.contains("たまま") {
        t = j::replace(&r.leave, &t, "ておいて", 0);
    }
    if t.contains("」と言われ") {
        // 主治医に電話し、「…」と言われる: "I told the doctor"
        t = j::replace_all_with(&r.told_by, &t, |c| {
            let (who, what) = (j::group(c, 1), j::group(c, 2));
            let end = if j::group(c, 3) == "る" {
                "言っています"
            } else {
                "言っていました"
            };
            format!("{who}{what}と{who}が{end}")
        });
    }
    if t.contains("と言われる") {
        // a record: what the resident says came out as "is said", "will say"
        t = j::replace_java(&r.said, &t, "$1とご本人が言っています", 0);
    }
    if t.contains("てもらう") {
        // プリンを冷蔵庫に入れてもらう: "put it in", "I put it in for you"
        t = j::replace_java(&r.have_done, &t, "$1るように頼みます", 0);
    }
    if t.contains("ないようにして") {
        t = j::replace(&r.so_that_not, &t, "ないで", 0);
    }
    if t.contains("薬を") || t.contains("くすりを") || t.contains("クスリを") {
        t = j::replace_all_with(&r.quit, &t, |c| {
            let own = c.get(1).map_or("", |_| "自分の判断で、");
            format!("{own}{}飲むのをやめ", j::group(c, 2))
        });
    }
    super::subject::takes_medicine(&t)
}

/// 立たないで待っていてください was read as "stand and wait": two requests, 待っていてください。
/// 立たないでください。
fn wait_first(ja: &str) -> String {
    j::replace_all_with(&JA.wait, ja, |c| {
        let (what, wait, end) = (j::group(c, 1), j::group(c, 2), j::group(c, 4));
        let ne = c.get(3).map_or("", |_| "ね");
        let end = if end.is_empty() { "。" } else { end };
        let please = if wait.ends_with('て') {
            ""
        } else {
            "ください"
        };
        format!("{wait}{ne}{end}{what}ないで{please}{ne}。")
    })
}

/// 呼ばれ and its end, as what somebody does.
fn called(end: &str) -> String {
    match end {
        "" => "呼び".into(),
        e if e.starts_with('ま') => format!("呼び{e}"),
        "た" => "呼びました".into(),
        _ => "呼びます".into(),
    }
}

/// JaRequests.calls: 職員を手招きで呼ばれる (a record: the resident does it, said politely)
/// was read as "is called". ご本人が, unless the sentence has named somebody before.
fn calls(t: &str) -> String {
    if !t.contains("呼ばれ") {
        return t.to_string();
    }
    // 隣の利用者様に職員を呼ばれる: the neighbour called them
    let t = j::replace_all_with(&JA.called_by, t, |c| {
        let end = called(j::group(c, 3));
        format!("{}が{}{end}", j::group(c, 1), j::group(c, 2))
    });
    j::replace_all_with(&JA.calls, &t, |c| {
        let Some(m) = c.get(0) else {
            return String::new();
        };
        let before = t[..m.start()].rsplit('。').next().unwrap_or("");
        // 息子様に大声で職員を呼ばれる: somebody else called them
        if j::is_match(&JA.named_to, before) {
            return m.as_str().to_string();
        }
        let who = if before.contains(['は', 'が', 'も']) {
            ""
        } else {
            "ご本人が"
        };
        let end = called(j::group(c, 2));
        format!("{who}{}{end}", j::group(c, 1))
    })
}

/// JaRequests.rewrite
pub fn ja(ja: &str) -> String {
    let called = calls(ja);
    let ja = called.as_str();
    let waits = ja.contains("ないで") && ja.contains('待');
    let two = waits.then(|| wait_first(ja));
    let ja = two.as_deref().unwrap_or(ja);
    if !["もらって", "しい", "取って"]
        .iter()
        .any(|w| ja.contains(w))
    {
        return ja.to_string();
    }
    let r = &*JA;
    let mut out = String::with_capacity(ja.len() + 24);
    let mut end = 0;
    for part in j::split(ja, &r.clause) {
        end += part.len();
        let mut t = j::replace(&r.hand, part, "を渡して", 0);
        // 先生に診てもらっていいですか: the doctor does it, nothing is asked of the listener
        if j::is_match(&r.other, &t) {
            out.push_str(&t);
            continue;
        }
        if let Some(m) = j::find(&r.may, &t) {
            // 〜てもらってもよろしいでしょうか keeps its politeness
            let polite = m.contains("よろしい") || m.contains("でしょう");
            let with = if polite {
                "いただけますか"
            } else {
                "もらえますか"
            };
            t = j::replace(&r.may, &t, with, 0);
        }
        // 来てほしいんだけど、無理かな: the speaker is not sure, so it stays as it is
        if !j::is_match(&r.unsure, &ja[end..]) {
            t = j::replace(&r.want, &t, "ください", 0);
        }
        out.push_str(&t);
    }
    out
}

/// NeRequests.notWithout: रेलिङ नसमाती नहिँड्नुहोस् (do not walk without holding the handrail) came out
/// as "do not step on the handrail"; रेलिङ समातेर मात्र हिँड्नुहोस् (only holding it) is read right.
pub fn not_without(ne: &str) -> String {
    if !ne.contains("नसमात") && !ne.contains("नलगा") {
        return ne.to_string();
    }
    j::replace_all_with(&NE.not_without, ne, |c| {
        let how = if c.get(1).is_some() {
            "समातेर"
        } else if j::group(c, 3).contains("लाई") {
            "लगाएपछि"
        } else {
            "लगाएर"
        };
        format!("{how} मात्र{}{}", j::group(c, 3), j::group(c, 4))
    })
}

struct Ne {
    not_without: Regex,
    asks: Regex,
    can: Regex,
    regret: Regex,
    agent: Regex,
    past: Regex,
    for_somebody: Regex,
    needs: Regex,
    sentence: Regex,
    may: Regex,
    may_do: Regex,
    dose: Regex,
    tell_if: Regex,
    when: Regex,
    what: Regex,
    where_: Regex,
    wanted: Regex,
    /// बसे -> बसे बस्न बस्दा: the infinitive, and the form after "when"
    verbs: HashMap<&'static str, Vec<&'static str>>,
}

static NE: LazyLock<Ne> = LazyLock::new(|| {
    let p = |n: &str| tables::pattern(&format!("NeRequests.{n}"));
    Ne {
        not_without: p("NOT_WITHOUT"),
        asks: p("ASKS"),
        can: p("CAN"),
        regret: p("REGRET"),
        agent: p("AGENT"),
        past: p("PAST"),
        for_somebody: p("FOR_SOMEBODY"),
        needs: p("NEEDS"),
        sentence: p("SENTENCE"),
        may: p("MAY"),
        may_do: p("MAY_DO"),
        dose: p("DOSE"),
        tell_if: p("TELL_IF"),
        when: p("WHEN"),
        what: p("WHAT"),
        where_: p("WHERE"),
        wanted: p("WANTED"),
        verbs: tables::pairs("NeRequests.VERBS")
            .into_iter()
            .map(|(k, v)| (k, v.split(' ').collect()))
            .collect(),
    }
});

/// यहाँ बसे हुन्छ? -> यहाँ बस्न मिल्छ?; कहाँ राखे हुन्छ? -> कहाँ राख्नु पर्छ?; कति बजे आए हुन्छ? ->
/// कति बजे आउँदा हुन्छ?
fn may(r: &Ne, s: &str) -> String {
    let Some(c) = r.may.captures(s).ok().flatten() else {
        // औषधि नखाए हुन्छ: you need not take it
        let other = [&r.dose, &r.when, &r.where_, &r.what];
        let found = j::captures(&r.may_do, s).filter(|_| !other.iter().any(|p| j::is_match(p, s)));
        return match found.as_ref().and_then(|c| Some((c, c.get(0)?))) {
            Some((c, all)) => format!(
                "{}{}{} पनि हुन्छ{}",
                &s[..all.start()],
                j::group(c, 1),
                r.verbs.get(j::group(c, 2)).map_or("", |v| v[0]),
                &s[all.end()..]
            ),
            None => s.to_string(),
        };
    };
    let (Some(all), Some(v)) = (c.get(0), r.verbs.get(j::group(&c, 1))) else {
        return s.to_string();
    };
    let by = if j::is_match(&r.when, s) {
        format!("{} हुन्छ", v[2])
    } else if j::is_match(&r.where_, s) {
        format!("{}ु पर्छ", v[1])
    } else if j::is_match(&r.what, s) {
        all.as_str().to_string()
    } else {
        format!("{} मिल्छ", v[1])
    };
    format!("{}{by}{}", &s[..all.start()], &s[all.end()..])
}

/// NeRequests.rewrite
pub fn ne(ne: &str) -> String {
    let ne = &*not_without(ne);
    if !["दिन", "दिए", "हुन्छ", "चाहियो", "भन्नु"]
        .iter()
        .any(|w| ne.contains(w))
    {
        return ne.to_string();
    }
    let r = &*NE;
    let mut out = String::with_capacity(ne.len());
    for part in j::split(ne, &r.sentence) {
        let asked = match r.asks.find(part).ok().flatten() {
            Some(m) if !j::is_match(&r.regret, &part[m.end()..]) => true,
            _ => j::is_match(&r.can, part),
        };
        let mut s = part.to_string();
        if asked && !j::is_match(&r.agent, part) && !j::is_match(&r.past, part) {
            if j::is_match(&r.for_somebody, &s) {
                s = j::replace(&r.needs, &s, "दिनुपर्छ", 0);
            }
            s = j::replace(&r.asks, &s, "दिनुहोस्", 0);
            s = j::replace(&r.can, &s, "दिनुहुन्छ", 0);
        } else {
            s = may(r, &s);
        }
        s = j::replace_java(&r.tell_if, &s, "$1मा", 0);
        if !j::is_match(&r.past, &s) {
            s = j::replace(&r.wanted, &s, "चाहिन्छ", 0);
        }
        out.push_str(&s);
    }
    out
}

/// Not to go out of a room, for Nepali (this app only): 部屋から出て行かないでください came out as
/// "leave the room, please do not", 廊下に出ないでください as "will perhaps not go" (public model,
/// 2026-12-27). Said with 行かないで it is right. Only of places: not 電話に出ないで.
pub fn do_not_leave(ja: &str) -> String {
    static OUT_OF: LazyLock<Regex> = LazyLock::new(|| {
        j::p(concat!(
            "(部屋|居室|病室|玄関|施設|建物|家|食堂|ホール|トイレ|浴室|フロア|病棟)(?:から|を)",
            "(?:外[にへ])?(?:出て(?:行|い)か|出)ないで"
        ))
    });
    static OUT_TO: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(廊下|ベランダ|庭|玄関|道路|部屋の外)([にへ])(?:出て(?:行|い)か|出)ないで")
    });
    // 黙って出て行かないで: "stay quiet and do not go", 黙って部屋を出ないで "stay quiet, leave the room"
    static SILENTLY: LazyLock<Regex> = LazyLock::new(|| {
        j::p("(?:黙って|だまって)(?=[^。、！!？?]{0,10}(?:出|行か|帰ら|離れ|いなくなら|外出し)(?:て(?:行|い)か)?ないで)")
    });
    if !ja.contains("ないで") {
        return ja.to_string();
    }
    let ja = j::replace_all_with(&SILENTLY, ja, |_| "何も言わずに".to_string());
    let t = j::replace_all_with(&OUT_OF, &ja, |c| {
        format!("{}から外へ行かないで", j::group(c, 1))
    });
    j::replace_all_with(&OUT_TO, &t, |c| {
        format!("{}{}行かないで", j::group(c, 1), j::group(c, 2))
    })
}
