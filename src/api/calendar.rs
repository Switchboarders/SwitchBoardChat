//! What SwitchBoard does with a committee's calendar, with the committee's own API token: see whether the bridge
//! has one, use its built-in calendar, read it (as SwitchBoard would read an ICS address), copy another
//! calendar into it and name its scheduling administrators. See docs/schedule.md.

use axum::Json;
use chrono::{Duration, Utc};
use matrix_sdk::Client;
use matrix_sdk::ruma::UserId;
use serde_json::{Value, json};
use tracing::{info, warn};

use super::{QueryStatus, ReturnQuery, complete_user_id, own_server_name};
use crate::crypto::{generate_token, hash_token};
use crate::db_manager::DbManager;
use crate::rooms;
use crate::schedule::calendar::Connection;
use crate::schedule::{feed, import, public_url, service, timezone};

/// The answer in `message` is JSON for `calendar_status`, `import_calendar` and `set_calendar_admins`, the ICS
/// text for `get_calendar`. On an error it is a short code, followed after a colon by the names it is about.
fn answer(querystatus: QueryStatus, message: String) -> Json<ReturnQuery> {
    Json(ReturnQuery { querystatus, message, vec_answer: vec![], vec_error: vec![] })
}

fn error(code: &str) -> Json<ReturnQuery> {
    answer(QueryStatus::Error, code.to_string())
}

fn database(err: impl std::fmt::Display) -> Json<ReturnQuery> {
    warn!("Calendar API: database error: {err}");
    error("internal")
}

/// The read-only address of a built-in calendar. The same one comes back after the calendar was switched off and on
/// again; it is made here for a calendar that was never given one to show.
fn feed_address(db: &DbManager, line: u64) -> rusqlite::Result<Option<String>> {
    let Some(base) = public_url() else {
        return Ok(None);
    };
    let token = db.schedule_feed_token(line)?.unwrap_or_else(|| generate_token(48));
    if db.schedule_line_of_feed(&hash_token(&token))? != Some(line) {
        db.set_schedule_feed(line, &token)?;
    }
    Ok(Some(format!("{base}/cedule/feed/{token}.ics")))
}

async fn status(line: u64, own_server: &str) -> Json<ReturnQuery> {
    let db = DbManager::new();
    let connection = match db.get_schedule_connection(line) {
        Ok(connection) => connection,
        Err(err) => return database(err),
    };
    // events kept from an earlier use of the built-in calendar, even while it is off
    let stored = db.schedule_events(line).map(|events| events.len()).unwrap_or_default();
    let mut body = json!({
        "provider": Value::Null,
        "name": Value::Null,
        "upcoming": Value::Null,
        "stored": stored,
        // without a public address nobody gets a `!cedule` link
        "page_enabled": public_url().is_some(),
        "feed_url": Value::Null,
        "imported": Value::Null,
        "admins": Value::Null,
        "guide_url": Value::Null,
    });
    if let Some(base) = public_url() {
        body["guide_url"] = json!({ "fr": format!("{base}/cedule/aide"), "en": format!("{base}/cedule/help") });
    }
    match db.schedule_admins(line) {
        Ok(admins) => body["admins"] = json!(admins),
        Err(err) => return database(err),
    }
    match db.last_schedule_import(line) {
        Ok(Some((source, events, at))) => body["imported"] = json!({ "source": source, "events": events, "at": at }),
        Ok(None) => {}
        Err(err) => return database(err),
    }
    if let Some((connection, name)) = connection {
        // a connected provider's feed address is the one given when it was connected (`schedule-connect`)
        if connection == Connection::Builtin {
            match feed_address(&db, line) {
                Ok(address) => body["feed_url"] = json!(address),
                Err(err) => return database(err),
            }
        }
        body["provider"] = json!(connection.provider());
        body["name"] = json!(name);
        let now = Utc::now();
        // null when the calendar cannot be read right now
        if let Ok(calendar) = service::open_calendar(line)
            && let Ok(events) = calendar.list(now, now + Duration::days(60)).await
            && let Ok(events) = service::counted(line, events, own_server)
        {
            body["upcoming"] = json!(events.len());
        }
    }
    answer(QueryStatus::Success, body.to_string())
}

/// Switches the built-in calendar on or off. A line connected to Google, Outlook or CalDAV keeps that
/// calendar either way. Events are kept when it is switched off.
fn use_builtin(line: u64, payload: &Value) -> Json<ReturnQuery> {
    let Some(wanted) = payload["use"].as_bool() else {
        return error("bad_request");
    };
    let db = DbManager::new();
    let connection = match db.get_schedule_connection(line) {
        Ok(connection) => connection,
        Err(err) => return database(err),
    };
    let asked_name: String = payload["name"].as_str().unwrap_or_default().trim().chars().take(60).collect();
    let result = match connection {
        None if wanted => {
            let name = if asked_name.is_empty() { format!("Line {line}") } else { asked_name };
            // its feed address is made when someone asks for it (`schedule-feed`)
            db.set_schedule_calendar(line, &name, &Connection::Builtin, &hash_token(&generate_token(48))).map(|_| ())
        }
        Some((Connection::Builtin, _)) if !wanted => db.delete_schedule_calendar(line).map(|_| ()),
        _ => Ok(()),
    };
    match result {
        Ok(()) => {
            info!("Calendar API: line {line} set its built-in calendar to {wanted}");
            answer(QueryStatus::Success, "ok".to_string())
        }
        Err(err) => database(err),
    }
}

