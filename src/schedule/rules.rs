//! The scheduling rules, with no network and no database: who an event belongs to, local times,
//! overlaps, uncovered time and the fixed blocks a committee may impose.

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// The Matrix user an event title names, as SwitchBoard reads it: lowercase, trimmed, and completed with the
/// bridge's homeserver when written short ("@bob"). None for any other title (those events are never touched).
pub fn title_user(title: &str, own_server: &str) -> Option<String> {
    let name = title.trim().to_lowercase();
    is_matrix_name(&name).then(|| crate::api::complete_user_id(&name, own_server))
}

/// Same rule as SwitchBoard's NomMatrix: `@localpart` or `@localpart:domain`
pub fn is_matrix_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('@') else {
        return false;
    };
    let (local, domain) = match rest.split_once(':') {
        Some((local, domain)) => (local, Some(domain)),
        None => (rest, None),
    };
    let ok = |s: &str, extra: &str| {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
    };
    ok(local, "._=-") && domain.is_none_or(|d| ok(d, ".-"))
}

/// A wall-clock time in the committee's time zone. In the spring gap the clock is moved forward one hour; in
/// the autumn overlap the first of the two instants is used.
pub fn local_to_utc(local: NaiveDateTime, tz: Tz) -> DateTime<Utc> {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(first, _) => first.with_timezone(&Utc),
        LocalResult::None => match tz.from_local_datetime(&(local + Duration::hours(1))).earliest() {
            Some(t) => t.with_timezone(&Utc),
            None => Utc.from_utc_datetime(&local),
        },
    }
}

/// Start and end of a shift typed as a day and two times: an end at or before the start is the next day
pub fn shift_times(date: NaiveDate, start: NaiveTime, end: NaiveTime) -> (NaiveDateTime, NaiveDateTime) {
    let end_date = if end <= start { date + Duration::days(1) } else { date };
    (date.and_time(start), end_date.and_time(end))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Interval {
    pub fn new(start: DateTime<Utc>, end: DateTime<Utc>) -> Self {
        Self { start, end }
    }

    /// Shifts that only touch (one ends when the other starts) do not overlap
    pub fn overlaps(&self, other: &Interval) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// The parts of `removed` that nothing in `remaining` covers, from `now` on, merged and in order
pub fn uncovered(removed: &[Interval], remaining: &[Interval], now: DateTime<Utc>) -> Vec<Interval> {
    let mut cover = remaining.to_vec();
    cover.sort_by_key(|i| i.start);
    let mut gaps = Vec::new();
    for slot in removed {
        let mut at = slot.start.max(now);
        for other in &cover {
            if other.end <= at || other.start >= slot.end {
                continue;
            }
            if other.start > at {
                gaps.push(Interval::new(at, other.start));
            }
            at = at.max(other.end);
        }
        if at < slot.end {
            gaps.push(Interval::new(at, slot.end));
        }
    }
    gaps.sort_by_key(|i| i.start);
    let mut merged: Vec<Interval> = Vec::new();
    for gap in gaps {
        match merged.last_mut() {
            Some(last) if gap.start <= last.end => last.end = last.end.max(gap.end),
            _ => merged.push(gap),
        }
    }
    merged
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Any start and end; the blocks are quick buttons
    #[default]
    Free,
    /// Respondents choose among the blocks only
    Blocks,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    #[serde(default)]
    pub label: String,
    /// "HH:MM"
    pub start: String,
    /// "HH:MM"; at or before `start` means the next day
    pub end: String,
    /// 1 = Monday … 7 = Sunday; empty = every day
    #[serde(default)]
    pub days: Vec<u8>,
}

impl Block {
    fn new(start: &str, end: &str) -> Self {
        Self { label: String::new(), start: start.into(), end: end.into(), days: Vec::new() }
    }

    pub fn matches(&self, date: NaiveDate, start: NaiveTime, end: NaiveTime) -> bool {
        let weekday = date.weekday().number_from_monday() as u8;
        parse_time(&self.start) == Some(start)
            && parse_time(&self.end) == Some(end)
            && (self.days.is_empty() || self.days.contains(&weekday))
    }
}

/// A committee's choice, set by an admin on the page
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub blocks: Vec<Block>,
    /// Respondents are offered to have their answers counted (tracking.rs)
    #[serde(default)]
    pub tracking: bool,
    /// The counting is not a choice: it covers every respondent who signed the confidentiality agreement that says
    /// so. Only together with `tracking`.
    #[serde(default)]
    pub tracking_required: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Free,
            blocks: vec![Block::new("09:00", "12:00"), Block::new("12:00", "17:00"), Block::new("17:00", "22:00")],
            tracking: false,
            tracking_required: false,
        }
    }
}

pub const MAX_BLOCKS: usize = 20;
const MAX_LABEL: usize = 40;

