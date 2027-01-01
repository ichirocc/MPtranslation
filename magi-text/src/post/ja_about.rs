//! JaAboutPerson.java: Nepali -> Japanese, उहाँ, the one a colleague is told about,
//! is said when the Japanese names nobody (उहाँ आज निल्न सक्नुहुन्न: 今日は飲み込めません
//! read as the speaker's own trouble; उहाँलाई पानी नदिनुहोस्: お水をあげないでください, to
//! whom?). Left as it was when the Nepali speaks of somebody else too, or its
//! place in the Japanese is not clear.
use crate::check::jregex::{self as j, nfc, p};
use fancy_regex::Regex;
use std::sync::LazyLock;

/// The patterns are the Java's; <W> is a Nepali letter, <L> / <R> no such letter
/// before / after, <END> the rest of the word.
fn of(pattern: &str) -> Regex {
    let whole = pattern.replace("<KIN>", KIN).replace("<PERSON>", PERSON);
    let ends = whole
        .replace("<L>", "(?<![<W>])")
        .replace("<R>", "(?![<W>])")
        .replace("<END>", "[<W>]*");
    p(&ends.replace("<W>", r"\u0900-\u0963\u0966-\u097F"))
}

const KIN: &str = "छोर[ाी]|श्रीमान|श्रीमती|आमा|आमै|बुबा|बाबा|दाइ|दाजु|भाइ|दिदी|बहिनी|नाति|नातिनी|परिवार|आफन्त|साथी|बुहारी|ज्वाइँ";
const PERSON: &str = "おばあ|おじい|お婆|お爺|祖母|祖父|ばあ|じい|利用者|患者|入居者|彼|[あこそ]の[人方子]|本人|(?<!たく)さん|様(?!子)|さま(?!ざ)|旦那|主人|お年寄り|高齢者|女性|男性|誰(?!とも|にも|かに|かと)|私|僕|俺|あなた|先生|医師|医者|看護|介護(?:士|職|福祉)|スタッフ|職員|家族|息子|娘|子ども|子供|お子|孫|妻|夫(?!婦)|奥(?!歯)|母|父|兄|弟|姉|妹|友達|友人|仲間|同僚|みんな|皆|お客|(?<![一二三四五六七八九十百0-9０-９何数])人(?=[がはにもを])";
static NE_CALL: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"^\s*(?:(?:दिदी|दाइ|दाजु|बहिनी|भाइ|सर|म्याडम|मिस|नर्स|डाक्टर(?: साहेब| साब)?|साथी|हजुर|सुन्नु(?:होस्|स्)|हेर्नु(?:होस्|स्)|ओहो|लौ|ल|हो|अँ|तर)\s*[,،]\s*|(?:दिदी|दाइ|दाजु|बहिनी|भाइ|तर)\s+(?=उहा|आज |हिजो |राति |बिहान ))+",
    )
});
static NE_SENTENCE: LazyLock<Regex> = LazyLock::new(|| of(r"^[^।॥?!？！\n]+"));
static NE_THIRD: LazyLock<Regex> = LazyLock::new(|| of("<L>उहा[ँं](हर[ूु])?(ले|लाई|को|की|का)?<R>"));
static NE_PART_END: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"\s*[,،;]|\s(?:भने|पछि|बेला(?:मा)?|अघि|अगाडि|सम्म|अनि|तर|त्यसैले|किनभने)(?=\s)|(?:एपछि|एसम्म|[ँं]दा|न्दा|नुअघि|नुअगाडि|एका?ले|एको?मा|[ञन]्जेल)(?=\s)|\sन[<W>]+ई(?=\s)",
    )
});
static NE_KIN: LazyLock<Regex> = LazyLock::new(|| of(r"^\s*(?:<KIN>)<END>"));
static NE_OTHER: LazyLock<Regex> = LazyLock::new(|| {
    of("<L>(?:म|मैले|मबाट|हामी(?:ले)?|तपाई[ँं]?(?:हर[ूु])?(?:ले)?|हजुर(?:हर[ूु])?(?:ले)?|तिमी(?:हर[ूु])?(?:ले)?|तँ|तैँले|ऊ|उसले|उनी(?:हर[ूु])?(?:ले)?|उनले|यिनी(?:हर[ूु])?(?:ले)?|यिनले|तिनी(?:हर[ूु])?(?:ले)?|तिनले|(?:<KIN>|नर्स|डाक्टर|म्याडम|छिमेकी|मान्छे|मानिस|केट[ाी]|बच्चा|महिला|पुरुष|स्टाफ|कर्मचारी|प्रहरी|पुलिस|पाहुना|आन्टी|अंकल|लामखुट्टे|हजुरबा|हजुरआमा|हजुरबुबा|हजुरबुवा)(?:हर[ूु])?(?:ले|जी|ज्यू)?|डा|सर(?:ले)?|मिस(?:ले)?|बा(?:ले)?|बिरामी(?:ले|हर[ूु](?:ले)?)|कोही|कसैले|कसले|सबै(?:ले|जना(?:ले)?)|अर[ूु](?:ले)?|(?!एलर्जी|एनर्जी|सब्जी|मर्जी|अर्जी)[<W>]+(?:जी|ज्यू)(?:ले)?)<R>")
});
static NE_WHOM: LazyLock<Regex> =
    LazyLock::new(|| of("<L>(?!उहा|मलाई|हामीलाई|त्यसलाई|यसलाई|केलाई)[<W>]+(?:लाई|सँग|सित)<R>"));
