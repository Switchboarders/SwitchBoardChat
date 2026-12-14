//! Google Calendar API with a service account: each committee calendar is shared with the account's address
//! ("Make changes to events"), so nobody has to sign in.

use std::env;
use std::sync::Mutex;
use std::time::{Duration as StdDuration, Instant};

use anyhow::{Context, Result, anyhow};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, Utc};
use chrono_tz::Tz;
use matrix_sdk::reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use super::{NewShift, Occurrence, Scope, http, ical, send, send_json, with_form, with_json};
use crate::schedule::rules::local_to_utc;

const API: &str = "https://www.googleapis.com/calendar/v3";
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.events";

#[derive(Deserialize)]
pub struct ServiceAccount {
    pub client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".to_string()
}

/// The current access token: (account, token, renew after)
static TOKEN: Mutex<Option<(String, String, Instant)>> = Mutex::new(None);

impl ServiceAccount {
    /// The key file downloaded from Google Cloud, at `GOOGLE_SERVICE_ACCOUNT_FILE`
    pub fn load() -> Result<Self> {
        let path = env::var("GOOGLE_SERVICE_ACCOUNT_FILE").context("GOOGLE_SERVICE_ACCOUNT_FILE is not set")?;
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read the Google key file {path}"))?;
        // the parse error could quote the key: not passed on
        serde_json::from_str(&text).map_err(|_| anyhow!("{path} is not a Google service account key file"))
    }

