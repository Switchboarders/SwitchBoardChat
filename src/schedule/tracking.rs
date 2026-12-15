//! Which conversations each respondent answered, counted for the coordinators.
//!
//! Law 25, s. 8.1: this analyses a person's work, so a person is counted only after being told what is counted:
//! either they switch it on for themselves (the line offers it), or the line requires it and they have signed the
//! confidentiality agreement, which says so (and then counting starts the day they sign, never before).
//! Kept per respondent and conversation: the day, and whether they wrote in it. The conversation is a fingerprint
//! of its room: no message, nothing about the caller. Rows older than DAYS are deleted. See docs/law25.md.

use chrono::{Duration, Utc};
use matrix_sdk::Client;
use tracing::{info, warn};

use super::{service, timezone};
use crate::agreement::{self, Agreement};
use crate::crypto;
use crate::db_manager::DbManager;
use crate::userroom::UserRoom;

/// How long a count is kept, which is also the period shown
pub const DAYS: i64 = 60;
/// With no answer and fewer conversations than this, there is too little to mark someone
const MIN_JUDGED: u64 = 3;

/// Where one person stands on a line that counts
#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Standing {
    /// The person is counted: they switched it on, or the line requires it and they signed the agreement
    pub active: bool,
    /// The line requires it of every respondent: it is not a choice, and it starts when they sign the agreement
    pub required: bool,
    /// The first day the counts cover, when it was switched on less than DAYS ago
    pub since: Option<String>,
    /// Conversations in which a caller wrote while they were on duty
    pub received: u64,
    /// Those they wrote in
    pub answered: u64,
    /// The colour shown: "active" (one conversation in four or more), "some", "never", none when too little to tell
    pub level: Option<&'static str>,
}

fn level(received: u64, answered: u64) -> Option<&'static str> {
    match answered {
        0 if received >= MIN_JUDGED => Some("never"),
        0 => None,
        n if n * 4 >= received => Some("active"),
        _ => Some("some"),
    }
}

fn day(days_ago: i64) -> String {
    (Utc::now().with_timezone(&timezone()) - Duration::days(days_ago)).format("%Y-%m-%d").to_string()
}

/// What a line does about the counting
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counting {
    Off,
    /// Offered: each respondent decides for themselves
    Chosen,
    /// Required of everyone who signed the agreement
    Required,
}

fn counting(db: &DbManager, line: u64) -> Counting {
    match db.get_schedule_settings(line) {
        Ok(settings) if settings.tracking_required => Counting::Required,
        Ok(settings) if settings.tracking => Counting::Chosen,
        _ => Counting::Off,
    }
}

/// Whether a person is counted: they chose it, or the line requires it and they signed the agreement in force
fn is_counted(counting: Counting, chose: bool, signed: bool) -> bool {
    counting != Counting::Off && (chose || (counting == Counting::Required && signed))
}

fn signed(agreement: Option<&Agreement>, user: &str) -> bool {
    agreement.and_then(|agreement| agreement::standing(agreement, user)).is_some_and(|standing| standing.status == "signed")
}

/// Whether this person is counted now. The day a person becomes covered by a requirement is noted here.
fn counted(db: &DbManager, counting: Counting, agreement: Option<&Agreement>, line: u64, user: &str) -> rusqlite::Result<bool> {
    let chose = db.tracked_since(line, user)?.is_some();
    // the agreement is looked at only when it decides
    let covered = counting == Counting::Required && !chose && signed(agreement, user);
    if covered {
        db.set_required_tracking(line, user, &day(0))?;
    }
    Ok(is_counted(counting, chose, covered))
}

/// The person switches the counting of their own answers on or off
pub fn switch(line: u64, user: &str, on: bool) -> rusqlite::Result<()> {
    DbManager::new().set_tracking(line, user, on.then(|| day(0)).as_deref())
}