static NE_ME: LazyLock<Regex> =
    LazyLock::new(|| of("<L>(?:मलाई|हामीलाई|मसँग|मसित|हामीसँग|मेर[ोाी]|हाम्र[ोाी])<R>"));
static NE_MINE: LazyLock<Regex> =
    LazyLock::new(|| of(r"(?:छु|[ँं])(?:\s+(?:है|त|नि|र|न|कि|होला|ल))*\s*$"));
static NE_ASKED: LazyLock<Regex> =
    LazyLock::new(|| of(r"(?:नुहोस्?|नुहोला|नुस्?|नु)(?:\s+(?:है|न|ल|त|नि))*\s*$"));
static NE_HIS: LazyLock<Regex> =
    LazyLock::new(|| of(r"नु\s?(?:भ|हु[नँं]|पर्)<END>(?:\s+[<W>]+){0,3}\s*$"));
static NE_SAID: LazyLock<Regex> = LazyLock::new(|| of("(?:भन्|सोध्)नु<END>"));
static NE_BESIDE: LazyLock<Regex> = LazyLock::new(|| {
    of(r"^\s*(?:नजिक|छेउ|अगाडि|पछाडि|माथि|मुनि|साथ|लागि|बारे|तर्फ|सट्टा|विषय|कारण|बदला|पालो|इच्छा)<END>")
});
static NE_WORRY: LazyLock<Regex> = LazyLock::new(|| of("<L>(?:चिन्ता|पीर)<R>"));
static NE_WHEN: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"^\s*(?:(?:आज|हिजो|भोलि|अहिले|अब|अझै|राति|बिहान|दिउँसो|साँझ|बेलुका|कहिल्यै|कृपया|पहिले|सधैँ|सधैं|एकछिन|छिटो|फेरि|खाना|हरेक|दिन|[<W>]+(?:देखि|सम्म|एपछि))\s+)*$",
    )
});
static NE_TEACHER: LazyLock<Regex> =
    LazyLock::new(|| of("<L>(?:डाक्टर|डा|सर|शिक्षक|शिक्षिका|गुरु|मास्टर|मिस|म्याडम|टिचर|चिकित्सक)<END>"));
