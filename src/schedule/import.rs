//! Copies another calendar into a line's built-in one, from its iCalendar address (Google's "secret address",
//! Outlook's published ICS link, …) or a file. It is a copy, not a link: later changes there do not come over.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use matrix_sdk::reqwest;
use serde::Serialize;
use tracing::error;
use url::Url;

use super::calendar::{ical, occurrences_of};
use super::rules::title_user;
use super::{service, timezone};
use crate::db_manager::DbManager;

/// Years of a busy committee calendar are a few hundred kilobytes
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;
/// Titles that name nobody are listed, up to this many
const MAX_SKIPPED_SHOWN: usize = 20;

#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Not an https:// (or webcal://) address
    Address,
    /// The address leads inside the server's own network
    Private,
    Unreachable,
    TooLarge,
    NotACalendar,
    /// No event is titled with a respondent's name
    NothingFound,
    /// The bridge's own database failed
    Storage,
}

impl ImportError {
    pub fn code(&self) -> &'static str {
        match self {
            ImportError::Address => "bad_address",
            ImportError::Private => "private_address",
            ImportError::Unreachable => "unreachable",
            ImportError::TooLarge => "too_large",
            ImportError::NotACalendar => "not_a_calendar",
            ImportError::NothingFound => "nothing_found",
            ImportError::Storage => "internal",
        }
    }
}

#[derive(Serialize)]
pub struct Skipped {
    pub title: String,
    pub count: usize,
}

/// What an import would do, or did
#[derive(Serialize)]
pub struct Summary {
    /// Events and series copied
    pub events: usize,
    /// Shifts they give in the next 60 days
    pub upcoming: usize,
    pub respondents: BTreeSet<String>,
    /// Titles that are not a respondent's name: left out
    pub skipped: Vec<Skipped>,
    pub skipped_total: usize,
    /// Unknown zone names: those times were read in the committee's zone
    pub unknown_zones: BTreeSet<String>,
    /// Events already imported before, overwritten
    pub replaced: usize,
}

pub struct Plan {
    /// (UID, iCalendar text) to store
    pub events: Vec<(String, String)>,
    pub summary: Summary,
}

pub fn plan(text: &str, tz: Tz, own_server: &str, now: DateTime<Utc>) -> Result<Plan, ImportError> {
    if !text.contains("BEGIN:VCALENDAR") {
        return Err(ImportError::NotACalendar);
    }
    let mut events = Vec::new();
    let mut respondents = BTreeSet::new();
    let mut unknown_zones = BTreeSet::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut upcoming = 0;
    for resource in ical::split(text, tz) {
        let names: Vec<String> = resource.titles.iter().filter_map(|t| title_user(t, own_server)).collect();
        if names.is_empty() {
            *skipped.entry(resource.titles.first().cloned().unwrap_or_default()).or_default() += 1;
            continue;
        }
        respondents.extend(names);
        unknown_zones.extend(resource.unknown_zones);
        upcoming += occurrences_of(&resource.uid, &resource.text, now, now + Duration::days(60), tz)
            .iter()
            .filter(|o| title_user(&o.title, own_server).is_some())
            .count();
        events.push((resource.uid, resource.text));
    }
    if events.is_empty() {
        return Err(ImportError::NothingFound);
    }
    let skipped_total = skipped.values().sum();
    Ok(Plan {
        summary: Summary {
            events: events.len(),
            upcoming,
            respondents,
            skipped: skipped.into_iter().take(MAX_SKIPPED_SHOWN).map(|(title, count)| Skipped { title, count }).collect(),
            skipped_total,
            unknown_zones,
            replaced: 0,
        },
        events,
    })
}

/// What is kept about where a copy came from: the host alone, since the rest of such an address is a password
pub fn source_of(address: Option<&str>) -> String {
    match address {
        Some(address) => Url::parse(address.trim()).ok().and_then(|url| url.host_str().map(String::from)).unwrap_or_default(),
        None => "file".to_string(),
    }
}

