use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use regex::{Captures, Regex};
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};
use url::{Url, form_urlencoded};

use crate::Result;
use crate::oauth::TokenRequest;
use crate::project::{Body, Defaults, Details, Field, FormField, Parameter, Query, Request};
use crate::values::{Variables, fill};

/// A request with everything filled in
#[derive(Clone, Debug)]
pub struct Outgoing {
    pub method: String,
    pub url: String,
    /// Names are lower case
    pub headers: BTreeMap<String, String>,
    pub body: Option<Payload>,
    /// Milliseconds. 0 means no limit.
    pub timeout: u64,
    pub follow_redirects: bool,
    pub max_redirects: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Text(String),
    /// What isn't text, such as an image
    Bytes(Vec<u8>),
    /// Has no `content-type` yet, because the network call adds it with the form's boundary
    Form(Vec<Part>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    /// Only files have one
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub content: Vec<u8>,
}

/// The entries of an optional list that aren't disabled
macro_rules! active {
    ($list:expr) => {
        $list.iter().flatten().filter(|entry| !entry.disabled)
    };
}
pub(crate) use active;

/// Gives the OAuth 2.0 token for a request, from the server or from before
pub type GetToken<'a> = dyn Fn(&TokenRequest) -> Result<String> + 'a;

/// Fills in a request. `outer` is what it gets from the collection and then each folder, from the outside in.
pub fn build_request(
    request: &Request,
    outer: &[&Defaults],
    variables: &Variables,
    read_file: &dyn Fn(&str) -> Result<Vec<u8>>,
    get_token: &GetToken,
) -> Result<Outgoing> {
    let settings: Vec<_> = outer
        .iter()
        .flat_map(|layer| &layer.settings.http)
        .chain(&request.settings)
        .collect();
    match (
        request.info.kind.as_deref(),
        &request.http,
        &request.graphql,
    ) {
        (None | Some("http"), Some(details), _) => {
            let body = details
                .body
                .as_ref()
                .map(|body| build_body(body, variables, read_file))
                .transpose()?;
            let method = details
                .method
                .as_deref()
                .ok_or("The request has no method")?;
            build(
                details, method, body, outer, &settings, variables, get_token,
            )
        }
        (Some("graphql"), _, Some(details)) => {
            let method = details.method.as_deref().unwrap_or("POST");
            if ["GET", "HEAD"].contains(&method.to_uppercase().as_str()) {
                return Err(format!("GraphQL with the method {method} is not supported"));
            }
            let body = Payload::Text(build_query(details.body.as_ref(), variables)?);
            build(
                details,
                method,
                Some(("application/json", body)),
                outer,
                &settings,
                variables,
                get_token,
            )
        }
        _ => Err("Only http and graphql requests are supported".into()),
    }
}

fn build<B>(
    details: &Details<B>,
    method: &str,
    body: Option<(&str, Payload)>,
    outer: &[&Defaults],
    settings: &[&Map<String, Value>],
    variables: &Variables,
    get_token: &GetToken,
) -> Result<Outgoing> {
    let mut headers = BTreeMap::new();
    let (content_type, body) = body.unzip();
    if let Some(content_type) = content_type {
        headers.insert("content-type".to_string(), content_type.to_string());
    }
    for Field { name, value, .. } in outer
        .iter()
        .flat_map(|layer| active!(layer.headers))
        .chain(active!(details.headers))
    {
        headers.insert(
            fill(name, variables)?.to_lowercase(),
            fill(value, variables)?,
        );
    }
    if let Some(Payload::Form(_)) = body {
        headers.remove("content-type");
    }

    let is_own = |auth: &&Value| !auth.is_null() && *auth != "inherit";
    let auth = match &details.auth {
        Some(auth) if auth == "inherit" => outer
            .iter()
            .rev()
            .filter_map(|layer| layer.auth.as_ref())
            .find(is_own),
        auth => auth.as_ref().filter(is_own),
    };
    let (timeout, follow_redirects, max_redirects) = resolve_settings(settings)?;
    let method = clean_method(method)?;
    // Everything else is checked first, so a mistake doesn't ask for a token
    let mut url = build_url(details, variables, None)?;
    match auth
        .map(|auth| build_auth(auth, variables, timeout))
        .transpose()?
    {
        Some(Credentials::Header(name, value)) => drop(headers.insert(name, value)),
        Some(Credentials::Query(text)) => url = build_url(details, variables, Some(text))?,
        Some(Credentials::Token {
            request,
            scheme,
            query,
        }) => {
            let token = get_token(&request)?;
            match query {
                Some(name) => {
                    let text = format!("{}={}", encode(&name), encode(&token));
                    url = build_url(details, variables, Some(text))?;
                }
                None => {
                    let value = format!("{scheme} {token}").trim().to_string();
                    headers.insert("authorization".into(), value);
                }
            }
        }
        None => {}
    }

    Ok(Outgoing {
        method,
        url,
        headers,
        body,
        timeout,
        follow_redirects,
        max_redirects,
    })
}

/// Encodes everything that has a meaning in a url, as `encodeURIComponent` does
fn encode(text: &str) -> String {
    let encode_byte = |byte: u8| match byte {
        b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (byte as char).to_string(),
        _ if byte.is_ascii_alphanumeric() => (byte as char).to_string(),
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(encode_byte).collect()
}

fn build_url<B>(
    Details { url, params, .. }: &Details<B>,
    variables: &Variables,
    extra_query: Option<String>,
) -> Result<String> {
    static SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new("/:([^/]+)").unwrap());
    let without_fragment = url.split('#').next().unwrap_or_default();
    let (path, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));

