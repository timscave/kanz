//! The other end of the API, for `kanz mcp` and the command line.

use std::time::Duration;

use kanz_ops::{Code, Definition, Method, OPENED, Problem};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ureq::http::Request;

use crate::input::CURRENT;

/// What `kanz serve` writes in `server.json`: how to reach it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub pid: u32,
    pub port: u16,
    pub url: String,
    pub token: String,
    pub version: String,
    /// The data directory it has, as the system knows it: a copy of that has this file too, and is
    /// another one. A server from before this says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Where the owner's other machines reach it, when it has such an address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<AtNetwork>,
}

/// The address for the owner's other machines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtNetwork {
    pub url: String,
    /// Whether this server answers there. When it does not, something else may.
    pub open: bool,
    /// Why it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

pub struct Client {
    agent: ureq::Agent,
    url: String,
    token: String,
    /// What it says it is: `cli` or `mcp`.
    door: &'static str,
}

/// What the server said.
struct Heard {
    body: Result<Vec<u8>, Problem>,
    /// Which file it is of, `Kanz-Opened`. Nothing when the server did not say.
    opened: Option<String>,
}

/// Everything but letters, digits and `-._~`, as `%20`.
fn escape(text: &str) -> String {
    use std::fmt::Write;
    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            escaped.push(byte.into());
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

fn in_words(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(all) => all.iter().map(in_words).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        // The server is on this machine, and its token must not reach a proxy.
        .proxy(None)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(2)))
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

/// Whether the server of this address answers there. Another one may have its port by now.
pub fn answers(address: &Address) -> bool {
    let health = agent().get(format!("{}/health", address.url)).call();
    let health = health.and_then(|mut answer| answer.body_mut().read_to_string());
    health
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|health| health["app"] == "kanz" && health["pid"] == address.pid)
}

impl Client {
    pub fn new(url: String, token: String, door: &'static str) -> Self {
        Self {
            agent: agent(),
            url,
            token,
            door,
        }
    }

    /// Sends a request and gives the body of the answer.
    pub fn ask(&self, method: &str, path: &str, body: Vec<u8>) -> Result<Vec<u8>, Problem> {
        self.hear(method, path, body, None)?.body
    }

    fn hear(
        &self,
        method: &str,
        path: &str,
        body: Vec<u8>,
        made_for: Option<&str>,
    ) -> Result<Heard, Problem> {
        let lost = |error: ureq::Error| {
            Problem::new(
                Code::Internal,
                format!("The server cannot be reached: {error}."),
            )
            .next("Try again. kanz status says whether it runs.")
        };
        let mut request = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header("authorization", format!("Bearer {}", self.token))
            .header("content-type", "application/json")
            .header("kanz-door", self.door);
        if let Some(opened) = made_for {
            request = request.header(OPENED, opened);
        }
        let request = request.body(body).map_err(|error| lost(error.into()))?;
        let mut answer = self.agent.run(request).map_err(lost)?;
        let opened = answer.headers().get(OPENED);
        let opened = opened.and_then(|opened| Some(opened.to_str().ok()?.to_owned()));
        let content = answer
            .body_mut()
            .with_config()
            .limit(1 << 30)
            .read_to_vec()
            .map_err(lost)?;
        let body = if answer.status().is_success() {
            Ok(content)
        } else {
            Err(serde_json::from_slice(&content).unwrap_or_else(|_| {
                let status = answer.status();
                Problem::new(Code::Internal, format!("The server answered {status}."))
            }))
        };
        Ok(Heard { body, opened })
    }

    /// Runs an operation at its route, on the file that is served when it comes there.
    pub fn run(
        &self,
        definition: &Definition,
        input: Map<String, Value>,
    ) -> Result<Value, Problem> {
        Ok(self.run_for(None, definition, input)?.0)
    }

    /// Runs an operation at its route, each field where the route has it. `made_for` is the
    /// `Kanz-Opened` that its numbers are of. The one of the answer comes with it.
    pub fn run_for(
        &self,
        made_for: Option<&str>,
        definition: &Definition,
        mut input: Map<String, Value>,
    ) -> Result<(Value, Option<String>), Problem> {
        let mut path = String::from("/v1");
        for part in definition.path.split('/').skip(1) {
            path.push('/');
            match part
                .strip_prefix('{')
                .and_then(|name| name.strip_suffix('}'))
            {
                Some(name) => {
                    let value = input.remove(name).map(|value| in_words(&value));
                    let value = value
                        .or_else(|| (name == "month").then(|| CURRENT.to_owned()))
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| Problem::invalid(format!("Say which {name}.")))?;
                    path.push_str(&escape(&value));
                }
                None => path.push_str(part),
            }
        }
        let body = if definition.method == Method::Get {
            for (at, (name, value)) in input
                .iter()
                .filter(|(_, value)| !value.is_null())
                .enumerate()
            {
                path.push(if at == 0 { '?' } else { '&' });
                path.push_str(&format!("{}={}", escape(name), escape(&in_words(value))));
            }
            Vec::new()
        } else {
            Value::Object(input).to_string().into_bytes()
        };
        let heard = self.hear(definition.method.word(), &path, body, made_for)?;
        let answer = serde_json::from_slice(&heard.body?).map_err(|error| {
            Problem::new(Code::Internal, format!("The answer is not JSON: {error}."))
        })?;
        Ok((answer, heard.opened))
    }
}
