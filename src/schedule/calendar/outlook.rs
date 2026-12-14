//! Outlook / Microsoft 365 through Microsoft Graph. The calendar's owner signs in once with a device code
//! (`schedule-connect`); the bridge then keeps the refresh token, which Microsoft replaces as it is used.

use std::collections::HashMap;
use std::env;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration as StdDuration, Instant};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Utc};
use chrono_tz::Tz;
use matrix_sdk::reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use tracing::{error, info};
use url::Url;

use super::{Connection, NewShift, Occurrence, Scope, http, same_server, send, send_json, with_form, with_json};
use crate::schedule::rules::local_to_utc;

const API: &str = "https://graph.microsoft.com/v1.0";
const LOGIN: &str = "https://login.microsoftonline.com";
const SCOPES: &str = "offline_access https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/Calendars.ReadWrite.Shared";

/// The application registered in Microsoft Entra: `MS_GRAPH_CLIENT_ID`, and `MS_GRAPH_TENANT`
/// (default "common"; a single-organization app needs its tenant id or domain)
pub struct App {
    login: String,
    client_id: String,
    tenant: String,
}

impl App {
    pub fn from_env() -> Result<Self> {
        let client_id = env::var("MS_GRAPH_CLIENT_ID").ok().filter(|v| !v.trim().is_empty()).context("MS_GRAPH_CLIENT_ID is not set")?;
        let tenant = env::var("MS_GRAPH_TENANT").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "common".into());
        Ok(Self { login: LOGIN.into(), client_id: client_id.trim().into(), tenant: tenant.trim().into() })
    }

    fn endpoint(&self, name: &str) -> String {
        format!("{}/{}/oauth2/v2.0/{name}", self.login, self.tenant)
    }

    async fn refresh(&self, refresh_token: &str) -> Result<Value> {
        let request = with_form(
            http().post(self.endpoint("token")),
            &[("grant_type", "refresh_token"), ("client_id", &self.client_id), ("refresh_token", refresh_token), ("scope", SCOPES)],
        );
        send_json(request, "Microsoft sign-in").await
    }

    /// Signs a person in with a device code: `show` receives the instructions, then this waits.
    /// Returns (access token, refresh token).
    pub async fn device_login(&self, show: impl Fn(&str)) -> Result<(String, String)> {
        let request = with_form(http().post(self.endpoint("devicecode")), &[("client_id", &self.client_id), ("scope", SCOPES)]);
        let code = send_json(request, "Microsoft device code").await?;
        show(code["message"].as_str().context("Microsoft device code: no instructions")?);
        let device_code = code["device_code"].as_str().context("Microsoft device code: no code")?;
        let mut interval = code["interval"].as_u64().unwrap_or(5);
        let deadline = Instant::now() + StdDuration::from_secs(code["expires_in"].as_u64().unwrap_or(900));
        while Instant::now() < deadline {
            tokio::time::sleep(StdDuration::from_secs(interval)).await;
            let request = with_form(
                http().post(self.endpoint("token")),
                &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("client_id", &self.client_id), ("device_code", device_code)],
            );
            let response = send(request, "Microsoft sign-in").await?;
            let text = response.text().await.map_err(|err| anyhow!("Microsoft sign-in: {}", err.without_url()))?;
            let answer: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if let (Some(access), Some(refresh)) = (answer["access_token"].as_str(), answer["refresh_token"].as_str()) {
                return Ok((access.to_string(), refresh.to_string()));
            }
            match answer["error"].as_str() {
                Some("authorization_pending") => {}
                Some("slow_down") => interval += 5,
                _ => return Err(anyhow!("Microsoft sign-in refused: {}", answer["error_description"].as_str().unwrap_or("no reason given"))),
            }
        }
        Err(anyhow!("Microsoft sign-in: the code expired"))
    }
}

/// Access tokens per (line, calendar): (token, renew after)
static TOKENS: LazyLock<Mutex<HashMap<(u64, String), (String, Instant)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// Two refreshes at once would each invalidate the other's refresh token
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

enum Auth {
    Refresh { app: App, line: u64, refresh_token: String },
    #[cfg(test)]
    Fixed(String),
}

