use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Read};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use flate2::read::MultiGzDecoder;
use ureq::http::Request;
use ureq::tls::TlsConfig;
use ureq::{Agent, Proxy};
use url::Url;

use crate::Result;
use crate::certificates::Certificates;
use crate::cookies::Cookies;
use crate::request::{Outgoing, Part, Payload};

/// The largest body of an answer, as it arrives and unpacked. A server could fill the memory otherwise.
const MOST_BYTES: usize = 100_000_000;

pub struct Incoming {
    pub status: u16,
    /// The usual text for this status, because the HTTP library doesn't pass on what the server wrote
    pub status_text: String,
    /// In the order they arrived. A name can be there more than once.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Incoming {
    pub fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.body);
        text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
    }
}

/// Makes the network calls of one run, and keeps its cookies between them
pub struct Client {
    agent: Agent,
    cookies: Option<Mutex<Cookies>>,
}

impl Client {
    /// `user_agent` is sent unless the request has its own. Without a `proxy`, the usual environment variables
    /// such as `HTTPS_PROXY` and `NO_PROXY` count. Without `cookies`, none are sent or kept. `is_insecure` accepts any
    /// certificate, so nobody can be sure who answers. `certificates` are those of your own.
    pub fn new(
        user_agent: &str,
        proxy: Option<&str>,
        cookies: Option<Cookies>,
        is_insecure: bool,
        certificates: &Certificates,
    ) -> Result<Self> {
        let mut tls = TlsConfig::builder()
            .disable_verification(is_insecure)
            .client_cert(certificates.client.clone());
        if let Some(roots) = &certificates.roots {
            tls = tls.root_certs(roots.clone());
        }
        let mut config = Agent::config_builder()
            .user_agent(user_agent)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .tls_config(tls.build())
            // It doesn't repeat a POST after a 307, and forgets the login on a local server, so `send` follows them
            .max_redirects(0);
        if let Some(proxy) = proxy {
            // Anything else would need another feature of the HTTP library
            let is_supported = ["http://", "https://"]
                .iter()
                .any(|scheme| proxy.starts_with(scheme));
            let proxy = Proxy::new(proxy).ok().filter(|_| is_supported);
            config = config.proxy(Some(
                proxy.ok_or("The proxy must be a url like http://host:8080")?,
            ));
        }
        Ok(Client {
            agent: config.build().new_agent(),
            cookies: cookies.map(Mutex::new),
        })
    }

    /// The cookies it has now
    pub fn cookies(&self) -> Option<Cookies> {
        self.cookies.as_ref().map(|cookies| lock(cookies).clone())
    }

    /// Starts again without cookies, but keeps the connections
    pub fn forget_cookies(&self) {
        if let Some(cookies) = &self.cookies {
            *lock(cookies) = Cookies::default();
        }
    }

