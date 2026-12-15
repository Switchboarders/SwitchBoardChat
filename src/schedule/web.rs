//! The page, its JSON API and the calendar feed. The page holds no rule: every change is checked in `service`.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower_http::timeout::TimeoutLayer;
use tracing::{error, info, warn};

use super::calendar::{Connection, Occurrence, Scope};
use super::rules::{self, Interval, Mode, Settings};
use super::service::{self, Context, Refusal, Session, ShiftRequest};
use super::{Admins, HORIZON_DAYS, feed, import, link_minutes, links, timezone, tracking};
use crate::agreement::{self, Agreement};
use crate::api::own_server_name;
use crate::db_manager::DbManager;
use crate::rooms;
use crate::verification;
use crate::web_chat::{ViaProxy, client_ip, trusted_proxies};
use crate::web_server::{AppState, FailureLimiter};

const PAGE: &str = include_str!("page.html");
const SCRIPT: &str = include_str!("page.js");
const STYLE: &str = include_str!("page.css");
/// The administrator's guide, in both languages: public, it holds nothing of this server
const GUIDE_FR: &str = include_str!("guide.fr.html");
const GUIDE_EN: &str = include_str!("guide.en.html");
const GUIDE_STYLE: &str = include_str!("guide.css");

/// The page only loads its own script and style and only talks to this server
const CONTENT_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Wrong or expired links and feed addresses per client address
pub(super) static BAD_TOKENS: LazyLock<FailureLimiter> = LazyLock::new(|| FailureLimiter::new("Schedule page"));

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/cedule", get(|| async { asset("text/html; charset=utf-8", PAGE) }))
        .route("/cedule/page.js", get(|| async { asset("text/javascript; charset=utf-8", SCRIPT) }))
        .route("/cedule/page.css", get(|| async { asset("text/css; charset=utf-8", STYLE) }))
        .route("/cedule/aide", get(|| async { guide(GUIDE_FR) }))
        .route("/cedule/help", get(|| async { guide(GUIDE_EN) }))
        .route("/cedule/guide.css", get(|| async { asset("text/css; charset=utf-8", GUIDE_STYLE) }))
        .route("/cedule/api/state", get(state))
        .route("/cedule/api/save", post(save))
        .route("/cedule/api/remove", post(remove))
        .route("/cedule/api/settings", post(change_settings))
        .route("/cedule/api/tracking", post(change_tracking))
        .route("/cedule/api/person", post(change_person))
        .route("/cedule/api/team", get(team))
        .route("/cedule/feed/:token", get(feed::feed))
        .layer(DefaultBodyLimit::max(16 * 1024))
        // a whole calendar file, written as a JSON string
        .route("/cedule/api/import", post(import_calendar).layer(DefaultBodyLimit::max(2 * import::MAX_BYTES)))
        // a calendar provider may be slow
        .layer(TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, Duration::from_secs(60)))
}

fn guide(page: &str) -> Response {
    asset("text/html; charset=utf-8", page.replace("{{minutes}}", &link_minutes().to_string()))
}

fn asset(content_type: &'static str, body: impl Into<Body>) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_SECURITY_POLICY, CONTENT_POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body.into(),
    )
        .into_response()
}

fn reply(status: StatusCode, body: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn fail(status: StatusCode, code: &str) -> Response {
    reply(status, json!({ "error": code }))
}

fn internal(err: impl std::fmt::Display) -> Response {
    error!("Schedule: {err}");
    fail(StatusCode::INTERNAL_SERVER_ERROR, "internal")
}

pub(super) fn caller_address(headers: &HeaderMap, addr: SocketAddr, via_proxy: bool) -> IpAddr {
    client_ip(headers, addr, via_proxy, &trusted_proxies())
}

/// Who is calling, from the link's token
fn authenticate(headers: &HeaderMap, addr: SocketAddr, via_proxy: bool) -> Result<Session, Response> {
    let ip = caller_address(headers, addr, via_proxy);
    let now = Instant::now();
    if BAD_TOKENS.blocked(ip, now) {
        return Err(fail(StatusCode::TOO_MANY_REQUESTS, "too_many_requests"));
    }
    let token = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    match token.map(|t| links::session_of(t.trim())) {
        Some(Ok(Some(session))) => Ok(session),
        Some(Err(err)) => Err(internal(err)),
        _ => {
            BAD_TOKENS.note_failure(ip, now);
            Err(fail(StatusCode::UNAUTHORIZED, "link_expired"))
        }
    }
}

fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|_| fail(StatusCode::BAD_REQUEST, "bad_request"))
}

