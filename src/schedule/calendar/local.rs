//! The bridge's own calendar: the same iCalendar resources a CalDAV server would hold (one per event or series),
//! kept in its database. Nothing else to install, and the bridge's backups include it.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;

use super::{NewShift, Occurrence, Scope, ical, occurrences_of};
use crate::db_manager::DbManager;

pub struct Local {
    db: DbManager,
    line: u64,
    tz: Tz,
}

impl Local {
    pub fn new(db: DbManager, line: u64, tz: Tz) -> Self {
        Self { db, line, tz }
    }

    pub fn list(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Occurrence>> {
        let mut out = Vec::new();
        for (uid, text) in self.db.schedule_events(self.line)? {
            out.extend(occurrences_of(&uid, &text, from, to, self.tz));
        }
        out.sort_by_key(|o| (o.start, o.end));
        Ok(out)
    }

    pub fn create(&self, shift: &NewShift) -> Result<()> {
        let uid = format!("{}@switchboardchat", crate::crypto::generate_token(32));
        let text = ical::new_event(&uid, &shift.title, shift.start, shift.end, shift.tz, shift.rrule().as_deref(), Utc::now());
        self.db.put_schedule_events(self.line, &[(uid, text)])?;
        Ok(())
    }

    /// Changes to one line are serialized by `service::line_lock`
    pub fn remove(&self, occurrence: &Occurrence, scope: Scope) -> Result<()> {
        // the id is "<uid>|<slot>", and a UID written by another program may itself hold a "|"
        let uid = occurrence.id.rsplit_once('|').context("Unknown event")?.0;
        let Some(text) = self.db.schedule_event(self.line, uid)? else {
            return Ok(());
        };
        match ical::remove_occurrence(&text, occurrence.original_start, scope, self.tz) {
            Some(text) => {
                self.db.put_schedule_events(self.line, &[(uid.to_string(), text)])?;
            }
            None => self.db.delete_schedule_event(self.line, uid)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, NaiveDateTime};

    use super::*;

    const TZ: Tz = chrono_tz::America::Toronto;

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn weekly(title: &str) -> NewShift {
        let start = NaiveDateTime::parse_from_str("2026-12-15 13:00", "%Y-%m-%d %H:%M").unwrap();
        NewShift { title: title.into(), start, end: start + Duration::hours(2), tz: TZ, weekly: true, until: Some("2027-01-05".parse().unwrap()) }
    }

    #[test]
    fn shifts_are_kept_per_line_and_edited_like_on_a_caldav_server() {
        let (db, path) = crate::db_manager::tests::temp_db("schedule-local");
        let calendar = Local::new(db, 2, TZ);
        calendar.create(&weekly("@alice:x")).unwrap();
        let (from, to) = (utc("2026-12-01T00:00:00Z"), utc("2027-02-01T00:00:00Z"));
        let all = calendar.list(from, to).unwrap();
        assert_eq!(all.len(), 4);
        assert!(all[0].series.is_some() && all[0].title == "@alice:x");
        assert!(Local::new(DbManager::at(&path), 3, TZ).list(from, to).unwrap().is_empty());

        calendar.remove(&all[1], Scope::One).unwrap();
        assert_eq!(calendar.list(from, to).unwrap().len(), 3);
        calendar.remove(&all[2], Scope::Following).unwrap();
        assert_eq!(calendar.list(from, to).unwrap().len(), 1);
        calendar.remove(&all[0], Scope::Following).unwrap();
        assert!(calendar.list(from, to).unwrap().is_empty());
        assert!(DbManager::at(&path).schedule_events(2).unwrap().is_empty());
        // already gone: nothing to do
        calendar.remove(&all[0], Scope::One).unwrap();
    }
}
