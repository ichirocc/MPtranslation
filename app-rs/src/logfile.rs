//! The log on this PC only: one file a day in %LOCALAPPDATA%\MagiTranslator\logs, never sent
//! anywhere. The user decided (2026-12-25) that the recognised and translated sentences are
//! kept too; both can be switched off, and old files are deleted.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// All files together; the oldest go first.
const MAX_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rules {
    pub on: bool,
    /// the sentences themselves
    pub texts: bool,
    pub days: u32,
}

struct Log {
    dir: PathBuf,
    rules: Rules,
    /// the day old files were last looked for
    swept: String,
    /// why the last line could not be written
    failed: Option<String>,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// Nothing is written before this.
pub fn start(dir: PathBuf, rules: Rules) {
    let mut g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    *g = Some(Log {
        dir,
        rules,
        swept: String::new(),
        failed: None,
    });
}

pub fn set(rules: Rules) {
    if let Some(l) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.rules = rules;
        l.swept.clear();
    }
}

/// A line without anybody's words. False: the log was not started.
pub fn line(t: &str) -> bool {
    put(|_| t.to_string())
}

/// A line about a sentence: `what` always, the sentences only when they are kept.
pub fn sentence(what: &str, texts: &[&str]) {
    put(|r| {
        if !r.texts {
            return what.to_string();
        }
        let one = |t: &&str| format!(" | {}", t.trim().replace("\r\n", "\n").replace('\n', "⏎"));
        texts.iter().map(one).fold(what.to_string(), |a, t| a + &t)
    });
}

fn put(t: impl FnOnce(Rules) -> String) -> bool {
    let mut g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let Some(l) = g.as_mut() else { return false };
    let now = crate::settings::now_string();
    let (day, time) = now.split_once(' ').unwrap_or((&now, ""));
    if l.swept != day {
        l.swept = day.to_string();
        // also with the log switched off: what is there does not stay for ever
        sweep(&l.dir, day, l.rules.days);
    }
    if !l.rules.on {
        return true;
    }
    let path = l.dir.join(format!("magi-{day}.log"));
    let text = t(l.rules);
    let write = || {
        fs::create_dir_all(&l.dir)?;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        writeln!(f, "{time} {text}")
    };
    l.failed = write().err().map(|e| e.to_string());
    true
}

/// For the settings: how much was written today, or why nothing can be.
pub fn state() -> String {
    let g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let Some(l) = g.as_ref() else {
        return String::new();
    };
    if !l.rules.on {
        return "今は残していません".into();
    }
    if let Some(e) = &l.failed {
        return format!("記録を書けません：{e}");
    }
    let now = crate::settings::now_string();
    let day = now.split(' ').next().unwrap_or_default();
    match fs::metadata(l.dir.join(format!("magi-{day}.log"))) {
        Ok(m) => format!("今日の記録：{} KB", m.len().div_ceil(1024)),
        Err(_) => "今日の記録はまだありません".into(),
    }
}

/// The logs of every day in `dir` as one text, for the user to hand on: the newest `most` bytes.
pub fn all(dir: &Path, most: usize) -> String {
    let _g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let files = fs::read_dir(dir).map_or(Vec::new(), |d| d.flatten().collect());
    let mut days: Vec<(i64, PathBuf)> = files
        .iter()
        .filter_map(|e| Some((day_of(&e.path())?, e.path())))
        .collect();
    days.sort();
    let mut out = String::new();
    for (_, p) in days {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        out += &format!("=== {name} ===\n");
        match fs::read(&p) {
            Ok(b) => out += &String::from_utf8_lossy(&b),
            Err(e) => out += &format!("(読めません：{e})\n"),
        }
    }
    if out.is_empty() {
        return "(記録はありません)\n".into();
    }
    let mut from = out.len().saturating_sub(most);
    while !out.is_char_boundary(from) {
        from += 1;
    }
    out.split_off(from)
}

/// Deletes every log of ours; how many could not be. The next line begins a new one.
pub fn delete_all(dir: &Path) -> usize {
    let _g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(all) = fs::read_dir(dir) else { return 0 };
    let ours = all.flatten().map(|e| e.path());
    ours.filter(|p| day_of(p).is_some() && fs::remove_file(p).is_err())
        .count()
}

