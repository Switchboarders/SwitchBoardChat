//! Texting through the providers other than voip.ms (Twilio, SignalWire, Telnyx, Plivo) and their incoming
//! webhooks. **None of them has been tried against its real API yet**: requests and signatures follow their
//! documentation and official SDKs.
//!
//! A call center keeps the provider account identifier and secret where voip.ms keeps its username and API
//! password; `call_center.fournisseur` says which provider they belong to.

pub mod send;
pub mod webhook;

use serde_json::Value;

pub use send::send_sms;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    VoipMs,
    Twilio,
    SignalWire,
    Telnyx,
    Plivo,
}

impl Provider {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "voipms" => Some(Self::VoipMs),
            "twilio" => Some(Self::Twilio),
            "signalwire" => Some(Self::SignalWire),
            "telnyx" => Some(Self::Telnyx),
            "plivo" => Some(Self::Plivo),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::VoipMs => "voipms",
            Self::Twilio => "twilio",
            Self::SignalWire => "signalwire",
            Self::Telnyx => "telnyx",
            Self::Plivo => "plivo",
        }
    }
}

/// The provider's name, as written to respondents
pub fn label(id_call_center: u64) -> &'static str {
    match crate::db_manager::DbManager::new().get_provider_account(id_call_center).map(|a| a.provider) {
        Ok(Provider::Twilio) => "Twilio",
        Ok(Provider::SignalWire) => "SignalWire",
        Ok(Provider::Telnyx) => "Telnyx",
        Ok(Provider::Plivo) => "Plivo",
        _ => "voip.ms",
    }
}

/// What a call center needs to talk to its provider
pub struct ProviderAccount {
    pub provider: Provider,
    pub account: String,
    pub secret: String,
    /// SignalWire only: the account's host, "name.signalwire.com"
    pub space: String,
    /// SignalWire: the signing key; Telnyx: the public key. Both check incoming webhooks
    pub verification_key: String,
}

impl std::fmt::Debug for ProviderAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderAccount").field("provider", &self.provider).finish_non_exhaustive()
    }
}

/// The identifier goes into the path of an API URL
fn is_valid_identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 100 && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The secret is sent to this host: only a SignalWire space is accepted
pub fn is_signalwire_space(value: &str) -> bool {
    value.strip_suffix(".signalwire.com").is_some_and(|name| {
        !name.is_empty() && name.len() <= 63 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    })
}

/// The provider fields of an admin API request (`provider`, `provider_account`...). None: a voip.ms request.
/// `did` names a Telnyx account, which has no identifier of its own.
pub fn account_from_payload(payload: &Value, did: &str) -> Result<Option<ProviderAccount>, &'static str> {
    let Some(name) = payload.get("provider").and_then(Value::as_str) else {
        return Ok(None);
    };
    let provider = Provider::from_name(name).ok_or("unknown provider")?;
    if provider == Provider::VoipMs {
        return Ok(None);
    }
    let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let mut account = text("provider_account");
    if account.is_empty() && provider == Provider::Telnyx {
        account = format!("telnyx-{did}");
    }
    if !is_valid_identifier(&account) {
        return Err("provider_account is missing or invalid");
    }
    let secret = text("provider_secret");
    if secret.is_empty() {
        return Err("provider_secret is missing");
    }
    let space = if provider == Provider::SignalWire { text("provider_space") } else { String::new() };
    if provider == Provider::SignalWire && !is_signalwire_space(&space) {
        return Err("provider_space is not a SignalWire space");
    }
    Ok(Some(ProviderAccount { provider, account, secret, space, verification_key: text("provider_verification_key") }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_without_provider_is_voip_ms() {
        assert!(account_from_payload(&json!({"voip_ms_username": "a@b.ca"}), "5145550100").unwrap().is_none());
        assert!(account_from_payload(&json!({"provider": "voipms"}), "5145550100").unwrap().is_none());
        assert!(account_from_payload(&json!({"provider": "nobody"}), "5145550100").is_err());
    }

    #[test]
    fn provider_fields_are_checked() {
        let telnyx = account_from_payload(&json!({"provider": "telnyx", "provider_secret": "KEY"}), "5145550100").unwrap().unwrap();
        assert_eq!(telnyx.account, "telnyx-5145550100");
        assert!(account_from_payload(&json!({"provider": "twilio", "provider_secret": "s"}), "1").is_err());
        assert!(account_from_payload(&json!({"provider": "twilio", "provider_account": "a/../b", "provider_secret": "s"}), "1").is_err());
        assert!(account_from_payload(&json!({"provider": "twilio", "provider_account": "AC1"}), "1").is_err());
        let space = |space: &str| account_from_payload(&json!({"provider": "signalwire", "provider_account": "p", "provider_secret": "s", "provider_space": space}), "1");
        assert!(space("banc.signalwire.com").is_ok());
        for bad in ["", "signalwire.com", "evil.example", "a.signalwire.com.evil.example", "evil.example/.signalwire.com", "a@evil.signalwire.com"] {
            assert!(space(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_debug_form_shows_no_secret() {
        let account = account_from_payload(&json!({"provider": "plivo", "provider_account": "MAXX", "provider_secret": "very-secret"}), "1").unwrap().unwrap();
        assert!(!format!("{account:?}").contains("very-secret"));
    }
}
