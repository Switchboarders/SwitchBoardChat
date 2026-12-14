//! The committee calendar, whatever hosts it. Four operations are enough for self-scheduling: list the
//! occurrences, create a shift (once or weekly), remove one occurrence, remove one and all the following.

pub mod caldav;
pub mod google;
pub mod ical;
pub mod local;
pub mod outlook;

use std::time::Duration as StdDuration;

use anyhow::{Result, anyhow};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Tz;
use matrix_sdk::reqwest;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schedule::rules::{Interval, local_to_utc};

/// One occurrence of an event
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// Identifies this occurrence for the provider
    pub id: String,
    /// Set when it belongs to a repeating series
    pub series: Option<String>,
    /// The slot of the series it fills (its start, unless it was moved)
    pub original_start: DateTime<Utc>,
    pub title: String,
    pub description: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

/// The occurrences of one stored iCalendar resource (an event, or a series with its changed dates) that
/// overlap [from, to). `resource` names it for `remove`.
pub(crate) fn occurrences_of(resource: &str, text: &str, from: DateTime<Utc>, to: DateTime<Utc>, tz: Tz) -> Vec<Occurrence> {
    ical::expand(&ical::parse(text, tz).events, from, to)
        .into_iter()
        .map(|instance| Occurrence {
            id: format!("{resource}|{}", instance.original_start.timestamp()),
            series: instance.recurring.then(|| resource.to_string()),
            original_start: instance.original_start,
            title: instance.summary,
            description: instance.description,
            start: instance.start,
            end: instance.end,
        })
        .collect()
}

impl Occurrence {
    pub fn interval(&self) -> Interval {
        Interval::new(self.start, self.end)
    }
}

/// A shift to write. Times are wall-clock times of the committee's zone, so a weekly shift keeps its time
/// across daylight saving changes.
#[derive(Clone, Debug)]
pub struct NewShift {
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub tz: Tz,
    pub weekly: bool,
    /// Last day a repeat may start; None = no end
    pub until: Option<NaiveDate>,
}

impl NewShift {
    /// The end of the last repeat day, as an instant
    pub fn until_utc(&self) -> Option<DateTime<Utc>> {
        let day = self.until?.and_hms_opt(23, 59, 59)?;
        Some(local_to_utc(day, self.tz))
    }

    pub fn rrule(&self) -> Option<String> {
        self.weekly.then(|| match self.until_utc() {
            Some(until) => format!("FREQ=WEEKLY;UNTIL={}", ical::utc_stamp(until)),
            None => "FREQ=WEEKLY".to_string(),
        })
    }

    /// Every slot this shift takes up to `horizon`
    pub fn intervals(&self, horizon: DateTime<Utc>) -> Vec<Interval> {
        let mut out = Vec::new();
        for week in 0.. {
            let shift = Duration::weeks(week);
            let (start, end) = (self.start + shift, self.end + shift);
            let interval = Interval::new(local_to_utc(start, self.tz), local_to_utc(end, self.tz));
            if week > 0 && (!self.weekly || interval.start > horizon || self.until.is_some_and(|u| start.date() > u)) {
                break;
            }
            out.push(interval);
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    One,
    Following,
}

/// How a line's calendar is reached. Stored sealed in the database (it holds passwords and tokens).
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "provider", rename_all = "lowercase")]
pub enum Connection {
    Google { calendar_id: String },
    Outlook { calendar_id: String, refresh_token: String },
    CalDav { url: String, username: String, password: String },
    /// Kept by the bridge itself, in its database
    Builtin,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.provider())
    }
}

impl Connection {
    pub fn provider(&self) -> &'static str {
        match self {
            Connection::Google { .. } => "Google",
            Connection::Outlook { .. } => "Outlook",
            Connection::CalDav { .. } => "CalDAV",
            Connection::Builtin => "built-in",
        }
    }

    pub fn open(&self, line: u64, tz: Tz) -> Result<Calendar> {
        Ok(match self {
            Connection::Google { calendar_id } => Calendar::Google(google::Google::new(calendar_id, tz)?),
            Connection::Outlook { calendar_id, refresh_token } => {
                Calendar::Outlook(outlook::Outlook::new(line, calendar_id, refresh_token, tz)?)
            }
            Connection::CalDav { url, username, password } => Calendar::CalDav(caldav::CalDav::new(url, username, password, tz)?),
            Connection::Builtin => Calendar::Local(local::Local::new(crate::db_manager::DbManager::new(), line, tz)),
        })
    }
}

