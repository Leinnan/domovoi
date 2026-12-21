//! Finishing a browser sign-in from another device: a command-line program
//! waits for the browser at an address of this machine, so a browser elsewhere
//! ends on a page it cannot open. The user pastes that address, and it is
//! delivered here, if it answers the sign-in that is waiting and no other.

use std::borrow::Cow;
use std::time::Duration;

const DELIVERY_LIMIT: Duration = Duration::from_secs(10);
const LONGEST: usize = 16_384;

/// Why a pasted address is not delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    TooLong,
    /// Not an address at all.
    Unreadable,
    /// It is not where the waiting sign-in returns.
    Foreign,
    /// It carries no single answer (a code, or an error).
    NoAnswer,
}

/// Where a sign-in returns, and the word it must return with.
#[derive(Clone, Debug, PartialEq)]
pub struct Expected {
    pub redirect_uri: String,
    pub state: String,
}

/// The value of `key`, when the query has it once.
pub fn single<'a>(url: &'a url::Url, key: &str) -> Option<Cow<'a, str>> {
    let mut values = url.query_pairs().filter(|(k, _)| k == key).map(|(_, v)| v);
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

pub fn count(url: &url::Url, key: &str) -> usize {
    url.query_pairs().filter(|(k, _)| k == key).count()
}

fn loopback(url: &url::Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
}

impl Expected {
    /// What the sign-in page `authorization_url` returns to: `None` when that
    /// is not an unprivileged port of this machine, or nothing marks the
    /// answer as this sign-in's.
    pub fn of(authorization_url: &str) -> Option<Self> {
        let url = url::Url::parse(authorization_url).ok()?;
        let state = single(&url, "state").filter(|state| !state.is_empty())?;
        let redirect_uri = single(&url, "redirect_uri")?;
        let redirect = url::Url::parse(&redirect_uri).ok()?;
        (loopback(&redirect) && redirect.port().is_some_and(|port| port >= 1024)).then(|| {
            Expected {
                redirect_uri: redirect_uri.into_owned(),
                state: state.into_owned(),
            }
        })
    }

    /// The pasted address, if it answers this sign-in.
    pub fn check(&self, pasted: &str) -> Result<url::Url, Problem> {
        if pasted.len() > LONGEST {
            return Err(Problem::TooLong);
        }
        let url = url::Url::parse(pasted.trim()).map_err(|_| Problem::Unreadable)?;
        let expected = url::Url::parse(&self.redirect_uri).map_err(|_| Problem::Foreign)?;
        if !loopback(&url)
            || url.origin() != expected.origin()
            || url.path() != expected.path()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || single(&url, "state").as_deref() != Some(self.state.as_str())
        {
            return Err(Problem::Foreign);
        }
        let (codes, errors) = (count(&url, "code"), count(&url, "error"));
        let given = |key: &str| single(&url, key).is_some_and(|value| !value.is_empty());
        if (codes == 1 && errors == 0 && given("code"))
            || (errors == 1 && codes == 0 && given("error"))
        {
            Ok(url)
        } else {
            Err(Problem::NoAnswer)
        }
    }
}

/// Delivers a checked address to the program that waits on this machine: a
/// plain GET, no proxy, no redirects followed. The status it answered.
pub async fn deliver(callback: &url::Url) -> Option<u16> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(DELIVERY_LIMIT)
        .build()
        .ok()?;
    let answer = client.get(callback.as_str()).send().await.ok()?;
    let status = answer.status().as_u16();
    let _ = answer.bytes().await;
    Some(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://auth.example.com/authorize?client_id=x&state=s1&redirect_uri=http%3A%2F%2Flocalhost%3A5123%2Fcallback";

    #[test]
    fn only_the_answer_to_the_waiting_sign_in_is_delivered() {
        let waiting = Expected::of(PAGE).unwrap();
        assert!(
            waiting
                .check(" http://localhost:5123/callback?code=c&state=s1 ")
                .is_ok()
        );
        assert!(
            waiting
                .check("http://localhost:5123/callback?error=access_denied&state=s1")
                .is_ok()
        );
        for foreign in [
            "http://localhost:5124/callback?code=c&state=s1",
            "http://localhost:5123/admin?code=c&state=s1",
            "http://localhost:5123/callback?code=c&state=s2",
            "http://localhost:5123/callback?code=c",
            "http://example.com:5123/callback?code=c&state=s1",
            "https://localhost:5123/callback?code=c&state=s1",
            "http://me@localhost:5123/callback?code=c&state=s1",
        ] {
            assert_eq!(waiting.check(foreign), Err(Problem::Foreign), "{foreign}");
        }
        assert_eq!(
            waiting.check("http://localhost:5123/callback?code=a&code=b&state=s1"),
            Err(Problem::NoAnswer)
        );
        assert_eq!(waiting.check("done"), Err(Problem::Unreadable));
    }

    #[test]
    fn a_sign_in_that_returns_elsewhere_takes_no_address() {
        for page in [
            "https://auth.example.com/authorize?state=s1&redirect_uri=https%3A%2F%2Fexample.com%2Fcallback",
            "https://auth.example.com/authorize?state=s1&redirect_uri=http%3A%2F%2Flocalhost%3A80%2Fcallback",
            "https://auth.example.com/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A5123%2Fcallback",
            "https://auth.example.com/authorize",
        ] {
            assert_eq!(Expected::of(page), None, "{page}");
        }
    }
}
