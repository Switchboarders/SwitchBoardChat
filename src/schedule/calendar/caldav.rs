//! CalDAV (cPanel, Nextcloud, Radicale, …) with a user name and password. Every change is made on the
//! resource the server holds, and only if it did not change in between (`If-Match`).

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use matrix_sdk::reqwest::{Method, RequestBuilder};
use url::Url;

use super::{NewShift, Occurrence, Scope, http, ical, occurrences_of, same_server, send};

pub struct CalDav {
    /// The calendar collection, ending with "/"
    url: Url,
    username: String,
    password: String,
    tz: Tz,
}

/// (path, iCalendar text) of every resource in a multistatus answer
fn resources(xml: &str) -> Result<Vec<(String, String)>> {
    let document = roxmltree::Document::parse(xml).context("CalDAV: the answer is not XML")?;
    let child_text = |node: roxmltree::Node, name: &str| {
        node.descendants().find(|n| n.tag_name().name() == name).and_then(|n| n.text()).map(str::to_string)
    };
    Ok(document
        .descendants()
        .filter(|n| n.tag_name().name() == "response")
        .filter_map(|response| Some((child_text(response, "href")?, child_text(response, "calendar-data")?)))
        .collect())
}

impl CalDav {
    pub fn new(url: &str, username: &str, password: &str, tz: Tz) -> Result<Self> {
        let mut url = Url::parse(url.trim()).context("CalDAV: the calendar address is not valid")?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
        if url.scheme() != "https" && !(url.scheme() == "http" && (local || std::env::var("CALDAV_ALLOW_HTTP").is_ok())) {
            return Err(anyhow!("CalDAV: the calendar address must start with https://"));
        }
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        Ok(Self { url, username: username.into(), password: password.into(), tz })
    }

    fn request(&self, method: Method, url: Url) -> RequestBuilder {
        http().request(method, url).basic_auth(&self.username, Some(&self.password))
    }

    /// A path returned by the server, on that same server only (the password goes with it)
    fn resolve(&self, href: &str) -> Result<Url> {
        let url = self.url.join(href)?;
        if !same_server(&url, &self.url) {
            return Err(anyhow!("CalDAV: the server points to another server"));
        }
        Ok(url)
    }

