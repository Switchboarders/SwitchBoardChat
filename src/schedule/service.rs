//! What a person can do with a calendar, checked on the server: every shift change goes through here.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use anyhow::{Result, anyhow};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use tracing::warn;

use super::calendar::{Calendar, Connection, NewShift, Occurrence, Scope, ical};
use super::rules::{self, Interval, Settings};
use super::{Admins, HORIZON_DAYS, timezone};
use crate::db_manager::DbManager;

/// Removing or changing a series warns about uncovered time this far ahead
const COVERAGE_DAYS: i64 = 8 * 7;
/// Someone named in a calendar this recently still belongs to the line
const MEMBER_PAST_DAYS: i64 = 60;

/// Who a link was made for
#[derive(Clone, Debug)]
pub struct Session {
    /// The person using the page
    pub actor: String,
    /// The person whose shifts are edited (the same, unless an admin edits someone else)
    pub target: String,
    pub french: bool,
}

#[derive(Debug)]
pub enum Refusal {
    /// Not a shift of this person, or gone
    UnknownShift,
    /// Past, too far ahead, or an end date before the start
    InvalidTimes,
    /// The committee only allows its fixed blocks
    NotABlock,
    /// "This date and the following" can only be rewritten for a weekly series
    NotWeekly,
    /// The person already has a shift then
    Overlap(Interval),
    /// Nobody else is on for these periods: needs a confirmation
    Uncovered(Vec<Interval>),
    Calendar(anyhow::Error),
    /// The new shift was written but the old one could not be removed
    PartlyDone(anyhow::Error),
}

pub struct Context<'a> {
    pub target: &'a str,
    pub is_admin: bool,
    pub settings: &'a Settings,
    pub tz: Tz,
    pub own_server: &'a str,
    pub now: DateTime<Utc>,
    /// People removed from the line: their shifts cover nothing
    pub removed: &'a [String],
}

impl Context<'_> {
    fn is_own(&self, occurrence: &Occurrence) -> bool {
        rules::title_user(&occurrence.title, self.own_server).as_deref() == Some(self.target)
    }

    /// From two days ago (a shift that started yesterday may still run) to the horizon
    fn window(&self) -> (DateTime<Utc>, DateTime<Utc>) {
        (self.now - Duration::days(2), self.now + Duration::days(HORIZON_DAYS))
    }
}

pub struct ShiftRequest {
    pub date: NaiveDate,
    pub start: NaiveTime,
    pub end: NaiveTime,
    pub weekly: bool,
    pub until: Option<NaiveDate>,
    /// The shift this one replaces
    pub replaces: Option<(String, Scope)>,
    /// The person accepted that some time is left with nobody
    pub confirm: bool,
}

/// One lock per line: checking the calendar and writing to it must not interleave
pub fn line_lock(line: u64) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<u64, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Default::default);
    LOCKS.lock().unwrap_or_else(PoisonError::into_inner).entry(line).or_default().clone()
}

/// The person's shifts that are not over yet, up to the horizon
pub async fn own_shifts(calendar: &Calendar, context: &Context<'_>) -> Result<Vec<Occurrence>> {
    let (from, to) = context.window();
    let mut shifts = calendar.list(from, to).await?;
    shifts.retain(|o| context.is_own(o) && o.end > context.now);
    Ok(shifts)
}

/// The shift being changed, and with `Following` the later ones of its series
fn selection(events: &[Occurrence], context: &Context<'_>, id: &str, scope: Scope) -> Result<(Occurrence, Vec<Occurrence>), Refusal> {
    let chosen = events.iter().find(|o| o.id == id && context.is_own(o)).ok_or(Refusal::UnknownShift)?;
    if chosen.end <= context.now {
        return Err(Refusal::InvalidTimes);
    }
    let removed = events
        .iter()
        .filter(|o| {
            o.id == chosen.id
                || (scope == Scope::Following
                    && chosen.series.is_some()
                    && o.series == chosen.series
                    && o.original_start >= chosen.original_start)
        })
        .cloned()
        .collect();
    Ok((chosen.clone(), removed))
}

