//! The page links: a random token, stored hashed, that says who is editing whose shifts. The token is in the
//! address's fragment (`/cedule#…`), which browsers never send to a server or a proxy log.

use anyhow::Result;
use chrono::Utc;

use super::service::Session;
use super::{link_minutes, public_url};
use crate::crypto::{generate_token, hash_token};
use crate::db_manager::DbManager;

/// A new link for this session, or None when no public address is configured. Earlier links for the same two
/// people stop working.
pub fn issue(session: &Session) -> Result<Option<String>> {
    let Some(base) = public_url() else {
        return Ok(None);
    };
    let token = generate_token(48);
    let now = Utc::now().timestamp();
    DbManager::new().save_schedule_link(
        &hash_token(&token),
        &session.actor,
        &session.target,
        session.french,
        now,
        now + link_minutes() * 60,
    )?;
    Ok(Some(format!("{base}/cedule#{token}")))
}

pub fn session_of(token: &str) -> Result<Option<Session>> {
    if token.is_empty() || token.len() > 128 {
        return Ok(None);
    }
    let link = DbManager::new().get_schedule_link(&hash_token(token), Utc::now().timestamp())?;
    Ok(link.map(|(actor, target, french)| Session { actor, target, french }))
}