/// Plans an import into a line's built-in calendar and, unless only a preview is wanted, stores it
pub async fn into_line(line: u64, text: &str, preview: bool, own_server: &str, source: &str) -> Result<Summary, ImportError> {
    let mut plan = plan(text, timezone(), own_server, Utc::now())?;
    let lock = service::line_lock(line);
    let _one_change_at_a_time = lock.lock().await;
    let db = DbManager::new();
    let storage = |err: rusqlite::Error| {
        error!("Schedule import: database error: {err}");
        ImportError::Storage
    };
    plan.summary.replaced = if preview {
        let there: BTreeSet<String> = db.schedule_events(line).map_err(storage)?.into_iter().map(|(uid, _)| uid).collect();
        plan.events.iter().filter(|(uid, _)| there.contains(uid)).count()
    } else {
        let replaced = db.put_schedule_events(line, &plan.events).map_err(storage)?;
        // whoever is copied over is an admitted respondent
        db.add_schedule_members(line, &plan.summary.respondents.iter().cloned().collect::<Vec<_>>()).map_err(storage)?;
        db.record_schedule_import(line, source, plan.events.len(), Utc::now().timestamp()).map_err(storage)?;
        replaced
    };
    Ok(plan.summary)
}

/// Whether an address is on the public Internet. The import must not reach the services next to the bridge.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || a == 0
                || a >= 240
                // carrier-grade NAT, benchmarking
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(v6) => match v6.to_ipv4() {
            // ::a.b.c.d and ::ffff:a.b.c.d are the IPv4 address
            Some(v4) => is_public(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                // only global unicast (2000::/3), without the tunnels that carry an IPv4 address inside
                (0x2000..0x4000).contains(&first) && first != 0x2002 && !(first == 0x2001 && v6.segments()[1] == 0)
            }
        },
    }
}

/// The address of one request, checked: https, and a host that resolves to public addresses only
async fn checked(url: &Url, allow_local: bool) -> Result<(String, SocketAddr), ImportError> {
    if url.scheme() != "https" && !(allow_local && url.scheme() == "http") {
        return Err(ImportError::Address);
    }
    let host = url.host_str().ok_or(ImportError::Address)?.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port_or_known_default().ok_or(ImportError::Address)?;
    let found: Vec<SocketAddr> =
        tokio::net::lookup_host((host.as_str(), port)).await.map_err(|_| ImportError::Unreachable)?.collect();
    if !allow_local && found.iter().any(|a| !is_public(a.ip())) {
        return Err(ImportError::Private);
    }
    found.first().map(|a| (host, *a)).ok_or(ImportError::Unreachable)
}