    /// The signed request for an access token (RFC 7523)
    fn assertion(&self, now: DateTime<Utc>) -> Result<String> {
        let header = URL_SAFE_NO_PAD.encode(json!({ "alg": "RS256", "typ": "JWT" }).to_string());
        let claims = URL_SAFE_NO_PAD.encode(
            json!({
                "iss": self.client_email,
                "scope": SCOPE,
                "aud": self.token_uri,
                "iat": now.timestamp(),
                "exp": now.timestamp() + 3600,
            })
            .to_string(),
        );
        let message = format!("{header}.{claims}");
        let base64: String = self.private_key.lines().filter(|l| !l.starts_with("-----")).map(str::trim).collect();
        let der = STANDARD.decode(base64).map_err(|_| anyhow!("the Google private key is not readable"))?;
        let key = RsaKeyPair::from_pkcs8(&der).map_err(|_| anyhow!("the Google private key is not a PKCS#8 RSA key"))?;
        let mut signature = vec![0; key.public_modulus_len()];
        key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), message.as_bytes(), &mut signature)
            .map_err(|_| anyhow!("signing for Google failed"))?;
        Ok(format!("{message}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }

    async fn access_token(&self) -> Result<String> {
        if let Some((account, token, until)) = TOKEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && *account == self.client_email
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let assertion = self.assertion(Utc::now())?;
        let request = with_form(
            http().post(&self.token_uri),
            &[("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", &assertion)],
        );
        let answer = send_json(request, "Google sign-in").await?;
        let token = answer["access_token"].as_str().context("Google sign-in: no token")?.to_string();
        let lifetime = answer["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((self.client_email.clone(), token.clone(), Instant::now() + StdDuration::from_secs(lifetime)));
        Ok(token)
    }
}

enum Auth {
    Account(Box<ServiceAccount>),
    #[cfg(test)]
    Fixed(String),
}

pub struct Google {
    api: String,
    calendar_id: String,
    tz: Tz,
    auth: Auth,
}

/// `{"dateTime": …}`, or `{"date": …}` for a whole day
fn instant(value: &Value, tz: Tz) -> Option<DateTime<Utc>> {
    if let Some(text) = value["dateTime"].as_str() {
        return DateTime::parse_from_rfc3339(text).ok().map(|t| t.with_timezone(&Utc));
    }
    let day: NaiveDate = value["date"].as_str()?.parse().ok()?;
    Some(local_to_utc(day.and_hms_opt(0, 0, 0)?, tz))
}

fn occurrence(item: &Value, tz: Tz) -> Option<Occurrence> {
    if item["status"] == "cancelled" {
        return None;
    }
    let start = instant(&item["start"], tz)?;
    Some(Occurrence {
        id: item["id"].as_str()?.to_string(),
        series: item["recurringEventId"].as_str().map(str::to_string),
        original_start: instant(&item["originalStartTime"], tz).unwrap_or(start),
        title: item["summary"].as_str().unwrap_or_default().to_string(),
        description: item["description"].as_str().unwrap_or_default().to_string(),
        start,
        end: instant(&item["end"], tz)?,
    })
}

impl Google {
    pub fn new(calendar_id: &str, tz: Tz) -> Result<Self> {
        Ok(Self {
            api: API.to_string(),
            calendar_id: calendar_id.to_string(),
            tz,
            auth: Auth::Account(Box::new(ServiceAccount::load()?)),
        })
    }

    /// `…/calendars/<calendar>/events[/<event>]`, both encoded
    fn events_url(&self, event: Option<&str>) -> Result<Url> {
        let mut url = Url::parse(&self.api)?;
        {
            let mut path = url.path_segments_mut().map_err(|_| anyhow!("bad API address"))?;
            path.extend(["calendars", &self.calendar_id, "events"]);
            path.extend(event);
        }
        Ok(url)
    }

    async fn request(&self, method: Method, url: Url) -> Result<RequestBuilder> {
        let token = match &self.auth {
            Auth::Account(account) => account.access_token().await?,
            #[cfg(test)]
            Auth::Fixed(token) => token.clone(),
        };
        Ok(http().request(method, url).bearer_auth(token))
    }

    pub async fn list(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Occurrence>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..20 {
            let mut url = self.events_url(None)?;
            {
                let mut query = url.query_pairs_mut();
                query
                    .append_pair("singleEvents", "true")
                    .append_pair("orderBy", "startTime")
                    .append_pair("maxResults", "2500")
                    .append_pair("timeMin", &from.to_rfc3339_opts(SecondsFormat::Secs, true))
                    .append_pair("timeMax", &to.to_rfc3339_opts(SecondsFormat::Secs, true));
                if let Some(page) = &page {
                    query.append_pair("pageToken", page);
                }
            }
            let answer = send_json(self.request(Method::GET, url).await?, "Google Calendar list").await?;
            out.extend(answer["items"].as_array().into_iter().flatten().filter_map(|item| occurrence(item, self.tz)));
            page = answer["nextPageToken"].as_str().map(str::to_string);
            if page.is_none() {
                return Ok(out);
            }
        }
        Err(anyhow!("Google Calendar list: too many pages"))
    }

    pub async fn create(&self, shift: &NewShift) -> Result<()> {
        let time = |t: chrono::NaiveDateTime| json!({ "dateTime": t.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": shift.tz.name() });
        let mut body = json!({ "summary": shift.title, "start": time(shift.start), "end": time(shift.end) });
        if let Some(rule) = shift.rrule() {
            body["recurrence"] = json!([format!("RRULE:{rule}")]);
        }
        let url = self.events_url(None)?;
        send_json(with_json(self.request(Method::POST, url).await?, &body), "Google Calendar create").await?;
        Ok(())
    }

    async fn delete(&self, event: &str) -> Result<()> {
        let url = self.events_url(Some(event))?;
        let response = send(self.request(Method::DELETE, url).await?, "Google Calendar delete").await?;
        // 410: already deleted, which is what was asked
        match response.status().as_u16() {
            200..=299 | 410 => Ok(()),
            status => Err(anyhow!("Google Calendar delete: HTTP {status}")),
        }
    }

    pub async fn remove(&self, occurrence: &Occurrence, scope: Scope) -> Result<()> {
        let series = match (&occurrence.series, scope) {
            (Some(series), Scope::Following) => series,
            _ => return self.delete(&occurrence.id).await,
        };
        let url = self.events_url(Some(series))?;
        let master = send_json(self.request(Method::GET, url.clone()).await?, "Google Calendar series").await?;
        let first = instant(&master["start"], self.tz).context("Google Calendar series: no start")?;
        if occurrence.original_start <= first {
            return self.delete(series).await;
        }
        let until = match master["start"]["date"].as_str() {
            Some(_) => (occurrence.original_start.with_timezone(&self.tz).date_naive() - Duration::days(1)).format("%Y%m%d").to_string(),
            None => ical::utc_stamp(occurrence.original_start - Duration::seconds(1)),
        };
        let recurrence: Vec<String> = master["recurrence"]
            .as_array()
            .context("Google Calendar series: not a repeating event")?
            .iter()
            .filter_map(Value::as_str)
            .map(|line| match line.strip_prefix("RRULE:") {
                Some(rule) => {
                    let kept: Vec<&str> = rule.split(';').filter(|p| !p.starts_with("UNTIL=") && !p.starts_with("COUNT=")).collect();
                    format!("RRULE:{};UNTIL={until}", kept.join(";"))
                }
                None => line.to_string(),
            })
            .collect();
        let body = json!({ "recurrence": recurrence });
        send_json(with_json(self.request(Method::PATCH, url).await?, &body), "Google Calendar end series").await?;
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::schedule::calendar::mock::Mock;

    const TZ: Tz = chrono_tz::America::Toronto;

    fn google(mock: &Mock) -> Google {
        Google { api: mock.url.clone(), calendar_id: "abc@group.calendar.google.com".into(), tz: TZ, auth: Auth::Fixed("test-token".into()) }
    }

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[tokio::test]
    async fn lists_occurrences_with_their_series() {
        let mock = Mock::start(vec![
            (200, json!({ "nextPageToken": "p2", "items": [
                { "id": "a_1", "recurringEventId": "a", "summary": "@alice", "start": { "dateTime": "2026-12-14T09:00:00-05:00" },
                  "end": { "dateTime": "2026-12-14T12:00:00-05:00" }, "originalStartTime": { "dateTime": "2026-12-14T09:00:00-05:00" } },
                { "id": "gone", "status": "cancelled" }
            ] }).to_string()),
            (200, json!({ "items": [ { "id": "d", "summary": "@bob", "start": { "date": "2026-12-15" }, "end": { "date": "2026-12-16" } } ] }).to_string()),
        ])
        .await;
        let events = google(&mock).list(utc("2026-12-01T00:00:00Z"), utc("2027-01-01T00:00:00Z")).await.unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].series.as_deref(), events[0].start), (Some("a"), utc("2026-12-14T14:00:00Z")));
        assert_eq!(events[1].start, utc("2026-12-15T05:00:00Z"));
        let seen = mock.requests();
        assert!(seen[0].line.starts_with("GET /calendars/abc@group.calendar.google.com/events?singleEvents=true"), "{}", seen[0].line);
        assert!(seen[1].line.contains("pageToken=p2"));
        assert_eq!(seen[0].authorization, "Bearer test-token");
    }

    #[tokio::test]
    async fn creates_a_weekly_shift_in_local_time() {
        let mock = Mock::start(vec![(200, "{}".into())]).await;
        let start = chrono::NaiveDateTime::parse_from_str("2026-12-14 09:00", "%Y-%m-%d %H:%M").unwrap();
        let shift = NewShift { title: "@a:b".into(), start, end: start + Duration::hours(1), tz: TZ, weekly: true, until: None };
        google(&mock).create(&shift).await.unwrap();
        let body: Value = serde_json::from_str(&mock.requests()[0].body).unwrap();
        assert_eq!(body["start"], json!({ "dateTime": "2026-12-14T09:00:00", "timeZone": "America/Toronto" }));
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY"]));
        assert_eq!(body["summary"], "@a:b");
    }

    #[tokio::test]
    async fn ending_a_series_sets_until_and_keeps_its_exceptions() {
        let mock = Mock::start(vec![
            (200, json!({ "start": { "dateTime": "2026-11-02T13:00:00-05:00" }, "recurrence": ["EXDATE;TZID=America/Toronto:20261109T130000", "RRULE:FREQ=WEEKLY;COUNT=30;BYDAY=MO"] }).to_string()),
            (200, "{}".into()),
        ])
        .await;
        let at = utc("2026-11-16T18:00:00Z");
        let occurrence = Occurrence { id: "a_3".into(), series: Some("a".into()), original_start: at, title: String::new(), description: String::new(), start: at, end: at };
        google(&mock).remove(&occurrence, Scope::Following).await.unwrap();
        let seen = mock.requests();
        assert!(seen[1].line.starts_with("PATCH /calendars/abc@group.calendar.google.com/events/a"), "{}", seen[1].line);
        let body: Value = serde_json::from_str(&seen[1].body).unwrap();
        assert_eq!(body["recurrence"], json!(["EXDATE;TZID=America/Toronto:20261109T130000", "RRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261116T175959Z"]));
    }

    #[tokio::test]
    async fn one_occurrence_is_deleted_by_its_own_id_and_errors_are_reported() {
        let mock = Mock::start(vec![(410, String::new()), (403, json!({ "error": { "message": "no" } }).to_string())]).await;
        let at = utc("2026-11-16T18:00:00Z");
        let occurrence = Occurrence { id: "a_3".into(), series: Some("a".into()), original_start: at, title: String::new(), description: String::new(), start: at, end: at };
        google(&mock).remove(&occurrence, Scope::One).await.unwrap();
        assert!(mock.requests()[0].line.starts_with("DELETE /calendars/abc@group.calendar.google.com/events/a_3"));
        assert!(google(&mock).remove(&occurrence, Scope::One).await.is_err());
    }

    /// A key made for this test only
    #[test]
    fn the_token_request_is_a_signed_jwt() {
        use aws_lc_rs::encoding::AsDer;
        use aws_lc_rs::rsa::KeySize;
        use aws_lc_rs::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
        let pair = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let der: aws_lc_rs::encoding::Pkcs8V1Der = pair.as_der().unwrap();
        let pem = format!("-----BEGIN {0}-----\n{1}\n-----END {0}-----\n", "PRIVATE KEY", STANDARD.encode(der.as_ref()));
        let account = ServiceAccount { client_email: "bot@project.example".into(), private_key: pem, token_uri: default_token_uri() };
        let jwt = account.assertion(utc("2026-12-14T00:00:00Z")).unwrap();
        let (message, signature) = jwt.rsplit_once('.').unwrap();
        let public = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref());
        public.verify(message.as_bytes(), &URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
        let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(message.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["iss"], "bot@project.example");
        assert_eq!(claims["scope"], SCOPE);
        assert_eq!(claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(), 3600);
    }
}