/// None when the line does not count. `agreement`: the one in force, if this server has one.
pub fn standing(line: u64, user: &str, agreement: Option<&Agreement>) -> Option<Standing> {
    let db = DbManager::new();
    let mode = counting(&db, line);
    if mode == Counting::Off {
        return None;
    }
    let read = counted(&db, mode, agreement, line, user).and_then(|counted| {
        if !counted {
            return Ok((false, None, (0, 0)));
        }
        let since = match db.tracked_since(line, user)? {
            Some(day) => Some(day),
            None => db.required_since(line, user)?,
        };
        Ok((true, since, db.chat_counts(line, user, &day(DAYS))?))
    });
    match read {
        Ok((active, since, (received, answered))) => Some(Standing {
            active,
            required: mode == Counting::Required,
            since: since.filter(|d| *d > day(DAYS)),
            received,
            answered,
            level: level(received, answered),
        }),
        Err(err) => {
            warn!("Schedule: database error: {err}");
            None
        }
    }
}

fn record(db: &DbManager, line: u64, user: &str, room_id: &str, answered: bool) {
    let written = db
        .record_chat(line, user, &crypto::hash_token(room_id), &day(0), answered)
        .and_then(|()| db.purge_chats(&day(DAYS)));
    if let Err(err) = written {
        warn!("Schedule: a conversation could not be counted: {err}");
    }
}

/// A caller's message reached the room of a line: those on duty were offered this conversation
pub fn received(line: u64, room_id: &str) {
    let db = DbManager::new();
    let mode = counting(&db, line);
    if mode == Counting::Off {
        return;
    }
    let agreement = Agreement::current();
    // only those who are counted: the database keeps no one else
    for user in db.get_call_center_respondant(line, true).ok().flatten().unwrap_or_default() {
        let user = user.to_lowercase();
        match counted(&db, mode, agreement.as_ref(), line, &user) {
            Ok(true) => record(&db, line, &user, room_id, false),
            Ok(false) => {}
            Err(err) => warn!("Schedule: a conversation could not be counted: {err}"),
        }
    }
}

/// A respondent wrote back in a caller's room
pub fn answered(line: u64, room_id: &str, user: &str) {
    let db = DbManager::new();
    let mode = counting(&db, line);
    if mode == Counting::Off {
        return;
    }
    let user = user.to_lowercase();
    match counted(&db, mode, Agreement::current().as_ref(), line, &user) {
        Ok(true) => record(&db, line, &user, room_id, true),
        Ok(false) => {}
        Err(err) => warn!("Schedule: a conversation could not be counted: {err}"),
    }
}

const WHY_FR: &str = "Pourquoi : des personnes nous écrivent quand elles ont besoin d'aide, et la coordination doit savoir qu'on leur répond vraiment. Ces comptes servent à prévoir des gardes tenues par des personnes qui répondent, à aider qui n'y arrive pas, et à retirer l'accès aux conversations aux personnes qui ne participent plus. Ils ne servent à rien d'autre.";
const WHY_EN: &str = "Why: people write to us when they need help, and the coordinators need to know they really get an answer. The counts are used to schedule people who answer, to help anyone who is struggling, and to withdraw access to conversations from those who no longer take part. They are used for nothing else.";