async fn download(address: &str, allow_local: bool) -> Result<String, ImportError> {
    let address = address.trim();
    let address = match address.strip_prefix("webcal://") {
        Some(rest) => format!("https://{rest}"),
        None => address.to_string(),
    };
    let mut url = Url::parse(&address).map_err(|_| ImportError::Address)?;
    for _ in 0..=MAX_REDIRECTS {
        let (host, resolved) = checked(&url, allow_local).await?;
        // connects to the address that was checked (a second look-up could answer something else), and follows
        // redirects itself so that each one is checked too
        let client = reqwest::Client::builder()
            .resolve(&host, resolved)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(StdDuration::from_secs(20))
            .build()
            .map_err(|_| ImportError::Unreachable)?;
        // errors are not logged: they would carry the secret address
        let mut response = client.get(url.clone()).send().await.map_err(|_| ImportError::Unreachable)?;
        if response.status().is_redirection() {
            let next = response.headers().get("location").and_then(|v| v.to_str().ok()).ok_or(ImportError::Unreachable)?;
            url = url.join(next).map_err(|_| ImportError::Unreachable)?;
            continue;
        }
        if !response.status().is_success() {
            return Err(ImportError::Unreachable);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ImportError::Unreachable)? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(ImportError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        return String::from_utf8(body).map_err(|_| ImportError::NotACalendar);
    }
    Err(ImportError::Unreachable)
}

/// Reads the calendar at an address an administrator gave
pub async fn fetch(address: &str) -> Result<String, ImportError> {
    download(address, false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::calendar::mock::Mock;

    const TZ: Tz = chrono_tz::America::Toronto;

    fn calendar(events: &[(&str, &str)]) -> String {
        let body: String = events
            .iter()
            .map(|(uid, title)| {
                format!("BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20261215T180000Z\r\nDTEND:20261215T200000Z\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nSUMMARY:{title}\r\nEND:VEVENT\r\n")
            })
            .collect();
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{body}END:VCALENDAR\r\n")
    }

    #[test]
    fn only_the_host_of_a_copied_address_is_kept() {
        assert_eq!(source_of(Some(" https://calendar.example.org/ical/secret-part/basic.ics ")), "calendar.example.org");
        assert_eq!(source_of(Some("webcal://user:secret@example.net/c.ics")), "example.net");
        assert_eq!(source_of(Some("not an address")), "");
        assert_eq!(source_of(None), "file");
    }

    #[test]
    fn only_events_named_after_respondents_are_copied_and_the_rest_is_listed() {
        let now = "2026-12-14T12:00:00Z".parse().unwrap();
        let text = calendar(&[("1", "@Alice"), ("2", "@bob:other.org"), ("3", "Team meeting"), ("4", "Team meeting")]);
        let plan = plan(&text, TZ, "example.org", now).unwrap();
        assert_eq!(plan.events.len(), 2);
        assert_eq!(plan.summary.upcoming, 6);
        assert_eq!(plan.summary.respondents.iter().cloned().collect::<Vec<_>>(), ["@alice:example.org", "@bob:other.org"]);
        assert_eq!(plan.summary.skipped_total, 2);
        assert_eq!((plan.summary.skipped[0].title.as_str(), plan.summary.skipped[0].count), ("Team meeting", 2));
        assert_eq!(super::plan("<html>Sign in</html>", TZ, "example.org", now).err(), Some(ImportError::NotACalendar));
        assert_eq!(super::plan(&calendar(&[("1", "Meeting")]), TZ, "example.org", now).err(), Some(ImportError::NothingFound));
    }

    #[test]
    fn only_public_addresses_are_public() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.18.0.4", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:10.0.0.1", "64:ff9b::a00:1", "2002:a00:1::"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "158.69.200.10", "2607:f8b0:4020::200e", "::ffff:8.8.8.8"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn an_address_inside_the_server_or_without_https_is_refused() {
        assert_eq!(fetch("http://example.org/c.ics").await.err(), Some(ImportError::Address));
        assert_eq!(fetch("file:///etc/passwd").await.err(), Some(ImportError::Address));
        assert_eq!(fetch("https://127.0.0.1/c.ics").await.err(), Some(ImportError::Private));
        assert_eq!(fetch("https://localhost:3443/c.ics").await.err(), Some(ImportError::Private));
        assert_eq!(fetch("webcal://[::1]/c.ics").await.err(), Some(ImportError::Private));
    }

    #[tokio::test]
    async fn downloads_a_calendar_and_follows_its_redirect() {
        let text = calendar(&[("1", "@alice")]);
        let second = Mock::start(vec![(200, text.clone()), (200, text.clone())]).await;
        assert_eq!(download(&format!("{}/c.ics", second.url), true).await.unwrap(), text);
        let to = format!("{}/c.ics", second.url);
        let app = axum::Router::new().fallback(move || {
            let to = to.clone();
            async move { axum::response::Redirect::temporary(&to) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let first = format!("http://{}/old.ics", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        assert_eq!(download(&first, true).await.unwrap(), text);
        let gone = Mock::start(vec![(404, String::new())]).await;
        assert_eq!(download(&format!("{}/c.ics", gone.url), true).await.err(), Some(ImportError::Unreachable));
        let huge = Mock::start(vec![(200, "x".repeat(MAX_BYTES + 1))]).await;
        assert_eq!(download(&format!("{}/c.ics", huge.url), true).await.err(), Some(ImportError::TooLarge));
    }
}