/// Whether these dates of a series all fall on the same weekday, at most one per week
fn weekly_apart(occurrences: &[Occurrence], tz: Tz) -> bool {
    let mut dates: Vec<NaiveDate> = occurrences.iter().map(|o| o.original_start.with_timezone(&tz).date_naive()).collect();
    dates.sort_unstable();
    dates.windows(2).all(|pair| {
        let days = (pair[1] - pair[0]).num_days();
        days > 0 && days % 7 == 0
    })
}

/// The time nobody would be on for once `removed` is gone and `added` written
fn gaps(events: &[Occurrence], removed: &[Occurrence], added: &[Interval], context: &Context<'_>) -> Vec<Interval> {
    let limit = context.now + Duration::days(COVERAGE_DAYS);
    let gone: Vec<Interval> = removed.iter().filter(|o| o.start < limit).map(Occurrence::interval).collect();
    let cover: Vec<Interval> = events
        .iter()
        .filter(|o| !removed.iter().any(|r| r.id == o.id))
        .filter(|o| rules::title_user(&o.title, context.own_server).is_some_and(|name| !context.removed.contains(&name)))
        .map(Occurrence::interval)
        .chain(added.iter().copied())
        .collect();
    rules::uncovered(&gone, &cover, context.now)
}

/// Adds a shift, or replaces one. The new shift is written before the old one is removed, so a failure never
/// leaves a hole.
pub async fn save_shift(calendar: &Calendar, context: &Context<'_>, request: &ShiftRequest) -> Result<(), Refusal> {
    let (start, end) = rules::shift_times(request.date, request.start, request.end);
    let shift = NewShift {
        title: context.target.to_string(),
        start,
        end,
        tz: context.tz,
        weekly: request.weekly,
        until: request.until.filter(|_| request.weekly),
    };
    let (from, to) = context.window();
    let added: Vec<Interval> = shift.intervals(to).into_iter().filter(|i| i.end > context.now).collect();
    let first_ends = rules::local_to_utc(end, context.tz);
    let too_far = rules::local_to_utc(start, context.tz) >= to;
    if too_far || first_ends <= context.now || shift.until.is_some_and(|until| until < request.date) {
        return Err(Refusal::InvalidTimes);
    }
    if !context.is_admin && !context.settings.allows(request.date, request.start, request.end) {
        return Err(Refusal::NotABlock);
    }

    let events = calendar.list(from, to).await.map_err(Refusal::Calendar)?;
    let (replaced, removed) = match &request.replaces {
        Some((id, scope)) => {
            let (chosen, removed) = selection(&events, context, id, *scope)?;
            // The replacement repeats weekly: a daily series, or one on several weekdays, would lose days
            if *scope == Scope::Following && !weekly_apart(&removed, context.tz) {
                return Err(Refusal::NotWeekly);
            }
            (Some((chosen, *scope)), removed)
        }
        None => (None, Vec::new()),
    };
    let kept_own = events.iter().filter(|o| context.is_own(o) && !removed.iter().any(|r| r.id == o.id));
    let own: Vec<Interval> = kept_own.map(Occurrence::interval).collect();
    if let Some(clash) = added.iter().find_map(|new| own.iter().find(|o| o.overlaps(new))) {
        return Err(Refusal::Overlap(*clash));
    }
    if !request.confirm {
        let uncovered = gaps(&events, &removed, &added, context);
        if !uncovered.is_empty() {
            return Err(Refusal::Uncovered(uncovered));
        }
    }

    calendar.create(&shift).await.map_err(Refusal::Calendar)?;
    if let Some((old, scope)) = replaced {
        calendar.remove(&old, scope).await.map_err(Refusal::PartlyDone)?;
    }
    Ok(())
}