static NE_FEELS: LazyLock<Regex> = LazyLock::new(|| {
    of("<L>(?:ज्वरो|दुख<END>|भोक|तिर्खा|प्यास|निद्रा|रि[ँङं]गटा|चक्कर|वाकवाकी|वाक्वाकी|बान्ता|उल्टी|खोकी|रुघा|चिसो|जाडो|गर्मी|पसिना|गाह्रो|सजिलो|अप्ठ्यारो|थकाइ|थकान|डर|पीर|लाज|सास|दम|एलर्जी|सुगर|मधुमेह|प्रेसर|रक्तचाप|सन्चो|बिसन्चो|आराम|कब्जियत|पखाला|झाडा|पिसाब|दिसा|चिला[यउए]<END>|पोल<END>|होस|थाहा|मन|याद|चाहि<END>|रोग|समस्या|इन्फेक्सन|संक्रमण|स्ट्रोक|निमोनिया|कोरोना|फ्लु|क्यान्सर|डिमेन्सिया|चोट|घाउ|के भ(?:यो|एको)|कस्तो)<R>")
});
static JA_LEAD: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"^(?:(?:はい|ええ|いいえ|いえ|うん|あの|あのう|ねえ|ねぇ|すみません|すいません|先生|でも|だから|ですから|それで|しかし|なので|じゃあ|では|それでは|さて|そして|ただ|実は|[^。！？!?、,]{1,12}さん)[、,。]\s*|(?:でも|しかし|だから|それで|なので)(?![、,。]))+",
    )
});
static JA_WHEN: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"^(?:(?:今日|昨日|明日|昨夜|昨晩|今朝|夜間)(?:は|に|から|、|(?=[お\p{IsHan}\p{IsKatakana}]))[、,]?|(?:ゆうべ|今夜|今晩|今|朝|昼|夜|夕方|夜中|食後|食前|食事の(?:後|あと|前)|最近|いま)(?:は|に|から|、)[、,]?|(?:これから|もう少し|もう(?![ろひ一])|まだ|絶対に|決して|必ず|どうか|今すぐ|すぐに|いつも|さっき|先ほど|さあ|さ)[、,]?)+",
    )
});
static JA_SENTENCE: LazyLock<Regex> = LazyLock::new(|| of("^[^。！？!?]+"));
static JA_UNDER: LazyLock<Regex> = LazyLock::new(|| {
    of("^.*?(?:たら|[れえけせめね]ば|なら|とき|時|まで|前に|後に|あと|ので|限り|と、|、)")
});
static JA_NAMED: LazyLock<Regex> = LazyLock::new(|| of("<PERSON>"));
static JA_KIN: LazyLock<Regex> = LazyLock::new(|| {
    of("^(?:ご?家族|息子|娘|お子|子ども|子供|お?孫|妻|夫|奥|旦那|ご?主人|お?母|お?父|お?兄|弟|お?姉|妹|ご?親戚|お?友達|友人)")
});
static JA_WHOM: LazyLock<Regex> =
    LazyLock::new(|| of("^[^はがも、]{0,3}(?:<PERSON>)[^はがも、。]{0,6}?[をにと]"));
static JA_WHO: LazyLock<Regex> =
    LazyLock::new(|| of("(?:<PERSON>)[^、。をにとはがも]{0,6}[はがも]"));
static JA_ME: LazyLock<Regex> =
    LazyLock::new(|| of("^(?:私|僕|俺)(?:たち|達)?(?:[をにと]|の(?=[^、。はがも]{1,8}[をに]))"));
static JA_ASKED: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"(?:ください|下さい|なさい|ましょう|ましょうか|てね|てよ|お願いします|くれますか|もらえますか|いただけますか|はいけません|はいけない|はダメです|はだめです|なければなりません|必要があります)[！!?？\s]*$",
    )
});
static JA_NOT: LazyLock<Regex> =
    LazyLock::new(|| of("(?:ないで|はいけ|はダメ|はだめ|な)[^。]{0,8}$"));
static JA_PASSIVE: LazyLock<Regex> =
    LazyLock::new(|| of("[かがさたなばまらわ]れ(?:まし|て|た(?!い)|そう)"));
static JA_HARMED: LazyLock<Regex> = LazyLock::new(|| {
    of("(?:叩か|たたか|噛ま|嚙ま|かま|殴ら|蹴ら|引っかか|引っ掻か|ひっかか|つねら|押さ|つかま|掴ま|怒鳴ら|叱ら|怒ら|言わ|呼ば|頼ま|断ら|拒ま|罵ら|襲わ|突き飛ばさ|つけら|かけら)れ|(?:噛みつ|叩|殴|蹴|つか|つね)[^。、]{0,4}うとされ")
});
static JA_GAVE: LazyLock<Regex> = LazyLock::new(|| of("[てで]くれ|くださいました|をくれ"));
static JA_GOT: LazyLock<Regex> =
    LazyLock::new(|| of("(?<![てで])(?:いただ|頂|もら)(?:いた|きました|った|いました)"));
