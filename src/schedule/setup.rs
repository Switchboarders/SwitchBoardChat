//! Subcommands that connect a line to its calendar (run once, on the server):
//!   switchboard-chat schedule-lines
//!   switchboard-chat schedule-connect <line>
//!   switchboard-chat schedule-feed <line>        (a new feed address, the old one stops working)
//!   switchboard-chat schedule-disconnect <line>

use std::collections::BTreeSet;
use std::env;
use std::io::{IsTerminal, Write};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Duration, Utc};

use super::calendar::{Connection, NewShift, Scope, google, outlook};
use super::rules::title_user;
use super::{public_url, timezone};
use crate::crypto::{generate_token, hash_token};
use crate::db_manager::DbManager;

const USAGE: &str = "usage: switchboard-chat schedule-lines | schedule-connect <line> | schedule-feed <line> | schedule-disconnect <line>";

pub async fn run(command: &str, line: Option<String>) -> Result<()> {
    let _ = dotenvy::dotenv();
    if let Err(problem) = crate::config::check_secrets(|name| env::var(name).ok()) {
        bail!("Refusing to run: {problem}");
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let db = DbManager::new();
    db.create_db_if_not_exist()?;
    if command == "schedule-lines" {
        return show_lines(&db);
    }
    let line: u64 = line.context(USAGE)?.parse().context(USAGE)?;
    match command {
        "schedule-connect" => connect(&db, line).await,
        "schedule-feed" => new_feed(&db, line),
        "schedule-disconnect" => {
            if !db.delete_schedule_calendar(line)? {
                bail!("Line {line} has no calendar");
            }
            println!("Line {line} disconnected. Its calendar is unchanged.");
            Ok(())
        }
        _ => Err(anyhow!(USAGE)),
    }
}

fn show_lines(db: &DbManager) -> Result<()> {
    let lines = db.schedule_candidate_lines()?;
    if lines.is_empty() {
        println!("No line yet: SwitchBoard creates them when a committee gets its token.");
    }
    for (line, number) in lines {
        let number = if number == 0 { "web chat only".to_string() } else { number.to_string() };
        match db.get_schedule_connection(line)? {
            Some((connection, name)) => println!("{line:>3}  {number:<14} {} calendar, shown as \"{name}\"", connection.provider()),
            None => println!("{line:>3}  {number:<14} no calendar"),
        }
    }
    Ok(())
}

fn ask(prompt: &str) -> Result<String> {
    print!("{prompt}: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer)? == 0 {
        bail!("No answer (run it with a terminal)");
    }
    Ok(answer.trim().to_string())
}

/// Without showing what is typed, when it is a terminal
fn ask_secret(prompt: &str) -> Result<String> {
    let terminal = std::io::stdin().is_terminal();
    let echo = |on: bool| {
        if terminal {
            let _ = std::process::Command::new("stty").arg(if on { "echo" } else { "-echo" }).status();
        }
    };
    echo(false);
    let answer = ask(prompt);
    echo(true);
    println!();
    answer
}

async fn ask_connection() -> Result<Connection> {
    println!(
        "Where is the calendar?\n  1. Google\n  2. Outlook / Microsoft 365\n  3. CalDAV (cPanel, Nextcloud, …)\n  \
         4. Built into SwitchBoard Chat (nothing else to set up)"
    );
    Ok(match ask("Number")?.as_str() {
        "1" => {
            let account = google::ServiceAccount::load()?;
            println!("First share the calendar with {} and choose \"Make changes to events\".", account.client_email);
            Connection::Google { calendar_id: ask("Calendar ID (calendar settings, \"Integrate calendar\")")? }
        }
        "2" => {
            let (access_token, refresh_token) = outlook::App::from_env()?.device_login(|message| println!("{message}")).await?;
            let calendars = outlook::writable_calendars(&access_token).await?;
            if calendars.is_empty() {
                bail!("This account cannot write to any calendar");
            }
            for (i, (_, name)) in calendars.iter().enumerate() {
                println!("  {}. {name}", i + 1);
            }
            let choice: usize = ask("Calendar number")?.parse().context("Not a number")?;
            let (calendar_id, _) = calendars.get(choice.wrapping_sub(1)).context("No such calendar")?;
            Connection::Outlook { calendar_id: calendar_id.clone(), refresh_token }
        }
        "3" => Connection::CalDav {
            url: ask("Calendar address (https://…/calendars/<user>/<calendar>/)")?,
            username: ask("User name")?,
            password: ask_secret("Password")?,
        },
        "4" => Connection::Builtin,
        other => bail!("Unknown choice: {other}"),
    })
}

/// Reads the calendar, then writes and removes a test event if wanted
async fn check(line: u64, connection: &Connection) -> Result<()> {
    let tz = timezone();
    let calendar = connection.open(line, tz)?;
    let now = Utc::now();
    let events = calendar.list(now - Duration::days(7), now + Duration::days(60)).await?;
    let server = env::var("MATRIX_USERNAME").ok().and_then(|u| u.split_once(':').map(|(_, s)| s.to_string())).unwrap_or_default();
    let names: BTreeSet<String> = events.iter().filter_map(|e| title_user(&e.title, &server)).collect();
    println!("Reading works: {} shifts from last week to the next 60 days.", events.len());
    println!("Respondents named: {}", if names.is_empty() { "none".into() } else { names.into_iter().collect::<Vec<_>>().join(", ") });

    if ask("Write a test event half a year ahead and remove it, to check write access? [Y/n]")?.to_lowercase().starts_with('n') {
        return Ok(());
    }
    let title = format!("SwitchBoardChat test {}", generate_token(8));
    let day = (now.with_timezone(&tz) + Duration::days(180)).date_naive();
    let start = day.and_hms_opt(3, 0, 0).context("date")?;
    calendar.create(&NewShift { title: title.clone(), start, end: start + Duration::minutes(15), tz, weekly: false, until: None }).await?;
    let written = calendar.list(now + Duration::days(178), now + Duration::days(182)).await?;
    let test = written.iter().find(|e| e.title == title).context("The test event was written but is not listed: remove it by hand")?;
    calendar.remove(test, Scope::One).await?;
    println!("Writing works.");
    Ok(())
}

async fn connect(db: &DbManager, line: u64) -> Result<()> {
    if !db.schedule_candidate_lines()?.iter().any(|(id, _)| *id == line) {
        bail!("There is no line {line} (see schedule-lines)");
    }
    let previous = db.get_schedule_connection(line)?;
    let connection = ask_connection().await?;
    let default_name = previous.as_ref().map_or_else(|| format!("Line {line}"), |(_, name)| name.clone());
    let name = ask(&format!("Name shown on the page [{default_name}]"))?;
    let name = if name.is_empty() { default_name } else { name };
    let token = generate_token(48);
    // Saved before the check so that a sign-in Microsoft renews during it is kept
    db.set_schedule_calendar(line, &name, &connection, &hash_token(&token))?;
    if let Err(err) = check(line, &connection).await {
        match previous {
            Some((old, old_name)) => {
                db.set_schedule_calendar(line, &old_name, &old, &hash_token(&token))?;
                println!("The previous calendar of line {line} is kept; its feed address changed (schedule-feed {line}).");
            }
            None => {
                db.delete_schedule_calendar(line)?;
            }
        }
        return Err(err.context("The calendar was not connected"));
    }
    db.set_schedule_feed(line, &token)?;
    println!("Line {line} is connected.");
    show_feed(&token);
    Ok(())
}

fn new_feed(db: &DbManager, line: u64) -> Result<()> {
    let token = generate_token(48);
    if !db.set_schedule_feed(line, &token)? {
        bail!("Line {line} has no calendar");
    }
    show_feed(&token);
    Ok(())
}

fn show_feed(token: &str) {
    let base = public_url().unwrap_or_else(|| "<SCHEDULE_PUBLIC_URL>".into());
    println!(
        "Feed address for SwitchBoard (\"URL de l'agenda\" of SwitchBoard Chat). Needed for CalDAV, optional otherwise.\n\
         It is secret:\n  {base}/cedule/feed/{token}.ics"
    );
}
