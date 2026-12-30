//! English is the source language; the key is the English text itself.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static LANG: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tongue {
    English,
    Polish,
    German,
}
pub fn set(t: Tongue) {
    LANG.store(t as u8, Ordering::Relaxed);
}
pub fn set_polish(on: bool) {
    set(if on { Tongue::Polish } else { Tongue::English });
}
pub fn polish() -> bool {
    LANG.load(Ordering::Relaxed) == Tongue::Polish as u8
}
pub fn german() -> bool {
    LANG.load(Ordering::Relaxed) == Tongue::German as u8
}
/// Whether fractions are written with a comma.
pub fn comma() -> bool {
    polish() || german()
}

type Table = HashMap<&'static str, &'static str>;
fn read(text: &'static str) -> Table {
    text.lines().filter_map(|l| l.split_once(" = ")).collect()
}
fn table() -> Option<&'static Table> {
    static PL: OnceLock<Table> = OnceLock::new();
    static DE: OnceLock<Table> = OnceLock::new();
    match (polish(), german()) {
        (true, _) => Some(PL.get_or_init(|| read(include_str!("pl.txt")))),
        (_, true) => Some(DE.get_or_init(|| read(include_str!("de.txt")))),
        _ => None,
    }
}

pub fn tr(en: &'static str) -> &'static str {
    table().and_then(|t| t.get(en).copied()).unwrap_or(en)
}
pub fn known(en: &str) -> bool {
    read(include_str!("pl.txt")).contains_key(en)
}

/// `n` of something, with Polish plural forms: `plural(5, "app", "apps", ["aplikacja", "aplikacje", "aplikacji"])`.
/// The German words are in the table, like everything else.
pub fn plural(n: u64, one: &'static str, many: &'static str, pl: [&str; 3]) -> String {
    let word = if polish() {
        match (n, n % 10, n % 100) {
            (1, ..) => pl[0],
            (_, 2..=4, t) if !(12..=14).contains(&t) => pl[1],
            _ => pl[2],
        }
    } else if n == 1 {
        tr(one)
    } else {
        tr(many)
    };
    format!("{n} {word}")
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_PL: [&str; 12] = ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];
const MONTHS_PL_NOM: [&str; 12] = ["Styczeń", "Luty", "Marzec", "Kwiecień", "Maj", "Czerwiec", "Lipiec", "Sierpień", "Wrzesień", "Październik", "Listopad", "Grudzień"];
const MONTHS_DE: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const DAYS_DE: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAYS_PL: [&str; 7] = ["poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota", "niedziela"];
const SHORT_PL: [&str; 7] = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];

pub fn weekday(w: usize) -> &'static str {
    if polish() {
        DAYS_PL[w % 7]
    } else if german() {
        DAYS_DE[w % 7]
    } else {
        DAYS[w % 7]
    }
}
pub fn weekday_short(w: usize) -> &'static str {
    if polish() {
        SHORT_PL[w % 7]
    } else if german() {
        &DAYS_DE[w % 7][..2]
    } else {
        &DAYS[w % 7][..3]
    }
}
pub fn month(m: u8) -> &'static str {
    let i = (m.max(1) as usize - 1) % 12;
    if polish() {
        MONTHS_PL_NOM[i]
    } else if german() {
        MONTHS_DE[i]
    } else {
        MONTHS[i]
    }
}
/// Polish names of days are written small, but not at the beginning of a line.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}
/// `Thursday, December 24` / `czwartek, 24 grudnia`.
pub fn long_date(d: crate::date::Date) -> String {
    let i = (d.m.max(1) as usize - 1) % 12;
    if polish() {
        format!("{}, {} {}", weekday(d.weekday()), d.d, MONTHS_PL[i])
    } else if german() {
        format!("{}, {}. {}", weekday(d.weekday()), d.d, MONTHS_DE[i])
    } else {
        format!("{}, {} {}", weekday(d.weekday()), MONTHS[i], d.d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plurals_and_dates() {
        let p = ["plik", "pliki", "plików"];
        let f = |n| plural(n, "file", "files", p);
        assert_eq!((f(1), f(2)), ("1 file".into(), "2 files".into()));
        set_polish(true);
        assert_eq!((0..7).map(|d| capital(weekday(d))).collect::<String>(), "PoniedziałekWtorekŚrodaCzwartekPiątekSobotaNiedziela");
        assert_eq!([f(1), f(3), f(5), f(12), f(22)], ["1 plik", "3 pliki", "5 plików", "12 plików", "22 pliki"].map(String::from));
        assert_eq!(long_date(crate::date::Date::new(2026, 12, 24)), "czwartek, 24 grudnia");
        set(Tongue::German);
        assert_eq!((tr("Settings"), weekday_short(2), month(3)), ("Einstellungen", "Mi", "März"));
        assert_eq!([f(1), f(2)], ["1 file", "2 files"].map(String::from));
        assert_eq!(plural(2, "agent at work", "agents at work", p), "2 Agenten arbeiten");
        assert_eq!(long_date(crate::date::Date::new(2026, 12, 24)), "Donnerstag, 24. Dezember");
        set_polish(false);
        assert_eq!(long_date(crate::date::Date::new(2026, 12, 24)), "Thursday, December 24");
    }
}