static JA_TO: LazyLock<Regex> = LazyLock::new(|| {
    of("(?<![てで])あげ(?!る?よう)|渡[しさせ]|与え|差し上げ|飲ませ|のませ|食べさせ|[取摂と]らせ|打[ったち]|投与|注射|話しかけ|話[しさ]|言[っわい]|伝え|聞[いかき]|尋ね|見せ|塗[っらり]|貼[っらり]|知らせ|着せ|[履は]かせ|触[らっれ]|さわ[らっ]|近づ|注意|気をつけ|気を配|手を貸|声を|(?<!気に)かけて|譲|電話し|連絡|報告|相談|お願い|挨拶|返事|頼[んま]|謝|お礼|確認し|[てで](?:もら|いただ)")
});
static JA_MOVED: LazyLock<Regex> = LazyLock::new(|| {
    of("連れ|起こ|座ら|寝かせ|支え|動か|運ん|運び|見守|揺|待[たっ]|呼[びんば]|入れ(?!歯)|降ろ|下ろ|抱|移[しすさ]|立た|歩か|助け|送[りっ]|迎え|案内|誘|止め|預|放置|残|洗|拭|診|介助|付き添|一人に|入院させ|戻")
});
static JA_THING: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"^(?:[お御ご]?[\p{IsHan}\p{IsKatakana}ー]{1,8}(?:の[\p{IsHan}\p{IsKatakana}ー]{1,8})?(?:(?![がはもをにのとへでや])[ぁ-ん](?:(?![がはもをにのとへでや])[ぁ-ん])?\p{IsHan}{1,3})?(?:すり|いす|[りえみれちきけ])?|おしっこ|おむつ|めがね|かかと|めまい|むくみ|せき|たん)([がはもをにへ])",
    )
});
static JA_THERE: LazyLock<Regex> = LazyLock::new(|| {
    of("^(?:ご?家族|お?(?:傷口|傷|部屋|手|足|体|顔|頭|目|耳|口|背中|腰|肌|皮膚|ベッド|服|腹|胸|肩|腕|首|膝|名前|食事|居室|枕元))[にへ]")
});
static JA_BESIDE: LazyLock<Regex> =
    LazyLock::new(|| of("^(?:隣|となり|横|そば|傍|近く|前|後ろ)[にで]"));
static JA_HIS: LazyLock<Regex> = LazyLock::new(|| {
    of("^お?(?:むつ|体温|体|手足|手|足|顔|頭|髪|爪|服|洋服|靴下|靴|入れ歯|眼鏡|めがね|補聴器|血圧|熱|脈拍|脈|傷口|傷|背中|腰|口|目(?!を離)|耳|鼻|車椅子|車いす|布団|枕|ベッド|部屋|食事|トイレ|入浴|着替え|歩行|荷物|包帯|様子|名前)を")
});
static JA_WORRY: LazyLock<Regex> = LazyLock::new(|| of("^(?:とても|すごく|本当に|大変)?心配"));
static JA_GUESSED: LazyLock<Regex> = LazyLock::new(|| of("彼女?(?=[はがのをにもとへ])"));
static JA_HE_OF: LazyLock<Regex> = LazyLock::new(|| of("^彼女?の"));
static JA_THAT: LazyLock<Regex> = LazyLock::new(|| of(r"^その(?=[お\p{IsHan}\p{IsKatakana}])"));

/// छिटो आउनुस्, उहाँ लड्नुभयो: what is asked first is asked of the listener, and उहाँ comes
/// after it. Put in front of the whole answer it turned the order round
/// (あの方は早く来てください、転びました), so he is said in what follows the order.
static NE_ORDER: LazyLock<Regex> = LazyLock::new(|| {
    of(
        r"^(?:(?!उहा)[^,،।॥?!？！\n])*?(?:नुहोस्?|नुहोला|नुस्?|नू|<L>(?:न?आ[ऊउ]|न?जा[ऊउ]|न?हेर|न?गर|न?दे[ऊउ]|न?बोला[ऊउ]|न?राख|पर्ख))(?:\s+(?:है|न|ल|त|नि))*(?:\s*[,،।॥!！]\s*|\s+(?=उहा))",
    )
});
static JA_ORDER: LazyLock<Regex> = LazyLock::new(|| {
    of(r"^[^。！!？?]*?(?:ください|下さい|なさい|お願いします|ましょう|ないで)[ねよ]?[、。！!]\s*")
});
static JA_TE: LazyLock<Regex> = LazyLock::new(|| of(r"^[^。、！!？?]*?[てで][ねよ]?[、。！!]\s*"));
static JA_STAFF: LazyLock<Regex> = LazyLock::new(|| {
    of(
        "看護師?|お?医者|医師|先生|介護(?:士|職|福祉士)|スタッフ|職員|ご?家族|息子|娘|みんな|皆|誰|私|あなた|(?<=師|者|族|子|娘)さん",
    )
});