    let written: HashSet<&str> = query
        .split('&')
        .map(|pair| pair.split('=').next().unwrap_or_default())
        .collect();
    let is_sent = |name: &str| {
        written.contains(name)
            || form_urlencoded::parse(query.as_bytes()).any(|(other, _)| other == name)
    };
    if let Some(Parameter { name, .. }) =
        active!(params).find(|param| param.kind == "query" && !is_sent(&param.name))
    {
        return Err(format!("Query parameter {name} is missing from the url"));
    }

    // A value fills exactly one segment, so it can't add or remove parts of the path
    let fill_segment = |found: &Captures| -> Result<String> {
        let name = &found[1];
        let param = active!(params).find(|param| param.kind == "path" && param.name == name);
        let value = fill(
            &param
                .ok_or_else(|| format!("No path parameter named {name}"))?
                .value,
            variables,
        )?;
        match value.as_str() {
            "" | "." | ".." => Err(format!(
                "Path parameter {name} can't be empty, \".\" or \"..\""
            )),
            _ => Ok(format!("/{}", encode(&value))),
        }
    };
    let mut filled_path = String::new();
    let mut end = 0;
    for found in SEGMENT.captures_iter(path) {
        let place = found.get_match();
        filled_path += &path[end..place.start()];
        filled_path += &fill_segment(&found)?;
        end = place.end();
    }
    filled_path += &path[end..];

    let full_query = [fill(query, variables)?, extra_query.unwrap_or_default()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let mut full = fill(&filled_path, variables)?;
    if !full_query.is_empty() {
        full += &format!("?{}", full_query.join("&"));
    }
    // The fragment is off already, so this one is from a value, and would cut off everything after it
    clean_url(&full.replace('#', "%23"))
}

pub fn clean_method(method: &str) -> Result<String> {
    if method.is_empty() || !method.chars().all(|letter| letter.is_ascii_alphabetic()) {
        return Err(format!("Invalid method: {method}"));
    }
    Ok(method.to_uppercase())
}

/// Encodes what isn't allowed in a url, as browsers do. Messages leave the url out, because it can hold secrets.
pub fn clean_url(url: &str) -> Result<String> {
    let scheme = url
        .split_once("://")
        .map(|(scheme, _)| scheme.to_lowercase());
    if !matches!(scheme.as_deref(), Some("http" | "https")) {
        return Err("The url must start with http:// or https://".into());
    }
    Url::parse(url)
        .map(String::from)
        .map_err(|_| "The url is not valid".into())
}

/// Paths can't leave the project folder, so a request from a stranger can't send any other file
fn is_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':'])
        && !path.split('/').any(|name| name == "..")
}