/// The person an administrator chose on the page, instead of the one the link was made for. `access` refuses
/// anyone but an administrator of the line acting on someone else.
fn on_behalf_of(mut session: Session, person: Option<&str>, own_server: &str) -> Result<Session, Response> {
    let Some(person) = person.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(session);
    };
    let typed = if person.starts_with('@') { person.to_string() } else { format!("@{person}") };
    session.target = rules::title_user(&typed, own_server).ok_or_else(|| fail(StatusCode::UNPROCESSABLE_ENTITY, "unknown_person"))?;
    Ok(session)
}

/// Before admitting a name an administrator typed
async fn account_exists(app: &AppState, user: &str) -> bool {
    match matrix_sdk::ruma::UserId::parse(user) {
        Ok(user) => rooms::do_user_is_from_homeserver(&app.client, &user).await && rooms::do_user_exist(&app.client, &user).await,
        Err(_) => false,
    }
}

/// What the holder of a link may do on one line
struct Access {
    is_admin: bool,
    settings: Settings,
    own_server: String,
    tz: Tz,
    removed: Vec<String>,
}

impl Access {
    fn context<'a>(&'a self, session: &'a Session) -> Context<'a> {
        Context {
            target: &session.target,
            is_admin: self.is_admin,
            settings: &self.settings,
            tz: self.tz,
            own_server: &self.own_server,
            now: Utc::now(),
            removed: &self.removed,
        }
    }
}

/// Checked on every request: a removed administrator or respondent loses access at once
async fn access(state: &AppState, session: &Session, line: u64) -> Result<Access, Response> {
    let own_server = own_server_name(&state.client);
    let admins = Admins::load(&own_server);
    let db = DbManager::new();
    if db.get_schedule_connection(line).map_err(internal)?.is_none() {
        return Err(fail(StatusCode::FORBIDDEN, "not_allowed"));
    }
    match service::may_use(line, session, &admins, &own_server).await {
        Ok(true) => {}
        Ok(false) => return Err(fail(StatusCode::FORBIDDEN, "not_allowed")),
        Err(err) => {
            warn!("Schedule: the calendar of line {line} could not be read: {err}");
            return Err(fail(StatusCode::BAD_GATEWAY, "calendar_unavailable"));
        }
    }
    Ok(Access {
        is_admin: admins.is_admin(&session.actor, line),
        settings: db.get_schedule_settings(line).map_err(internal)?,
        own_server,
        tz: timezone(),
        removed: db.schedule_removed(line).map_err(internal)?,
    })
}

/// A period in the committee's local time
fn period(start: DateTime<Utc>, end: DateTime<Utc>, tz: Tz) -> Value {
    let (start, end) = (start.with_timezone(&tz), end.with_timezone(&tz));
    json!({
        "date": start.format("%Y-%m-%d").to_string(),
        "start": start.format("%H:%M").to_string(),
        "end": end.format("%H:%M").to_string(),
        "end_date": end.format("%Y-%m-%d").to_string(),
    })
}

fn shift(occurrence: &Occurrence, tz: Tz) -> Value {
    let mut value = period(occurrence.start, occurrence.end, tz);
    value["id"] = json!(occurrence.id);
    value["recurring"] = json!(occurrence.series.is_some());
    if let Some(series) = &occurrence.series {
        value["series"] = json!(series);
        // where the series had put it, even when this date was moved
        value["original_date"] = json!(occurrence.original_start.with_timezone(&tz).format("%Y-%m-%d").to_string());
    }
    value
}

fn periods(intervals: &[Interval], tz: Tz) -> Vec<Value> {
    intervals.iter().take(5).map(|i| period(i.start, i.end, tz)).collect()
}

