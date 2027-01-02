//! "Dentist tomorrow 3pm" / "Dentysta jutro 15:30" → a title, a day and maybe a time.
use crate::date::Date;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    /// `None` when none was named. "Today" is named, and may be another day than the one that is looked at.
    pub day: Option<Date>,
    /// Minutes after midnight. `None` means a thing to do, not an appointment.
    pub minutes: Option<i64>,
}

const DAYS: [&[&str]; 7] = [
    &["monday", "mon", "poniedziałek", "poniedzialek", "pon", "montag"],
    &["tuesday", "tue", "wtorek", "wt", "dienstag"],
    &["wednesday", "wed", "środa", "środę", "sroda", "srode", "śr", "mittwoch"],
    &["thursday", "thu", "czwartek", "czw", "donnerstag"],
    &["friday", "fri", "piątek", "piatek", "pt", "freitag"],
    &["saturday", "sat", "sobota", "sobotę", "sobote", "sob", "samstag"],
    &["sunday", "sun", "niedziela", "niedzielę", "niedziele", "nd", "sonntag"],
];

/// The short names of the days in German, from Monday. In other languages some of them are ordinary words: "do homework".
const SHORT_DE: [&str; 7] = ["mo", "di", "mi", "do", "fr", "sa", "so"];

/// `Samstag` or `24.12.`, after which an "am" before it means "on" and not the morning.
fn german_day(tok: &str, german: bool) -> bool {
    let t = tok.trim_matches([',', ';']).to_lowercase();
    let number = |n: Option<&str>| n.is_some_and(|n| matches!(n.len(), 1 | 2) && n.bytes().all(|b| b.is_ascii_digit()));
    let mut parts = t.split('.');
    ["montag", "dienstag", "mittwoch", "donnerstag", "freitag", "samstag", "sonntag"].contains(&t.as_str())
        || german && SHORT_DE.contains(&t.as_str())
        || number(parts.next()) && number(parts.next()) && parts.next().is_some()
}

/// The day whose short name stands at `i`. Some of them are ordinary words in German too ("so", "To Do"), so one counts only
/// when it is written like a name, or when a time or an "am" beside it leaves no doubt.
fn short_day(toks: &[&str], i: usize) -> Option<usize> {
    let bare = |i: usize| toks.get(i).map(|t| t.trim_matches([',', ';']));
    let tok = bare(i)?;
    let day = SHORT_DE.iter().position(|d| tok.eq_ignore_ascii_case(d))?;
    let is = |i: usize, word: &str| bare(i).is_some_and(|t| t.eq_ignore_ascii_case(word));
    let clock = |i: usize| bare(i).is_some_and(|t| time(t).is_some());
    let before = i.wrapping_sub(1);
    if tok.starts_with(char::is_uppercase) && tok.ends_with(char::is_lowercase) {
        return (!is(before, "to")).then_some(day);
    }
    // "so um 15:00" is about three, and "15:00 so wie immer" no Sunday either.
    let so = tok.eq_ignore_ascii_case("so");
    let after = clock(i + 1) || !so && is(i + 1, "um") && clock(i + 2);
    let ends = (clock(before) || is(before, "uhr") || is(before, "am")) && (!so || i + 1 == toks.len());
    (after || ends).then_some(day)
}

