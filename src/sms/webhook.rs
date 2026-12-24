//! Incoming texts of the providers other than voip.ms: `POST /sms_api/{provider}?sbchatapikey=<hashed token>`.
//! The request must carry the provider's signature (in addition to the key in the address); it is then turned
//! into the same `QueryParams` a voip.ms webhook gives, and processed the same way.

use super::{Provider, ProviderAccount};
use crate::web_server::QueryParams;
use aws_lc_rs::{hmac, signature};
use axum::http::HeaderMap;
use base64::Engine;
use std::collections::BTreeMap;

/// A signed Telnyx request older (or newer) than this is refused, so it cannot be replayed later
const TELNYX_TOLERANCE_SECS: i64 = 300;

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().filter(|value| !value.is_empty())
}

fn decode(value: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(value.trim()).ok()
}

fn hmac_matches(algorithm: hmac::Algorithm, key: &str, data: &str, received: &str) -> bool {
    !key.is_empty() && decode(received).is_some_and(|tag| hmac::verify(&hmac::Key::new(algorithm, key.as_bytes()), data.as_bytes(), &tag).is_ok())
}

/// The form fields, by name; a repeated name keeps each value once, sorted
fn form_fields(body: &[u8]) -> BTreeMap<String, Vec<String>> {
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in url::form_urlencoded::parse(body) {
        fields.entry(name.into_owned()).or_default().push(value.into_owned());
    }
    for values in fields.values_mut() {
        values.sort();
        values.dedup();
    }
    fields
}

fn concatenated(fields: &BTreeMap<String, Vec<String>>) -> String {
    fields.iter().flat_map(|(name, values)| values.iter().map(move |value| format!("{name}{value}"))).collect()
}

/// Twilio and SignalWire: base64(HMAC-SHA1(url + sorted form fields)); the URL may be signed with its port
fn twilio_signature_matches(key: &str, url: &str, body: &[u8], received: &str) -> bool {
    let fields = concatenated(&form_fields(body));
    let matches = |url: &str| hmac_matches(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key, &format!("{url}{fields}"), received);
    matches(url) || with_default_port(url).is_some_and(|url| matches(&url))
}

fn with_default_port(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    (!rest[..end].contains(':')).then(|| format!("https://{}:443{}", &rest[..end], &rest[end..]))
}

/// Plivo, signature V3 (as in its SDKs): URL, sorted query, sorted form fields, then the nonce
fn plivo_v3_base(url: &str, body: &[u8], nonce: &str) -> String {
    let (mut base, query) = match url.split_once('?') {
        Some((base, query)) => (base.to_string(), query),
        None => (url.to_string(), ""),
    };
    let mut pairs: Vec<(&str, &str)> = query.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).collect();
    pairs.sort();
    let query = pairs.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("&");
    let fields = concatenated(&form_fields(body));
    if !query.is_empty() || !fields.is_empty() {
        base.push('?');
        base.push_str(&query);
    }
    if !query.is_empty() && !fields.is_empty() {
        base.push('.');
    }
    format!("{base}{fields}.{nonce}")
}

fn plivo_signature_matches(key: &str, url: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    // V3 covers the body and the query; V2, sent for messages, only the URL without its query
    let (received, base) = match (header(headers, "x-plivo-signature-v3"), header(headers, "x-plivo-signature-v3-nonce")) {
        (Some(received), Some(nonce)) => (received, plivo_v3_base(url, body, nonce)),
        _ => match (header(headers, "x-plivo-signature-v2"), header(headers, "x-plivo-signature-v2-nonce")) {
            (Some(received), Some(nonce)) => (received, format!("{}{nonce}", url.split('?').next().unwrap_or(url))),
            _ => return false,
        },
    };
    // Plivo's PHP SDK encodes the signed string as UTF-8 a second time, the others sign it as it is: which one
    // Plivo's servers do for accented text is not known, so both are accepted (each needs the token)
    let twice: String = base.bytes().map(char::from).collect();
    // Several active auth tokens: several signatures, separated by commas
    received.split(',').any(|one| hmac_matches(hmac::HMAC_SHA256, key, &base, one) || hmac_matches(hmac::HMAC_SHA256, key, &twice, one))
}

/// Telnyx: Ed25519 of "timestamp|body" with the account's public key
fn telnyx_signature_matches(public_key: &str, headers: &HeaderMap, body: &[u8], now: i64) -> bool {
    let (Some(received), Some(timestamp)) = (header(headers, "telnyx-signature-ed25519"), header(headers, "telnyx-timestamp")) else {
        return false;
    };
    let fresh = timestamp.parse::<i64>().is_ok_and(|sent| (now - sent).abs() <= TELNYX_TOLERANCE_SECS);
    let (Some(mut key), Some(received)) = (decode(public_key), decode(received)) else {
        return false;
    };
    // The portal gives the raw 32-byte key; the same key in its 44-byte SPKI form is accepted too
    if key.len() == 44 {
        key.drain(..12);
    }
    let mut signed = format!("{timestamp}|").into_bytes();
    signed.extend_from_slice(body);
    fresh && signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(&signed, &received).is_ok()
}