pub enum Calendar {
    Google(google::Google),
    Outlook(outlook::Outlook),
    CalDav(caldav::CalDav),
    Local(local::Local),
    #[cfg(test)]
    Memory(memory::Memory),
}

impl Calendar {
    /// Every occurrence overlapping [from, to)
    pub async fn list(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Occurrence>> {
        match self {
            Calendar::Google(c) => c.list(from, to).await,
            Calendar::Outlook(c) => c.list(from, to).await,
            Calendar::CalDav(c) => c.list(from, to).await,
            Calendar::Local(c) => c.list(from, to),
            #[cfg(test)]
            Calendar::Memory(c) => Ok(c.list(from, to)),
        }
    }

    pub async fn create(&self, shift: &NewShift) -> Result<()> {
        match self {
            Calendar::Google(c) => c.create(shift).await,
            Calendar::Outlook(c) => c.create(shift).await,
            Calendar::CalDav(c) => c.create(shift).await,
            Calendar::Local(c) => c.create(shift),
            #[cfg(test)]
            Calendar::Memory(c) => c.create(shift),
        }
    }

    pub async fn remove(&self, occurrence: &Occurrence, scope: Scope) -> Result<()> {
        match self {
            Calendar::Google(c) => c.remove(occurrence, scope).await,
            Calendar::Outlook(c) => c.remove(occurrence, scope).await,
            Calendar::CalDav(c) => c.remove(occurrence, scope).await,
            Calendar::Local(c) => c.remove(occurrence, scope),
            #[cfg(test)]
            Calendar::Memory(c) => {
                c.remove(occurrence, scope);
                Ok(())
            }
        }
    }
}

pub(crate) fn http() -> &'static reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .connect_timeout(StdDuration::from_secs(10))
            .timeout(StdDuration::from_secs(20))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    });
    &CLIENT
}

/// Whether an address a server sent leads to that same server. Not `Url::origin`, which a crafted `blob:`
/// address can overflow (RUSTSEC-2026-0650 and friends).
pub(crate) fn same_server(a: &url::Url, b: &url::Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port_or_known_default() == b.port_or_known_default()
}

/// Sends a request; the error text never carries the address (it may name a private calendar)
pub(crate) async fn send(request: reqwest::RequestBuilder, what: &str) -> Result<reqwest::Response> {
    request.send().await.map_err(|err| anyhow!("{what}: {}", err.without_url()))
}

/// Sends a request and reads a JSON answer; any status other than 2xx is an error
pub(crate) async fn send_json(request: reqwest::RequestBuilder, what: &str) -> Result<Value> {
    let response = send(request, what).await?;
    let status = response.status();
    let text = response.text().await.map_err(|err| anyhow!("{what}: {}", err.without_url()))?;
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let reason = json["error"]["message"].as_str().or_else(|| json["error_description"].as_str()).unwrap_or_default();
        return Err(anyhow!("{what}: HTTP {status} {reason}"));
    }
    Ok(json)
}

/// A JSON request body (the bundled HTTP client has no JSON helper)
pub(crate) fn with_json(request: reqwest::RequestBuilder, body: &Value) -> reqwest::RequestBuilder {
    request.header("Content-Type", "application/json").body(body.to_string())
}

/// A form request body, as token endpoints want it
pub(crate) fn with_form(request: reqwest::RequestBuilder, fields: &[(&str, &str)]) -> reqwest::RequestBuilder {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
    request.header("Content-Type", "application/x-www-form-urlencoded").body(body)
}

#[cfg(test)]
pub mod memory {
    //! A calendar kept in memory, to test the scheduling rules without any provider

    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    pub struct Memory {
        pub events: Arc<Mutex<Vec<Occurrence>>>,
    }

