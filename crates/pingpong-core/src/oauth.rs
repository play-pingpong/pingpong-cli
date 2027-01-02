//! OAuth 2.0 with client credentials, the one flow that works without a browser

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use url::Url;

use crate::Result;
use crate::http::Incoming;
use crate::request::Outgoing;
use crate::values::parse_json;

/// How to get a token
pub struct TokenRequest {
    pub outgoing: Outgoing,
    /// What the token address gets to know, so that no message repeats it
    pub(crate) secret: String,
    pub(crate) use_id_token: bool,
}

struct Token {
    value: String,
    /// Without it the server didn't say
    expires: Option<Instant>,
}

/// The tokens of one run of the program, or of a project that is open. Each is asked for again only when it ends.
#[derive(Default)]
pub struct Tokens(Mutex<HashMap<String, Token>>);

impl Tokens {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Token>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For when a server doesn't take one any more before its time is over
    pub fn clear(&self) {
        self.all().clear();
    }

    pub(crate) fn get(
        &self,
        request: &TokenRequest,
        send: &dyn Fn(&Outgoing) -> Result<Incoming>,
    ) -> Result<String> {
        let Outgoing {
            url, headers, body, ..
        } = &request.outgoing;
        // Everything that is asked for, so another environment with its own login gets its own token
        let key = format!("{url} {headers:?} {body:?} {}", request.use_id_token);
        // Not one that ends while the request is on its way
        let soon = Instant::now() + Duration::from_secs(10);
        if let Some(token) = self.all().get(&key)
            && token.expires.is_none_or(|expires| expires > soon)
        {
            return Ok(token.value.clone());
        }
        let token = ask(request, send)?;
        let value = token.value.clone();
        self.all().insert(key, token);
        Ok(value)
    }
}

fn ask(request: &TokenRequest, send: &dyn Fn(&Outgoing) -> Result<Incoming>) -> Result<Token> {
    let url = Url::parse(&request.outgoing.url).map_err(|_| "The url is not valid")?;
    let host = url.host_str().unwrap_or_default();
    let answer = send(&request.outgoing)
        .map_err(|problem| format!("No token from the token address {host}: {problem}"))?;
    let data = parse_json(&answer.text()).unwrap_or_default();
    let field = if request.use_id_token {
        "id_token"
    } else {
        "access_token"
    };
    let is_ok = (200..300).contains(&answer.status);
    let Some(value) = data[field].as_str().filter(|_| is_ok) else {
        let said = [&data["error"], &data["error_description"]];
        let said = said.into_iter().filter_map(Value::as_str);
        let said = said.collect::<Vec<_>>().join(", ");
        // A server can repeat what it got
        let is_secret = !request.secret.is_empty() && said.contains(&request.secret);
        let why = if is_ok && request.use_id_token {
            "it has no id_token".into()
        } else if said.is_empty() || is_secret {
            format!("status {}", answer.status)
        } else {
            said
        };
        return Err(format!("The token address gave no token: {why}"));
    };
    let seconds = &data["expires_in"];
    let seconds = seconds
        .as_f64()
        .or_else(|| seconds.as_str()?.parse().ok())
        .filter(|seconds| *seconds > 0.0);
    let expires = seconds
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .and_then(|seconds| Instant::now().checked_add(seconds));
    Ok(Token {
        value: value.into(),
        expires,
    })
}