fn refusal(refusal: Refusal, tz: Tz) -> Response {
    match refusal {
        Refusal::UnknownShift => fail(StatusCode::NOT_FOUND, "unknown_shift"),
        Refusal::InvalidTimes => fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_times"),
        Refusal::NotABlock => fail(StatusCode::UNPROCESSABLE_ENTITY, "not_a_block"),
        Refusal::NotWeekly => fail(StatusCode::UNPROCESSABLE_ENTITY, "not_weekly"),
        Refusal::Overlap(clash) => reply(StatusCode::CONFLICT, json!({ "error": "overlap", "periods": periods(&[clash], tz) })),
        Refusal::Uncovered(gaps) => reply(StatusCode::CONFLICT, json!({ "error": "uncovered", "periods": periods(&gaps, tz) })),
        Refusal::Calendar(err) => {
            warn!("Schedule: {err}");
            fail(StatusCode::BAD_GATEWAY, "calendar_unavailable")
        }
        Refusal::PartlyDone(err) => {
            warn!("Schedule: the new shift was written but the old one stayed: {err}");
            fail(StatusCode::BAD_GATEWAY, "partly_done")
        }
    }
}

#[derive(Deserialize)]
struct StateQuery {
    line: Option<u64>,
    person: Option<String>,
}

async fn state(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    Query(query): Query<StateQuery>,
    headers: HeaderMap,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let own_server = own_server_name(&app.client);
    let session = match on_behalf_of(session, query.person.as_deref(), &own_server) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let admins = Admins::load(&own_server);
    let lines = match service::lines_for(&session, &admins, &own_server).await {
        Ok(lines) => lines,
        Err(_) => return fail(StatusCode::BAD_GATEWAY, "calendar_unavailable"),
    };
    let tz = timezone();
    let now = Utc::now().with_timezone(&tz);
    let mut body = json!({
        "language": if session.french { "fr" } else { "en" },
        "target": session.target,
        "self": session.actor == session.target,
        "today": now.format("%Y-%m-%d").to_string(),
        "now": now.format("%H:%M").to_string(),
        // shifts are listed up to this date: a series that stops earlier has an end
        "horizon": (now + chrono::Duration::days(HORIZON_DAYS)).format("%Y-%m-%d").to_string(),
        "lines": lines.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "shifts": [],
    });
    let Some(line) = lines.iter().map(|(id, _)| *id).find(|id| query.line.is_none_or(|asked| asked == *id)) else {
        return reply(StatusCode::OK, body);
    };
    let access = match access(&app, &session, line).await {
        Ok(access) => access,
        Err(response) => return response,
    };
    let calendar = match service::open_calendar(line) {
        Ok(calendar) => calendar,
        Err(err) => return refusal(Refusal::Calendar(err), tz),
    };
    let shifts = match service::own_shifts(&calendar, &access.context(&session)).await {
        Ok(shifts) => shifts,
        Err(err) => return refusal(Refusal::Calendar(err), tz),
    };
    body["line"] = json!(line);
    body["verification"] = json!(verification::standing(&app.client, &session.target).await);
    // null when this server has no confidentiality agreement: the page then says nothing about it
    body["agreement"] = json!(Agreement::current().and_then(|a| agreement::standing(&a, &session.target)));
    body["admin"] = json!(access.is_admin);
    body["settings"] = json!(access.settings);
    // null when the line does not count answers
    body["tracking"] = json!(tracking::standing(line, &session.target, Agreement::current().as_ref()));
    // an administrator looking at someone else's hours also sees how long it is since the last ones
    if access.is_admin && session.actor != session.target {
        let now = Utc::now();
        match calendar.list(now - chrono::Duration::days(rules::ACTIVITY_DAYS), now + chrono::Duration::days(HORIZON_DAYS)).await {
            Ok(events) => body["activity"] = json!(service::activity_of(&events, &session.target, &own_server, now, tz)),
            Err(err) => return refusal(Refusal::Calendar(err), tz),
        }
    }
    body["shifts"] = shifts.iter().map(|o| shift(o, tz)).collect();
    if access.is_admin {
        match service::is_member(line, &session.target, &own_server).await {
            Ok(admitted) => body["admitted"] = json!(admitted),
            Err(err) => return refusal(Refusal::Calendar(err), tz),
        }
        // importing is only offered for the calendar the bridge keeps itself
        body["builtin"] = json!(matches!(DbManager::new().get_schedule_connection(line), Ok(Some((Connection::Builtin, _)))));
    }
    reply(StatusCode::OK, body)
}