fn has(p: &Regex, s: &str) -> bool {
    j::is_match(p, s)
}

/// where p stops at the head of s, 0 when it does not stand there
fn past(p: &Regex, s: &str) -> usize {
    p.find(s).ok().flatten().map_or(0, |m| m.end())
}

/// उहाँको: what is his stands first in the Japanese (あの方の血圧が高いです)
fn owned(said: &[&str; 4], front: &str, body: &str, head: &str, them: &str) -> Option<String> {
    let [whole, before, after, part] = *said;
    let (when, mut what) = body.split_at(past(&JA_WHEN, body));
    let his = |what: &str| Some(format!("{front}{when}{them}の{what}"));
    if !has(&NE_WHEN, before) {
        let worry = has(&NE_WORRY, after) && has(&JA_WORRY, body);
        return worry.then(|| format!("{front}{them}のことが{body}"));
    }
    if has(&NE_BESIDE, after) {
        return if has(&JA_BESIDE, what) {
            his(what)
        } else {
            None
        };
    }
    if has(&NE_KIN, after) {
        what = &what[past(&JA_HE_OF, what)..];
        return if has(&JA_KIN, what) { his(what) } else { None };
    }
    if has(&JA_NAMED, head) || has(&NE_OTHER, part) || has(&NE_ME, part) {
        return None;
    }
    what = &what[past(&JA_THAT, what)..];
    let done = has(&JA_ASKED, first(body)) || has(&NE_HIS, part);
    if let Some(m) = j::captures(&JA_THING, what) {
        let mark = j::group(&m, 1);
        if "がはも".contains(mark) || done && (mark == "を" || has(&JA_THERE, what)) {
            return his(what);
        }
    }
    (!done && !has(&NE_MINE, whole)).then(|| format!("{front}{them}は{body}"))
}

fn first(body: &str) -> &str {
    &body[..past(&JA_SENTENCE, body)]
}

