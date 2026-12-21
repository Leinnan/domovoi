//! What an agent's failure on a model service means.
//!
//! A service bills its own key, so a rejected key, an empty balance or a
//! rate limit is the service's, not a Claude sign-in, subscription or usage
//! limit. Treating it as one would sign the user out of Anthropic or offer a
//! remedy that cannot work; the message names the service instead.

use crate::claude_acp::Refusal;
use serde::Deserialize;

/// What a service said in an error answer: its words and, where it numbers
/// its errors, the code. Vendors reuse HTTP statuses loosely (Z.ai answers an
/// empty balance with 429), so the code and words say more than the status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VendorError {
    pub message: String,
    pub code: Option<String>,
}

impl VendorError {
    /// The words, with the code where they do not already carry it.
    pub fn text(&self) -> String {
        match &self.code {
            Some(code) if !self.message.contains(code.as_str()) => {
                format!("{} (code {code})", self.message)
            }
            _ => self.message.clone(),
        }
    }
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    error: Option<ErrorDetail>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    msg: Option<String>,
    #[serde(default)]
    code: Option<Code>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ErrorDetail {
    Object {
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        code: Option<Code>,
    },
    Text(String),
}

/// An error code, which vendors write as a string or a number.
#[derive(Deserialize)]
#[serde(untagged)]
enum Code {
    Text(String),
    Number(i64),
    Other(serde::de::IgnoredAny),
}

fn code_of(value: Option<Code>) -> Option<String> {
    match value? {
        Code::Text(s) => Some(s),
        Code::Number(n) => Some(n.to_string()),
        Code::Other(_) => None,
    }
    .map(|c| c.trim().to_owned())
    .filter(|c| !c.is_empty() && c.len() <= 40)
}

/// Words written as `[code][words][request id]`, as Z.ai writes them.
fn bracketed(message: &str) -> Option<(Option<String>, String)> {
    let mut parts = Vec::new();
    let mut rest = message.trim();
    while let Some(inner) = rest.strip_prefix('[') {
        let end = inner.find(']')?;
        parts.push(inner[..end].trim());
        rest = inner[end + 1..].trim_start();
    }
    if !rest.is_empty() || parts.len() < 2 {
        return None;
    }
    let numbered = !parts[0].is_empty() && parts[0].chars().all(|c| c.is_ascii_digit());
    let code = numbered.then(|| parts[0].to_owned());
    let words = parts[usize::from(numbered)..].first()?.to_string();
    Some((code, words))
}

/// What the service said in an error body, or in a message that quotes one
/// (Claude Code's `API Error: 429 {…}`).
pub fn vendor_error(text: &str) -> Option<VendorError> {
    let parsed = serde_json::from_str::<ErrorBody>(text.trim())
        .ok()
        .or_else(|| {
            let start = text.find('{')?;
            let end = text.rfind('}')?;
            serde_json::from_str::<ErrorBody>(text.get(start..=end)?).ok()
        })?;
    let (message, code) = match parsed.error {
        Some(ErrorDetail::Object { message, code }) => (message, code_of(code)),
        Some(ErrorDetail::Text(text)) => (Some(text), None),
        None => (None, None),
    };
    let message = message.or(parsed.message).or(parsed.msg)?;
    let mut code = code.or_else(|| code_of(parsed.code));
    let message = match bracketed(&message) {
        Some((said_code, words)) => {
            code = code.or(said_code);
            words
        }
        None => message.trim().to_owned(),
    };
    let message: String = message.chars().take(300).collect();
    (!message.is_empty()).then_some(VendorError { message, code })
}

/// `label said: …`, when what the service said can be read from `text`.
fn quoted(label: &str, text: &str) -> String {
    vendor_error(text)
        .map(|e| format!(" {label} said: {}", e.text()))
        .unwrap_or_default()
}

/// The message for a Claude Code refusal on the service called `label`. No
/// refusal is passed on: none of Anthropic's remedies apply.
pub fn claude_message(label: &str, refusal: Option<Refusal>, said: String) -> String {
    match refusal {
        Some(Refusal::SignedOut) => format!(
            "{label} rejected the API key. Replace it in the server's model services and test it."
        ),
        Some(Refusal::Billing) => format!(
            "The {label} account has insufficient balance or a billing hold.{}",
            quoted(label, &said)
        ),
        Some(Refusal::UsageLimit(_)) => format!(
            "{label} could not serve this turn: the key is out of quota, out of balance or rate-limited.{} Check the {label} account or try again later.",
            quoted(label, &said)
        ),
        Some(Refusal::Subscription) => format!(
            "{label} refused the request. Check its key and account in the server's model services."
        ),
        None => said,
    }
}

/// Whether a refusal means the account may be out of money or quota, which
/// makes a remembered balance worth reading again.
pub fn suggests_balance(refusal: Option<&Refusal>) -> bool {
    matches!(refusal, Some(Refusal::Billing | Refusal::UsageLimit(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_failures_name_the_service_and_never_echo_the_detail_as_a_sign_in() {
        let message = claude_message("Z.ai (GLM)", Some(Refusal::SignedOut), "bad sk-x".into());
        assert!(message.starts_with("Z.ai (GLM) rejected the API key"));
        assert!(!message.contains("sk-x"));
        assert!(
            claude_message("DeepSeek", Some(Refusal::Billing), String::new())
                .contains("DeepSeek account")
        );
        assert_eq!(claude_message("X", None, "plain".into()), "plain");
        assert!(suggests_balance(Some(&Refusal::Billing)));
        assert!(!suggests_balance(Some(&Refusal::SignedOut)));
    }

    #[test]
    fn what_the_vendor_said_is_read_from_its_own_error_codes() {
        // Z.ai answers an account without a plan or balance with 429.
        let anthropic = r#"{"type":"error","error":{"type":"rate_limit_error","code":"1113","message":"[1113][Insufficient balance or no resource package. Please recharge.][20261218183237c32e]"},"request_id":"x"}"#;
        let said = vendor_error(anthropic).unwrap();
        assert_eq!(said.code.as_deref(), Some("1113"));
        assert_eq!(
            said.message,
            "Insufficient balance or no resource package. Please recharge."
        );
        assert_eq!(
            said.text(),
            "Insufficient balance or no resource package. Please recharge. (code 1113)"
        );
        let openai = r#"{"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#;
        assert_eq!(vendor_error(openai).unwrap(), said);
        // Z.ai's general endpoint, with a 200 status.
        let envelope = r#"{"code":1001,"msg":"Authentication parameter not received in Header","success":false}"#;
        assert_eq!(
            vendor_error(envelope).unwrap().text(),
            "Authentication parameter not received in Header (code 1001)"
        );
        // As Claude Code quotes it in a failed turn.
        let turn = format!("API Error: 429 {anthropic}");
        assert_eq!(vendor_error(&turn).unwrap(), said);
        let message = claude_message("Z.ai (GLM)", Some(Refusal::UsageLimit(None)), turn);
        assert!(
            message.contains("Z.ai (GLM) said: Insufficient balance"),
            "{message}"
        );
        assert!(vendor_error("plain words").is_none());
        assert!(
            vendor_error(r#"{"error":{"message":"[a]"}}"#)
                .unwrap()
                .message
                == "[a]"
        );
    }
}