pub async fn remove_shift(calendar: &Calendar, context: &Context<'_>, id: &str, scope: Scope, confirm: bool) -> Result<(), Refusal> {
    let (from, to) = context.window();
    let events = calendar.list(from, to).await.map_err(Refusal::Calendar)?;
    let (chosen, removed) = selection(&events, context, id, scope)?;
    if !confirm {
        let uncovered = gaps(&events, &removed, &[], context);
        if !uncovered.is_empty() {
            return Err(Refusal::Uncovered(uncovered));
        }
    }
    calendar.remove(&chosen, scope).await.map_err(Refusal::Calendar)
}

/// The calendar connected to a line
pub fn open_calendar(line: u64) -> Result<Calendar> {
    let (connection, _) = DbManager::new()
        .get_schedule_connection(line)?
        .ok_or_else(|| anyhow!("line {line} has no readable calendar connection"))?;
    connection.open(line, timezone())
}

/// Respondents are admitted one by one (by an administrator or by a copied calendar). A line's first list is made
/// here from those it already had: put on duty lately by SwitchBoard, or named in its calendar.
pub async fn ensure_members(line: u64, own_server: &str) -> Result<()> {
    let db = DbManager::new();
    if db.schedule_members_seeded(line)? {
        return Ok(());
    }
    let mut names: BTreeSet<String> = db
        .get_call_center_respondant(line, false)?
        .unwrap_or_default()
        .iter()
        .map(|user| user.to_lowercase())
        .collect();
    if matches!(db.get_schedule_connection(line)?, Some((Connection::Builtin, _))) {
        // every event kept, however old: whoever was copied from another calendar stays admitted
        for (_, text) in db.schedule_events(line)? {
            names.extend(ical::parse(&text, timezone()).events.iter().filter_map(|e| rules::title_user(&e.summary, own_server)));
        }
    } else {
        let now = Utc::now();
        let events = open_calendar(line)?.list(now - Duration::days(MEMBER_PAST_DAYS), now + Duration::days(HORIZON_DAYS)).await?;
        names.extend(events.iter().filter_map(|o| rules::title_user(&o.title, own_server)));
    }
    db.seed_schedule_members(line, &names.into_iter().collect::<Vec<_>>())?;
    Ok(())
}

/// `user`'s activity among a line's shifts, which must go back `rules::ACTIVITY_DAYS`
pub fn activity_of(events: &[Occurrence], user: &str, own_server: &str, now: DateTime<Utc>, tz: Tz) -> rules::Activity {
    let own = events.iter().filter(|o| rules::title_user(&o.title, own_server).as_deref() == Some(user));
    rules::activity(own.map(|o| Interval::new(o.start, o.end)), now, tz)
}

pub async fn is_member(line: u64, user: &str, own_server: &str) -> Result<bool> {
    ensure_members(line, own_server).await?;
    Ok(DbManager::new().is_schedule_member(line, user)?)
}

/// The shifts that count: not those of someone an administrator removed
pub fn counted(line: u64, mut events: Vec<Occurrence>, own_server: &str) -> Result<Vec<Occurrence>> {
    let removed = DbManager::new().schedule_removed(line)?;
    if !removed.is_empty() {
        events.retain(|o| rules::title_user(&o.title, own_server).is_none_or(|name| !removed.contains(&name)));
    }
    Ok(events)
}

/// Whether this link's holder may use this line
pub async fn may_use(line: u64, session: &Session, admins: &Admins, own_server: &str) -> Result<bool> {
    if admins.is_admin(&session.actor, line) {
        return Ok(true);
    }
    if session.actor != session.target {
        return Ok(false);
    }
    is_member(line, &session.target, own_server).await
}