impl Settings {
    pub fn is_valid(&self) -> bool {
        self.blocks.len() <= MAX_BLOCKS
            && (self.tracking || !self.tracking_required)
            && !(self.mode == Mode::Blocks && self.blocks.is_empty())
            && self.blocks.iter().all(|b| {
                b.label.chars().count() <= MAX_LABEL
                    && parse_time(&b.start).is_some()
                    && parse_time(&b.end).is_some()
                    && b.days.len() <= 7
                    && b.days.iter().all(|d| (1..=7).contains(d))
            })
    }

    pub fn allows(&self, date: NaiveDate, start: NaiveTime, end: NaiveTime) -> bool {
        self.mode == Mode::Free || self.blocks.iter().any(|b| b.matches(date, start, end))
    }
}

/// "HH:MM", 24-hour clock
pub fn parse_time(text: &str) -> Option<NaiveTime> {
    (text.len() == 5).then(|| NaiveTime::parse_from_str(text, "%H:%M").ok()).flatten()
}

/// A respondent with no shift for this many days, and none planned, is pointed out to administrators
pub const IDLE_DAYS: i64 = 60;
/// How far back the last shift is looked for
pub const ACTIVITY_DAYS: i64 = 365;

/// Where a person stands in a line's calendar. Worked out from the shifts each time it is shown, never stored.
#[derive(Debug, PartialEq, Serialize)]
pub struct Activity {
    /// Day of their latest finished shift
    pub last: Option<String>,
    /// Day of the one running or coming next
    pub next: Option<String>,
    /// Nothing planned, and no shift within IDLE_DAYS
    pub idle: bool,
}