fn time(tok: &str) -> Option<i64> {
    let t = tok.to_lowercase();
    let (body, pm) = if let Some(b) = t.strip_suffix("pm") {
        (b.to_string(), Some(true))
    } else if let Some(b) = t.strip_suffix("am") {
        (b.to_string(), Some(false))
    } else {
        (t, None)
    };
    let (h, m) = match body.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        Some(_) => return None,
        None if pm.is_some() => (body.parse().ok()?, 0),
        None => return None,
    };
    let h = match pm {
        Some(p) if (1..=12).contains(&h) => h % 12 + if p { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

pub fn parse(text: &str, today: Date) -> Option<Entry> {
    read(text, today, crate::i18n::german())
}
fn read(text: &str, today: Date, german: bool) -> Option<Entry> {
    let mut day = None;
    let mut minutes = None;
    let mut words: Vec<&str> = Vec::new();
    let toks: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < toks.len() {
        let raw = toks[i];
        let low = raw.trim_matches([',', ';']).to_lowercase();
        i += 1;
        if minutes.is_none() {
            // "3 pm"
            if let Some(next) = toks.get(i).map(|t| t.to_lowercase()).filter(|t| t == "pm" || t == "am" && !toks.get(i + 1).is_some_and(|d| german_day(d, german))) {
                if let Some(m) = time(&format!("{low}{next}")) {
                    minutes = Some(m);
                    i += 1;
                    drop_joiner(&mut words);
                    continue;
                }
            }
            if let Some(m) = time(&low) {
                minutes = Some(m);
                if toks.get(i).is_some_and(|t| t.eq_ignore_ascii_case("uhr")) {
                    i += 1;
                }
                drop_joiner(&mut words);
                continue;
            }
        }
        if day.is_none() {
            let hit = match low.as_str() {
                "today" | "heute" | "dzisiaj" | "dziś" | "dzis" => {
                    // "heute morgen" is this morning.
                    if low == "heute" && toks.get(i).is_some_and(|t| t.trim_matches([',', ';']).eq_ignore_ascii_case("morgen")) {
                        i += 1;
                    }
                    Some(today)
                }
                "tomorrow" | "morgen" | "jutro" => Some(today.add(1)),
                "pojutrze" | "übermorgen" | "uebermorgen" => Some(today.add(2)),
                _ => DAYS.iter().position(|n| n.contains(&low.as_str())).or_else(|| short_day(&toks, i - 1).filter(|_| german)).map(|wd| {
                    let ahead = (wd as i64 - today.weekday() as i64).rem_euclid(7);
                    today.add(if ahead == 0 { 7 } else { ahead })
                }),
            };
            if hit.is_some() {
                day = hit;
                drop_joiner(&mut words);
                continue;
            }
        }
        words.push(raw);
    }
    let title = words.join(" ").trim_matches([',', ' ']).to_string();
    (!title.is_empty()).then_some(Entry { title, day, minutes })
}

fn drop_joiner(words: &mut Vec<&str>) {
    if words.last().is_some_and(|w| ["at", "on", "o", "w", "we", "na", "um", "am", "@"].contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
}

/// `25`, `10m`, `1h 30m`, `90s`, `1:30` → seconds.
pub fn duration(text: &str) -> Option<i64> {
    let t = text.trim().to_lowercase();
    if let Ok(m) = t.parse::<i64>() {
        return (1..=1440).contains(&m).then(|| m * 60);
    }
    if let Some((m, s)) = t.split_once(':') {
        let part = |p: &str| p.trim().parse::<u32>().ok().map(i64::from);
        let v = part(m)? * 60 + part(s)?;
        return (v > 0 && v <= DAY_MAX).then_some(v);
    }
    let (mut total, mut num) = (0i64, String::new());
    let mut unit = String::new();
    let mut flush = |num: &mut String, unit: &mut String| -> Option<()> {
        if num.is_empty() && unit.is_empty() {
            return Some(());
        }
        let k = match unit.as_str() {
            "h" | "hr" | "hour" | "hours" | "godz" | "g" | "std" | "stunde" | "stunden" => 3600,
            "m" | "min" | "mins" | "minutes" | "minut" | "minute" | "minuten" => 60,
            "s" | "sec" | "secs" | "sek" | "sekunden" => 1,
            _ => return None,
        };
        let secs = (num.replace(',', ".").parse::<f64>().ok()? * k as f64).round();
        if !(0.0..=DAY_MAX as f64).contains(&secs) {
            return None;
        }
        total = total.checked_add(secs as i64)?;
        num.clear();
        unit.clear();
        Some(())
    };
    for c in t.chars() {
        if c.is_ascii_digit() {
            if !unit.is_empty() {
                flush(&mut num, &mut unit)?;
            }
            num.push(c);
        } else if matches!(c, '.' | ',') && !num.is_empty() && unit.is_empty() {
            // "1.5h", or "2,5 min" the way it is written in Polish.
            num.push(c);
        } else if c.is_alphabetic() {
            unit.push(c);
        }
    }
    flush(&mut num, &mut unit)?;
    (total > 0 && total <= DAY_MAX).then_some(total)
}
const DAY_MAX: i64 = 86_400;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn understands() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| parse(s, t).map(|e| (e.title, e.day.unwrap_or(t), e.minutes));
        assert_eq!(p("Dentist 3pm"), Some(("Dentist".into(), t, Some(900))));
        assert_eq!(p("Dentist at 3 pm tomorrow"), Some(("Dentist".into(), t.add(1), Some(900))));
        assert_eq!(p("Zahnarzt morgen um 15:30 Uhr"), Some(("Zahnarzt".into(), t.add(1), Some(930))));
        assert_eq!(p("Dentysta jutro o 15:30"), Some(("Dentysta".into(), t.add(1), Some(930))));
        assert_eq!(p("Call Sam on Friday"), Some(("Call Sam".into(), t.add(1), None)));
        assert_eq!(p("Obiad w czwartek 12.00"), Some(("Obiad".into(), t.add(7), Some(720))));
        assert_eq!(p("Buy 2 tickets"), Some(("Buy 2 tickets".into(), t, None)));
        assert_eq!(p("15:00"), None);
        assert_eq!(p("  "), None);
    }
    #[test]
    fn durations() {
        for (s, v) in [
            ("25", 1500),
            ("10m", 600),
            ("1h 30m", 5400),
            ("1h30", 0),
            ("90s", 90),
            ("1:30", 90),
            ("5 min", 300),
            ("0", 0),
            ("abc", 0),
            ("99999999999999999999h", 0),
            ("1.5h", 5400),
            ("2,5 min", 150),
            ("0.5 h 10m", 2400),
            ("1..5h", 0),
            ("1.5", 0),
        ] {
            assert_eq!(duration(s).unwrap_or(0), v, "{s}");
        }
    }
    #[test]
    fn am_before_a_german_day_is_no_time() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| read(s, t, false).map(|e| (e.title, e.day.unwrap_or(t), e.minutes));
        assert_eq!(p("Party um 12:30 am Samstag"), Some(("Party".into(), t.add(2), Some(750))));
        assert_eq!(p("Team 2 am Freitag"), Some(("Team 2".into(), t.add(1), None)));
        assert_eq!(p("Essen 12:30 am 24.12."), Some(("Essen am 24.12.".into(), t, Some(750))));
        assert_eq!(p("Flight 3 am Monday"), Some(("Flight".into(), t.add(4), Some(180))));
        assert_eq!(p("Flight 12:30 am"), Some(("Flight".into(), t, Some(30))));
        assert_eq!(read("Party 12:30 am Sa", t, true).map(|e| (e.title, e.day.unwrap_or(t), e.minutes)), Some(("Party".into(), t.add(2), Some(750))));
    }
    #[test]
    fn short_german_days_only_in_german() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str, german| read(s, t, german).map(|e| (e.title, e.day.unwrap_or(t)));
        assert_eq!(p("Zadzwonić do mamy", false), Some(("Zadzwonić do mamy".into(), t)));
        assert_eq!(p("do homework tomorrow", false), Some(("do homework".into(), t.add(1))));
        assert_eq!(p("Zahnarzt am Mo", true), Some(("Zahnarzt".into(), t.add(4))));
        assert_eq!(p("Essen So", true), Some(("Essen".into(), t.add(3))));
        // Whole words and the short ones of the other languages everywhere.
        for german in [false, true] {
            assert_eq!(p("Zahnarzt am Montag", german), Some(("Zahnarzt".into(), t.add(4))));
            assert_eq!(p("Dentist on Mon", german), Some(("Dentist".into(), t.add(4))));
            assert_eq!(p("Dentysta w pt", german), Some(("Dentysta".into(), t.add(1))));
        }
    }
    #[test]
    fn short_german_days_that_are_also_words() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| read(s, t, true).map(|e| (e.title, e.day.unwrap_or(t), e.minutes));
        for plain in ["Kuchen backen so wie Oma", "essen so um 15", "so geht das", "To Do Liste", "to do aufräumen", "do homework", "pasta di mama", "mi casa", "TO DO"] {
            assert_eq!(p(plain), Some((plain.into(), t, None)), "{plain}");
        }
        assert_eq!(p("Kuchen 15:00 so wie Oma"), Some(("Kuchen so wie Oma".into(), t, Some(900))));
        assert_eq!(p("Kuchen so um 15:00"), Some(("Kuchen so".into(), t, Some(900))), "about three");
        for (text, ahead) in [
            ("Zahnarzt Do 15:00", 7),
            ("Zahnarzt do 15:00", 7),
            ("Zahnarzt do, 15:00 Uhr", 7),
            ("Zahnarzt do um 15:00", 7),
            ("Zahnarzt 15:00 Uhr do", 7),
            ("Zahnarzt am do 15:00", 7),
            ("Zahnarzt so 15:00", 3),
            ("Zahnarzt 15:00 So", 3),
            ("Zahnarzt 15:00 so", 3),
            ("mi 15:00 Zahnarzt", 6),
            ("MO 15:00 Zahnarzt", 4),
        ] {
            assert_eq!(p(text), Some(("Zahnarzt".into(), t.add(ahead), Some(900))), "{text}");
        }
        for (text, ahead) in [("Zahnarzt Di", 5), ("Zahnarzt am di", 5), ("Zahnarzt am Mo", 4), ("Fr Zahnarzt", 1), ("Zahnarzt am so", 3)] {
            assert_eq!(p(text), Some(("Zahnarzt".into(), t.add(ahead), None)), "{text}");
        }
    }
    #[test]
    fn today_is_a_day_too() {
        let t = Date::new(2026, 12, 24); // Thursday
        let p = |s: &str| read(s, t, true).map(|e| (e.title, e.day, e.minutes));
        for (text, day, minutes) in [
            ("Anna anrufen", None, None),
            ("Anna anrufen heute", Some(t), None),
            ("Anna anrufen heute morgen", Some(t), None),
            ("heute Morgen, 9:00 Anna anrufen", Some(t), Some(540)),
            ("Anna anrufen morgen", Some(t.add(1)), None),
            ("morgen Anna anrufen 9:00", Some(t.add(1)), Some(540)),
            ("Anna anrufen today", Some(t), None),
            ("Anna anrufen dziś", Some(t), None),
        ] {
            assert_eq!(p(text), Some(("Anna anrufen".into(), day, minutes)), "{text}");
        }
        assert_eq!(p("heute für morgen kochen"), Some(("für morgen kochen".into(), Some(t), None)), "the first one counts");
    }
    #[test]
    fn nothing_lasts_less_than_nothing() {
        for bad in ["-1:90", "-0:30", "2:-30"] {
            assert_eq!(duration(bad), None, "{bad}");
        }
        assert_eq!((duration("1:90"), duration("0:30"), duration("99999999999:1")), (Some(150), Some(30), None));
    }
}