#[derive(Deserialize)]
struct Replaces {
    id: String,
    scope: Scope,
}

#[derive(Deserialize)]
struct SaveBody {
    line: u64,
    date: NaiveDate,
    start: String,
    end: String,
    #[serde(default)]
    weekly: bool,
    until: Option<NaiveDate>,
    replaces: Option<Replaces>,
    #[serde(default)]
    confirm: bool,
    person: Option<String>,
}

async fn save(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let body: SaveBody = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let own_server = own_server_name(&app.client);
    let session = match on_behalf_of(session, body.person.as_deref(), &own_server) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let access = match access(&app, &session, body.line).await {
        Ok(access) => access,
        Err(response) => return response,
    };
    let (Some(start), Some(end)) = (rules::parse_time(&body.start), rules::parse_time(&body.end)) else {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_times");
    };
    // Hours go only to admitted respondents. An administrator adding their own is admitted by doing so.
    let admitted = match service::is_member(body.line, &session.target, &own_server).await {
        Ok(admitted) => admitted,
        Err(err) => return refusal(Refusal::Calendar(err), access.tz),
    };
    if !admitted {
        if session.actor != session.target {
            return fail(StatusCode::UNPROCESSABLE_ENTITY, "not_admitted");
        }
        if let Err(err) = DbManager::new().admit_schedule_member(body.line, &session.target) {
            return internal(err);
        }
    }
    let request = ShiftRequest {
        date: body.date,
        start,
        end,
        weekly: body.weekly,
        until: body.until,
        replaces: body.replaces.map(|r| (r.id, r.scope)),
        confirm: body.confirm,
    };
    let lock = service::line_lock(body.line);
    let _one_change_at_a_time = lock.lock().await;
    let result = match service::open_calendar(body.line) {
        Ok(calendar) => service::save_shift(&calendar, &access.context(&session), &request).await,
        Err(err) => Err(Refusal::Calendar(err)),
    };
    match result {
        Ok(()) => {
            info!("Schedule: {} saved a shift for {} on line {}", session.actor, session.target, body.line);
            reply(StatusCode::OK, json!({ "ok": true }))
        }
        Err(refused) => refusal(refused, access.tz),
    }
}

#[derive(Deserialize)]
struct RemoveBody {
    line: u64,
    id: String,
    scope: Scope,
    #[serde(default)]
    confirm: bool,
    person: Option<String>,
}

async fn remove(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let body: RemoveBody = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let session = match on_behalf_of(session, body.person.as_deref(), &own_server_name(&app.client)) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let access = match access(&app, &session, body.line).await {
        Ok(access) => access,
        Err(response) => return response,
    };
    let lock = service::line_lock(body.line);
    let _one_change_at_a_time = lock.lock().await;
    let result = match service::open_calendar(body.line) {
        Ok(calendar) => service::remove_shift(&calendar, &access.context(&session), &body.id, body.scope, body.confirm).await,
        Err(err) => Err(Refusal::Calendar(err)),
    };
    match result {
        Ok(()) => {
            info!("Schedule: {} removed a shift of {} on line {}", session.actor, session.target, body.line);
            reply(StatusCode::OK, json!({ "ok": true }))
        }
        Err(refused) => refusal(refused, access.tz),
    }
}

#[derive(Deserialize)]
struct SettingsBody {
    line: u64,
    mode: Mode,
    blocks: Vec<rules::Block>,
    /// Left as they are when not sent
    tracking: Option<bool>,
    tracking_required: Option<bool>,
}