    pub async fn list(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Occurrence>> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
<D:prop><D:getetag/><C:calendar-data/></D:prop>
<C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT">
<C:time-range start="{}" end="{}"/>
</C:comp-filter></C:comp-filter></C:filter>
</C:calendar-query>"#,
            ical::utc_stamp(from),
            ical::utc_stamp(to)
        );
        let request = self
            .request(Method::from_bytes(b"REPORT")?, self.url.clone())
            .header("Content-Type", "application/xml; charset=utf-8")
            .header("Depth", "1")
            .body(body);
        let response = send(request, "CalDAV list").await?;
        let status = response.status().as_u16();
        if status != 207 {
            return Err(anyhow!("CalDAV list: HTTP {status}"));
        }
        let xml = response.text().await.map_err(|err| anyhow!("CalDAV list: {}", err.without_url()))?;
        let mut out = Vec::new();
        for (href, text) in resources(&xml)? {
            out.extend(occurrences_of(&href, &text, from, to, self.tz));
        }
        out.sort_by_key(|o| (o.start, o.end));
        Ok(out)
    }

    async fn put(&self, url: Url, text: String, condition: (&str, &str)) -> Result<()> {
        let request = self
            .request(Method::PUT, url)
            .header("Content-Type", "text/calendar; charset=utf-8")
            .header(condition.0, condition.1)
            .body(text);
        match send(request, "CalDAV write").await?.status().as_u16() {
            200..=299 => Ok(()),
            412 => Err(anyhow!("CalDAV write: the event changed meanwhile")),
            status => Err(anyhow!("CalDAV write: HTTP {status}")),
        }
    }

    pub async fn create(&self, shift: &NewShift) -> Result<()> {
        let name = crate::crypto::generate_token(32);
        let text = ical::new_event(
            &format!("{name}@switchboardchat"),
            &shift.title,
            shift.start,
            shift.end,
            shift.tz,
            shift.rrule().as_deref(),
            Utc::now(),
        );
        self.put(self.url.join(&format!("{name}.ics"))?, text, ("If-None-Match", "*")).await
    }

    pub async fn remove(&self, occurrence: &Occurrence, scope: Scope) -> Result<()> {
        let href = occurrence.id.rsplit_once('|').context("CalDAV: unknown event")?.0;
        let url = self.resolve(href)?;
        let response = send(self.request(Method::GET, url.clone()), "CalDAV read").await?;
        let status = response.status().as_u16();
        if status == 404 {
            return Ok(());
        }
        if status != 200 {
            return Err(anyhow!("CalDAV read: HTTP {status}"));
        }
        let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = response.text().await.map_err(|err| anyhow!("CalDAV read: {}", err.without_url()))?;
        let edited = ical::remove_occurrence(&text, occurrence.original_start, scope, self.tz);
        let condition = etag.as_deref().map_or(("If-Match", "*"), |etag| ("If-Match", etag));
        match edited {
            Some(text) => self.put(url, text, condition).await,
            None => {
                let request = self.request(Method::DELETE, url).header(condition.0, condition.1);
                match send(request, "CalDAV delete").await?.status().as_u16() {
                    200..=299 | 404 => Ok(()),
                    status => Err(anyhow!("CalDAV delete: HTTP {status}")),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::calendar::mock::Mock;

    const TZ: Tz = chrono_tz::America::Toronto;
    const EVENT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:w\r\nDTSTART;TZID=America/Toronto:20261207T130000\r\nDTEND;TZID=America/Toronto:20261207T150000\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:@alice\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn multistatus() -> String {
        format!(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:cal="urn:ietf:params:xml:ns:caldav">
<d:response><d:href>/cal/user/agenda/w.ics</d:href><d:propstat><d:prop><d:getetag>"1"</d:getetag>
<cal:calendar-data>{}</cal:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#,
            EVENT.replace('\r', "&#13;")
        )
    }

    #[tokio::test]
    async fn lists_the_occurrences_of_each_resource() {
        let mock = Mock::start(vec![(207, multistatus())]).await;
        let calendar = CalDav::new(&format!("{}/cal/user/agenda", mock.url), "user", "pw-for-test", TZ).unwrap();
        let events = calendar.list(utc("2026-12-07T00:00:00Z"), utc("2026-12-22T00:00:00Z")).await.unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].id, format!("/cal/user/agenda/w.ics|{}", utc("2026-12-14T18:00:00Z").timestamp()));
        assert_eq!(events[1].series.as_deref(), Some("/cal/user/agenda/w.ics"));
        let seen = mock.requests();
        assert!(seen[0].line.starts_with("REPORT /cal/user/agenda/ "), "{}", seen[0].line);
        assert!(seen[0].authorization.starts_with("Basic "));
        assert!(seen[0].body.contains(r#"<C:time-range start="20261207T000000Z" end="20261222T000000Z"/>"#));
    }

    #[tokio::test]
    async fn removing_one_date_rewrites_the_resource_and_a_single_event_is_deleted() {
        let single = EVENT.replace("RRULE:FREQ=WEEKLY\r\n", "");
        let mock = Mock::start(vec![(200, EVENT.into()), (204, String::new()), (200, single), (204, String::new())]).await;
        let calendar = CalDav::new(&format!("{}/cal/user/agenda/", mock.url), "user", "pw-for-test", TZ).unwrap();
        let at = utc("2026-12-14T18:00:00Z");
        let mut occurrence = Occurrence { id: format!("/cal/user/agenda/w.ics|{}", at.timestamp()), series: Some("s".into()), original_start: at, title: String::new(), description: String::new(), start: at, end: at };
        calendar.remove(&occurrence, Scope::One).await.unwrap();
        occurrence.original_start = utc("2026-12-07T18:00:00Z");
        calendar.remove(&occurrence, Scope::One).await.unwrap();
        let seen = mock.requests();
        assert!(seen[1].line.starts_with("PUT /cal/user/agenda/w.ics "));
        assert_eq!(seen[1].if_match, "\"etag-1\"");
        assert!(seen[1].body.contains("EXDATE;TZID=America/Toronto:20261214T130000"));
        assert!(seen[3].line.starts_with("DELETE /cal/user/agenda/w.ics "));
    }

    #[test]
    fn the_password_is_only_sent_over_https_to_its_own_server() {
        assert!(CalDav::new("http://cal.example.org/c/", "u", "p", TZ).is_err());
        let calendar = CalDav::new("https://cal.example.org:2080/calendars/a/calendar", "u", "p", TZ).unwrap();
        assert_eq!(calendar.url.path(), "/calendars/a/calendar/");
        assert!(calendar.resolve("https://evil.example.net/x.ics").is_err());
        assert!(calendar.resolve("//evil.example.net/x.ics").is_err());
        assert_eq!(calendar.resolve("/calendars/a/calendar/x.ics").unwrap().host_str(), Some("cal.example.org"));
    }
}
