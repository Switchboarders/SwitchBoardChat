//! Self-scheduling tables: how each line's calendar is reached, its settings, the page links, the people whose
//! self-scheduling is switched off, and the events of the built-in calendar (the shifts of a line connected to
//! Google, Outlook or CalDAV stay there).

use rusqlite::{Connection as Db, OptionalExtension, Result, params};

use super::DbManager;
use crate::crypto;
use crate::schedule::calendar::Connection;
use crate::schedule::rules::Settings;

const TABLES: [&str; 13] = [
    "schedule_calendar", "schedule_settings", "schedule_blocked", "schedule_link", "schedule_event", "schedule_feed",
    "schedule_import", "schedule_admin", "schedule_member", "schedule_member_seeded", "schedule_tracking",
    "schedule_answer", "schedule_required",
];

impl DbManager {
    pub(super) fn create_schedule_tables(conn: &Db) -> Result<()> {
        conn.execute_batch(
            "create table if not exists schedule_calendar (
                 id_call_center integer primary key,
                 name text not null,
                 connection text not null,
                 feed_token_hashed text not null
             );
             create table if not exists schedule_settings (
                 id_call_center integer primary key,
                 settings text not null
             );
             create table if not exists schedule_blocked (
                 id_call_center integer not null,
                 respondant_username text not null,
                 unique(id_call_center, respondant_username)
             );
             create table if not exists schedule_link (
                 token_hash text primary key,
                 actor text not null,
                 target text not null,
                 french integer not null,
                 expires_at integer not null
             );
             create table if not exists schedule_event (
                 id_call_center integer not null,
                 uid text not null,
                 ics text not null,
                 primary key(id_call_center, uid)
             );
             create table if not exists schedule_feed (
                 id_call_center integer primary key,
                 token text not null
             );
             create table if not exists schedule_import (
                 id_call_center integer primary key,
                 source text not null,
                 events integer not null,
                 imported_at integer not null
             );
             create table if not exists schedule_admin (
                 id_call_center integer not null,
                 username text not null,
                 unique(id_call_center, username)
             );
             create table if not exists schedule_member (
                 id_call_center integer not null,
                 respondant_username text not null,
                 unique(id_call_center, respondant_username)
             );
             create table if not exists schedule_member_seeded (
                 id_call_center integer primary key
             );
             create table if not exists schedule_tracking (
                 id_call_center integer not null,
                 respondant_username text not null,
                 since text not null,
                 unique(id_call_center, respondant_username)
             );
             create table if not exists schedule_required (
                 id_call_center integer not null,
                 respondant_username text not null,
                 since text not null,
                 unique(id_call_center, respondant_username)
             );
             create table if not exists schedule_answer (
                 id_call_center integer not null,
                 respondant_username text not null,
                 chat text not null,
                 day text not null,
                 answered integer not null,
                 unique(id_call_center, respondant_username, chat)
             );",
        )
    }

    /// Removes everything kept for the committee that owns this API token (links expire by themselves)
    pub(super) fn delete_schedule_of_token(conn: &Db, token_hash: &str) -> Result<()> {
        for table in TABLES.iter().filter(|t| **t != "schedule_link") {
            conn.execute(
                &format!("DELETE FROM {table} WHERE id_call_center IN (SELECT id_call_center FROM call_center WHERE sb_chat_api_token_hashed = ?1)"),
                params![token_hash],
            )?;
        }
        Ok(())
    }

    fn open(&self) -> Result<Db> {
        Db::open(&self.path)
    }

    /// Committees of the installation, without the administrator entry: (id, phone number, 0 for web only)
    pub fn schedule_candidate_lines(&self) -> Result<Vec<(u64, u64)>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT id_call_center, COALESCE(call_center_did, 0) FROM call_center WHERE privilege_level <= 100 ORDER BY id_call_center",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    pub fn set_schedule_calendar(&self, line: u64, name: &str, connection: &Connection, feed_token_hash: &str) -> Result<()> {
        self.open()?.execute(
            "INSERT OR REPLACE INTO schedule_calendar (id_call_center, name, connection, feed_token_hashed) VALUES (?1, ?2, ?3, ?4)",
            params![line, name, seal(connection), feed_token_hash],
        )?;
        Ok(())
    }

    /// Replaces the stored sign-in of a connected line
    pub fn update_schedule_connection(&self, line: u64, connection: &Connection) -> Result<()> {
        self.open()?.execute("UPDATE schedule_calendar SET connection = ?1 WHERE id_call_center = ?2", params![seal(connection), line])?;
        Ok(())
    }

    /// Gives a line's calendar this feed address. It is also kept, encrypted, to be shown to the committee again.
    pub fn set_schedule_feed(&self, line: u64, token: &str) -> Result<bool> {
        let conn = self.open()?;
        let changed = conn.execute(
            "UPDATE schedule_calendar SET feed_token_hashed = ?1 WHERE id_call_center = ?2",
            params![crypto::hash_token(token), line],
        )?;
        if changed > 0 {
            conn.execute(
                "INSERT OR REPLACE INTO schedule_feed (id_call_center, token) VALUES (?1, ?2)",
                params![line, crypto::seal_secret(token)],
            )?;
        }
        Ok(changed > 0)
    }

    /// The feed token last given to this line, whether or not its calendar still answers to it
    pub fn schedule_feed_token(&self, line: u64) -> Result<Option<String>> {
        let sealed: Option<String> = self
            .open()?
            .query_row("SELECT token FROM schedule_feed WHERE id_call_center = ?1", params![line], |row| row.get(0))
            .optional()?;
        Ok(sealed.map(|sealed| crypto::open_secret(&sealed)))
    }

    /// Notes where the last copy into the built-in calendar came from: a host name or "file", never an address
    pub fn record_schedule_import(&self, line: u64, source: &str, events: usize, at: i64) -> Result<()> {
        self.open()?.execute(
            "INSERT OR REPLACE INTO schedule_import (id_call_center, source, events, imported_at) VALUES (?1, ?2, ?3, ?4)",
            params![line, source, events, at],
        )?;
        Ok(())
    }

    /// (source, events, time) of the last copy
    pub fn last_schedule_import(&self, line: u64) -> Result<Option<(String, usize, i64)>> {
        self.open()?
            .query_row("SELECT source, events, imported_at FROM schedule_import WHERE id_call_center = ?1", params![line], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()
    }

    pub fn delete_schedule_calendar(&self, line: u64) -> Result<bool> {
        Ok(self.open()?.execute("DELETE FROM schedule_calendar WHERE id_call_center = ?1", params![line])? > 0)
    }

    /// The connection and the display name of a line's calendar
    pub fn get_schedule_connection(&self, line: u64) -> Result<Option<(Connection, String)>> {
        let conn = self.open()?;
        let row: Option<(String, String)> = conn
            .query_row("SELECT connection, name FROM schedule_calendar WHERE id_call_center = ?1", params![line], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        Ok(row.and_then(|(sealed, name)| serde_json::from_str(&crypto::open_secret(&sealed)).ok().map(|c| (c, name))))
    }

    /// Lines that have a calendar: (id, display name)
    pub fn schedule_lines(&self) -> Result<Vec<(u64, String)>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT id_call_center, name FROM schedule_calendar ORDER BY id_call_center")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    pub fn schedule_line_of_feed(&self, feed_token_hash: &str) -> Result<Option<u64>> {
        self.open()?
            .query_row("SELECT id_call_center FROM schedule_calendar WHERE feed_token_hashed = ?1", params![feed_token_hash], |row| row.get(0))
            .optional()
    }

    pub fn get_schedule_settings(&self, line: u64) -> Result<Settings> {
        let text: Option<String> = self
            .open()?
            .query_row("SELECT settings FROM schedule_settings WHERE id_call_center = ?1", params![line], |row| row.get(0))
            .optional()?;
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    pub fn set_schedule_settings(&self, line: u64, settings: &Settings) -> Result<()> {
        let text = serde_json::to_string(settings).expect("settings are plain data");
        self.open()?.execute("INSERT OR REPLACE INTO schedule_settings (id_call_center, settings) VALUES (?1, ?2)", params![line, text])?;
        Ok(())
    }

    /// The person switches the counting of their answers on (`since` that day), or off, which erases what was counted
    /// (also what was counted because the line requires it: this is also how a person who leaves is forgotten)
    pub fn set_tracking(&self, line: u64, user: &str, since: Option<&str>) -> Result<()> {
        let conn = self.open()?;
        if let Some(since) = since {
            conn.execute(
                "INSERT OR IGNORE INTO schedule_tracking (id_call_center, respondant_username, since) VALUES (?1, ?2, ?3)",
                params![line, user, since],
            )?;
        } else {
            for table in ["schedule_tracking", "schedule_required", "schedule_answer"] {
                conn.execute(&format!("DELETE FROM {table} WHERE id_call_center = ?1 AND respondant_username = ?2"), params![line, user])?;
            }
        }
        Ok(())
    }

    /// The line requires the counting and this person is covered (they signed the agreement that says so): from that
    /// day. Kept apart from the person's own choice, so that it can be taken back without touching the choice.
    pub fn set_required_tracking(&self, line: u64, user: &str, since: &str) -> Result<()> {
        self.open()?.execute(
            "INSERT OR IGNORE INTO schedule_required (id_call_center, respondant_username, since) VALUES (?1, ?2, ?3)",
            params![line, user, since],
        )?;
        Ok(())
    }

    /// The day the counting began for this person because the line requires it
    pub fn required_since(&self, line: u64, user: &str) -> Result<Option<String>> {
        self.open()?
            .query_row(
                "SELECT since FROM schedule_required WHERE id_call_center = ?1 AND respondant_username = ?2",
                params![line, user],
                |row| row.get(0),
            )
            .optional()
    }

    /// The line stops requiring the counting: what was counted for people who never chose it is erased
    pub fn stop_required_tracking(&self, line: u64) -> Result<()> {
        let conn = self.open()?;
        conn.execute(
            "DELETE FROM schedule_answer WHERE id_call_center = ?1 AND NOT EXISTS(
                 SELECT 1 FROM schedule_tracking t WHERE t.id_call_center = schedule_answer.id_call_center
                 AND t.respondant_username = schedule_answer.respondant_username)",
            params![line],
        )?;
        conn.execute("DELETE FROM schedule_required WHERE id_call_center = ?1", params![line])?;
        Ok(())
    }

    /// The line stops counting: nothing counted or switched on is kept
    pub fn stop_tracking_line(&self, line: u64) -> Result<()> {
        let conn = self.open()?;
        for table in ["schedule_tracking", "schedule_required", "schedule_answer"] {
            conn.execute(&format!("DELETE FROM {table} WHERE id_call_center = ?1"), params![line])?;
        }
        Ok(())
    }

    /// The day the person switched the counting on, when it is on
    pub fn tracked_since(&self, line: u64, user: &str) -> Result<Option<String>> {
        self.open()?
            .query_row(
                "SELECT since FROM schedule_tracking WHERE id_call_center = ?1 AND respondant_username = ?2",
                params![line, user],
                |row| row.get(0),
            )
            .optional()
    }

    /// One conversation of a person who is counted: who switched it on, or whom the line requires (nothing for anyone
    /// else). Once answered, it stays so.
    pub fn record_chat(&self, line: u64, user: &str, chat: &str, day: &str, answered: bool) -> Result<()> {
        self.open()?.execute(
            "INSERT INTO schedule_answer (id_call_center, respondant_username, chat, day, answered)
             SELECT ?1, ?2, ?3, ?4, ?5
             WHERE EXISTS(SELECT 1 FROM schedule_tracking WHERE id_call_center = ?1 AND respondant_username = ?2)
                OR EXISTS(SELECT 1 FROM schedule_required WHERE id_call_center = ?1 AND respondant_username = ?2)
             ON CONFLICT(id_call_center, respondant_username, chat) DO UPDATE SET answered = max(answered, excluded.answered)",
            params![line, user, chat, day, answered],
        )?;
        Ok(())
    }

    pub fn purge_chats(&self, before_day: &str) -> Result<()> {
        self.open()?.execute("DELETE FROM schedule_answer WHERE day < ?1", params![before_day])?;
        Ok(())
    }

    /// (conversations received, answered) since that day
    pub fn chat_counts(&self, line: u64, user: &str, since_day: &str) -> Result<(u64, u64)> {
        self.open()?.query_row(
            "SELECT count(*), COALESCE(sum(answered), 0) FROM schedule_answer
             WHERE id_call_center = ?1 AND respondant_username = ?2 AND day >= ?3",
            params![line, user, since_day],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    /// Whether the line's first list of admitted respondents has been made
    pub fn schedule_members_seeded(&self, line: u64) -> Result<bool> {
        self.open()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM schedule_member_seeded WHERE id_call_center = ?1)",
            params![line],
            |row| row.get(0),
        )
    }

    /// Makes that first list: all or nothing, so a failure is simply tried again
    pub fn seed_schedule_members(&self, line: u64, users: &[String]) -> Result<()> {
        let mut conn = self.open()?;
        let transaction = conn.transaction()?;
        for user in users {
            transaction.execute(
                "INSERT OR IGNORE INTO schedule_member (id_call_center, respondant_username) VALUES (?1, ?2)",
                params![line, user],
            )?;
        }
        transaction.execute("INSERT OR IGNORE INTO schedule_member_seeded (id_call_center) VALUES (?1)", params![line])?;
        transaction.commit()
    }

    /// Adds respondents without bringing back anyone an administrator removed (a copied calendar names them too)
    pub fn add_schedule_members(&self, line: u64, users: &[String]) -> Result<()> {
        let mut conn = self.open()?;
        let transaction = conn.transaction()?;
        for user in users {
            transaction.execute(
                "INSERT OR IGNORE INTO schedule_member (id_call_center, respondant_username) VALUES (?1, ?2)",
                params![line, user],
            )?;
        }
        transaction.commit()
    }

    /// An administrator admits someone, whether new or removed earlier
    pub fn admit_schedule_member(&self, line: u64, user: &str) -> Result<()> {
        self.add_schedule_members(line, &[user.to_string()])?;
        self.set_schedule_blocked(line, user, false)
    }

    /// Admitted on the line and not removed since
    pub fn is_schedule_member(&self, line: u64, user: &str) -> Result<bool> {
        self.open()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM schedule_member WHERE id_call_center = ?1 AND respondant_username = ?2)
                AND NOT EXISTS(SELECT 1 FROM schedule_blocked WHERE id_call_center = ?1 AND respondant_username = ?2)",
            params![line, user],
            |row| row.get(0),
        )
    }

    pub fn schedule_members(&self, line: u64) -> Result<Vec<String>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT respondant_username FROM schedule_member WHERE id_call_center = ?1 AND respondant_username NOT IN
                (SELECT respondant_username FROM schedule_blocked WHERE id_call_center = ?1) ORDER BY respondant_username",
        )?;
        let rows = stmt.query_map(params![line], |row| row.get(0))?;
        rows.collect()
    }

    /// People removed from the line by an administrator
    pub fn schedule_removed(&self, line: u64) -> Result<Vec<String>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT respondant_username FROM schedule_blocked WHERE id_call_center = ?1")?;
        let rows = stmt.query_map(params![line], |row| row.get(0))?;
        rows.collect()
    }

    pub fn set_schedule_blocked(&self, line: u64, user: &str, blocked: bool) -> Result<()> {
        let sql = if blocked {
            "INSERT OR IGNORE INTO schedule_blocked (id_call_center, respondant_username) VALUES (?1, ?2)"
        } else {
            "DELETE FROM schedule_blocked WHERE id_call_center = ?1 AND respondant_username = ?2"
        };
        self.open()?.execute(sql, params![line, user])?;
        Ok(())
    }

    pub fn is_schedule_blocked(&self, line: u64, user: &str) -> Result<bool> {
        self.open()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM schedule_blocked WHERE id_call_center = ?1 AND respondant_username = ?2)",
            params![line, user],
            |row| row.get(0),
        )
    }

    /// The administrators a committee named for its own line, in the order given
    pub fn schedule_admins(&self, line: u64) -> Result<Vec<String>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT username FROM schedule_admin WHERE id_call_center = ?1 ORDER BY rowid")?;
        let rows = stmt.query_map(params![line], |row| row.get(0))?;
        rows.collect()
    }

    /// (line, administrator) for every line
    pub fn all_schedule_admins(&self) -> Result<Vec<(u64, String)>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT id_call_center, username FROM schedule_admin ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// Replaces a line's list, all or nothing
    pub fn set_schedule_admins(&self, line: u64, users: &[String]) -> Result<()> {
        let mut conn = self.open()?;
        let transaction = conn.transaction()?;
        transaction.execute("DELETE FROM schedule_admin WHERE id_call_center = ?1", params![line])?;
        for user in users {
            transaction.execute("INSERT OR IGNORE INTO schedule_admin (id_call_center, username) VALUES (?1, ?2)", params![line, user])?;
        }
        transaction.commit()
    }

    /// The built-in calendar of a line: (UID, iCalendar text) of every event or series
    pub fn schedule_events(&self, line: u64) -> Result<Vec<(String, String)>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT uid, ics FROM schedule_event WHERE id_call_center = ?1 ORDER BY uid")?;
        let rows = stmt.query_map(params![line], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    pub fn schedule_event(&self, line: u64, uid: &str) -> Result<Option<String>> {
        self.open()?
            .query_row("SELECT ics FROM schedule_event WHERE id_call_center = ?1 AND uid = ?2", params![line, uid], |row| row.get(0))
            .optional()
    }

    /// Adds or replaces events, all or none. Returns how many replaced one that was there.
    pub fn put_schedule_events(&self, line: u64, events: &[(String, String)]) -> Result<usize> {
        let mut conn = self.open()?;
        let transaction = conn.transaction()?;
        let mut replaced = 0;
        for (uid, ics) in events {
            replaced += transaction.execute("DELETE FROM schedule_event WHERE id_call_center = ?1 AND uid = ?2", params![line, uid])?;
            transaction.execute("INSERT INTO schedule_event (id_call_center, uid, ics) VALUES (?1, ?2, ?3)", params![line, uid, ics])?;
        }
        transaction.commit()?;
        Ok(replaced)
    }

    pub fn delete_schedule_event(&self, line: u64, uid: &str) -> Result<()> {
        self.open()?.execute("DELETE FROM schedule_event WHERE id_call_center = ?1 AND uid = ?2", params![line, uid])?;
        Ok(())
    }

    /// Stores a new link; the earlier ones for the same two people stop working, expired ones are purged
    pub fn save_schedule_link(&self, token_hash: &str, actor: &str, target: &str, french: bool, now: i64, expires_at: i64) -> Result<()> {
        let conn = self.open()?;
        conn.execute("DELETE FROM schedule_link WHERE expires_at <= ?1 OR (actor = ?2 AND target = ?3)", params![now, actor, target])?;
        conn.execute(
            "INSERT INTO schedule_link (token_hash, actor, target, french, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![token_hash, actor, target, french, expires_at],
        )?;
        Ok(())
    }

    /// (actor, target, french) of a link that is still valid
    pub fn get_schedule_link(&self, token_hash: &str, now: i64) -> Result<Option<(String, String, bool)>> {
        self.open()?
            .query_row(
                "SELECT actor, target, french FROM schedule_link WHERE token_hash = ?1 AND expires_at > ?2",
                params![token_hash, now],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
    }
}

fn seal(connection: &Connection) -> String {
    crypto::seal_secret(&serde_json::to_string(connection).expect("a connection is plain data"))
}

#[cfg(test)]
mod tests {
    use super::super::tests::temp_db;
    use super::*;
    use crate::schedule::rules::Mode;

    #[test]
    fn a_calendar_password_is_sealed_and_read_back() {
        let (db, path) = temp_db("schedule-calendar");
        let connection = Connection::CalDav { url: "https://cal.example.org/c/".into(), username: "u".into(), password: "not-a-real-password".into() };
        db.set_schedule_calendar(2, "Line", &connection, "feed-hash").unwrap();
        assert_eq!(db.schedule_feed_token(2).unwrap(), None);
        let stored: String = Db::open(&path).unwrap().query_row("SELECT connection FROM schedule_calendar", [], |r| r.get(0)).unwrap();
        assert!(stored.starts_with("enc:") && !stored.contains("not-a-real-password"), "{stored}");
        assert!(db.get_schedule_connection(2).unwrap() == Some((connection, "Line".into())));
        assert_eq!(db.schedule_line_of_feed("feed-hash").unwrap(), Some(2));
        assert_eq!(db.schedule_line_of_feed("other").unwrap(), None);
        assert!(db.set_schedule_feed(2, "new-token").unwrap());
        assert_eq!(db.schedule_line_of_feed("feed-hash").unwrap(), None);
        assert_eq!(db.schedule_line_of_feed(&crypto::hash_token("new-token")).unwrap(), Some(2));
        assert_eq!(db.schedule_feed_token(2).unwrap(), Some("new-token".into()));
        let sealed: String = Db::open(&path).unwrap().query_row("SELECT token FROM schedule_feed", [], |r| r.get(0)).unwrap();
        assert!(sealed.starts_with("enc:") && !sealed.contains("new-token"), "{sealed}");
        assert!(!db.set_schedule_feed(3, "for-no-calendar").unwrap());
        assert_eq!(db.schedule_feed_token(3).unwrap(), None);
        assert!(db.delete_schedule_calendar(2).unwrap());
        assert!(db.schedule_lines().unwrap().is_empty());
    }

    #[test]
    fn links_expire_and_a_new_one_replaces_the_old() {
        let (db, _) = temp_db("schedule-link");
        db.save_schedule_link("h1", "@admin:x", "@bob:x", true, 100, 200).unwrap();
        assert_eq!(db.get_schedule_link("h1", 199).unwrap(), Some(("@admin:x".into(), "@bob:x".into(), true)));
        assert_eq!(db.get_schedule_link("h1", 200).unwrap(), None);
        db.save_schedule_link("h2", "@admin:x", "@carol:x", false, 100, 200).unwrap();
        db.save_schedule_link("h3", "@admin:x", "@bob:x", false, 150, 300).unwrap();
        assert_eq!(db.get_schedule_link("h1", 150).unwrap(), None);
        assert!(db.get_schedule_link("h2", 150).unwrap().is_some());
        assert!(db.get_schedule_link("h3", 150).unwrap().is_some());
    }

    #[test]
    fn settings_and_blocked_people_are_per_line() {
        let (db, _) = temp_db("schedule-settings");
        assert_eq!(db.get_schedule_settings(1).unwrap(), Settings::default());
        let settings = Settings { mode: Mode::Blocks, ..Settings::default() };
        db.set_schedule_settings(1, &settings).unwrap();
        assert_eq!(db.get_schedule_settings(1).unwrap(), settings);
        assert_eq!(db.get_schedule_settings(2).unwrap(), Settings::default());
        db.set_schedule_blocked(1, "@bob:x", true).unwrap();
        db.set_schedule_blocked(1, "@bob:x", true).unwrap();
        assert!(db.is_schedule_blocked(1, "@bob:x").unwrap());
        assert!(!db.is_schedule_blocked(2, "@bob:x").unwrap());
        db.set_schedule_blocked(1, "@bob:x", false).unwrap();
        assert!(!db.is_schedule_blocked(1, "@bob:x").unwrap());
        db.set_schedule_admins(1, &["@zed:x".into(), "@amy:x".into()]).unwrap();
        db.set_schedule_admins(2, &["@bob:x".into()]).unwrap();
        assert_eq!(db.schedule_admins(1).unwrap(), ["@zed:x", "@amy:x"]);
        db.set_schedule_admins(1, &["@amy:x".into()]).unwrap();
        assert_eq!(db.all_schedule_admins().unwrap(), [(2, "@bob:x".to_string()), (1, "@amy:x".to_string())]);
        db.set_schedule_admins(1, &[]).unwrap();
        assert!(db.schedule_admins(1).unwrap().is_empty());
    }

    #[test]
    fn respondents_are_admitted_removed_and_admitted_again() {
        let (db, _) = temp_db("schedule-members");
        assert!(!db.schedule_members_seeded(1).unwrap());
        db.seed_schedule_members(1, &["@bob:x".into()]).unwrap();
        assert!(db.schedule_members_seeded(1).unwrap());
        assert!(db.is_schedule_member(1, "@bob:x").unwrap() && !db.is_schedule_member(2, "@bob:x").unwrap());
        db.set_schedule_blocked(1, "@bob:x", true).unwrap();
        // a copied calendar that names him does not bring him back
        db.add_schedule_members(1, &["@bob:x".into(), "@amy:x".into()]).unwrap();
        assert_eq!(db.schedule_members(1).unwrap(), ["@amy:x"]);
        assert_eq!(db.schedule_removed(1).unwrap(), ["@bob:x"]);
        assert!(!db.is_schedule_member(1, "@bob:x").unwrap());
        db.admit_schedule_member(1, "@bob:x").unwrap();
        assert_eq!(db.schedule_members(1).unwrap(), ["@amy:x", "@bob:x"]);
        assert!(db.schedule_removed(1).unwrap().is_empty());
    }

    #[test]
    fn deleting_a_committee_forgets_its_calendar() {
        let (db, _) = temp_db("schedule-delete");
        let (token, _) = db.create_or_update_call_center("user", "password-for-test", 5550000001, 0, false).unwrap();
        let line = db.schedule_candidate_lines().unwrap().last().unwrap().0;
        db.set_schedule_calendar(line, "Line", &Connection::Builtin, "h").unwrap();
        db.put_schedule_events(line, &[("u".into(), "ics".into())]).unwrap();
        db.set_schedule_feed(line, "feed").unwrap();
        db.set_schedule_admins(line, &["@amy:x".into()]).unwrap();
        db.record_schedule_import(line, "calendar.example.org", 1, 100).unwrap();
        assert_eq!(db.last_schedule_import(line).unwrap(), Some(("calendar.example.org".into(), 1, 100)));
        db.delete_call_center_by_token(token).unwrap();
        assert_eq!(db.schedule_feed_token(line).unwrap(), None);
        assert_eq!(db.last_schedule_import(line).unwrap(), None);
        assert!(db.schedule_admins(line).unwrap().is_empty());
        assert!(db.schedule_lines().unwrap().is_empty());
        assert!(db.schedule_events(line).unwrap().is_empty());
    }

    #[test]
    fn only_those_who_switched_it_on_are_counted() {
        let (db, _path) = temp_db("schedule-tracking");
        let counts = |user: &str| db.chat_counts(2, user, "2026-01-01").unwrap();
        // nothing before the person switched it on
        db.record_chat(2, "@ann:x", "one", "2026-03-01", false).unwrap();
        assert_eq!(counts("@ann:x"), (0, 0));
        db.set_tracking(2, "@ann:x", Some("2026-02-28")).unwrap();
        db.set_tracking(2, "@ann:x", Some("2026-02-28")).unwrap();
        db.record_chat(2, "@ann:x", "one", "2026-03-01", false).unwrap();
        db.record_chat(2, "@ann:x", "one", "2026-03-02", false).unwrap();
        db.record_chat(2, "@ann:x", "two", "2026-03-02", false).unwrap();
        db.record_chat(2, "@bob:x", "one", "2026-03-01", true).unwrap();
        assert_eq!((counts("@ann:x"), counts("@bob:x")), ((2, 0), (0, 0)));
        // answering counts once, and another message does not undo it
        db.record_chat(2, "@ann:x", "one", "2026-03-03", true).unwrap();
        db.record_chat(2, "@ann:x", "one", "2026-03-04", false).unwrap();
        assert_eq!(counts("@ann:x"), (2, 1));
        // the day is the first one, so that old conversations leave
        db.purge_chats("2026-03-02").unwrap();
        assert_eq!(counts("@ann:x"), (1, 0));
        // switching it off erases the counts
        db.set_tracking(2, "@ann:x", None).unwrap();
        assert_eq!(db.tracked_since(2, "@ann:x").unwrap(), None);
        assert_eq!(counts("@ann:x"), (0, 0));
        db.set_tracking(2, "@ann:x", Some("2026-02-28")).unwrap();
        db.record_chat(2, "@ann:x", "three", "2026-03-05", true).unwrap();
        db.stop_tracking_line(2).unwrap();
        assert_eq!(db.tracked_since(2, "@ann:x").unwrap(), None);
        assert_eq!(counts("@ann:x"), (0, 0));
    }

    #[test]
    fn a_required_line_counts_those_it_covers_and_forgets_them_when_it_stops() {
        let (db, _path) = temp_db("schedule-required");
        let counts = |user: &str| db.chat_counts(2, user, "2026-01-01").unwrap();
        // Ann chose it, Bob is covered by the requirement, Cy is neither
        db.set_tracking(2, "@ann:x", Some("2026-02-28")).unwrap();
        db.set_required_tracking(2, "@bob:x", "2026-03-01").unwrap();
        db.set_required_tracking(2, "@bob:x", "2026-03-09").unwrap();
        assert_eq!(db.required_since(2, "@bob:x").unwrap().as_deref(), Some("2026-03-01"));
        for user in ["@ann:x", "@bob:x", "@cy:x"] {
            db.record_chat(2, user, "one", "2026-03-02", true).unwrap();
        }
        assert_eq!((counts("@ann:x"), counts("@bob:x"), counts("@cy:x")), ((1, 1), (1, 1), (0, 0)));
        // the requirement ends: what was counted only because of it goes, and what a person chose stays
        db.stop_required_tracking(2).unwrap();
        assert_eq!((counts("@ann:x"), counts("@bob:x")), ((1, 1), (0, 0)));
        assert_eq!(db.required_since(2, "@bob:x").unwrap(), None);
        assert_eq!(db.tracked_since(2, "@ann:x").unwrap().as_deref(), Some("2026-02-28"));
        // a person who leaves is forgotten whichever way they were counted
        db.set_required_tracking(2, "@bob:x", "2026-03-01").unwrap();
        db.record_chat(2, "@bob:x", "two", "2026-03-03", false).unwrap();
        db.set_tracking(2, "@bob:x", None).unwrap();
        assert_eq!((db.required_since(2, "@bob:x").unwrap(), counts("@bob:x")), (None, (0, 0)));
        // and the whole line is cleared at once
        db.set_required_tracking(2, "@bob:x", "2026-03-01").unwrap();
        db.stop_tracking_line(2).unwrap();
        assert_eq!(db.required_since(2, "@bob:x").unwrap(), None);
    }
}