async fn read(line: u64, own_server: &str) -> Json<ReturnQuery> {
    let now = Utc::now();
    let events = match service::open_calendar(line) {
        Ok(calendar) => calendar.list(now - Duration::days(feed::PAST_DAYS), now + Duration::days(feed::NEXT_DAYS)).await,
        Err(err) => Err(err),
    };
    match events.and_then(|events| service::counted(line, events, own_server)) {
        Ok(events) => answer(QueryStatus::Success, feed::to_ics(&events, timezone(), now)),
        // never an empty calendar: SwitchBoard then keeps its previous copy
        Err(err) => {
            warn!("Calendar API: the calendar of line {line} could not be read: {err}");
            error("calendar_unavailable")
        }
    }
}

async fn import_address(line: u64, own_server: &str, payload: &Value) -> Json<ReturnQuery> {
    let Some(address) = payload["url"].as_str() else {
        return error("bad_request");
    };
    match DbManager::new().get_schedule_connection(line) {
        Ok(Some((Connection::Builtin, _))) => {}
        Ok(_) => return error("not_builtin"),
        Err(err) => return database(err),
    }
    let preview = payload["preview"].as_bool().unwrap_or(false);
    let result = match import::fetch(address).await {
        Ok(text) => import::into_line(line, &text, preview, own_server, &import::source_of(Some(address))).await,
        Err(err) => Err(err),
    };
    match result {
        Ok(summary) => {
            if !preview {
                info!("Calendar API: line {line} imported {} events", summary.events);
            }
            answer(QueryStatus::Success, json!(summary).to_string())
        }
        Err(err) => error(err.code()),
    }
}

const MAX_ADMINS: usize = 20;

/// Full Matrix ids from what was typed ("cleo", "@cleo" or "@cleo:server"), once each
fn admin_names(typed: &[Value], own_server: &str) -> Vec<String> {
    let mut names = Vec::new();
    for name in typed.iter().filter_map(Value::as_str).map(str::trim).filter(|name| !name.is_empty()) {
        let name = complete_user_id(&name.to_lowercase(), own_server);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Replaces the line's administrators. All of them must be accounts of this homeserver: a mistyped name would
/// otherwise look accepted and give nobody the right.
async fn set_admins(line: u64, client: &Client, payload: &Value) -> Json<ReturnQuery> {
    let Some(typed) = payload["admins"].as_array() else {
        return error("bad_request");
    };
    let own_server = own_server_name(client);
    let names = admin_names(typed, &own_server);
    if names.len() > MAX_ADMINS {
        return error("too_many");
    }
    let mut unknown = Vec::new();
    for name in &names {
        let exists = match UserId::parse(name.as_str()) {
            Ok(user) => user.server_name().as_str() == own_server && rooms::do_user_exist(client, &user).await,
            Err(_) => false,
        };
        if !exists {
            unknown.push(name.as_str());
        }
    }
    if !unknown.is_empty() {
        return error(&format!("unknown_account:{}", unknown.join(", ")));
    }
    match DbManager::new().set_schedule_admins(line, &names) {
        Ok(()) => {
            info!("Calendar API: line {line} has {} scheduling administrator(s)", names.len());
            answer(QueryStatus::Success, json!(names).to_string())
        }
        Err(err) => database(err),
    }
}

/// Every command acts on the line of the token that was presented, never on another one
pub async fn calendar_command(command: &str, line: u64, client: &Client, payload: Value) -> Json<ReturnQuery> {
    // the administrator entry of the installation is not a committee
    match DbManager::new().schedule_candidate_lines() {
        Ok(lines) if lines.iter().any(|(id, _)| *id == line) => {}
        Ok(_) => return error("not_a_committee"),
        Err(err) => return database(err),
    }
    match command {
        "calendar_status" => status(line, &own_server_name(client)).await,
        "use_calendar" => use_builtin(line, &payload),
        "get_calendar" => read(line, &own_server_name(client)).await,
        "import_calendar" => import_address(line, &own_server_name(client), &payload).await,
        "set_calendar_admins" => set_admins(line, client, &payload).await,
        _ => error("bad_request"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_administrator_names_become_full_ids_once_each() {
        let typed = [json!(" Cleo "), json!("@cleo"), json!("@amy:other.org"), json!(""), json!(7)];
        assert_eq!(admin_names(&typed, "example.org"), ["@cleo:example.org", "@amy:other.org"]);
    }
}
