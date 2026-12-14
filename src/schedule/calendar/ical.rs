//! The parts of iCalendar (RFC 5545) the bridge needs: reading events, expanding repeats, and editing a
//! CalDAV resource without touching anything else in it (descriptions, alarms, other programs' fields).

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use rrule::RRuleSet;
use tracing::warn;

use super::Scope;
use crate::schedule::rules::local_to_utc;

/// A repeating event is not followed for more than this many repeats (a daily one over 13 years)
const MAX_REPEATS: usize = 5000;

/// A date-time as written in the file
#[derive(Clone, Debug, PartialEq)]
pub enum When {
    Utc(DateTime<Utc>),
    /// Wall-clock time, with the zone and the TZID as written
    Local(NaiveDateTime, Tz, String),
    /// A whole day, in the given zone
    Day(NaiveDate, Tz),
}

impl When {
    pub fn utc(&self) -> DateTime<Utc> {
        match self {
            When::Utc(t) => *t,
            When::Local(t, tz, _) => local_to_utc(*t, *tz),
            When::Day(d, tz) => local_to_utc(d.and_time(Default::default()), *tz),
        }
    }

    /// The same kind of property (`EXDATE`, …) holding another instant
    fn property(&self, name: &str, instant: DateTime<Utc>) -> String {
        match self {
            When::Utc(_) => format!("{name}:{}", utc_stamp(instant)),
            When::Local(_, tz, tzid) => format!("{name};TZID={tzid}:{}", local_stamp(instant.with_timezone(tz).naive_local())),
            When::Day(_, tz) => format!("{name};VALUE=DATE:{}", instant.with_timezone(tz).format("%Y%m%d")),
        }
    }
}

#[derive(Clone, Debug)]
pub struct VEvent {
    pub uid: String,
    pub summary: String,
    pub description: String,
    pub start: When,
    pub length: Duration,
    pub rrule: Option<String>,
    /// Extra dates listed one by one
    pub rdates: Vec<DateTime<Utc>>,
    pub exdates: Vec<DateTime<Utc>>,
    /// Set on the event that replaces one repeat of a series
    pub recurrence_id: Option<DateTime<Utc>>,
    pub cancelled: bool,
    /// BEGIN:VEVENT to END:VEVENT in `Doc::lines`
    lines: RangeInclusive<usize>,
}

pub struct Doc {
    /// Unfolded lines of the whole file
    lines: Vec<String>,
    pub events: Vec<VEvent>,
}

/// One occurrence of an event
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub uid: String,
    /// The slot of the series this occurrence fills (its start, unless it was moved)
    pub original_start: DateTime<Utc>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub summary: String,
    pub description: String,
    pub recurring: bool,
}

fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match raw.strip_prefix([' ', '\t']) {
            Some(rest) if !lines.is_empty() => lines.last_mut().expect("not empty").push_str(rest),
            _ if raw.is_empty() => {}
            _ => lines.push(raw.to_string()),
        }
    }
    lines
}

/// Folds at 75 bytes without cutting a character, and ends every line with CRLF
pub fn fold(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        let mut width = 0;
        for c in line.chars() {
            if width + c.len_utf8() > 75 {
                out.push_str("\r\n ");
                width = 1;
            }
            out.push(c);
            width += c.len_utf8();
        }
        out.push_str("\r\n");
    }
    out
}

pub fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// `NAME;PARAM=a;PARAM="b:c":value` -> (name, parameters, value). Colons inside quotes belong to the parameters.
fn property(line: &str) -> Option<(String, Vec<(String, String)>, &str)> {
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(i, c)| {
        if c == '"' {
            quoted = !quoted;
        }
        (c == ':' && !quoted).then_some(i)
    })?;
    let mut parts = line[..colon].split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some((name, params, &line[colon + 1..]))
}

/// Outlook names zones its own way
const WINDOWS_ZONES: [(&str, Tz); 10] = [
    ("Eastern Standard Time", chrono_tz::America::Toronto),
    ("Central Standard Time", chrono_tz::America::Chicago),
    ("Mountain Standard Time", chrono_tz::America::Denver),
    ("US Mountain Standard Time", chrono_tz::America::Phoenix),
    ("Pacific Standard Time", chrono_tz::America::Los_Angeles),
    ("Atlantic Standard Time", chrono_tz::America::Halifax),
    ("Newfoundland Standard Time", chrono_tz::America::St_Johns),
    ("GMT Standard Time", chrono_tz::Europe::London),
    ("Romance Standard Time", chrono_tz::Europe::Paris),
    ("UTC", chrono_tz::UTC),
];

