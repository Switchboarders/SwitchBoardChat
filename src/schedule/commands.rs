//! `!cedule` / `!schedule`: answers with a page link. The link is only ever posted in the personal room of the
//! person who asked.

use std::collections::HashSet;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::UserId;
use tracing::{error, info, warn};

use super::rules::is_matrix_name;
use super::service::{self, Session, lines_for};
use super::{Admins, links, link_minutes, public_url};
use crate::api::{complete_user_id, own_server_name};
use crate::db_manager::DbManager;
use crate::rooms;
use crate::userroom::UserRoom;

/// The reply in a caller's conversation room, where the link itself must not appear
const SENT_TO_PERSONAL_ROOM: &str = "📅 La réponse est dans votre salle personnelle. / The answer is in your personal room.";
const ADMIN_ROOM_EVERY: Duration = Duration::from_secs(60);
const ADMIN_WELCOME: &str = "📅 Horaires : écrivez ici !cedule @nom pour admettre une personne ou changer ses heures, et !aide pour le guide.\nSchedules: write !schedule @name here to admit someone or change their hours, and !help for the guide.";
const PERSON_WELCOME: &str = "📅 Écrivez ici !cedule pour voir et changer vos heures de réponse.\nWrite !schedule here to see and change the times you answer.";
const PERSONAL_ROOM_FAILED: &str = "Impossible d'écrire dans votre salle personnelle. Réessayez. / Could not write to your personal room. Please try again.";

#[derive(Debug, PartialEq)]
pub enum TargetError {
    SeveralPeople,
    NotAName,
}

/// Whom the command is about (None = the sender). `mentions` are the users Element says the message names:
/// when a name is picked from its list, the text only holds the display name.
pub fn target_of(
    argument: Option<&str>,
    mentions: &[String],
    sender: &str,
    bot: &str,
    own_server: &str,
) -> Result<Option<String>, TargetError> {
    let Some(argument) = argument.map(str::trim).filter(|a| !a.is_empty()) else {
        return Ok(None);
    };
    let mentioned: Vec<&String> = mentions.iter().filter(|m| m.as_str() != bot).collect();
    let target = match mentioned.as_slice() {
        [one] => one.to_string(),
        [_, _, ..] => return Err(TargetError::SeveralPeople),
        [] => {
            let written = argument.strip_prefix("https://matrix.to/#/").unwrap_or(argument);
            let written = written.trim_end_matches([':', ',', '.', ';', '!', '?']).to_lowercase();
            if written.split_whitespace().count() != 1 {
                return Err(TargetError::NotAName);
            }
            let written = if written.starts_with('@') { written } else { format!("@{written}") };
            if !is_matrix_name(&written) {
                return Err(TargetError::NotAName);
            }
            complete_user_id(&written, own_server)
        }
    };
    Ok((target != sender).then_some(target))
}

fn pick(french: bool, fr: &str, en: &str) -> String {
    if french { fr } else { en }.to_string()
}

