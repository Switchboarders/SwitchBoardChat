//! Sending a text with the provider of the call center, and retrying it from the queue.
//!
//! voip.ms keeps its own code (`voip_ms.rs`). The other providers share the retry queue: they are stored as
//! `sms://<provider>/send?cc=..&did=..&dst=..&message=..`, with no secret. The queue reads `did` and `dst` from
//! it to cancel a text to a caller who sent STOP.

use super::{Provider, ProviderAccount};
use crate::config::load_config;
use crate::db_manager::DbManager;
use crate::voip_ms::{VoipMs, http_client};
use anyhow::{Context, anyhow};
use matrix_sdk::reqwest;
use tracing::{error, info};
use url::Url;

/// The longest text these providers accept in one request (they cut it into SMS segments themselves)
pub const PROVIDER_MAX_CHARS: usize = 1600;
/// Queue levels: never resent
pub const PROVIDER_REFUSED: &str = "Provider return error";

pub enum Delivery {
    Sent,
    /// The provider said no: asking again would get the same answer
    Refused(String),
    /// Network error, busy or broken provider: try again later
    Retry(String),
}

pub async fn send_sms(id_call_center: u64, call_center_did: u64, caller_did: u64, message: String) -> anyhow::Result<()> {
    let account = DbManager::new()
        .get_provider_account(id_call_center)
        .with_context(|| format!("No telephony account for id_call_center {id_call_center}"))?;
    if account.provider == Provider::VoipMs {
        return VoipMs::new().send_sms(id_call_center, call_center_did, caller_did, message).await;
    }
    for part in crate::voip_ms::split_text(&message, PROVIDER_MAX_CHARS) {
        send_one(&account, id_call_center, call_center_did, caller_did, part).await?;
    }
    Ok(())
}

async fn send_one(account: &ProviderAccount, id_call_center: u64, did: u64, dst: u64, message: String) -> anyhow::Result<()> {
    let db_manager = DbManager::new();
    let queued = db_manager.add_to_voip_ms_queue_item(queued_url(account.provider, id_call_center, did, dst, &message)?, "Processing".to_string())?;
    let note = |level: &str, detail: String| {
        db_manager
            .change_processing_level_to_voip_ms_queue_item(queued, level.to_string(), detail)
            .unwrap_or_else(|err| error!("Database error : {err}"));
    };
    if load_config().mute_voipms_request {
        note("Test mode", "Message not sent because texting is in test mode.".to_string());
        return Ok(());
    }
    let name = account.provider.name();
    match deliver(account, did, dst, &message).await {
        Delivery::Sent => {
            info!("SMS sent to caller {} with {name}.", crate::crypto::short_id(dst));
            db_manager.remove_to_voip_ms_queue_item(queued)?;
            Ok(())
        }
        Delivery::Refused(reason) => {
            error!("{name} refused the SMS: {reason}");
            note(PROVIDER_REFUSED, reason.clone());
            Err(anyhow!("{name} refused the SMS: {reason}"))
        }
        Delivery::Retry(reason) => {
            error!("SMS not sent with {name}, it will be tried again: {reason}");
            note("Network error", reason.clone());
            Err(anyhow!("SMS not sent with {name}: {reason}"))
        }
    }
}

/// A queued text of one of these providers, tried again. None: not one of theirs (a voip.ms URL).
pub async fn resend(stored: &str) -> Option<Delivery> {
    if !stored.starts_with("sms://") {
        return None;
    }
    let Some((id_call_center, did, dst, message)) = read_queued_url(stored) else {
        return Some(Delivery::Refused("unreadable queued text".to_string()));
    };
    match DbManager::new().get_provider_account(id_call_center) {
        // The call center went back to voip.ms, or was deleted, since this text was queued
        Ok(account) if account.provider != Provider::VoipMs && stored.starts_with(&format!("sms://{}/", account.provider.name())) => {
            Some(deliver(&account, did, dst, &message).await)
        }
        Ok(_) => Some(Delivery::Refused("the call center changed provider".to_string())),
        Err(err) => Some(Delivery::Retry(err.to_string())),
    }
}

fn queued_url(provider: Provider, id_call_center: u64, did: u64, dst: u64, message: &str) -> anyhow::Result<String> {
    let mut url = Url::parse(&format!("sms://{}/send", provider.name()))?;
    url.query_pairs_mut()
        .append_pair("cc", &id_call_center.to_string())
        .append_pair("did", &did.to_string())
        .append_pair("dst", &dst.to_string())
        .append_pair("message", message);
    Ok(url.to_string())
}

fn read_queued_url(stored: &str) -> Option<(u64, u64, u64, String)> {
    let url = Url::parse(stored).ok()?;
    let param = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.to_string());
    Some((param("cc")?.parse().ok()?, param("did")?.parse().ok()?, param("dst")?.parse().ok()?, param("message")?))
}

/// "+15145550100": our numbers are 10 digits (North America), a longer one already has its country code
pub fn e164(number: u64) -> String {
    let digits = number.to_string();
    if digits.len() == 10 { format!("+1{digits}") } else { format!("+{digits}") }
}