fn build_body(
    body: &Body,
    variables: &Variables,
    read_file: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<(&'static str, Payload)> {
    let (content_type, text) = match body {
        Body::Text(text) => ("text/plain", fill(text, variables)?),
        Body::Xml(text) => ("application/xml", fill(text, variables)?),
        Body::Json(text) => {
            let text = fill(text, variables)?;
            if serde_json::from_str::<IgnoredAny>(&text).is_err() {
                return Err("The body is not valid JSON after filling in variables".into());
            }
            ("application/json", text)
        }
        Body::FormUrlencoded(fields) => {
            let mut form = form_urlencoded::Serializer::new(String::new());
            for Field { name, value, .. } in fields.iter().filter(|field| !field.disabled) {
                form.append_pair(&fill(name, variables)?, &fill(value, variables)?);
            }
            ("application/x-www-form-urlencoded", form.finish())
        }
        Body::MultipartForm(fields) => {
            let parts = fields
                .iter()
                .filter(|field| !field.disabled)
                .map(|field| build_parts(field, variables, read_file));
            return Ok((
                "",
                Payload::Form(parts.collect::<Result<Vec<_>>>()?.concat()),
            ));
        }
    };
    Ok((content_type, Payload::Text(text)))
}

/// A text is one part, and each file is one with the same name
fn build_parts(
    field: &FormField,
    variables: &Variables,
    read_file: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<Vec<Part>> {
    let name = fill(&field.name, variables)?;
    let values = match &field.value {
        Value::Array(values) => values.iter().map(Value::as_str).collect(),
        value => vec![value.as_str()],
    };
    let values: Vec<&str> = values
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| format!("The value of {name} must be text"))?;
    match (field.kind.as_str(), &values[..]) {
        ("text", _) if field.content_type.is_some() => Err(format!(
            "The text {name} has its own content type, which is not supported"
        )),
        ("text", [value]) => Ok(vec![Part {
            name,
            file_name: None,
            content_type: None,
            content: fill(value, variables)?.into(),
        }]),
        ("text", _) => Err(format!("The value of {name} must be text")),
        ("file", paths) if paths.is_empty() || paths.contains(&"") => {
            Err(format!("{name} has no file"))
        }
        ("file", paths) => paths
            .iter()
            .map(|path| {
                let path = fill(path, variables)?;
                if !is_inside(&path) {
                    return Err(format!("Not a file inside the project: {path}"));
                }
                Ok(Part {
                    name: name.clone(),
                    file_name: path.split('/').next_back().map(String::from),
                    content_type: field.content_type.clone(),
                    content: read_file(&path)?,
                })
            })
            .collect(),
        (kind, _) => Err(format!("Unsupported form part: {kind}")),
    }
}

fn build_query(body: Option<&Query>, variables: &Variables) -> Result<String> {
    let query = body
        .and_then(|body| body.query.as_deref())
        .filter(|query| !query.is_empty())
        .ok_or("The request has no GraphQL query")?;
    let written = fill(
        body.and_then(|body| body.variables.as_deref())
            .unwrap_or_default(),
        variables,
    )?;
    let values: Value = match written.trim() {
        "" => json!({}),
        text => serde_json::from_str(text)
            .map_err(|_| "The GraphQL variables are not valid JSON after filling in variables")?,
    };
    Ok(json!({ "query": fill(query, variables)?, "variables": values }).to_string())
}

enum Credentials {
    Header(String, String),
    Query(String),
    /// An OAuth 2.0 token, which still has to be asked for
    Token {
        request: Box<TokenRequest>,
        /// The word before the token in the `authorization` header
        scheme: String,
        /// The name of the query parameter, when it goes there instead
        query: Option<String>,
    },
}

fn build_auth(auth: &Value, variables: &Variables, timeout: u64) -> Result<Credentials> {
    let kind = auth["type"].as_str().unwrap_or_default();
    let field = |name: &str| {
        fill(
            auth[name]
                .as_str()
                .ok_or_else(|| format!("{kind} auth has no {name}"))?,
            variables,
        )
    };
    let authorization = |value| Credentials::Header("authorization".into(), value);
    match kind {
        "bearer" => Ok(authorization(format!("Bearer {}", field("token")?))),
        "basic" => {
            let login = format!("{}:{}", field("username")?, field("password")?);
            Ok(authorization(format!(
                "Basic {}",
                BASE64_STANDARD.encode(login)
            )))
        }
        "apikey" => {
            let (key, value) = (field("key")?, field("value")?);
            match auth["placement"].as_str() {
                Some("header") => Ok(Credentials::Header(key.to_lowercase(), value)),
                Some("query") => Ok(Credentials::Query(format!(
                    "{}={}",
                    encode(&key),
                    encode(&value)
                ))),
                _ => Err("apikey auth needs a placement: header or query".into()),
            }
        }
        "oauth2" => build_oauth(auth, variables, timeout),
        _ => Err(format!("Unsupported auth: {kind}")),
    }
}

fn build_oauth(auth: &Value, variables: &Variables, timeout: u64) -> Result<Credentials> {
    let text = |value: &Value| fill(value.as_str().unwrap_or_default(), variables);
    match auth["flow"].as_str().unwrap_or_default() {
        "client_credentials" => {}
        "" => return Err("oauth2 auth has no flow".into()),
        "authorization_code" => {
            return Err("OAuth 2.0 with authorization_code needs a browser to sign in".into());
        }
        flow => return Err(format!("The OAuth 2.0 flow {flow} is not supported")),
    }
    let address = text(&auth["accessTokenUrl"])?;
    if address.is_empty() {
        return Err("Auth has no token address".into());
    }
    let id = text(&auth["credentials"]["clientId"])?;
    let secret = text(&auth["credentials"]["clientSecret"])?;
    let is_in_body = secret.is_empty() || auth["credentials"]["placement"] == "body";

    let mut headers = BTreeMap::from([
        ("accept".to_string(), "application/json".to_string()),
        (
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        ),
    ]);
    let mut fields = vec![
        ("grant_type", "client_credentials".to_string()),
        ("scope", text(&auth["scope"])?),
    ];
    if is_in_body {
        fields.extend([("client_id", id), ("client_secret", secret.clone())]);
    } else {
        let login = format!("{}:{}", encode(&id), encode(&secret));
        let basic = format!("Basic {}", BASE64_STANDARD.encode(login));
        headers.insert("authorization".into(), basic);
    }
    let mut form = form_urlencoded::Serializer::new(String::new());
    for (name, value) in fields.iter().filter(|(_, value)| !value.is_empty()) {
        form.append_pair(name, value);
    }

    let placement = &auth["tokenConfig"]["placement"];
    let query = Some(text(&placement["query"])?).filter(|name| !name.is_empty());
    // The schema calls `header` the name of a header, but Bruno writes the word before the token there
    let scheme = match &placement["header"] {
        Value::Null => "Bearer".into(),
        header => text(header)?,
    };
    let scheme = match scheme.eq_ignore_ascii_case("authorization") {
        true => "Bearer".into(),
        false => scheme,
    };
    Ok(Credentials::Token {
        request: Box::new(TokenRequest {
            outgoing: Outgoing {
                method: "POST".into(),
                url: clean_url(&address)?,
                headers,
                body: Some(Payload::Text(form.finish())),
                timeout,
                // Another server must not get the secret
                follow_redirects: false,
                max_redirects: 0,
            },
            secret,
            use_id_token: auth["tokenConfig"]["source"] == "id_token",
        }),
        scheme,
        query,
    })
}

/// The timeout, whether to follow redirects, and how many. The last layer is the closest one and wins.
fn resolve_settings(layers: &[&Map<String, Value>]) -> Result<(u64, bool, u64)> {
    let find = |name: &str| {
        layers
            .iter()
            .rev()
            .filter_map(|layer| layer.get(name))
            .find(|value| *value != "inherit")
    };
    let number = |name: &str, default: u64| match find(name) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .filter(|number| *number >= 0.0)
            .map(|number| number as u64)
            .ok_or(format!("{name} must be a number")),
    };
    if find("encodeUrl").is_some_and(|value| *value != true) {
        return Err("The setting encodeUrl: false is not supported".into());
    }
    if find("httpVersion").is_some_and(|value| value != "auto") {
        return Err("The setting httpVersion is not supported".into());
    }
    if find("omitHeaders").is_some_and(|value| *value != json!([])) {
        return Err("The setting omitHeaders is not supported".into());
    }
    let follow = match find("followRedirects") {
        None => true,
        Some(value) => value
            .as_bool()
            .ok_or("followRedirects must be true or false")?,
    };
    Ok((
        number("timeout", 30000)?,
        follow,
        number("maxRedirects", 5)?,
    ))
}
