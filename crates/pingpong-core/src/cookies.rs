use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use url::{Host, Url};

/// Cookies by the domain they are for, in the shape in which the Node CLI and the web app keep them. It decides
/// like a browser which request gets which.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Cookies(pub BTreeMap<String, Vec<Cookie>>);

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// With it the subdomains get the cookie too, and without it only the host itself
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub expires: Option<OffsetDateTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub http_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

impl Cookie {
    fn path(&self) -> &str {
        self.path.as_deref().unwrap_or("/")
    }

    fn is_expired(&self) -> bool {
        self.expires
            .is_some_and(|end| end <= OffsetDateTime::now_utc())
    }
}

/// The host of a cookie, or one of its subdomains. Addresses such as 127.0.0.1 have none.
fn matches_domain(url: &Url, domain: &str) -> bool {
    match url.host() {
        Some(Host::Domain(host)) => {
            host == domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|rest| rest.ends_with('.'))
        }
        Some(_) => url.host_str() == Some(domain),
        None => false,
    }
}

fn matches_path(path: &str, cookie_path: &str) -> bool {
    path.strip_prefix(cookie_path)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || cookie_path.ends_with('/'))
}

impl Cookies {
    /// Adds the cookie of a `Set-Cookie` header. Ignores it when the server of the url may not set it.
    pub fn store(&mut self, header: &str, url: &Url) {
        let (Ok(read), Some(host)) = (cookie::Cookie::parse(header), url.host_str()) else {
            return;
        };
        let domain = read
            .domain()
            .map(|domain| domain.trim_start_matches('.').to_lowercase())
            .filter(|domain| !domain.is_empty());
        // shortcut: a server under co.uk can set a cookie for all of co.uk; use the public suffix list before keeping cookies of servers that don't trust each other
        if domain.as_deref().is_some_and(|domain| {
            !matches_domain(url, domain) || !(domain.contains('.') || domain == host)
        }) {
            return;
        }
        let folder = url.path().rsplit_once('/').map_or("", |(folder, _)| folder);
        let default_path = if folder.is_empty() { "/" } else { folder };
        let end = match read.max_age() {
            // It wins over Expires. What is too far away for a date never ends.
            Some(age) if age <= Duration::ZERO => Some(OffsetDateTime::UNIX_EPOCH),
            Some(age) => OffsetDateTime::now_utc()
                .checked_add(age)
                .filter(|end| end.year() < 9999),
            None => read.expires_datetime(),
        };
        let cookie = Cookie {
            name: read.name().into(),
            value: read.value().into(),
            path: Some(
                read.path()
                    .filter(|path| path.starts_with('/'))
                    .unwrap_or(default_path)
                    .into(),
            ),
            expires: end.and_then(|end| end.replace_millisecond(end.millisecond()).ok()),
            http_only: read.http_only() == Some(true),
            secure: read.secure() == Some(true),
            same_site: read.same_site().map(|rule| rule.to_string()),
            domain,
        };

        let key = cookie.domain.clone().unwrap_or_else(|| host.to_string());
        let others = self.0.entry(key.clone()).or_default();
        others.retain(|other| other.name != cookie.name || other.path() != cookie.path());
        // An expired cookie is how servers delete one
        if !cookie.is_expired() {
            others.push(cookie);
        } else if others.is_empty() {
            self.0.remove(&key);
        }
    }

    /// The value of the `Cookie` header for a request to this url
    pub fn header(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?;
        let is_sent = |domain: &str, cookie: &Cookie| {
            (cookie.domain.is_some() || domain == host)
                && !cookie.is_expired()
                && (!cookie.secure || url.scheme() == "https")
                && matches_path(url.path(), cookie.path())
        };
        let domains = self
            .0
            .iter()
            .filter(|(domain, _)| matches_domain(url, domain));
        let mut sent: Vec<&Cookie> = domains
            .flat_map(|(domain, cookies)| {
                cookies.iter().filter(move |cookie| is_sent(domain, cookie))
            })
            .collect();
        sent.sort_by_key(|cookie| std::cmp::Reverse(cookie.path().len()));
        let pairs: Vec<String> = sent
            .iter()
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }
}