pub struct Outlook {
    api: String,
    calendar_id: String,
    tz: Tz,
    auth: Auth,
}

/// The refresh token stored for a line's calendar right now (another request may have just replaced it)
fn stored_refresh_token(line: u64, calendar_id: &str) -> Option<String> {
    match crate::db_manager::DbManager::new().get_schedule_connection(line) {
        Ok(Some((Connection::Outlook { calendar_id: id, refresh_token }, _))) if id == calendar_id => Some(refresh_token),
        _ => None,
    }
}

impl Auth {
    async fn token(&self, calendar_id: &str) -> Result<String> {
        let (app, line, refresh_token) = match self {
            Auth::Refresh { app, line, refresh_token } => (app, *line, refresh_token),
            #[cfg(test)]
            Auth::Fixed(token) => return Ok(token.clone()),
        };
        let key = (line, calendar_id.to_string());
        let cached = || {
            let tokens = TOKENS.lock().unwrap_or_else(|e| e.into_inner());
            tokens.get(&key).filter(|(_, until)| Instant::now() < *until).map(|(token, _)| token.clone())
        };
        if let Some(token) = cached() {
            return Ok(token);
        }
        let _one_at_a_time = REFRESH.lock().await;
        if let Some(token) = cached() {
            return Ok(token);
        }
        let current = stored_refresh_token(line, calendar_id).unwrap_or_else(|| refresh_token.clone());
        let answer = app.refresh(&current).await?;
        let token = answer["access_token"].as_str().context("Microsoft sign-in: no token")?.to_string();
        if let Some(renewed) = answer["refresh_token"].as_str() {
            let connection = Connection::Outlook { calendar_id: calendar_id.to_string(), refresh_token: renewed.to_string() };
            match crate::db_manager::DbManager::new().update_schedule_connection(line, &connection) {
                Ok(()) => info!("Schedule: Microsoft sign-in of line {line} renewed"),
                Err(err) => error!("Schedule: the renewed Microsoft sign-in of line {line} could not be saved: {err}"),
            }
        }
        let lifetime = answer["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
        TOKENS.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (token.clone(), Instant::now() + StdDuration::from_secs(lifetime)));
        Ok(token)
    }
}

/// `{"dateTime": "2026-12-14T14:00:00.0000000", "timeZone": "UTC"}` (asked with `Prefer`)
fn utc_time(value: &Value) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(value["dateTime"].as_str()?, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|t| t.and_utc())
}

fn occurrence(item: &Value, tz: Tz) -> Option<Occurrence> {
    if item["isCancelled"] == true {
        return None;
    }
    let (mut start, mut end) = (utc_time(&item["start"])?, utc_time(&item["end"])?);
    if item["isAllDay"] == true {
        // A whole day comes as midnight to midnight whatever the zone: it means the committee's days
        let midnight = |t: DateTime<Utc>| local_to_utc(t.date_naive().and_time(Default::default()), tz);
        (start, end) = (midnight(start), midnight(end));
    }
    let original = item["originalStart"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok());
    Some(Occurrence {
        id: item["id"].as_str()?.to_string(),
        series: item["seriesMasterId"].as_str().map(str::to_string),
        original_start: original.map_or(start, |t| t.with_timezone(&Utc)),
        title: item["subject"].as_str().unwrap_or_default().to_string(),
        description: item["bodyPreview"].as_str().unwrap_or_default().to_string(),
        start,
        end,
    })
}

fn weekday_name(day: NaiveDate) -> &'static str {
    ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"][day.weekday().num_days_from_monday() as usize]
}