    /// Fails only when there is no answer. A 404 is one.
    pub fn send(&self, request: &Outgoing) -> Result<Incoming> {
        let deadline =
            (request.timeout > 0).then(|| Instant::now() + Duration::from_millis(request.timeout));
        let mut url = Url::parse(&request.url).map_err(|_| "The url is not valid")?;
        let mut method = request.method.clone();
        let mut headers = request.headers.clone();
        let mut body = match &request.body {
            Some(Payload::Text(text)) => Some(text.clone().into_bytes()),
            Some(Payload::Bytes(bytes)) => Some(bytes.clone()),
            Some(Payload::Form(parts)) => {
                let boundary = format!("pingpong-{:016x}{:016x}", random(), random());
                headers.insert(
                    "content-type".into(),
                    format!("multipart/form-data; boundary={boundary}"),
                );
                Some(encode_form(parts, &boundary))
            }
            None => None,
        };

        let mut redirects = 0;
        loop {
            if !url.username().is_empty() || url.password().is_some() {
                return Err("A login in the url is not supported, use auth or a header".into());
            }
            let mut call = Request::builder().method(method.as_str()).uri(url.as_str());
            for (name, value) in &headers {
                call = call.header(name, value.as_bytes());
            }
            if !headers.contains_key("accept-encoding") {
                call = call.header("accept-encoding", "gzip");
            }
            // One that the request has itself is what the person wants to send
            let cookies = self
                .cookies
                .as_ref()
                .filter(|_| !headers.contains_key("cookie"));
            if let Some(cookies) = cookies.and_then(|cookies| lock(cookies).header(&url)) {
                call = call.header("cookie", cookies.as_bytes());
            }
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            let explain = |error| match error {
                ureq::Error::Timeout(_) => format!("No answer within {} ms", request.timeout),
                ureq::Error::Http(_) => {
                    "The url or a header has characters that can't be sent".into()
                }
                error => format!("No answer: {error}"),
            };
            let answer = match &body {
                Some(body) => self.run(call.body(&body[..]), left),
                // Otherwise these say that a body of unknown length follows, which some servers refuse
                None if ["POST", "PUT", "PATCH"].contains(&method.as_str()) => {
                    self.run(call.body(&[][..]), left)
                }
                None => self.run(call.body(()), left),
            };
            let mut answer = answer.map_err(explain)?;

            if let Some(cookies) = &self.cookies {
                for header in answer.headers().get_all("set-cookie") {
                    lock(cookies).store(&String::from_utf8_lossy(header.as_bytes()), &url);
                }
            }

            let status = answer.status();
            let location = answer
                .headers()
                .get("location")
                .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
            if let (true, 301 | 302 | 303 | 307 | 308, Some(location)) =
                (request.follow_redirects, status.as_u16(), location)
            {
                if redirects == request.max_redirects {
                    return Err(format!("More than {redirects} redirects"));
                }
                redirects += 1;
                let next = url
                    .join(&location)
                    .ok()
                    .filter(|next| ["http", "https"].contains(&next.scheme()));
                let next = next.ok_or("The server redirects to a url that is not valid")?;
                let is_elsewhere = next.origin() != url.origin();
                let becomes_get = match status.as_u16() {
                    301 | 302 => method == "POST",
                    303 => method != "HEAD",
                    _ => false,
                };
                if becomes_get {
                    method = "GET".into();
                    body = None;
                    headers.retain(|name, _| !name.starts_with("content-"));
                }
                // Any other header can hold a key or a login that is meant for the first server only
                if is_elsewhere {
                    headers.retain(|name, _| match name.as_str() {
                        "accept" | "accept-language" | "user-agent" => true,
                        "content-type" => body.is_some(),
                        _ => false,
                    });
                }
                url = next;
                continue;
            }

            let headers = answer.headers().iter();
            let headers: Vec<(String, String)> = headers
                .map(|(name, value)| {
                    (
                        name.to_string(),
                        String::from_utf8_lossy(value.as_bytes()).into(),
                    )
                })
                .collect();
            let too_large = "The answer is larger than 100 MB";
            let mut body = read_at_most(answer.body_mut().as_reader(), MOST_BYTES)
                .map_err(|error| explain(error.into()))?
                .ok_or(too_large)?;
            let is_zipped = headers.iter().any(|(name, value)| {
                name == "content-encoding" && value.eq_ignore_ascii_case("gzip")
            });
            // An answer without a body, such as one to HEAD, can still say that it is compressed
            if is_zipped && !body.is_empty() {
                body = read_at_most(MultiGzDecoder::new(&body[..]), MOST_BYTES)
                    .map_err(|_| "The answer is compressed, but it can't be unpacked")?
                    .ok_or(too_large)?;
            }
            return Ok(Incoming {
                status: status.as_u16(),
                status_text: status.canonical_reason().unwrap_or_default().into(),
                headers,
                body,
            });
        }
    }

    fn run<B: ureq::AsSendBody>(
        &self,
        request: ureq::http::Result<Request<B>>,
        timeout: Option<Duration>,
    ) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        self.agent.run(
            self.agent
                .configure_request(request?)
                .timeout_global(timeout)
                .build(),
        )
    }
}

/// None when there is more than `most`. It never makes room for more than that.
fn read_at_most(mut reader: impl Read, most: usize) -> io::Result<Option<Vec<u8>>> {
    let mut data = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) => return Ok(Some(data)),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let length = data.len() + count;
        if length > most {
            return Ok(None);
        }
        if length > data.capacity() {
            let room = (data.capacity() * 2).clamp(length, most);
            data.reserve_exact(room - data.len());
        }
        data.extend_from_slice(&chunk[..count]);
    }
}

/// A crash in another thread can't leave the cookies half changed
fn lock(cookies: &Mutex<Cookies>) -> MutexGuard<'_, Cookies> {
    cookies.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The standard library has no random numbers, but it does seed its hash maps with them
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn encode_form(parts: &[Part], boundary: &str) -> Vec<u8> {
    let escape = |text: &str| {
        text.replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    let mut form = Vec::new();
    for Part {
        name,
        file_name,
        content_type,
        content,
    } in parts
    {
        form.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
                escape(name)
            )
            .bytes(),
        );
        if let Some(file_name) = file_name {
            form.extend(format!("; filename=\"{}\"", escape(file_name)).bytes());
        }
        let default_type = file_name.as_ref().map(|_| "application/octet-stream");
        if let Some(content_type) = content_type.as_deref().or(default_type) {
            form.extend(
                format!(
                    "\r\nContent-Type: {}",
                    content_type.replace(['\r', '\n'], "")
                )
                .bytes(),
            );
        }
        form.extend(b"\r\n\r\n");
        form.extend(content);
        form.extend(b"\r\n");
    }
    form.extend(format!("--{boundary}--\r\n").bytes());
    form
}