    impl Memory {
        pub fn add(&self, title: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Occurrence {
            let mut events = self.events.lock().unwrap();
            let occurrence = Occurrence {
                id: format!("e{}", events.len()),
                series: None,
                original_start: start,
                title: title.into(),
                description: String::new(),
                start,
                end,
            };
            events.push(occurrence.clone());
            occurrence
        }

        pub fn list(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Occurrence> {
            let mut out: Vec<_> = self.events.lock().unwrap().iter().filter(|o| o.start < to && o.end > from).cloned().collect();
            out.sort_by_key(|o| o.start);
            out
        }

        pub fn create(&self, shift: &NewShift) -> Result<()> {
            let first = local_to_utc(shift.start, shift.tz);
            let mut events = self.events.lock().unwrap();
            let series = shift.weekly.then(|| format!("s{}", events.len()));
            for slot in shift.intervals(first + Duration::weeks(10)) {
                let id = format!("e{}-{}", events.len(), slot.start.timestamp());
                events.push(Occurrence {
                    id,
                    series: series.clone(),
                    original_start: slot.start,
                    title: shift.title.clone(),
                    description: String::new(),
                    start: slot.start,
                    end: slot.end,
                });
            }
            Ok(())
        }

        pub fn remove(&self, occurrence: &Occurrence, scope: Scope) {
            self.events.lock().unwrap().retain(|o| {
                let following = scope == Scope::Following
                    && occurrence.series.is_some()
                    && o.series == occurrence.series
                    && o.original_start >= occurrence.original_start;
                o.id != occurrence.id && !following
            });
        }
    }
}

#[cfg(test)]
pub mod mock {
    //! A local server that gives prepared answers and records what a provider connector asked

    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::{HeaderMap, Method, StatusCode, Uri, header};

    #[derive(Clone, Default)]
    pub struct Seen {
        /// "METHOD /path?query "
        pub line: String,
        pub authorization: String,
        pub if_match: String,
        pub body: String,
    }

    pub struct Mock {
        pub url: String,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Mock {
        /// The answers are given in order; after the last one every request gets a 500
        pub async fn start(answers: Vec<(u16, String)>) -> Self {
            let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
            let answers = Arc::new(Mutex::new(answers.into_iter()));
            let record = seen.clone();
            let app = Router::new().fallback(move |method: Method, uri: Uri, headers: HeaderMap, body: String| {
                let (record, answers) = (record.clone(), answers.clone());
                async move {
                    let text = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
                    record.lock().unwrap().push(Seen {
                        line: format!("{method} {uri} "),
                        authorization: text(header::AUTHORIZATION),
                        if_match: text(header::IF_MATCH),
                        body,
                    });
                    let (status, answer) = answers.lock().unwrap().next().unwrap_or((500, String::new()));
                    (StatusCode::from_u16(status).unwrap(), [(header::ETAG, "\"etag-1\"")], answer)
                }
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            Self { url, seen }
        }

        pub fn requests(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shift(weekly: bool, until: Option<&str>) -> NewShift {
        let start = NaiveDateTime::parse_from_str("2026-10-26 13:00", "%Y-%m-%d %H:%M").unwrap();
        NewShift {
            title: "@a:b".into(),
            start,
            end: start + Duration::hours(2),
            tz: chrono_tz::America::Toronto,
            weekly,
            until: until.map(|u| u.parse().unwrap()),
        }
    }

    #[test]
    fn weekly_slots_stop_at_the_end_date_and_follow_the_clock() {
        let horizon = "2027-01-01T00:00:00Z".parse().unwrap();
        assert_eq!(shift(false, None).intervals(horizon).len(), 1);
        let slots = shift(true, Some("2026-11-09")).intervals(horizon);
        let starts: Vec<String> = slots.iter().map(|s| s.start.format("%m-%d %H:%M").to_string()).collect();
        assert_eq!(starts, ["10-26 17:00", "11-02 18:00", "11-09 18:00"]);
        assert_eq!(shift(true, Some("2026-11-09")).rrule().unwrap(), "FREQ=WEEKLY;UNTIL=20261110T045959Z");
        assert_eq!(shift(true, None).rrule().unwrap(), "FREQ=WEEKLY");
        assert_eq!(shift(false, None).rrule(), None);
    }

    #[test]
    fn a_connection_never_prints_its_secrets() {
        let caldav = Connection::CalDav { url: "https://cal.example.org/c/".into(), username: "u".into(), password: "not-a-real-password".into() };
        assert_eq!(format!("{caldav:?}"), "CalDAV");
    }
}