/// The lines (id, name) this link's holder may use. An error only when none was found and a calendar could
/// not be read, so that an outage is not mistaken for "not registered".
pub async fn lines_for(session: &Session, admins: &Admins, own_server: &str) -> Result<Vec<(u64, String)>> {
    let mut lines = Vec::new();
    let mut failure = None;
    for (line, name) in DbManager::new().schedule_lines()? {
        match may_use(line, session, admins, own_server).await {
            Ok(true) => lines.push((line, name)),
            Ok(false) => {}
            Err(err) => {
                warn!("Schedule: the calendar of line {line} could not be read: {err}");
                failure = Some(err);
            }
        }
    }
    match failure {
        Some(err) if lines.is_empty() => Err(err),
        _ => Ok(lines),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::calendar::memory::Memory;
    use crate::schedule::rules::{Block, Mode};

    const TZ: Tz = chrono_tz::America::Toronto;
    const BOB: &str = "@bob:x";

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn setup() -> (Memory, Calendar, Settings) {
        let memory = Memory::default();
        let calendar = Calendar::Memory(memory.clone());
        (memory, calendar, Settings::default())
    }

    /// Monday 2026-12-14, 08:00 in Toronto
    fn context<'a>(settings: &'a Settings, is_admin: bool) -> Context<'a> {
        Context { target: BOB, is_admin, settings, tz: TZ, own_server: "x", now: utc("2026-12-14T13:00:00Z"), removed: &[] }
    }

    fn request(date: &str, start: &str, end: &str) -> ShiftRequest {
        ShiftRequest {
            date: date.parse().unwrap(),
            start: rules::parse_time(start).unwrap(),
            end: rules::parse_time(end).unwrap(),
            weekly: false,
            until: None,
            replaces: None,
            confirm: false,
        }
    }

    fn times(events: &[Occurrence]) -> Vec<String> {
        events.iter().map(|o| format!("{} {}-{}", o.title, o.start.format("%d %H:%M"), o.end.format("%H:%M"))).collect()
    }

    #[tokio::test]
    async fn a_shift_is_added_under_the_persons_name() {
        let (memory, calendar, settings) = setup();
        save_shift(&calendar, &context(&settings, false), &request("2026-12-15", "09:00", "12:00")).await.unwrap();
        let all = memory.list(utc("2026-12-01T00:00:00Z"), utc("2027-01-01T00:00:00Z"));
        assert_eq!(times(&all), ["@bob:x 15 14:00-17:00"]);
    }

    #[tokio::test]
    async fn past_overlapping_and_off_block_shifts_are_refused() {
        let (memory, calendar, mut settings) = setup();
        memory.add("@bob", utc("2026-12-15T14:00:00Z"), utc("2026-12-15T17:00:00Z"));
        let refused = save_shift(&calendar, &context(&settings, false), &request("2026-12-13", "09:00", "12:00")).await;
        assert!(matches!(refused, Err(Refusal::InvalidTimes)));
        let refused = save_shift(&calendar, &context(&settings, false), &request("2026-12-15", "11:00", "13:00")).await;
        assert!(matches!(refused, Err(Refusal::Overlap(_))), "{refused:?}");
        // A weekly series is refused when a later week clashes
        memory.add("@Bob:x", utc("2026-12-30T14:00:00Z"), utc("2026-12-30T17:00:00Z"));
        let mut weekly = request("2026-12-16", "09:00", "10:00");
        weekly.weekly = true;
        assert!(matches!(save_shift(&calendar, &context(&settings, false), &weekly).await, Err(Refusal::Overlap(_))));
        weekly.until = Some("2026-12-23".parse().unwrap());
        save_shift(&calendar, &context(&settings, false), &weekly).await.unwrap();

        settings.mode = Mode::Blocks;
        settings.blocks = vec![Block { label: String::new(), start: "17:00".into(), end: "22:00".into(), days: vec![] }];
        let refused = save_shift(&calendar, &context(&settings, false), &request("2026-12-17", "09:00", "12:00")).await;
        assert!(matches!(refused, Err(Refusal::NotABlock)));
        save_shift(&calendar, &context(&settings, false), &request("2026-12-17", "17:00", "22:00")).await.unwrap();
        // An admin is not held to the blocks
        save_shift(&calendar, &context(&settings, true), &request("2026-12-18", "09:00", "12:00")).await.unwrap();
    }

    #[tokio::test]
    async fn only_ones_own_shifts_can_be_removed() {
        let (memory, calendar, settings) = setup();
        let carol = memory.add("@carol:x", utc("2026-12-15T14:00:00Z"), utc("2026-12-15T17:00:00Z"));
        let note = memory.add("Réunion", utc("2026-12-15T14:00:00Z"), utc("2026-12-15T17:00:00Z"));
        for id in [carol.id.as_str(), note.id.as_str(), "nothing"] {
            let refused = remove_shift(&calendar, &context(&settings, true), id, Scope::One, true).await;
            assert!(matches!(refused, Err(Refusal::UnknownShift)), "{id}: {refused:?}");
        }
        assert_eq!(memory.events.lock().unwrap().len(), 2);
        assert!(own_shifts(&calendar, &context(&settings, false)).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn removing_the_last_person_needs_a_confirmation() {
        let (memory, calendar, settings) = setup();
        let mine = memory.add("@bob", utc("2026-12-15T14:00:00Z"), utc("2026-12-15T17:00:00Z"));
        memory.add("@carol", utc("2026-12-15T14:00:00Z"), utc("2026-12-15T15:00:00Z"));
        // A note in the calendar covers nothing
        memory.add("off-> @dan", utc("2026-12-15T14:00:00Z"), utc("2026-12-15T17:00:00Z"));
        match remove_shift(&calendar, &context(&settings, false), &mine.id, Scope::One, false).await {
            Err(Refusal::Uncovered(gaps)) => {
                assert_eq!(gaps, [Interval::new(utc("2026-12-15T15:00:00Z"), utc("2026-12-15T17:00:00Z"))]);
            }
            other => panic!("{other:?}"),
        }
        remove_shift(&calendar, &context(&settings, false), &mine.id, Scope::One, true).await.unwrap();
        assert!(own_shifts(&calendar, &context(&settings, false)).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_daily_series_is_not_rewritten_as_a_weekly_one() {
        let (memory, calendar, settings) = setup();
        for day in 15..18 {
            memory.add("@bob", utc(&format!("2026-12-{day}T14:00:00Z")), utc(&format!("2026-12-{day}T17:00:00Z")));
            memory.events.lock().unwrap().last_mut().unwrap().series = Some("daily".into());
        }
        let first = own_shifts(&calendar, &context(&settings, false)).await.unwrap()[0].id.clone();
        let mut change = request("2026-12-15", "10:00", "13:00");
        change.weekly = true;
        change.confirm = true;
        change.replaces = Some((first.clone(), Scope::Following));
        assert!(matches!(save_shift(&calendar, &context(&settings, false), &change).await, Err(Refusal::NotWeekly)));
        assert_eq!(memory.events.lock().unwrap().len(), 3);
        // Removing from that date on is still possible
        remove_shift(&calendar, &context(&settings, false), &first, Scope::Following, true).await.unwrap();
        assert!(memory.events.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn changing_a_series_from_a_date_keeps_the_earlier_ones() {
        let (memory, calendar, settings) = setup();
        let mut weekly = request("2026-12-15", "09:00", "12:00");
        weekly.weekly = true;
        weekly.until = Some("2027-01-05".parse().unwrap());
        save_shift(&calendar, &context(&settings, false), &weekly).await.unwrap();
        let shifts = own_shifts(&calendar, &context(&settings, false)).await.unwrap();
        assert_eq!(shifts.len(), 4);

        // Later and longer from the third week on: it overlaps the old times, which are being replaced
        let mut change = request("2026-12-29", "10:00", "13:00");
        change.weekly = true;
        change.until = weekly.until;
        change.replaces = Some((shifts[2].id.clone(), Scope::Following));
        assert!(matches!(save_shift(&calendar, &context(&settings, false), &change).await, Err(Refusal::Uncovered(_))));
        assert_eq!(memory.events.lock().unwrap().len(), 4, "nothing is written before the confirmation");
        change.confirm = true;
        save_shift(&calendar, &context(&settings, false), &change).await.unwrap();
        let shifts = own_shifts(&calendar, &context(&settings, false)).await.unwrap();
        assert_eq!(times(&shifts), ["@bob:x 15 14:00-17:00", "@bob:x 22 14:00-17:00", "@bob:x 29 15:00-18:00", "@bob:x 05 15:00-18:00"]);
    }
}