/// the Japanese with the one told about; as it was when it names somebody, or the
/// Nepali does not speak of उहाँ alone
pub fn say(ne: &str, ja: &str) -> String {
    // what was said comes without marks: the sentences are told apart as they were for the model
    let v = crate::rewrite::ne_punctuation(&nfc(ne));
    let v = &v[past(&NE_CALL, &v)..];
    let order = if v.contains("उहा") {
        past(&NE_ORDER, v)
    } else {
        0
    };
    if order > 0 {
        let asked = past(&JA_ORDER, ja);
        let mut cut = if asked == 0 { past(&JA_TE, ja) } else { asked };
        let rest = &v[order..];
        let next = &rest[..past(&NE_SENTENCE, rest)];
        // छिटो आउनुस् मद्दत गर्नुस् उहाँ लड्नुभयो: two orders in one breath are one Nepali
        // sentence and two Japanese ones
        let mut more = cut;
        while more > 0 && !has(&NE_ASKED, next) {
            more = past(&JA_ORDER, &ja[cut..]);
            cut += more;
        }
        let head = &ja[past(&JA_LEAD, ja).min(cut)..cut];
        return if cut == 0 || has(&JA_NAMED, &j::replace(&JA_STAFF, head, "", 0)) {
            ja.to_string()
        } else {
            format!("{}{}", &ja[..cut], say(rest, &ja[cut..]))
        };
    }
    let said = &v[..past(&NE_SENTENCE, v)];
    let Some(who) = j::captures(&NE_THIRD, said) else {
        return ja.to_string();
    };
    let at = who.get(0).map_or(0..0, |m| m.range());
    let (before, after) = (&said[..at.start], &said[at.end..]);
    let case = who.get(2).map_or("", |m| m.as_str());
    let them = if who.get(1).is_none() {
        "あの方"
    } else {
        "あの方たち"
    };
    let does = case.is_empty() || case == "ले";
    let alone = does && !has(&NE_OTHER, said);
    // उहाँलाई दुख्दैन came out as 先生は痛くありません, उहाँ छोरीसँग बोल्दै हुनुहुन्छ as 彼は娘と
    let mut t = if !has(&NE_TEACHER, ne) {
        ja.replace("先生", them)
    } else if alone && ja.starts_with("先生は") {
        ja.replacen("先生", them, 1)
    } else {
        ja.to_string()
    };
    if alone {
        t = j::replace(&JA_GUESSED, &t, them, 0);
    }
    let (front, body) = t.split_at(past(&JA_LEAD, &t));
    let first = first(body);
    if first.encode_utf16().count() < 2 || t != ja {
        return t;
    }
    let end = NE_PART_END.find(after).ok().flatten();
    let under = end.is_some_and(|m| !m.as_str().ends_with([',', '،', ';']));
    let asked = has(&JA_ASKED, first);
    let (part, rest) = match &end {
        Some(m) if under => (&after[..m.end()], &after[m.end()..]),
        Some(m) => (&after[..m.start()], &after[m.end()..]),
        None => (after, ""),
    };
    let order_first = |at: usize| at > 0 && has(&JA_ASKED, &first[..at]);
    if first.find('、').is_some_and(order_first) && !has(&NE_ASKED, part) {
        return t;
    }
    let stop = if under {
        past(&JA_UNDER, first)
    } else if end.is_some() {
        first.find('、').unwrap_or(0)
    } else {
        0
    };
    let head = if stop > 0 { &first[..stop] } else { first };
    let named = has(&JA_NAMED, head);
    let with = |mark: &str| format!("{front}{them}{mark}{body}");
    if case.starts_with('क') {
        return owned(&[said, before, after, part], front, body, head, them).unwrap_or(t);
    }
    if has(&NE_OTHER, before) || has(&NE_OTHER, part) || has(&NE_ME, before) {
        return t;
    }
    if case == "लाई" {
        if named || has(&NE_ME, part) {
            return t;
        }
        let another = has(&NE_HIS, part) && !has(&NE_SAID, part);
        if has(&NE_FEELS, part) && !has(&NE_ASKED, part) && !has(&NE_MINE, part) && !another {
            return with(if under && !head.contains('が') {
                "が"
            } else {
                "は"
            });
        }
        if has(&NE_OTHER, rest) {
            return t;
        }
        if !asked && has(&JA_PASSIVE, first) {
            return with("は");
        }
        if first.contains("目を離") {
            return with("から");
        }
        if has(&JA_TO, first) {
            return with(if asked && has(&JA_NOT, first) {
                "には"
            } else {
                "に"
            });
        }
        let (when, what) = body.split_at(past(&JA_WHEN, body));
        if has(&JA_HIS, what) {
            return format!("{front}{when}{them}の{what}");
        }
        return if !first.contains('を') && (asked || has(&JA_MOVED, first)) {
            with("を")
        } else {
            t
        };
    }
    if has(&NE_ME, part) {
        // उहाँले मलाई टोक्नुभयो: 噛まれました, 私を噛みました
        let me = past(&JA_ME, head);
        if under || has(&JA_NAMED, &head[me..]) {
            return t;
        }
        return if has(&JA_HARMED, head) {
            with("に")
        } else if has(&JA_GOT, head) {
            with("から")
        } else if me > 0 || has(&JA_GAVE, head) {
            with("は")
        } else {
            t
        };
    }
    let object = has(&NE_WHOM, part) && has(&JA_WHOM, head) && !has(&JA_WHO, head);
    if has(&JA_HARMED, head) || named && !object {
        return t;
    }
    let his = has(&NE_HIS, said);
    if end.is_none() {
        let not_told = asked && !his || has(&NE_MINE, said) || has(&NE_ASKED, said);
        return if not_told { t } else { with("は") };
    }
    let same = his && !asked && !has(&NE_OTHER, rest) && !has(&NE_ME, rest);
    with(if !under || same { "は" } else { "が" })
}