/// What is told to each respondent when the line offers the counting, or requires it
fn notice(required: bool) -> String {
    let (fr, en) = if required {
        (
            format!("ℹ️ Suivi des réponses (Loi 25). Pour chaque répondant, la coordination compte les conversations (textos et clavardage) reçues pendant ses gardes et celles auxquelles il répond. Ce suivi s'applique à tous les répondants de la ligne et fait partie de l'entente de confidentialité.\n\n{WHY_FR}\n\nLe comptage commence pour vous le jour où vous signez l'entente à jour : écrivez !entente pour la lire, puis !signer suivi de votre prénom et nom. Écrivez !cedule pour voir vos comptes.\n\nAucun message ni renseignement sur les appelants n'est gardé, seulement ces comptes, pendant {DAYS} jours, visibles par la coordination et par vous."),
            format!("ℹ️ Answer tracking (Law 25). For each respondent, the coordinators count the conversations (texts and web chat) received while on duty and those they answer. This applies to every respondent of the line and is part of the confidentiality agreement.\n\n{WHY_EN}\n\nCounting starts for you the day you sign the current agreement: write !agreement to read it, then !sign followed by your first and last name. Write !schedule to see your counts.\n\nNo message and nothing about callers is kept, only these counts, for {DAYS} days, seen by the coordinators and by you."),
        )
    } else {
        (
            format!("ℹ️ Suivi des réponses (Loi 25). La coordination propose de compter, pour chaque répondant, les conversations (textos et clavardage) reçues pendant ses gardes et celles auxquelles il répond.\n\n{WHY_FR}\n\nRien n'est compté pour vous tant que vous ne l'activez pas : écrivez !cedule, ouvrez le lien et touchez « Activer le suivi ».\n\nAucun message ni renseignement sur les appelants n'est gardé, seulement ces comptes, pendant {DAYS} jours, visibles par la coordination et par vous. Vous pouvez arrêter quand vous voulez, ce qui efface vos comptes."),
            format!("ℹ️ Answer tracking (Law 25). The coordinators propose to count, for each respondent, the conversations (texts and web chat) received while on duty and those they answer.\n\n{WHY_EN}\n\nNothing is counted for you until you turn it on: write !schedule, open the link and tap “Turn tracking on”.\n\nNo message and nothing about callers is kept, only these counts, for {DAYS} days, seen by the coordinators and by you. You can stop whenever you like, which erases your counts."),
        )
    };
    let officer = std::env::var("PRIVACY_OFFICER").ok().filter(|v| !v.trim().is_empty());
    let contact = officer.map(|who| {
        format!("\n\nResponsable de la protection des renseignements personnels / Person in charge of personal information: {}", who.trim())
    });
    format!("{fr}\n\n{en}{}", contact.unwrap_or_default())
}

/// Tells each respondent of the line, in their personal room, what would be counted and how to switch it on
/// (or, when `required`, that it is counted and what starts it)
pub async fn announce(client: Client, line: u64, own_server: String, required: bool) {
    if let Err(err) = service::ensure_members(line, &own_server).await {
        warn!("Schedule: the respondents of line {line} could not be listed: {err}");
    }
    let members = DbManager::new().schedule_members(line).unwrap_or_default();
    let user_room = UserRoom::new(client);
    let text = notice(required);
    let mut told = 0;
    for user in members {
        if !user_room.is_user_valid(&user).await {
            continue;
        }
        match user_room.send_message_to_user_room(&text, &user).await {
            Ok(()) => told += 1,
            Err(err) => warn!("Schedule: {user} could not be told about answer tracking: {err}"),
        }
    }
    info!("Schedule: {told} respondent(s) of line {line} told about answer tracking");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colour_follows_the_answers() {
        assert_eq!(level(0, 0), None);
        assert_eq!(level(2, 0), None); // too little to tell
        assert_eq!(level(3, 0), Some("never"));
        assert_eq!(level(1, 1), Some("active"));
        assert_eq!(level(8, 2), Some("active"));
        assert_eq!(level(9, 2), Some("some"));
    }

    #[test]
    fn the_notice_says_why_and_that_nothing_is_counted_yet() {
        let text = notice(false);
        for part in ["Pourquoi :", "Why:", "Rien n'est compté", "Nothing is counted", "Activer le suivi", "Turn tracking on", "!cedule", "!schedule"] {
            assert!(text.contains(part), "missing {part}");
        }
    }

    #[test]
    fn the_notice_of_a_required_counting_says_why_and_what_starts_it() {
        let text = notice(true);
        for part in ["Pourquoi :", "Why:", "entente de confidentialité", "confidentiality agreement", "!entente", "!agreement", "!signer", "!sign ", "60 jours", "60 days"] {
            assert!(text.contains(part), "missing {part}");
        }
        // there is nothing to turn on
        assert!(!text.contains("Activer le suivi") && !text.contains("Turn tracking on"));
    }

    #[test]
    fn who_is_counted() {
        use Counting::*;
        // not at all when the line does not count, whatever the person did
        assert!(!is_counted(Off, true, true));
        // offered: only those who chose it, signed or not
        assert!(is_counted(Chosen, true, false));
        assert!(!is_counted(Chosen, false, true));
        // required: those who signed the agreement, and those who had chosen it already
        assert!(is_counted(Required, false, true));
        assert!(is_counted(Required, true, false));
        assert!(!is_counted(Required, false, false));
    }
}