fn zone(tzid: &str) -> Option<Tz> {
    tzid.parse().ok().or_else(|| WINDOWS_ZONES.iter().find(|(name, _)| *name == tzid).map(|(_, tz)| *tz))
}

fn parse_when(value: &str, params: &[(String, String)], default_tz: Tz) -> Option<When> {
    let tzid = params.iter().find(|(k, _)| k == "TZID").map(|(_, v)| v.clone());
    // An unknown zone name (some programs invent their own) is read in the committee's zone
    let tz = tzid.as_deref().and_then(zone).unwrap_or(default_tz);
    let value = value.trim();
    if value.len() == 8 {
        return NaiveDate::parse_from_str(value, "%Y%m%d").ok().map(|d| When::Day(d, tz));
    }
    if let Some(utc) = value.strip_suffix('Z') {
        return NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok().map(|t| When::Utc(t.and_utc()));
    }
    let local = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok()?;
    Some(When::Local(local, tz, tzid.unwrap_or_else(|| tz.name().to_string())))
}

/// `P1D`, `PT1H30M`, `P2W`
fn parse_duration(value: &str) -> Option<Duration> {
    let body = value.trim().trim_start_matches('+').strip_prefix('P')?;
    let mut total = Duration::zero();
    let mut number = String::new();
    for c in body.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        if c == 'T' {
            continue;
        }
        let n: i64 = number.parse().ok()?;
        number.clear();
        total += match c {
            'W' => Duration::try_weeks(n)?,
            'D' => Duration::try_days(n)?,
            'H' => Duration::try_hours(n)?,
            'M' => Duration::try_minutes(n)?,
            'S' => Duration::try_seconds(n)?,
            _ => return None,
        };
    }
    Some(total)
}

pub fn parse(text: &str, default_tz: Tz) -> Doc {
    let lines = unfold(text);
    let mut events = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i] != "BEGIN:VEVENT" {
            i += 1;
            continue;
        }
        let begin = i;
        let mut depth = 0;
        let mut end_line = None;
        let (mut uid, mut summary, mut description) = (String::new(), String::new(), String::new());
        let (mut start, mut end, mut length) = (None::<When>, None::<When>, None::<Duration>);
        let (mut rrule, mut recurrence_id, mut cancelled) = (None, None, false);
        let (mut rdates, mut exdates) = (Vec::new(), Vec::new());
        for (j, line) in lines.iter().enumerate().skip(begin + 1) {
            if line == "END:VEVENT" && depth == 0 {
                end_line = Some(j);
                break;
            }
            // Properties of a nested component (an alarm has its own DESCRIPTION) are not the event's
            if line.starts_with("BEGIN:") {
                depth += 1;
            } else if line.starts_with("END:") {
                depth -= 1;
            }
            if depth > 0 {
                continue;
            }
            let Some((name, params, value)) = property(line) else {
                continue;
            };
            match name.as_str() {
                "UID" => uid = value.to_string(),
                "SUMMARY" => summary = unescape(value),
                "DESCRIPTION" => description = unescape(value),
                "DTSTART" => start = parse_when(value, &params, default_tz),
                "DTEND" => end = parse_when(value, &params, default_tz),
                "DURATION" => length = parse_duration(value),
                "RRULE" => rrule = Some(value.to_string()),
                "RECURRENCE-ID" => recurrence_id = parse_when(value, &params, default_tz).map(|w| w.utc()),
                "STATUS" => cancelled = value.trim().eq_ignore_ascii_case("CANCELLED"),
                "EXDATE" => exdates.extend(value.split(',').filter_map(|v| parse_when(v, &params, default_tz)).map(|w| w.utc())),
                // a period is written "start/end": its start is what counts
                "RDATE" => rdates.extend(
                    value.split(',').filter_map(|v| parse_when(v.split('/').next()?, &params, default_tz)).map(|w| w.utc()),
                ),
                _ => {}
            }
        }
        let Some(end_line) = end_line else {
            break;
        };
        i = end_line + 1;
        let Some(start) = start else {
            continue;
        };
        let length = match (&end, length) {
            (Some(end), _) => end.utc() - start.utc(),
            (None, Some(length)) => length,
            (None, None) if matches!(start, When::Day(..)) => Duration::days(1),
            (None, None) => Duration::zero(),
        };
        events.push(VEvent { uid, summary, description, start, length, rrule, rdates, exdates, recurrence_id, cancelled, lines: begin..=end_line });
    }
    Doc { lines, events }
}