async fn change_settings(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let body: SettingsBody = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    match access(&app, &session, body.line).await {
        Ok(access) if access.is_admin => {}
        Ok(_) => return fail(StatusCode::FORBIDDEN, "not_allowed"),
        Err(response) => return response,
    }
    let db = DbManager::new();
    let was = match db.get_schedule_settings(body.line) {
        Ok(settings) => settings,
        Err(err) => return internal(err),
    };
    let settings = Settings {
        mode: body.mode,
        blocks: body.blocks,
        tracking: body.tracking.unwrap_or(was.tracking),
        tracking_required: body.tracking_required.unwrap_or(was.tracking_required),
    };
    if !settings.is_valid() {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_settings");
    }
    // the requirement rests on the confidentiality agreement saying so: without one there is nothing to rest on
    if settings.tracking_required && !was.tracking_required && Agreement::current().is_none() {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "agreement_needed");
    }
    if let Err(err) = db.set_schedule_settings(body.line, &settings) {
        return internal(err);
    }
    info!("Schedule: {} changed the settings of line {}", session.actor, body.line);
    if settings.tracking_required && !was.tracking_required {
        // in the background: one message per respondent
        tokio::spawn(tracking::announce(app.client.clone(), body.line, own_server_name(&app.client), true));
    } else if settings.tracking && !was.tracking {
        tokio::spawn(tracking::announce(app.client.clone(), body.line, own_server_name(&app.client), false));
    }
    let erased = if was.tracking && !settings.tracking {
        db.stop_tracking_line(body.line)
    } else if was.tracking_required && !settings.tracking_required {
        db.stop_required_tracking(body.line)
    } else {
        Ok(())
    };
    if let Err(err) = erased {
        return internal(err);
    }
    reply(StatusCode::OK, json!({ "ok": true }))
}

#[derive(Deserialize)]
struct TrackingBody {
    line: u64,
    active: bool,
}

/// A respondent switches the counting of their own answers on or off. Only for oneself: no one, administrator
/// or not, can do it for another (Law 25, s. 8.1).
async fn change_tracking(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let body: TrackingBody = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if session.actor != session.target {
        return fail(StatusCode::FORBIDDEN, "not_allowed");
    }
    if let Err(response) = access(&app, &session, body.line).await {
        return response;
    }
    let db = DbManager::new();
    match db.get_schedule_settings(body.line) {
        // not a choice on this line: it covers everyone who signed the agreement
        Ok(settings) if settings.tracking_required => return fail(StatusCode::CONFLICT, "tracking_required"),
        Ok(settings) if settings.tracking || !body.active => {}
        Ok(_) => return fail(StatusCode::FORBIDDEN, "not_allowed"),
        Err(err) => return internal(err),
    }
    if let Err(err) = tracking::switch(body.line, &session.target, body.active) {
        return internal(err);
    }
    info!("Schedule: {} switched answer tracking {} on line {}", session.actor, if body.active { "on" } else { "off" }, body.line);
    reply(StatusCode::OK, json!({ "ok": true }))
}

#[derive(Deserialize)]
struct PersonBody {
    line: u64,
    admitted: bool,
    person: Option<String>,
}

/// An admin admits a respondent, or removes one (they left the team): no more access, and their hours stop counting
async fn change_person(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let body: PersonBody = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let session = match on_behalf_of(session, body.person.as_deref(), &own_server_name(&app.client)) {
        Ok(session) => session,
        Err(response) => return response,
    };
    match access(&app, &session, body.line).await {
        Ok(access) if access.is_admin => {}
        Ok(_) => return fail(StatusCode::FORBIDDEN, "not_allowed"),
        Err(response) => return response,
    }
    if body.admitted && !account_exists(&app, &session.target).await {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "unknown_person");
    }
    let db = DbManager::new();
    let saved = if body.admitted {
        db.admit_schedule_member(body.line, &session.target)
    } else {
        // someone who left has nothing counted any more
        db.set_tracking(body.line, &session.target, None).and_then(|()| db.set_schedule_blocked(body.line, &session.target, true))
    };
    if let Err(err) = saved {
        return internal(err);
    }
    let what = if body.admitted { "admitted" } else { "removed" };
    info!("Schedule: {} {what} {} on line {}", session.actor, session.target, body.line);
    reply(StatusCode::OK, json!({ "ok": true }))
}

#[derive(Deserialize)]
struct TeamQuery {
    line: u64,
}