/// Days since the year 0 of the calendar, for "2026-12-25".
fn number(day: &str) -> Option<i64> {
    let mut p = day.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    if p.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // the year begins with March: the leap day is the last one
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    Some(365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d)
}

/// The day of one of our files; nothing else in the folder is touched.
fn day_of(p: &Path) -> Option<i64> {
    let n = p.file_name()?.to_str()?;
    number(n.strip_prefix("magi-")?.strip_suffix(".log")?)
}

fn sweep(dir: &Path, today: &str, days: u32) {
    let Some(today) = number(today) else { return };
    let Ok(all) = fs::read_dir(dir) else { return };
    let mut files: Vec<(i64, PathBuf)> = all
        .flatten()
        .filter_map(|e| Some((day_of(&e.path())?, e.path())))
        .collect();
    // the newest first
    files.sort_by(|a, b| b.cmp(a));
    let mut sum = 0;
    for (day, p) in files {
        sum += fs::metadata(&p).map_or(0, |m| m.len());
        if today - day >= i64::from(days.max(1)) || (sum > MAX_BYTES && day != today) {
            let _ = fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_over_months_and_leap_years() {
        let n = |d| number(d).unwrap();
        assert_eq!(n("2027-01-01") - n("2026-12-31"), 1);
        assert_eq!(n("2028-03-01") - n("2028-02-28"), 2);
        assert_eq!(n("2027-03-01") - n("2027-02-28"), 1);
        assert_eq!(n("2027-12-25") - n("2026-12-25"), 365);
        for bad in ["2026-12", "2026-13-01", "x", "2026-12-25-1"] {
            assert_eq!(number(bad), None);
        }
    }

    #[test]
    fn keeps_what_was_chosen_and_deletes_old_files() {
        let dir = std::env::temp_dir().join(format!("magi_log_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = ["magi-2001-01-01.log", "magi-2001-01-08.log", "notes.log"];
        for f in old {
            fs::write(dir.join(f), "x").unwrap();
        }
        sweep(&dir, "2001-01-08", 7);
        let there = |f: &str| dir.join(f).exists();
        assert!(!there(old[0]) && there(old[1]) && there(old[2]));

        let mut r = Rules {
            on: true,
            texts: true,
            days: 7,
        };
        start(dir.clone(), r);
        sentence("trans ja->ne 900ms", &["昼食は8割。\n残した。", "खाना"]);
        r.texts = false;
        set(r);
        sentence("trans ja->ne 800ms", &["秘密"]);
        assert_eq!(state(), "今日の記録：1 KB");
        r.on = false;
        set(r);
        line("nothing");
        assert_eq!(state(), "今は残していません");
        let files = fs::read_dir(&dir).unwrap().flatten();
        let all: String = files
            .filter(|e| e.file_name() != "notes.log")
            .map(|e| fs::read_to_string(e.path()).unwrap())
            .collect();
        assert!(all.contains("trans ja->ne 900ms | 昼食は8割。⏎残した。 | खाना\n"));
        assert!(all.contains("trans ja->ne 800ms\n"));
        assert!(!all.contains("秘密") && !all.contains("nothing"));
        // to be handed on: ours only, the oldest first, the newest part
        for (f, t) in [
            ("magi-2001-01-08.log", "昔の行\n"),
            ("magi-2001-01-09.log", "次の日\n"),
        ] {
            fs::write(dir.join(f), t).unwrap();
        }
        let whole = super::all(&dir, 1 << 20);
        let want = "=== magi-2001-01-08.log ===\n昔の行\n=== magi-2001-01-09.log ===\n次の日\n";
        assert!(whole.starts_with(want) && !whole.contains("notes.log"));
        assert_eq!(super::all(&dir.join("magi"), 10), "(記録はありません)\n");
        let end = super::all(&dir, 11);
        assert!(end.len() <= 11 && whole.ends_with(&end));
        assert_eq!(delete_all(&dir), 0);
        let ours = |e: fs::DirEntry| day_of(&e.path()).is_some();
        assert!(!fs::read_dir(&dir).unwrap().flatten().any(ours));
        assert!(there("notes.log"));
        // a file stands where the folder should be: that is said
        r.on = true;
        start(dir.join("notes.log"), r);
        line("lost");
        assert!(state().starts_with("記録を書けません："), "{}", state());
        *LOG.lock().unwrap() = None;
        let _ = fs::remove_dir_all(&dir);
    }
}