/// The text to post in the sender's personal room
pub async fn answer(client: &Client, sender: &str, argument: Option<&str>, mentions: &[String], french: bool) -> String {
    let not_set_up = pick(
        french,
        "L'horaire en libre-service n'est pas configuré sur ce serveur.",
        "Self-scheduling is not set up on this server.",
    );
    let lines = DbManager::new().schedule_lines().unwrap_or_else(|err| {
        error!("Database error : {err}");
        Vec::new()
    });
    if public_url().is_none() || lines.is_empty() {
        return not_set_up;
    }
    let own_server = own_server_name(client);
    let bot = client.user_id().map(|u| u.to_string()).unwrap_or_default();
    let target = match target_of(argument, mentions, sender, &bot, &own_server) {
        Ok(target) => target,
        Err(TargetError::SeveralPeople) => {
            return pick(french, "Une seule personne à la fois.", "One person at a time.");
        }
        Err(TargetError::NotAName) => {
            return pick(
                french,
                &format!("Écrivez le nom Matrix complet, par exemple !cedule @prenom:{own_server}"),
                &format!("Write the full Matrix name, for example !schedule @name:{own_server}"),
            );
        }
    };
    let admins = Admins::load(&own_server);
    if let Some(other) = &target {
        if !lines.iter().any(|(line, _)| admins.is_admin(sender, *line)) {
            return pick(
                french,
                "Seul un administrateur peut modifier l'horaire d'une autre personne.",
                "Only an administrator can change someone else's schedule.",
            );
        }
        let exists = match UserId::parse(other.as_str()) {
            Ok(user) => rooms::do_user_is_from_homeserver(client, &user).await && rooms::do_user_exist(client, &user).await,
            Err(_) => false,
        };
        if !exists {
            return pick(
                french,
                &format!("Compte introuvable : {other}. Il faut d'abord créer son compte sur le serveur Matrix."),
                &format!("No such account: {other}. Their account must be created on the Matrix server first."),
            );
        }
    }
    // Naming someone is how an administrator admits them
    let admitted = match &target {
        Some(other) => admit(sender, other, &lines, &admins, &own_server, french).await,
        None => None,
    };
    let session = Session { actor: sender.to_string(), target: target.clone().unwrap_or_else(|| sender.to_string()), french };
    match lines_for(&session, &admins, &own_server).await {
        Ok(found) if found.is_empty() => {
            return pick(
                french,
                "Vous ne faites pas encore partie des répondants admis. Demandez à un administrateur de la cédule de vous ajouter.",
                "You are not an approved respondent yet. Ask a schedule administrator to add you.",
            );
        }
        Ok(_) => {}
        Err(err) => {
            warn!("Schedule: {err}");
            return pick(
                french,
                "L'agenda ne répond pas pour le moment. Réessayez dans quelques minutes.",
                "The calendar is not answering right now. Please try again in a few minutes.",
            );
        }
    }
    let url = match links::issue(&session) {
        Ok(Some(url)) => url,
        Ok(None) => return not_set_up,
        Err(err) => {
            error!("Schedule: the link could not be saved: {err}");
            return pick(french, "Erreur interne, réessayez.", "Internal error, please try again.");
        }
    };
    info!("Schedule: link made for {sender} to edit the shifts of {}", session.target);
    // Someone who has never had a conversation may have no room to ask for their own link in
    if let Some(other) = &target {
        welcome_without_room(client, other, PERSON_WELCOME).await;
    }
    let minutes = link_minutes();
    let answer = match &target {
        None => pick(
            french,
            &format!("📅 Votre horaire : {url}\nLien personnel, valide {minutes} minutes. Ne le transférez pas."),
            &format!("📅 Your schedule: {url}\nThis link is yours alone and works for {minutes} minutes. Do not forward it."),
        ),
        Some(other) => pick(
            french,
            &format!("📅 Horaire de {other} : {url}\nLien personnel, valide {minutes} minutes. Ne le transférez pas."),
            &format!("📅 Schedule of {other}: {url}\nThis link is yours alone and works for {minutes} minutes. Do not forward it."),
        ),
    };
    match admitted {
        Some(note) => format!("{note}\n{answer}"),
        None => answer,
    }
}

/// An administrator of one line admits the person there at once. With several, the page says for which one: the
/// person is not admitted to all of them by one message.
async fn admit(sender: &str, other: &str, lines: &[(u64, String)], admins: &Admins, own_server: &str, french: bool) -> Option<String> {
    let managed: Vec<&(u64, String)> = lines.iter().filter(|(line, _)| admins.is_admin(sender, *line)).collect();
    let [(line, name)] = managed.as_slice() else {
        return Some(pick(
            french,
            "Vous gérez plusieurs lignes : sur la page, choisissez la ligne puis « Admettre » au besoin.",
            "You manage several lines: on the page, pick the line, then use “Admit” if needed.",
        ));
    };
    match service::is_member(*line, other, own_server).await {
        Ok(true) => return None,
        Ok(false) => {}
        // admitting does not depend on the calendar
        Err(err) => warn!("Schedule: the respondents of line {line} could not be listed: {err}"),
    }
    if let Err(err) = DbManager::new().admit_schedule_member(*line, other) {
        error!("Schedule: {other} could not be admitted: {err}");
        return Some(pick(french, "La personne n'a pas pu être admise, réessayez.", "The person could not be admitted, please try again."));
    }
    info!("Schedule: {sender} admitted {other} on line {line}");
    Some(pick(
        french,
        &format!("✅ {other} fait maintenant partie des répondants de « {name} ». Dites-lui d'écrire !cedule dans sa salle personnelle."),
        &format!("✅ {other} is now a respondent of “{name}”. Tell them to write !schedule in their personal room."),
    ))
}