/// `shifts`: the person's own, in any order
pub fn activity(shifts: impl IntoIterator<Item = Interval>, now: DateTime<Utc>, tz: Tz) -> Activity {
    let (mut last, mut next) = (None::<Interval>, None::<Interval>);
    for shift in shifts {
        if shift.end <= now {
            if last.is_none_or(|l| l.start < shift.start) {
                last = Some(shift);
            }
        } else if next.is_none_or(|n| shift.start < n.start) {
            next = Some(shift);
        }
    }
    let day = |i: Interval| i.start.with_timezone(&tz).format("%Y-%m-%d").to_string();
    Activity {
        idle: next.is_none() && last.is_none_or(|l| l.end < now - Duration::days(IDLE_DAYS)),
        last: last.map(day),
        next: next.map(day),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TZ: Tz = chrono_tz::America::Toronto;

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn span(start: &str, end: &str) -> Interval {
        Interval::new(utc(start), utc(end))
    }

    fn local(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn titles_name_a_respondent_or_are_ignored() {
        for (title, user) in [("@Bob:Example.org ", "@bob:example.org"), ("@bob", "@bob:e2e.test"), ("  @a.b_c-d=1", "@a.b_c-d=1:e2e.test")] {
            assert_eq!(title_user(title, "e2e.test").as_deref(), Some(user), "{title}");
        }
        for title in ["", "bob", "off-> @bob", "@bob (office)", "@", "@bob:", "Réunion", "@bob:a:b"] {
            assert_eq!(title_user(title, "e2e.test"), None, "{title}");
        }
    }

    #[test]
    fn local_times_follow_daylight_saving() {
        assert_eq!(local_to_utc(local("2026-07-01 09:00"), TZ), utc("2026-07-01T13:00:00Z"));
        assert_eq!(local_to_utc(local("2026-12-01 09:00"), TZ), utc("2026-12-01T14:00:00Z"));
        // 2027-03-14: 02:30 does not exist, moved to 03:30 daylight time
        assert_eq!(local_to_utc(local("2027-03-14 02:30"), TZ), utc("2027-03-14T07:30:00Z"));
        // 2027-11-07: 01:30 happens twice, the first one is used
        assert_eq!(local_to_utc(local("2027-11-07 01:30"), TZ), utc("2027-11-07T05:30:00Z"));
    }

    #[test]
    fn a_shift_may_end_the_next_day() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let t = |s| parse_time(s).unwrap();
        assert_eq!(shift_times(day, t("21:00"), t("02:00")), (local("2026-12-14 21:00"), local("2026-12-15 02:00")));
        assert_eq!(shift_times(day, t("09:00"), t("12:00")), (local("2026-12-14 09:00"), local("2026-12-14 12:00")));
        assert_eq!(shift_times(day, t("00:00"), t("00:00")).1, local("2026-12-15 00:00"));
        assert_eq!(parse_time("9:00"), None);
        assert_eq!(parse_time("24:00"), None);
    }

    #[test]
    fn touching_shifts_do_not_overlap() {
        let morning = span("2026-12-14T09:00:00Z", "2026-12-14T12:00:00Z");
        assert!(!morning.overlaps(&span("2026-12-14T12:00:00Z", "2026-12-14T13:00:00Z")));
        assert!(morning.overlaps(&span("2026-12-14T11:59:00Z", "2026-12-14T13:00:00Z")));
    }

    #[test]
    fn uncovered_time_is_what_nobody_else_takes() {
        let slot = span("2026-12-14T09:00:00Z", "2026-12-14T17:00:00Z");
        let past = utc("2026-12-01T00:00:00Z");
        assert_eq!(uncovered(&[slot], &[], past), vec![slot]);
        assert_eq!(uncovered(&[slot], &[span("2026-12-14T08:00:00Z", "2026-12-14T18:00:00Z")], past), vec![]);
        let others = [span("2026-12-14T11:00:00Z", "2026-12-14T13:00:00Z"), span("2026-12-14T09:00:00Z", "2026-12-14T10:00:00Z")];
        assert_eq!(
            uncovered(&[slot], &others, past),
            vec![span("2026-12-14T10:00:00Z", "2026-12-14T11:00:00Z"), span("2026-12-14T13:00:00Z", "2026-12-14T17:00:00Z")]
        );
    }

    #[test]
    fn past_time_is_never_reported_uncovered() {
        let slot = span("2026-12-14T09:00:00Z", "2026-12-14T17:00:00Z");
        assert_eq!(uncovered(&[slot], &[], utc("2026-12-14T12:00:00Z")), vec![span("2026-12-14T12:00:00Z", "2026-12-14T17:00:00Z")]);
        assert_eq!(uncovered(&[slot], &[], utc("2026-12-15T00:00:00Z")), vec![]);
    }

    #[test]
    fn blocks_restrict_times_only_in_blocks_mode() {
        let monday = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let t = |s| parse_time(s).unwrap();
        let mut settings = Settings::default();
        assert!(settings.is_valid());
        assert!(settings.allows(monday, t("07:13"), t("08:00")));
        settings.mode = Mode::Blocks;
        settings.blocks = vec![Block { label: "Soir".into(), start: "17:00".into(), end: "22:00".into(), days: vec![1, 3] }];
        assert!(settings.allows(monday, t("17:00"), t("22:00")));
        assert!(!settings.allows(monday, t("17:00"), t("21:00")));
        assert!(!settings.allows(monday + Duration::days(1), t("17:00"), t("22:00")));
    }

    #[test]
    fn wrong_settings_are_refused() {
        let block = |start: &str, days: Vec<u8>| Block { label: String::new(), start: start.into(), end: "10:00".into(), days };
        let settings = |mode, blocks| Settings { mode, blocks, tracking: false, tracking_required: false };
        assert!(!settings(Mode::Blocks, vec![]).is_valid());
        assert!(settings(Mode::Free, vec![]).is_valid());
        assert!(!settings(Mode::Free, vec![block("9h", vec![])]).is_valid());
        assert!(!settings(Mode::Free, vec![block("09:00", vec![8])]).is_valid());
        assert!(!settings(Mode::Free, vec![block("09:00", vec![]); MAX_BLOCKS + 1]).is_valid());
    }

    #[test]
    fn activity_follows_the_shifts() {
        let tz = chrono_tz::America::Toronto;
        let now = Utc.with_ymd_and_hms(2026, 6, 15, 16, 0, 0).unwrap();
        // a three-hour shift starting this many days from now (negative: ago)
        let at = |days: i64| Interval::new(now + Duration::days(days), now + Duration::days(days) + Duration::hours(3));
        let of = |shifts: &[Interval]| activity(shifts.iter().copied(), now, tz);
        let day = |d: &str| Some(d.to_string());

        assert_eq!(of(&[]), Activity { last: None, next: None, idle: true });
        assert_eq!(of(&[at(-30), at(-10), at(20), at(5)]), Activity { last: day("2026-06-05"), next: day("2026-06-20"), idle: false });
        assert_eq!(of(&[at(-59)]), Activity { last: day("2026-04-17"), next: None, idle: false });
        assert_eq!(of(&[at(-61)]), Activity { last: day("2026-04-15"), next: None, idle: true });
        // something planned, however long since the last one
        assert!(!of(&[at(-200), at(100)]).idle);
        // the shift running now is the next one, not a finished one
        let running = Interval::new(now - Duration::hours(1), now + Duration::hours(1));
        assert_eq!(of(&[running]), Activity { last: None, next: day("2026-06-15"), idle: false });
    }

    #[test]
    fn settings_stored_before_the_requirement_existed_still_read() {
        // a row written by an earlier version has no `tracking_required`
        let old: Settings = serde_json::from_str(r#"{"mode":"free","blocks":[],"tracking":true}"#).unwrap();
        assert!(old.tracking && !old.tracking_required && old.is_valid());
        // and the row that makes a line count everyone, as an operator would write it by hand
        let line = r#"{"mode":"free","blocks":[{"label":"","start":"09:00","end":"12:00","days":[]},{"label":"","start":"12:00","end":"17:00","days":[]},{"label":"","start":"17:00","end":"22:00","days":[]}],"tracking":true,"tracking_required":true}"#;
        let required: Settings = serde_json::from_str(line).unwrap();
        assert!(required.tracking && required.tracking_required && required.is_valid());
        assert_eq!(required, Settings { tracking: true, tracking_required: true, ..Settings::default() });
    }
}