/// True when the request comes from the provider of this call center. `url`: the address it called.
pub fn signature_is_valid(account: &ProviderAccount, url: &str, headers: &HeaderMap, body: &[u8], now: i64) -> bool {
    match account.provider {
        Provider::Twilio => header(headers, "x-twilio-signature").is_some_and(|s| twilio_signature_matches(&account.secret, url, body, s)),
        Provider::SignalWire => header(headers, "x-signalwire-signature")
            .or_else(|| header(headers, "x-twilio-signature"))
            .is_some_and(|s| twilio_signature_matches(&account.verification_key, url, body, s)),
        Provider::Telnyx => telnyx_signature_matches(&account.verification_key, headers, body, now),
        Provider::Plivo => plivo_signature_matches(&account.secret, url, headers, body),
        Provider::VoipMs => false,
    }
}

/// "+15145550100" -> "5145550100": the rest of the bridge knows North American numbers by their 10 digits
pub fn local_number(number: &str) -> String {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    match digits.strip_prefix('1') {
        Some(rest) if rest.len() == 10 => rest.to_string(),
        _ => digits,
    }
}

/// The text of a webhook, as the bridge processes it. None: not a received text (a delivery report...).
pub fn read_text(provider: Provider, body: &[u8], sbchatapikey: &str, timestamp: String) -> Option<QueryParams> {
    let (to, from, message, id) = match provider {
        Provider::Twilio | Provider::SignalWire | Provider::Plivo => {
            let fields = form_fields(body);
            let field = |name: &str| fields.get(name).and_then(|values| values.first()).cloned();
            let (message, id) = if provider == Provider::Plivo {
                (field("Text"), field("MessageUUID"))
            } else {
                (field("Body"), field("MessageSid").or_else(|| field("SmsSid")))
            };
            (field("To")?, field("From")?, message.unwrap_or_default(), id)
        }
        Provider::Telnyx => {
            let json: serde_json::Value = serde_json::from_slice(body).ok()?;
            let data = &json["data"];
            if data["event_type"] != "message.received" {
                return None;
            }
            let payload = &data["payload"];
            let text = |value: &serde_json::Value| value.as_str().map(str::to_string);
            (text(&payload["to"][0]["phone_number"])?, text(&payload["from"]["phone_number"])?,
                text(&payload["text"]).unwrap_or_default(), text(&payload["id"]))
        }
        Provider::VoipMs => return None,
    };
    Some(QueryParams {
        to: Some(local_number(&to)),
        from: Some(local_number(&from)),
        message: Some(message),
        id,
        timestamp: Some(timestamp),
        sbchatapikey: Some(sbchatapikey.to_string()),
        is_reprocessing_error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::KeyPair;
    use axum::http::HeaderValue;

    fn account(provider: Provider, verification_key: &str) -> ProviderAccount {
        ProviderAccount { provider, account: "ID".into(), secret: "12345".into(), space: String::new(), verification_key: verification_key.into() }
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs.iter().map(|(name, value)| (axum::http::HeaderName::from_static(name), HeaderValue::from_str(value).unwrap())).collect()
    }

    /// The example of Twilio's documentation, also published by SignalWire for its signing key
    const URL: &str = "https://mycompany.com/myapp.php?foo=1&bar=2";
    const BODY: &[u8] = b"CallSid=CA1234567890ABCDE&Caller=%2B14158675309&Digits=1234&From=%2B14158675309&To=%2B18005551212";
    const SIGNATURE: &str = "RSOYDt4T1cUTdK1PDd93/VVr8B8=";

    #[test]
    fn the_published_twilio_example() {
        let good = headers(&[("x-twilio-signature", SIGNATURE)]);
        assert!(signature_is_valid(&account(Provider::Twilio, ""), URL, &good, BODY, 0));
        // SignalWire signs with the signing key, not the API token
        let signalwire = headers(&[("x-signalwire-signature", SIGNATURE)]);
        assert!(signature_is_valid(&account(Provider::SignalWire, "12345"), URL, &signalwire, BODY, 0));
        assert!(!signature_is_valid(&account(Provider::SignalWire, "other"), URL, &signalwire, BODY, 0));
        assert!(!signature_is_valid(&account(Provider::Twilio, ""), URL, &good, b"Digits=1", 0));
        assert!(!signature_is_valid(&account(Provider::Twilio, ""), "https://mycompany.com/myapp.php?foo=1&bar=3", &good, BODY, 0));
        assert!(!signature_is_valid(&account(Provider::Twilio, ""), URL, &HeaderMap::new(), BODY, 0));
    }

    /// Values produced by the official Plivo PHP SDK (4.72.0) for these inputs
    #[test]
    fn plivo_signatures_match_its_sdk() {
        let url = "https://sb.example/sms_api/plivo?sbchatapikey=abc123";
        let body = b"From=14385550199&To=15145550100&Text=All%C3%B4+ok&MessageUUID=u-1";
        let v3 = headers(&[("x-plivo-signature-v3", "hD9xf6QnR2g/5DZIBydPyRmoumCLXbTS/jfH5bZTN3Q="), ("x-plivo-signature-v3-nonce", "12345")]);
        let v2 = headers(&[("x-plivo-signature-v2", "64xnQLJlq5rJ/uJ/KCBa4SWQ6XRr873i1NkbY2eiUQQ="), ("x-plivo-signature-v2-nonce", "12345")]);
        let plivo = account(Provider::Plivo, "");
        // The accented text above is signed the way that SDK does it
        assert!(signature_is_valid(&plivo, url, &v3, body, 0));
        // And signed as plain UTF-8, as the other SDKs do
        let plain = base64::engine::general_purpose::STANDARD.encode(
            hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, b"12345"), plivo_v3_base(url, body, "12345").as_bytes()).as_ref());
        assert!(signature_is_valid(&plivo, url, &headers(&[("x-plivo-signature-v3", &plain), ("x-plivo-signature-v3-nonce", "12345")]), body, 0));
        assert!(!signature_is_valid(&plivo, url, &v3, b"Text=other", 0));
        assert!(signature_is_valid(&plivo, url, &v2, body, 0));
        assert!(!signature_is_valid(&plivo, "https://sb.example/sms_api/other", &v2, body, 0));
        assert!(!signature_is_valid(&plivo, url, &HeaderMap::new(), body, 0));
    }

    #[test]
    fn a_telnyx_signature_is_checked_and_expires() {
        let pair = signature::Ed25519KeyPair::generate().unwrap();
        let public = base64::engine::general_purpose::STANDARD.encode(pair.public_key().as_ref());
        let body = br#"{"data":{}}"#;
        let signed = base64::engine::general_purpose::STANDARD.encode(pair.sign(&[b"1000|".as_slice(), body].concat()).as_ref());
        let given = headers(&[("telnyx-signature-ed25519", &signed), ("telnyx-timestamp", "1000")]);
        let telnyx = account(Provider::Telnyx, &public);
        assert!(signature_is_valid(&telnyx, URL, &given, body, 1000 + TELNYX_TOLERANCE_SECS));
        assert!(!signature_is_valid(&telnyx, URL, &given, body, 1001 + TELNYX_TOLERANCE_SECS));
        assert!(!signature_is_valid(&telnyx, URL, &given, br#"{"data":1}"#, 1000));
        assert!(!signature_is_valid(&account(Provider::Telnyx, ""), URL, &given, body, 1000));
    }

    #[test]
    fn each_provider_gives_the_same_text() {
        let expected = |text: QueryParams, id: &str| {
            assert_eq!((text.to.as_deref(), text.from.as_deref()), (Some("5145550100"), Some("4385550199")));
            assert_eq!((text.message.as_deref(), text.id.as_deref()), (Some("Allô ok"), Some(id)));
        };
        let read = |provider, body: &str| read_text(provider, body.as_bytes(), "key", "2026-01-01 00:00:00".into());
        expected(read(Provider::Twilio, "To=%2B15145550100&From=%2B14385550199&Body=All%C3%B4+ok&MessageSid=SM1").unwrap(), "SM1");
        expected(read(Provider::SignalWire, "To=%2B15145550100&From=%2B14385550199&Body=All%C3%B4+ok&SmsSid=SM2").unwrap(), "SM2");
        expected(read(Provider::Plivo, "To=15145550100&From=14385550199&Text=All%C3%B4+ok&MessageUUID=u1").unwrap(), "u1");
        let telnyx = r#"{"data":{"event_type":"message.received","payload":{"id":"t1","from":{"phone_number":"+14385550199"},"to":[{"phone_number":"+15145550100"}],"text":"Allô ok"}}}"#;
        expected(read(Provider::Telnyx, telnyx).unwrap(), "t1");
        assert!(read(Provider::Telnyx, &telnyx.replace("message.received", "message.finalized")).is_none());
        assert!(read(Provider::Twilio, "MessageStatus=delivered").is_none());
        assert_eq!(local_number("+33 6 12 34 56 78"), "33612345678");
    }
}