/// The starts of a repeating event, up to `until` included
fn repeats(start: &When, rule: &str, until: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let (dtstart, tz) = match start {
        When::Utc(t) => (format!("DTSTART:{}", utc_stamp(*t)), None),
        When::Local(t, tz, _) => (format!("DTSTART;TZID={}:{}", tz.name(), local_stamp(*t)), Some(*tz)),
        When::Day(d, tz) => (format!("DTSTART;TZID={}:{}T000000", tz.name(), d.format("%Y%m%d")), Some(*tz)),
    };
    // The library wants UNTIL in UTC; files also write it as a day or a local time
    let rule = rule
        .split(';')
        .map(|part| {
            let Some(value) = part.strip_prefix("UNTIL=").filter(|v| !v.ends_with('Z')) else {
                return part.to_string();
            };
            let local = match value.len() {
                8 => NaiveDate::parse_from_str(value, "%Y%m%d").ok().and_then(|d| d.and_hms_opt(23, 59, 59)),
                _ => NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok(),
            };
            match local {
                Some(local) => format!("UNTIL={}", utc_stamp(local_to_utc(local, tz.unwrap_or(chrono_tz::UTC)))),
                None => part.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(";");
    let set: RRuleSet = match format!("{dtstart}\nRRULE:{rule}").parse() {
        Ok(set) => set,
        Err(err) => {
            warn!("Calendar: a repeating event has a rule that cannot be read, only its first date is used: {err}");
            return vec![start.utc()];
        }
    };
    set.into_iter()
        .map(|t| t.with_timezone(&Utc))
        .take_while(|t| *t <= until)
        .take(MAX_REPEATS)
        .collect()
}

/// Every occurrence that overlaps [from, to)
pub fn expand(events: &[VEvent], from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Instance> {
    let mut replaced: HashMap<&str, HashSet<DateTime<Utc>>> = HashMap::new();
    for event in events {
        if let Some(id) = event.recurrence_id {
            replaced.entry(event.uid.as_str()).or_default().insert(id);
        }
    }
    let mut out = Vec::new();
    let mut add = |event: &VEvent, original_start: DateTime<Utc>, start: DateTime<Utc>, recurring: bool| {
        let end = start + event.length;
        if start < to && end > from {
            out.push(Instance {
                uid: event.uid.clone(),
                original_start,
                start,
                end,
                summary: event.summary.clone(),
                description: event.description.clone(),
                recurring,
            });
        }
    };
    for event in events.iter().filter(|e| !e.cancelled) {
        let start = event.start.utc();
        if let Some(id) = event.recurrence_id {
            add(event, id, start, true);
            continue;
        }
        let recurring = event.rrule.is_some() || !event.rdates.is_empty();
        let mut dates = match &event.rrule {
            Some(rule) => repeats(&event.start, rule, to),
            None => vec![start],
        };
        dates.extend(event.rdates.iter().copied());
        dates.sort_unstable();
        dates.dedup();
        let gone = replaced.get(event.uid.as_str());
        for at in dates {
            if !event.exdates.contains(&at) && !gone.is_some_and(|g| g.contains(&at)) {
                add(event, at, at, recurring);
            }
        }
    }
    out.sort_by_key(|i| (i.start, i.end));
    out
}

/// Removes one occurrence from a CalDAV resource (one event, or a series with its changed dates).
/// None = nothing is left: delete the resource.
pub fn exclude_instance(text: &str, original_start: DateTime<Utc>, default_tz: Tz) -> Option<String> {
    let doc = parse(text, default_tz);
    let master = doc.events.iter().find(|e| e.recurrence_id.is_none());
    let mut lines = doc.lines.clone();
    let mut drop: Vec<RangeInclusive<usize>> =
        doc.events.iter().filter(|e| e.recurrence_id == Some(original_start)).map(|e| e.lines.clone()).collect();
    match master {
        Some(master) if master.rrule.is_none() && master.rdates.is_empty() => return None,
        Some(master) => {
            // Properties go before any nested component (RFC 5545)
            let at = master
                .lines
                .clone()
                .skip(1)
                .find(|&i| lines[i].starts_with("BEGIN:") || i == *master.lines.end())
                .expect("the end line at least");
            let exdate = master.start.property("EXDATE", original_start);
            // Insert after the removals so their line numbers stay right
            drop.sort_by_key(|r| *r.start());
            let removed_before: usize = drop.iter().filter(|r| *r.end() < at).map(|r| r.end() - r.start() + 1).sum();
            remove_ranges(&mut lines, drop);
            lines.insert(at - removed_before, exdate);
        }
        None => {
            if drop.len() == doc.events.len() {
                return None;
            }
            remove_ranges(&mut lines, drop);
        }
    }
    Some(fold(&lines))
}

/// Ends a series just before the occurrence at `original_start`. None = nothing is left: delete the resource.
pub fn end_series_before(text: &str, original_start: DateTime<Utc>, default_tz: Tz) -> Option<String> {
    let doc = parse(text, default_tz);
    let master = doc.events.iter().find(|e| e.recurrence_id.is_none())?;
    let rule = master.rrule.as_ref()?;
    if original_start <= master.start.utc() {
        return None;
    }
    // UNTIL is written like DTSTART: a day for whole days, otherwise UTC
    let until = match &master.start {
        When::Day(_, tz) => (original_start.with_timezone(tz).date_naive() - Duration::days(1)).format("%Y%m%d").to_string(),
        _ => utc_stamp(original_start - Duration::seconds(1)),
    };
    let new_rule = rule
        .split(';')
        .filter(|p| !p.starts_with("UNTIL=") && !p.starts_with("COUNT="))
        .map(str::to_string)
        .chain([format!("UNTIL={until}")])
        .collect::<Vec<_>>()
        .join(";");
    let mut lines = doc.lines.clone();
    for i in master.lines.clone() {
        if lines[i].starts_with("RRULE:") {
            lines[i] = format!("RRULE:{new_rule}");
        }
    }
    let later = doc.events.iter().filter(|e| e.recurrence_id.is_some_and(|id| id >= original_start)).map(|e| e.lines.clone());
    remove_ranges(&mut lines, later.collect());
    Some(fold(&lines))
}

/// What an imported event keeps: when it is and whose it is. Notes, places and guests may hold personal data.
const KEPT: [&str; 11] =
    ["UID", "DTSTAMP", "DTSTART", "DTEND", "DURATION", "RRULE", "RDATE", "EXDATE", "RECURRENCE-ID", "SUMMARY", "STATUS"];

/// One event, or a series with its changed dates, cut out of a larger file
pub struct Resource {
    pub uid: String,
    pub text: String,
    /// The titles it uses (a changed date may name someone else)
    pub titles: Vec<String>,
    /// Zone names that are not known, so its times were read in the committee's zone
    pub unknown_zones: Vec<String>,
}

fn tzid_of(line: &str) -> Option<String> {
    let (_, params, _) = property(line)?;
    params.into_iter().find(|(k, _)| k == "TZID").map(|(_, v)| v)
}

/// Cuts a whole calendar into the resources a CalDAV server would hold
pub fn split(text: &str, default_tz: Tz) -> Vec<Resource> {
    let doc = parse(text, default_tz);
    // the definitions of the zones, by name
    let mut zones: HashMap<String, RangeInclusive<usize>> = HashMap::new();
    let mut begin = None;
    for (i, line) in doc.lines.iter().enumerate() {
        if line == "BEGIN:VTIMEZONE" {
            begin = Some(i);
        } else if line == "END:VTIMEZONE"
            && let Some(begin) = begin.take()
            && let Some(name) = doc.lines[begin..i].iter().find_map(|l| l.strip_prefix("TZID:"))
        {
            zones.insert(name.to_string(), begin..=i);
        }
    }
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&VEvent>> = HashMap::new();
    for (n, event) in doc.events.iter().enumerate() {
        // the UID is what makes a second import replace the first
        let uid = match event.uid.trim() {
            "" => format!("import-{}-{n}@switchboardchat", utc_stamp(event.start.utc())),
            uid => uid.to_string(),
        };
        if !groups.contains_key(&uid) {
            order.push(uid.clone());
        }
        groups.entry(uid).or_default().push(event);
    }
    order
        .into_iter()
        .map(|uid| {
            let events = &groups[&uid];
            let mut kept: Vec<String> = Vec::new();
            let mut used: Vec<String> = Vec::new();
            for event in events {
                let mut depth = 0;
                kept.push("BEGIN:VEVENT".to_string());
                if event.uid.trim().is_empty() {
                    kept.push(format!("UID:{uid}"));
                }
                for line in &doc.lines[event.lines.start() + 1..*event.lines.end()] {
                    if line.starts_with("BEGIN:") {
                        depth += 1;
                    } else if line.starts_with("END:") {
                        depth -= 1;
                    } else if depth == 0 && property(line).is_some_and(|(name, _, _)| KEPT.contains(&name.as_str())) {
                        used.extend(tzid_of(line));
                        kept.push(line.clone());
                    }
                }
                kept.push("END:VEVENT".to_string());
            }
            used.sort();
            used.dedup();
            let mut lines: Vec<String> =
                ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Switchboarders//SwitchBoardChat//EN"].map(String::from).to_vec();
            for name in &used {
                if let Some(range) = zones.get(name) {
                    lines.extend_from_slice(&doc.lines[range.clone()]);
                }
            }
            lines.extend(kept);
            lines.push("END:VCALENDAR".to_string());
            Resource {
                titles: events.iter().map(|e| e.summary.clone()).collect(),
                unknown_zones: used.into_iter().filter(|name| zone(name).is_none()).collect(),
                text: fold(&lines),
                uid,
            }
        })
        .collect()
}

/// The resource once this occurrence (and with `Following` the later ones) is gone. None = delete it.
pub fn remove_occurrence(text: &str, original_start: DateTime<Utc>, scope: Scope, default_tz: Tz) -> Option<String> {
    let series = parse(text, default_tz).events.iter().any(|e| e.recurrence_id.is_none() && e.rrule.is_some());
    if scope == Scope::Following && series {
        end_series_before(text, original_start, default_tz)
    } else {
        exclude_instance(text, original_start, default_tz)
    }
}

fn remove_ranges(lines: &mut Vec<String>, mut ranges: Vec<RangeInclusive<usize>>) {
    ranges.sort_by_key(|r| *r.start());
    for range in ranges.into_iter().rev() {
        lines.drain(range);
    }
}

pub fn utc_stamp(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

fn local_stamp(t: NaiveDateTime) -> String {
    t.format("%Y%m%dT%H%M%S").to_string()
}

/// `name;TZID=…:` with the clock time of the zone. The hour that a clock change repeats cannot be told apart that
/// way, so its second occurrence is written in UTC.
pub fn zoned_stamp(name: &str, instant: DateTime<Utc>, tz: Tz) -> String {
    let local = instant.with_timezone(&tz).naive_local();
    if tz.from_local_datetime(&local).earliest().is_some_and(|first| first == instant) {
        format!("{name};TZID={}:{}", tz.name(), local_stamp(local))
    } else {
        format!("{name}:{}", utc_stamp(instant))
    }
}

fn offset_seconds(tz: Tz, at: DateTime<Utc>) -> i32 {
    tz.offset_from_utc_datetime(&at.naive_utc()).fix().local_minus_utc()
}

fn offset_text(seconds: i32) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    format!("{sign}{:02}{:02}", seconds.abs() / 3600, seconds.abs() / 60 % 60)
}

/// The zone definition a file with `TZID=` times must carry: the clock changes of the five years from `from`
/// (the last one stays in force for the years after)
pub fn vtimezone(tz: Tz, from: DateTime<Utc>) -> Vec<String> {
    let block = |kind: &str, local: NaiveDateTime, before: i32, after: i32| {
        vec![
            format!("BEGIN:{kind}"),
            format!("DTSTART:{}", local_stamp(local)),
            format!("TZOFFSETFROM:{}", offset_text(before)),
            format!("TZOFFSETTO:{}", offset_text(after)),
            format!("END:{kind}"),
        ]
    };
    let mut lines = vec!["BEGIN:VTIMEZONE".to_string(), format!("TZID:{}", tz.name())];
    let mut at = from - Duration::days(400);
    let first = offset_seconds(tz, at);
    lines.extend(block("STANDARD", at.with_timezone(&tz).naive_local(), first, first));
    let end = from + Duration::days(5 * 366);
    while at < end {
        let next = at + Duration::hours(1);
        let (before, after) = (offset_seconds(tz, at), offset_seconds(tz, next));
        if before != after {
            let kind = if after > before { "DAYLIGHT" } else { "STANDARD" };
            // Written in the clock time that was in force just before the change
            lines.extend(block(kind, next.naive_utc() + Duration::seconds(before.into()), before, after));
        }
        at = next;
    }
    lines.push("END:VTIMEZONE".to_string());
    lines
}

/// A file holding one new event, for CalDAV
pub fn new_event(uid: &str, title: &str, start: NaiveDateTime, end: NaiveDateTime, tz: Tz, rrule: Option<&str>, now: DateTime<Utc>) -> String {
    let mut lines: Vec<String> = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Switchboarders//SwitchBoardChat//EN"]
        .map(String::from)
        .to_vec();
    lines.extend(vtimezone(tz, local_to_utc(start, tz)));
    lines.extend([
        "BEGIN:VEVENT".to_string(),
        format!("UID:{uid}"),
        format!("DTSTAMP:{}", utc_stamp(now)),
        format!("DTSTART;TZID={}:{}", tz.name(), local_stamp(start)),
        format!("DTEND;TZID={}:{}", tz.name(), local_stamp(end)),
        format!("SUMMARY:{}", escape(title)),
    ]);
    lines.extend(rrule.map(|rule| format!("RRULE:{rule}")));
    lines.extend(["END:VEVENT".to_string(), "END:VCALENDAR".to_string()]);
    fold(&lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TZ: Tz = chrono_tz::America::Toronto;

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn calendar(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}END:VCALENDAR\r\n", events.replace('\n', "\r\n"))
    }

    fn starts(text: &str, from: &str, to: &str) -> Vec<String> {
        expand(&parse(text, TZ).events, utc(from), utc(to)).iter().map(|i| i.start.format("%m-%d %H:%M").to_string()).collect()
    }

    /// Like the committee calendars: a weekly series in Toronto time with one date removed and one moved
    const WEEKLY: &str = "BEGIN:VEVENT
UID:weekly-1
DTSTART;TZID=America/Toronto:20261026T130000
DTEND;TZID=America/Toronto:20261026T210000
RRULE:FREQ=WEEKLY;BYDAY=MO
EXDATE;TZID=America/Toronto:20261109T130000
SUMMARY:@alice
DESCRIPTION:note\\, with a comma
BEGIN:VALARM
ACTION:DISPLAY
DESCRIPTION:Reminder
END:VALARM
END:VEVENT
BEGIN:VEVENT
UID:weekly-1
RECURRENCE-ID;TZID=America/Toronto:20261116T130000
DTSTART;TZID=America/Toronto:20261117T090000
DTEND;TZID=America/Toronto:20261117T100000
SUMMARY:@alice
END:VEVENT
";

    #[test]
    fn a_weekly_series_keeps_its_clock_time_and_honours_exceptions() {
        let text = calendar(WEEKLY);
        // Daylight saving ends on November 1st: 13:00 Toronto moves from 17:00 to 18:00 UTC
        assert_eq!(starts(&text, "2026-10-20T00:00:00Z", "2026-11-25T00:00:00Z"), ["10-26 17:00", "11-02 18:00", "11-17 14:00", "11-23 18:00"]);
        let all = expand(&parse(&text, TZ).events, utc("2026-11-17T00:00:00Z"), utc("2026-11-18T00:00:00Z"));
        assert_eq!(all[0].original_start, utc("2026-11-16T18:00:00Z"));
        assert!(all[0].recurring);
        let first = expand(&parse(&text, TZ).events, utc("2026-10-26T00:00:00Z"), utc("2026-10-27T00:00:00Z"));
        assert_eq!(first[0].description, "note, with a comma");
        assert_eq!(first[0].end - first[0].start, Duration::hours(8));
    }

    #[test]
    fn daily_until_single_utc_and_whole_day_events() {
        let text = calendar(
            "BEGIN:VEVENT
UID:d
DTSTART;TZID=America/Toronto:20261101T090000
DURATION:PT1H30M
RRULE:FREQ=DAILY;UNTIL=20261104T045959Z
SUMMARY:@bob
END:VEVENT
BEGIN:VEVENT
UID:u
DTSTART:20261105T071500Z
DTEND:20261106T063000Z
SUMMARY:@carol
END:VEVENT
BEGIN:VEVENT
UID:w
DTSTART;VALUE=DATE:20261108
SUMMARY:@dan
END:VEVENT
BEGIN:VEVENT
UID:c
DTSTART:20261105T100000Z
DTEND:20261105T110000Z
STATUS:CANCELLED
SUMMARY:@eve
END:VEVENT
",
        );
        assert_eq!(starts(&text, "2026-11-01T00:00:00Z", "2026-11-30T00:00:00Z"), ["11-01 14:00", "11-02 14:00", "11-03 14:00", "11-05 07:15", "11-08 05:00"]);
    }

    #[test]
    fn an_until_written_as_a_day_is_accepted() {
        let text = calendar("BEGIN:VEVENT\nUID:d\nDTSTART;TZID=America/Toronto:20261101T090000\nDTEND;TZID=America/Toronto:20261101T100000\nRRULE:FREQ=DAILY;UNTIL=20261102\nSUMMARY:@bob\nEND:VEVENT\n");
        assert_eq!(starts(&text, "2026-10-01T00:00:00Z", "2026-12-01T00:00:00Z"), ["11-01 14:00", "11-02 14:00"]);
    }

    #[test]
    fn excluding_one_date_keeps_the_rest_of_the_file() {
        let text = calendar(WEEKLY);
        let edited = exclude_instance(&text, utc("2026-11-02T18:00:00Z"), TZ).unwrap();
        assert!(edited.contains("EXDATE;TZID=America/Toronto:20261102T130000\r\nBEGIN:VALARM"), "{edited}");
        assert!(edited.contains("DESCRIPTION:Reminder") && edited.contains("note\\, with a comma"));
        assert_eq!(starts(&edited, "2026-10-20T00:00:00Z", "2026-11-25T00:00:00Z"), ["10-26 17:00", "11-17 14:00", "11-23 18:00"]);
    }

    #[test]
    fn excluding_a_moved_date_removes_its_replacement() {
        let edited = exclude_instance(&calendar(WEEKLY), utc("2026-11-16T18:00:00Z"), TZ).unwrap();
        assert!(!edited.contains("RECURRENCE-ID"), "{edited}");
        assert_eq!(starts(&edited, "2026-11-10T00:00:00Z", "2026-11-25T00:00:00Z"), ["11-23 18:00"]);
    }

    #[test]
    fn ending_a_series_drops_that_date_and_the_following_ones() {
        let edited = end_series_before(&calendar(WEEKLY), utc("2026-11-16T18:00:00Z"), TZ).unwrap();
        assert!(edited.contains("RRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261116T175959Z"), "{edited}");
        assert!(!edited.contains("RECURRENCE-ID"));
        assert_eq!(starts(&edited, "2026-10-20T00:00:00Z", "2026-12-25T00:00:00Z"), ["10-26 17:00", "11-02 18:00"]);
    }

    #[test]
    fn nothing_left_means_delete() {
        let single = calendar("BEGIN:VEVENT\nUID:s\nDTSTART:20261105T100000Z\nDTEND:20261105T110000Z\nSUMMARY:@a\nEND:VEVENT\n");
        assert_eq!(exclude_instance(&single, utc("2026-11-05T10:00:00Z"), TZ), None);
        assert_eq!(end_series_before(&single, utc("2026-11-05T10:00:00Z"), TZ), None);
        // Ending a series at its first date leaves nothing
        assert_eq!(end_series_before(&calendar(WEEKLY), utc("2026-10-26T17:00:00Z"), TZ), None);
    }

    #[test]
    fn a_new_event_reads_back_with_its_zone_definition() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(9, 0, 0).unwrap();
        let text = new_event("uid-1", "@alice:example.org", start, start + Duration::hours(3), TZ, Some("FREQ=WEEKLY"), utc("2026-12-01T00:00:00Z"));
        assert!(text.contains("TZID:America/Toronto"));
        // 2027: clocks change on March 14 and November 7 at 02:00 local
        assert!(text.contains("BEGIN:DAYLIGHT\r\nDTSTART:20270314T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400"), "{text}");
        assert!(text.contains("BEGIN:STANDARD\r\nDTSTART:20271107T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500"), "{text}");
        assert!(text.lines().all(|l| l.len() <= 75));
        let events = parse(&text, TZ).events;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "@alice:example.org");
        assert_eq!(starts(&text, "2027-03-01T00:00:00Z", "2027-03-20T00:00:00Z"), ["03-01 14:00", "03-08 14:00", "03-15 13:00"]);
    }

    #[test]
    fn listed_dates_count_and_one_can_be_removed() {
        let text = calendar("BEGIN:VEVENT\nUID:r\nDTSTART:20261105T100000Z\nDTEND:20261105T110000Z\nRDATE:20261112T100000Z,20261120T100000Z\nSUMMARY:@a\nEND:VEVENT\n");
        assert_eq!(starts(&text, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z"), ["11-05 10:00", "11-12 10:00", "11-20 10:00"]);
        let edited = remove_occurrence(&text, utc("2026-11-12T10:00:00Z"), Scope::One, TZ).unwrap();
        assert_eq!(starts(&edited, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z"), ["11-05 10:00", "11-20 10:00"]);
    }

    #[test]
    fn a_whole_calendar_splits_into_one_resource_per_series_without_the_private_details() {
        let text = calendar(&format!(
            "BEGIN:VTIMEZONE\nTZID:Eastern Standard Time\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nEND:STANDARD\nEND:VTIMEZONE\n{WEEKLY}BEGIN:VEVENT\nUID:outlook\nDTSTART;TZID=Eastern Standard Time:20261105T090000\nDTEND;TZID=Eastern Standard Time:20261105T100000\nSUMMARY:@bob\nLOCATION:somewhere private\nATTENDEE:mailto:person@example.org\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART;TZID=Somewhere Odd:20261106T090000\nDTEND;TZID=Somewhere Odd:20261106T100000\nSUMMARY:@carol\nEND:VEVENT\n"
        ));
        let resources = split(&text, chrono_tz::America::Vancouver);
        assert_eq!(resources.iter().map(|r| r.uid.starts_with("import-")).collect::<Vec<_>>(), [false, false, true]);
        let weekly = &resources[0];
        assert_eq!(weekly.titles, ["@alice", "@alice"]);
        assert!(!weekly.text.contains("DESCRIPTION") && !weekly.text.contains("VALARM"), "{}", weekly.text);
        assert_eq!(starts(&weekly.text, "2026-10-20T00:00:00Z", "2026-11-25T00:00:00Z"), starts(&calendar(WEEKLY), "2026-10-20T00:00:00Z", "2026-11-25T00:00:00Z"));
        let outlook = &resources[1];
        assert!(outlook.text.contains("BEGIN:VTIMEZONE") && !outlook.text.contains("private") && !outlook.text.contains("example.org"));
        // 09:00 Eastern, whatever the committee's zone
        assert_eq!(starts(&outlook.text, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z"), ["11-05 14:00"]);
        assert!(outlook.unknown_zones.is_empty());
        assert_eq!(resources[2].unknown_zones, ["Somewhere Odd"]);
        assert!(resources[2].text.contains(&format!("UID:{}", resources[2].uid)));
    }

    #[test]
    fn long_lines_fold_and_unfold_without_cutting_characters() {
        let long = format!("SUMMARY:{}", "é".repeat(100));
        let folded = fold(std::slice::from_ref(&long));
        assert!(folded.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(unfold(&folded), [long]);
    }
}