/// Everyone's coming shifts on one line, for its administrators
async fn team(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    Query(query): Query<TeamQuery>,
    headers: HeaderMap,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let access = match access(&app, &session, query.line).await {
        Ok(access) if access.is_admin => access,
        Ok(_) => return fail(StatusCode::FORBIDDEN, "not_allowed"),
        Err(response) => return response,
    };
    let tz = access.tz;
    let now = Utc::now();
    let events = match service::open_calendar(query.line) {
        // far enough back to tell each respondent's last shift
        Ok(calendar) => calendar.list(now - chrono::Duration::days(rules::ACTIVITY_DAYS), now + chrono::Duration::days(HORIZON_DAYS)).await,
        Err(err) => Err(err),
    };
    let events = match events {
        Ok(events) => events,
        Err(err) => return refusal(Refusal::Calendar(err), tz),
    };
    let events = match service::counted(query.line, events, &access.own_server) {
        Ok(events) => events,
        Err(err) => return internal(err),
    };
    if let Err(err) = service::ensure_members(query.line, &access.own_server).await {
        return refusal(Refusal::Calendar(err), tz);
    }
    let mut people: std::collections::BTreeSet<String> = match DbManager::new().schedule_members(query.line) {
        Ok(members) => members.into_iter().collect(),
        Err(err) => return internal(err),
    };
    let shifts: Vec<Value> = events
        .iter()
        .filter_map(|o| Some((rules::title_user(&o.title, &access.own_server)?, o)))
        .inspect(|(person, o)| {
            if o.end > now - chrono::Duration::days(2) {
                people.insert(person.clone());
            }
        })
        .filter(|(_, o)| o.end > now)
        .map(|(person, o)| {
            let mut value = period(o.start, o.end, tz);
            value["person"] = json!(person);
            value
        })
        .collect();
    // the line's respondents, with where their verification stands (administrators only, like this whole answer)
    let mut respondents = Vec::new();
    let in_force = Agreement::current();
    match DbManager::new().schedule_members(query.line) {
        Ok(members) => {
            for user in members {
                let verification = verification::standing(&app.client, &user).await;
                let agreement = in_force.as_ref().and_then(|a| agreement::standing(a, &user));
                let activity = service::activity_of(&events, &user, &access.own_server, now, tz);
                let tracking = tracking::standing(query.line, &user, in_force.as_ref());
                respondents.push(json!({ "user": user, "verification": verification, "agreement": agreement, "activity": activity, "tracking": tracking }));
            }
        }
        Err(err) => return internal(err),
    }
    reply(StatusCode::OK, json!({ "server": access.own_server, "people": people, "shifts": shifts, "respondents": respondents }))
}

#[derive(Deserialize)]
struct ImportBody {
    line: u64,
    /// The address of the calendar, or
    url: Option<String>,
    /// the text of an .ics file
    ics: Option<String>,
    #[serde(default)]
    preview: bool,
}

/// An administrator copies another calendar into the built-in one
async fn import_calendar(
    State(app): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Extension(ViaProxy(via_proxy)): Extension<ViaProxy>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match authenticate(&headers, addr, via_proxy) {
        Ok(session) => session,
        Err(response) => return response,
    };
    let body: ImportBody = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let access = match access(&app, &session, body.line).await {
        Ok(access) if access.is_admin => access,
        Ok(_) => return fail(StatusCode::FORBIDDEN, "not_allowed"),
        Err(response) => return response,
    };
    if !matches!(DbManager::new().get_schedule_connection(body.line), Ok(Some((Connection::Builtin, _)))) {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "not_builtin");
    }
    let source = import::source_of(if body.ics.is_some() { None } else { body.url.as_deref() });
    let text = match (body.ics, body.url) {
        (Some(text), _) => Ok(text),
        (None, Some(url)) => import::fetch(&url).await,
        (None, None) => return fail(StatusCode::BAD_REQUEST, "bad_request"),
    };
    let result = match text {
        Ok(text) => import::into_line(body.line, &text, body.preview, &access.own_server, &source).await,
        Err(err) => Err(err),
    };
    match result {
        Ok(summary) => {
            if !body.preview {
                info!("Schedule: {} imported {} events into line {}", session.actor, summary.events, body.line);
            }
            reply(StatusCode::OK, json!(summary))
        }
        Err(err) => fail(StatusCode::UNPROCESSABLE_ENTITY, err.code()),
    }
}
