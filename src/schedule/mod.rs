//! Self-scheduling: a respondent types `!cedule` / `!schedule`, receives a link and manages their own shifts
//! on a web page. An admin does it for someone else with `!cedule @name`.
//!
//! The committee's calendar (Google, Outlook or CalDAV) stays the only place where shifts are stored:
//! SwitchBoard reads it as before and tells the bridge who is on duty. See docs/schedule.md.

pub mod calendar;
pub mod commands;
pub mod feed;
pub mod import;
pub mod links;
pub mod rules;
pub mod service;
pub mod setup;
pub mod tracking;
pub mod web;

use std::env;

use chrono_tz::Tz;

/// How far ahead the page lists and checks shifts
pub const HORIZON_DAYS: i64 = 26 * 7;

/// Time zone of the shifts typed on the page (`SCHEDULE_TIMEZONE`, default America/Toronto)
pub fn timezone() -> Tz {
    env::var("SCHEDULE_TIMEZONE").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(chrono_tz::America::Toronto)
}

/// The https address phones use to reach the page: `SCHEDULE_PUBLIC_URL`, else `WEB_PUBLIC_URL`
pub fn public_url() -> Option<String> {
    ["SCHEDULE_PUBLIC_URL", "WEB_PUBLIC_URL"]
        .iter()
        .filter_map(|name| env::var(name).ok())
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .find(|value| !value.is_empty())
}

/// A public address and at least one connected calendar
pub fn enabled() -> bool {
    public_url().is_some() && crate::db_manager::DbManager::new().schedule_lines().is_ok_and(|lines| !lines.is_empty())
}

/// Minutes a link stays usable (`SCHEDULE_LINK_MINUTES`, default 30)
pub fn link_minutes() -> i64 {
    env::var("SCHEDULE_LINK_MINUTES").ok().and_then(|v| v.parse().ok()).filter(|m| *m > 0).unwrap_or(30)
}

/// Who may change other people's shifts: `SCHEDULE_ADMINS` (every line) and `SCHEDULE_ADMINS_<line>`,
/// comma separated, "@bob" meaning "@bob:<the bridge's homeserver>"; and, per line, those a committee named in
/// SwitchBoard.
pub struct Admins {
    every_line: Vec<String>,
    by_line: Vec<(u64, Vec<String>)>,
}

impl Admins {
    /// Everyone named in `.env` or by a committee
    pub fn load(own_server: &str) -> Self {
        let mut admins = Self::from_vars(env::vars(), own_server);
        match crate::db_manager::DbManager::new().all_schedule_admins() {
            Ok(named) => admins.by_line.extend(named.into_iter().map(|(line, user)| (line, vec![user]))),
            Err(err) => tracing::error!("Schedule: the administrators could not be read: {err}"),
        }
        admins
    }

    pub fn from_vars(vars: impl Iterator<Item = (String, String)>, own_server: &str) -> Self {
        let list = |raw: &str| {
            raw.split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| crate::api::complete_user_id(&name.to_lowercase(), own_server))
                .collect::<Vec<_>>()
        };
        let mut admins = Admins { every_line: Vec::new(), by_line: Vec::new() };
        for (name, value) in vars {
            if name == "SCHEDULE_ADMINS" {
                admins.every_line = list(&value);
            } else if let Some(line) = name.strip_prefix("SCHEDULE_ADMINS_").and_then(|n| n.parse::<u64>().ok()) {
                admins.by_line.push((line, list(&value)));
            }
        }
        admins
    }

    /// Every administrator named for any line, once each
    pub fn everyone(&self) -> std::collections::BTreeSet<&str> {
        self.every_line.iter().chain(self.by_line.iter().flat_map(|(_, users)| users)).map(String::as_str).collect()
    }

    pub fn is_admin(&self, user: &str, line: u64) -> bool {
        self.every_line.iter().any(|a| a == user)
            || self.by_line.iter().any(|(id, users)| *id == line && users.iter().any(|a| a == user))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> impl Iterator<Item = (String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>().into_iter()
    }

    #[test]
    fn admins_are_global_or_per_line() {
        let admins = Admins::from_vars(
            vars(&[("SCHEDULE_ADMINS", " @Root , @boss:other.org"), ("SCHEDULE_ADMINS_2", "carol"), ("SCHEDULE_ADMINS_X", "@eve")]),
            "example.org",
        );
        assert!(admins.is_admin("@root:example.org", 1));
        assert!(admins.is_admin("@boss:other.org", 7));
        assert!(admins.is_admin("@carol:example.org", 2));
        assert!(!admins.is_admin("@carol:example.org", 1));
        assert!(!admins.is_admin("@eve:example.org", 2));
        assert!(!admins.is_admin("@root:other.org", 1));
        assert_eq!(admins.everyone().into_iter().collect::<Vec<_>>(), ["@boss:other.org", "@carol:example.org", "@root:example.org"]);
    }

    #[test]
    fn nobody_is_admin_without_settings() {
        assert!(!Admins::from_vars(vars(&[]), "example.org").is_admin("@a:example.org", 1));
    }
}