/// The calendars the signed-in person can write to: (id, name)
pub async fn writable_calendars(access_token: &str) -> Result<Vec<(String, String)>> {
    let request = http().get(format!("{API}/me/calendars?$top=100&$select=id,name,canEdit")).bearer_auth(access_token);
    let answer = send_json(request, "Microsoft calendars").await?;
    Ok(answer["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["canEdit"] == true)
        .filter_map(|c| Some((c["id"].as_str()?.to_string(), c["name"].as_str().unwrap_or("?").to_string())))
        .collect())
}

impl Outlook {
    pub fn new(line: u64, calendar_id: &str, refresh_token: &str, tz: Tz) -> Result<Self> {
        Ok(Self {
            api: API.into(),
            calendar_id: calendar_id.into(),
            tz,
            auth: Auth::Refresh { app: App::from_env()?, line, refresh_token: refresh_token.into() },
        })
    }

    fn url(&self, segments: &[&str]) -> Result<Url> {
        let mut url = Url::parse(&self.api)?;
        url.path_segments_mut().map_err(|_| anyhow!("bad API address"))?.extend(segments);
        Ok(url)
    }

    async fn request(&self, method: Method, url: Url) -> Result<RequestBuilder> {
        let token = self.auth.token(&self.calendar_id).await?;
        Ok(http().request(method, url).bearer_auth(token))
    }

    pub async fn list(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Occurrence>> {
        let mut url = self.url(&["me", "calendars", &self.calendar_id, "calendarView"])?;
        url.query_pairs_mut()
            .append_pair("startDateTime", &from.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .append_pair("endDateTime", &to.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .append_pair("$top", "500")
            .append_pair("$select", "id,subject,bodyPreview,start,end,seriesMasterId,originalStart,isCancelled,isAllDay");
        let api = Url::parse(&self.api)?;
        let mut out = Vec::new();
        for _ in 0..40 {
            let request = self.request(Method::GET, url).await?.header("Prefer", "outlook.timezone=\"UTC\"");
            let answer = send_json(request, "Outlook list").await?;
            out.extend(answer["value"].as_array().into_iter().flatten().filter_map(|item| occurrence(item, self.tz)));
            let Some(next) = answer["@odata.nextLink"].as_str() else {
                return Ok(out);
            };
            url = Url::parse(next)?;
            // the token only goes to Microsoft
            if !same_server(&url, &api) {
                return Err(anyhow!("Outlook list: unexpected next page address"));
            }
        }
        Err(anyhow!("Outlook list: too many pages"))
    }

    pub async fn create(&self, shift: &NewShift) -> Result<()> {
        let time = |t: NaiveDateTime| json!({ "dateTime": t.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": shift.tz.name() });
        let mut body = json!({ "subject": shift.title, "start": time(shift.start), "end": time(shift.end) });
        if shift.weekly {
            let day = shift.start.date();
            let mut range = json!({ "type": "noEnd", "startDate": day.to_string(), "recurrenceTimeZone": shift.tz.name() });
            if let Some(until) = shift.until {
                range["type"] = json!("endDate");
                range["endDate"] = json!(until.to_string());
            }
            body["recurrence"] = json!({
                "pattern": { "type": "weekly", "interval": 1, "daysOfWeek": [weekday_name(day)], "firstDayOfWeek": "sunday" },
                "range": range,
            });
        }
        let url = self.url(&["me", "calendars", &self.calendar_id, "events"])?;
        send_json(with_json(self.request(Method::POST, url).await?, &body), "Outlook create").await?;
        Ok(())
    }

    /// Through its calendar: in one shared with the account, the event is not among the account's own
    fn event_url(&self, event: &str) -> Result<Url> {
        self.url(&["me", "calendars", &self.calendar_id, "events", event])
    }

    async fn delete(&self, event: &str) -> Result<()> {
        let url = self.event_url(event)?;
        let response = send(self.request(Method::DELETE, url).await?, "Outlook delete").await?;
        match response.status().as_u16() {
            200..=299 | 404 => Ok(()),
            status => Err(anyhow!("Outlook delete: HTTP {status}")),
        }
    }

    pub async fn remove(&self, occurrence: &Occurrence, scope: Scope) -> Result<()> {
        let series = match (&occurrence.series, scope) {
            (Some(series), Scope::Following) => series,
            _ => return self.delete(&occurrence.id).await,
        };
        let mut url = self.event_url(series)?;
        url.query_pairs_mut().append_pair("$select", "recurrence");
        let master = send_json(self.request(Method::GET, url).await?, "Outlook series").await?;
        let mut recurrence = master["recurrence"].clone();
        let first: NaiveDate = recurrence["range"]["startDate"].as_str().and_then(|d| d.parse().ok()).context("Outlook series: not a repeating event")?;
        let last = occurrence.original_start.with_timezone(&self.tz).date_naive() - Duration::days(1);
        if last < first {
            return self.delete(series).await;
        }
        recurrence["range"]["type"] = json!("endDate");
        recurrence["range"]["endDate"] = json!(last.to_string());
        if let Some(range) = recurrence["range"].as_object_mut() {
            range.remove("numberOfOccurrences");
        }
        let url = self.event_url(series)?;
        let body = json!({ "recurrence": recurrence });
        send_json(with_json(self.request(Method::PATCH, url).await?, &body), "Outlook end series").await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::calendar::mock::Mock;

    const TZ: Tz = chrono_tz::America::Toronto;

    fn outlook(mock: &Mock) -> Outlook {
        Outlook { api: mock.url.clone(), calendar_id: "CAL=1".into(), tz: TZ, auth: Auth::Fixed("test-token".into()) }
    }

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[tokio::test]
    async fn lists_occurrences_and_whole_days() {
        let time = |t: &str| json!({ "dateTime": format!("{t}.0000000"), "timeZone": "UTC" });
        let mock = Mock::start(vec![(
            200,
            json!({ "value": [
                { "id": "o1", "seriesMasterId": "m", "subject": "@alice", "start": time("2026-12-14T14:00:00"), "end": time("2026-12-14T17:00:00") },
                { "id": "d", "subject": "@bob", "isAllDay": true, "start": time("2026-12-15T00:00:00"), "end": time("2026-12-16T00:00:00") },
                { "id": "x", "isCancelled": true, "start": time("2026-12-15T00:00:00"), "end": time("2026-12-16T00:00:00") }
            ] })
            .to_string(),
        )])
        .await;
        let events = outlook(&mock).list(utc("2026-12-01T00:00:00Z"), utc("2027-01-01T00:00:00Z")).await.unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].series.as_deref(), events[0].start), (Some("m"), utc("2026-12-14T14:00:00Z")));
        assert_eq!(events[1].start, utc("2026-12-15T05:00:00Z"));
        let seen = mock.requests();
        assert!(seen[0].line.starts_with("GET /me/calendars/CAL=1/calendarView?startDateTime=2026-12-01T00%3A00%3A00Z"), "{}", seen[0].line);
    }

    #[tokio::test]
    async fn weekly_shifts_and_series_ends_use_graph_patterns() {
        let mock = Mock::start(vec![
            (201, "{}".into()),
            (200, json!({ "recurrence": { "pattern": { "type": "weekly" }, "range": { "type": "noEnd", "startDate": "2026-11-02" } } }).to_string()),
            (200, "{}".into()),
        ])
        .await;
        let start = NaiveDateTime::parse_from_str("2026-12-14 09:00", "%Y-%m-%d %H:%M").unwrap();
        let shift = NewShift { title: "@a:b".into(), start, end: start + Duration::hours(1), tz: TZ, weekly: true, until: Some("2027-01-11".parse().unwrap()) };
        outlook(&mock).create(&shift).await.unwrap();
        let at = utc("2026-11-16T18:00:00Z");
        let occurrence = Occurrence { id: "o".into(), series: Some("m".into()), original_start: at, title: String::new(), description: String::new(), start: at, end: at };
        outlook(&mock).remove(&occurrence, Scope::Following).await.unwrap();
        let seen = mock.requests();
        let created: Value = serde_json::from_str(&seen[0].body).unwrap();
        assert_eq!(created["recurrence"]["pattern"]["daysOfWeek"], json!(["monday"]));
        assert_eq!(created["recurrence"]["range"]["endDate"], "2027-01-11");
        let ended: Value = serde_json::from_str(&seen[2].body).unwrap();
        assert!(seen[2].line.starts_with("PATCH /me/calendars/CAL=1/events/m"), "{}", seen[2].line);
        assert_eq!(ended["recurrence"]["range"]["endDate"], "2026-11-15");
        assert_eq!(ended["recurrence"]["range"]["type"], "endDate");
    }
}