/// The request to the provider's API
fn request(account: &ProviderAccount, did: u64, dst: u64, message: &str) -> anyhow::Result<reqwest::RequestBuilder> {
    let (from, to) = (e164(did), e164(dst));
    let form = |pairs: &[(&str, &str)]| url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish();
    let post = |url: String, content_type: &str, body: String| {
        http_client().post(url).header(reqwest::header::CONTENT_TYPE, content_type).body(body)
    };
    const FORM: &str = "application/x-www-form-urlencoded";
    const JSON: &str = "application/json";
    let id = &account.account;
    Ok(match account.provider {
        Provider::Twilio => post(format!("https://api.twilio.com/2010-04-01/Accounts/{id}/Messages.json"), FORM,
            form(&[("From", &from), ("To", &to), ("Body", message)])).basic_auth(id, Some(&account.secret)),
        Provider::SignalWire => {
            // Checked again here: the secret goes to this host
            if !super::is_signalwire_space(&account.space) {
                return Err(anyhow!("invalid SignalWire space"));
            }
            post(format!("https://{}/api/laml/2010-04-01/Accounts/{id}/Messages", account.space), FORM,
                form(&[("From", &from), ("To", &to), ("Body", message)])).basic_auth(id, Some(&account.secret))
        }
        Provider::Telnyx => post("https://api.telnyx.com/v2/messages".to_string(), JSON,
            serde_json::json!({"from": from, "to": to, "text": message}).to_string()).bearer_auth(&account.secret),
        Provider::Plivo => post(format!("https://api.plivo.com/v1/Account/{id}/Message/"), JSON,
            serde_json::json!({"src": from, "dst": to, "text": message}).to_string()).basic_auth(id, Some(&account.secret)),
        Provider::VoipMs => return Err(anyhow!("voip.ms texts are sent by voip_ms.rs")),
    })
}

async fn deliver(account: &ProviderAccount, did: u64, dst: u64, message: &str) -> Delivery {
    let request = match request(account, did, dst, message) {
        Ok(request) => request,
        Err(err) => return Delivery::Refused(err.to_string()),
    };
    match request.send().await {
        // Only the status: the body of an error could echo the number or the text
        Ok(response) => classify(response.status().as_u16()),
        Err(err) => Delivery::Retry(err.without_url().to_string()),
    }
}

fn classify(status: u16) -> Delivery {
    match status {
        200..=299 => Delivery::Sent,
        429 | 500..=599 => Delivery::Retry(format!("HTTP {status}")),
        _ => Delivery::Refused(format!("HTTP {status}")),
    }
}

/// Basic authentication header, for the tests
#[cfg(test)]
fn basic(account: &str, secret: &str) -> String {
    use base64::Engine;
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{account}:{secret}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(provider: Provider) -> ProviderAccount {
        ProviderAccount { provider, account: "ID1".into(), secret: "s3cret".into(), space: "banc.signalwire.com".into(), verification_key: String::new() }
    }

    fn built(provider: Provider) -> (String, String, String) {
        let request = request(&account(provider), 5145550100, 4385550199, "Allô & bonjour").unwrap().build().unwrap();
        let auth = request.headers()["authorization"].to_str().unwrap().to_string();
        let body = String::from_utf8(request.body().unwrap().as_bytes().unwrap().to_vec()).unwrap();
        (request.url().to_string(), auth, body)
    }

    #[test]
    fn each_provider_gets_its_own_request() {
        let form = "From=%2B15145550100&To=%2B14385550199&Body=All%C3%B4+%26+bonjour";
        assert_eq!(built(Provider::Twilio), ("https://api.twilio.com/2010-04-01/Accounts/ID1/Messages.json".into(), basic("ID1", "s3cret"), form.into()));
        assert_eq!(built(Provider::SignalWire), ("https://banc.signalwire.com/api/laml/2010-04-01/Accounts/ID1/Messages".into(), basic("ID1", "s3cret"), form.into()));
        let (url, auth, body) = built(Provider::Telnyx);
        assert_eq!((url.as_str(), auth.as_str()), ("https://api.telnyx.com/v2/messages", "Bearer s3cret"));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap(), serde_json::json!({"from": "+15145550100", "to": "+14385550199", "text": "Allô & bonjour"}));
        let (url, auth, body) = built(Provider::Plivo);
        assert_eq!((url.as_str(), auth), ("https://api.plivo.com/v1/Account/ID1/Message/", basic("ID1", "s3cret")));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap(), serde_json::json!({"src": "+15145550100", "dst": "+14385550199", "text": "Allô & bonjour"}));
    }

    #[test]
    fn a_queued_text_keeps_the_numbers_and_no_secret() {
        let stored = queued_url(Provider::Twilio, 7, 5145550100, 4385550199, "a & b ? c=d").unwrap();
        assert!(stored.starts_with("sms://twilio/send?") && stored.contains("did=5145550100") && stored.contains("dst=4385550199"));
        assert_eq!(read_queued_url(&stored), Some((7, 5145550100, 4385550199, "a & b ? c=d".to_string())));
    }

    #[test]
    fn which_answers_are_tried_again() {
        assert!(matches!(classify(201), Delivery::Sent) && matches!(classify(202), Delivery::Sent));
        assert!(matches!(classify(429), Delivery::Retry(_)) && matches!(classify(503), Delivery::Retry(_)));
        assert!(matches!(classify(400), Delivery::Refused(_)) && matches!(classify(401), Delivery::Refused(_)));
    }
}