/// Creates the person's personal room if they have none, and says there what to do
async fn welcome_without_room(client: &Client, user: &str, text: &str) {
    let user = user.to_string();
    if DbManager::new().get_user_room_id_by_username(user.clone()).is_ok_and(|room| room.is_some()) {
        return;
    }
    if let Err(err) = UserRoom::new(client.clone()).send_message_to_user_room(&text.to_string(), &user).await {
        warn!("Schedule: no personal room for {user}: {err}");
    }
}

/// The bot joins no room it is invited to, so an administrator who is not a respondent would have nowhere to
/// type the command: each one gets a personal room once self-scheduling is set up.
pub async fn give_admins_a_room(client: Client) {
    let mut unknown = HashSet::new();
    loop {
        tokio::time::sleep(ADMIN_ROOM_EVERY).await;
        if !super::enabled() {
            continue;
        }
        let own_server = own_server_name(&client);
        // each line's first list of respondents, made soon after its calendar is there
        for (line, _) in DbManager::new().schedule_lines().unwrap_or_default() {
            if let Err(err) = service::ensure_members(line, &own_server).await {
                warn!("Schedule: the respondents of line {line} could not be listed yet: {err}");
            }
        }
        for admin in Admins::load(&own_server).everyone() {
            let admin = admin.to_string();
            // asked first: whether the account exists is a request to the homeserver
            if DbManager::new().get_user_room_id_by_username(admin.clone()).is_ok_and(|room| room.is_some()) {
                continue;
            }
            let exists = match UserId::parse(admin.as_str()) {
                Ok(user) => rooms::do_user_is_from_homeserver(&client, &user).await && rooms::do_user_exist(&client, &user).await,
                Err(_) => false,
            };
            if !exists {
                if unknown.insert(admin.clone()) {
                    warn!("Schedule: the administrator {admin} is not an account of this server");
                }
                continue;
            }
            welcome_without_room(&client, &admin, ADMIN_WELCOME).await;
        }
    }
}

/// The command typed in a caller's conversation room: the answer goes to the personal room. Returns what to
/// say in the conversation room, nothing for an account of another server (which gets no room either).
pub async fn from_conversation_room(
    client: Client,
    sender: String,
    argument: Option<String>,
    mentions: Vec<String>,
    french: bool,
) -> Option<&'static str> {
    let user = UserId::parse(sender.as_str()).ok()?;
    if !rooms::do_user_is_from_homeserver(&client, &user).await {
        return None;
    }
    let text = answer(&client, &sender, argument.as_deref(), &mentions, french).await;
    Some(match UserRoom::new(client).send_message_to_user_room(&text, &sender).await {
        Ok(()) => SENT_TO_PERSONAL_ROOM,
        Err(err) => {
            error!("Schedule: no personal room for {sender}: {err}");
            PERSONAL_ROOM_FAILED
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "@admin:x";
    const BOT: &str = "@bot:x";

    fn of(argument: Option<&str>, mentions: &[&str]) -> Result<Option<String>, TargetError> {
        let mentions: Vec<String> = mentions.iter().map(|m| m.to_string()).collect();
        target_of(argument, &mentions, ME, BOT, "x")
    }

    #[test]
    fn a_name_can_be_typed_in_several_forms() {
        for written in ["@bob", "bob", "@Bob:x", "@bob:x:", "https://matrix.to/#/@bob:x"] {
            assert_eq!(of(Some(written), &[]), Ok(Some("@bob:x".into())), "{written}");
        }
        assert_eq!(of(None, &[]), Ok(None));
        assert_eq!(of(Some("  "), &[]), Ok(None));
        assert_eq!(of(Some("@admin"), &[]), Ok(None), "asking for oneself by name");
        assert_eq!(of(Some("Jane Doe"), &[]), Err(TargetError::NotAName));
        assert_eq!(of(Some("@b b"), &[]), Err(TargetError::NotAName));
    }

    #[test]
    fn a_name_picked_in_element_is_read_from_the_mention() {
        assert_eq!(of(Some("Jane Doe"), &["@jane:x"]), Ok(Some("@jane:x".into())));
        assert_eq!(of(Some("Jane Doe"), &[BOT, "@jane:x"]), Ok(Some("@jane:x".into())));
        assert_eq!(of(Some("Jane and Joe"), &["@jane:x", "@joe:x"]), Err(TargetError::SeveralPeople));
        // A mention without anything written (a reply to someone's message) does not choose a person
        assert_eq!(of(None, &["@jane:x"]), Ok(None));
    }
}
