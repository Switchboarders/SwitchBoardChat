//! A line's calendar as an ICS address SwitchBoard can read in place of the provider's. SwitchBoard cannot read
//! CalDAV for the chat calendar, and providers' own addresses may show changes late.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use tracing::{error, warn};

use super::calendar::Occurrence;
use super::calendar::ical::{escape, fold, utc_stamp, vtimezone, zoned_stamp};
use super::web::{BAD_TOKENS, caller_address};
use super::{service, timezone};
use crate::api::own_server_name;
use crate::crypto::hash_token;
use crate::db_manager::DbManager;
use crate::web_chat::ViaProxy;
use crate::web_server::AppState;

pub const PAST_DAYS: i64 = 7;
pub const NEXT_DAYS: i64 = 60;

/// Repeats are written out one by one, so the reader needs no repeat rules. Times are the zone's clock times, not
/// UTC: some calendar programs (Merkuro) show a UTC time as if it were local. An old placeholder is always there:
/// SwitchBoard keeps its previous copy of a calendar that has no event at all.
pub fn to_ics(events: &[Occurrence], tz: Tz, now: DateTime<Utc>) -> String {
    let mut lines: Vec<String> = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Switchboarders//SwitchBoardChat//EN"]
        .map(String::from)
        .to_vec();
    lines.push(format!("X-WR-TIMEZONE:{}", tz.name()));
    lines.extend(vtimezone(tz, now - Duration::days(PAST_DAYS)));
    let mut add = |uid: &str, start: String, end: String, title: &str, description: &str| {
        lines.extend([
            "BEGIN:VEVENT".to_string(),
            format!("UID:{uid}@switchboardchat"),
            format!("DTSTAMP:{}", utc_stamp(now)),
            start,
            end,
            format!("SUMMARY:{}", escape(title)),
        ]);
        if !description.is_empty() {
            lines.push(format!("DESCRIPTION:{}", escape(description)));
        }
        lines.push("END:VEVENT".to_string());
    };
    let old = DateTime::from_timestamp(946_684_800, 0).expect("2000-01-01");
    let placeholder_end = utc_stamp(old + Duration::minutes(1));
    add("placeholder", format!("DTSTART:{}", utc_stamp(old)), format!("DTEND:{placeholder_end}"), "SwitchBoardChat", "");
    for event in events {
        let (start, end) = (zoned_stamp("DTSTART", event.start, tz), zoned_stamp("DTEND", event.end, tz));
        add(&hash_token(&event.id), start, end, &event.title, &event.description);
    }
    lines.push("END:VCALENDAR".to_string());
    fold(&lines)
}

pub async fn feed(
    State(app): State<Arc<AppState>>,
    Path(token): Path<String>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
) -> Response {
    let ip = caller_address(&headers, addr, via_proxy);
    let attempt = Instant::now();
    if BAD_TOKENS.blocked(ip, attempt) {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    let token = token.strip_suffix(".ics").unwrap_or(&token);
    let line = match DbManager::new().schedule_line_of_feed(&hash_token(token)) {
        Ok(Some(line)) => line,
        Ok(None) => {
            BAD_TOKENS.note_failure(ip, attempt);
            return StatusCode::NOT_FOUND.into_response();
        }
        Err(err) => {
            error!("Schedule feed: database error: {err}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let now = Utc::now();
    let events = match service::open_calendar(line) {
        Ok(calendar) => calendar.list(now - Duration::days(PAST_DAYS), now + Duration::days(NEXT_DAYS)).await,
        Err(err) => Err(err),
    };
    match events.and_then(|events| service::counted(line, events, &own_server_name(&app.client))) {
        Ok(events) => (
            [
                (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
                // otherwise a saved copy is named after the secret part of the address
                (header::CONTENT_DISPOSITION, "inline; filename=\"switchboard-chat.ics\""),
            ],
            to_ics(&events, timezone(), now),
        )
            .into_response(),
        // Never an empty calendar: SwitchBoard falls back to its copy on an error
        Err(err) => {
            warn!("Schedule feed: the calendar of line {line} could not be read: {err}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::calendar::ical;

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn the_feed_reads_back_as_the_same_shifts() {
        let tz = chrono_tz::America::Toronto;
        let shift = |id: &str, title: &str| Occurrence {
            id: id.into(),
            series: None,
            original_start: utc("2026-12-15T14:00:00Z"),
            title: title.into(),
            description: "a, b; c".into(),
            start: utc("2026-12-15T14:00:00Z"),
            end: utc("2026-12-15T17:00:00Z"),
        };
        let text = to_ics(&[shift("1", "@alice:example.org"), shift("2", "@bob")], tz, utc("2026-12-14T00:00:00Z"));
        assert!(text.contains("X-WR-TIMEZONE:America/Toronto\r\n"));
        let events = ical::parse(&text, tz).events;
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].summary, "@alice:example.org");
        assert_eq!(events[1].description, "a, b; c");
        assert_eq!(events[1].start.utc(), utc("2026-12-15T14:00:00Z"));
        assert_ne!(events[1].uid, events[2].uid);
    }

    #[test]
    fn times_are_written_as_clock_times_of_the_zone() {
        let tz = chrono_tz::America::Toronto;
        let at = |start: &str, end: &str| Occurrence {
            id: start.into(),
            series: None,
            original_start: utc(start),
            title: "@alice".into(),
            description: String::new(),
            start: utc(start),
            end: utc(end),
        };
        // an evening shift, which in UTC is on the next day, and the two 1:30 of the night the clocks go back
        let shifts = [
            at("2026-12-16T02:00:00Z", "2026-12-16T03:00:00Z"),
            at("2026-11-01T05:30:00Z", "2026-11-01T06:30:00Z"),
        ];
        let text = to_ics(&shifts, tz, utc("2026-10-30T00:00:00Z"));
        assert!(text.contains("DTSTART;TZID=America/Toronto:20261215T210000\r\nDTEND;TZID=America/Toronto:20261215T220000"), "{text}");
        assert!(text.contains("DTSTART;TZID=America/Toronto:20261101T013000\r\nDTEND:20261101T063000Z"), "{text}");
        assert!(text.contains("BEGIN:VTIMEZONE\r\nTZID:America/Toronto"));
        let events = ical::parse(&text, tz).events;
        for (event, shift) in events[1..].iter().zip(&shifts) {
            assert_eq!(event.start.utc(), shift.start);
        }
    }

    #[test]
    fn an_empty_calendar_still_has_one_old_event() {
        let text = to_ics(&[], chrono_tz::America::Toronto, utc("2026-12-14T00:00:00Z"));
        assert!(text.contains("BEGIN:VEVENT") && text.contains("DTSTART:20000101T000000Z"));
    }
}
