use std::{fmt, io::Read, time::Duration};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use ureq::{
    Agent, Body, SendBody,
    http::{Method, Request, Response, header},
};

use crate::Secret;

const MAX_BODY: u64 = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// For files. The server ends a request after 2 minutes.
const FILE_TIMEOUT: Duration = Duration::from_secs(125);

/// A body that isn't JSON.
pub(crate) struct Upload {
    pub kind: String,
    pub length: u64,
    pub bytes: Box<dyn Read>,
}

enum Sent<'a> {
    Nothing,
    Json(&'a Value),
    Upload(Upload),
}

impl<'a> From<Option<&'a Value>> for Sent<'a> {
    fn from(body: Option<&'a Value>) -> Self {
        body.map_or(Self::Nothing, Self::Json)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// The request didn't get an answer.
    Unreachable(String),
    /// The server refused the request.
    Api {
        status: u16,
        code: String,
        retry_after: Option<Duration>,
    },
    /// The answer doesn't have the shape the API documents.
    BadAnswer(String),
}

impl NetError {
    /// The token is no longer good.
    pub fn is_signed_out(&self) -> bool {
        matches!(self, Self::Api { status: 401, .. })
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(why) => write!(f, "no answer from the server: {why}"),
            Self::Api { status, code, .. } => write!(f, "the server answered {status} {code}"),
            Self::BadAnswer(why) => write!(f, "unexpected answer from the server: {why}"),
        }
    }
}

impl std::error::Error for NetError {}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    code: String,
    retry_after: Option<f64>,
}

#[derive(Debug, Clone)]
pub(crate) struct Http(Agent);

impl Http {
    /// `https_only` also applies to redirects.
    pub fn new(https_only: bool) -> Self {
        let config = Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .user_agent(user_agent())
            .build();
        Self(config.into())
    }

    pub fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        url: &str,
        token: Option<&Secret>,
        body: Option<&Value>,
    ) -> Result<T, NetError> {
        parse(self.send(method, url, token, body.into(), TIMEOUT)?)
    }

    pub fn upload<T: DeserializeOwned>(
        &self,
        url: &str,
        token: &Secret,
        body: Upload,
    ) -> Result<T, NetError> {
        let body = Sent::Upload(body);
        parse(self.send(Method::POST, url, Some(token), body, FILE_TIMEOUT)?)
    }

    /// A file of at most `limit` bytes.
    pub fn file(&self, url: &str, token: Option<&Secret>, limit: u64) -> Result<Vec<u8>, NetError> {
        let mut answer = self.send(Method::GET, url, token, Sent::Nothing, FILE_TIMEOUT)?;
        read(&mut answer, limit)
    }

    /// The body as it came, for the core to read.
    pub fn text(
        &self,
        method: Method,
        url: &str,
        token: Option<&Secret>,
    ) -> Result<String, NetError> {
        let mut answer = self.send(method, url, token, Sent::Nothing, TIMEOUT)?;
        String::from_utf8(read(&mut answer, MAX_BODY)?)
            .map_err(|_| NetError::BadAnswer("the answer isn't UTF-8".into()))
    }

    pub fn empty(
        &self,
        method: Method,
        url: &str,
        token: Option<&Secret>,
        body: Option<&Value>,
    ) -> Result<(), NetError> {
        self.send(method, url, token, body.into(), TIMEOUT)
            .map(drop)
    }

    fn send(
        &self,
        method: Method,
        url: &str,
        token: Option<&Secret>,
        body: Sent,
        timeout: Duration,
    ) -> Result<Response<Body>, NetError> {
        let mut request = Request::builder().method(method).uri(url);
        if let Some(token) = token {
            request = request
                .header(header::AUTHORIZATION, token.expose())
                .header("X-Fluxer-Features", "channel_threads");
        }
        let bad_request = |_| NetError::BadAnswer("the request has an invalid part".into());
        let (kind, length, body) = match body {
            Sent::Nothing => (None, None, SendBody::none()),
            Sent::Json(body) => {
                let bytes = std::io::Cursor::new(body.to_string());
                let length = bytes.get_ref().len() as u64;
                let kind = "application/json".to_owned();
                (Some(kind), Some(length), SendBody::from_owned_reader(bytes))
            }
            Sent::Upload(Upload {
                kind,
                length,
                bytes,
            }) => (Some(kind), Some(length), SendBody::from_owned_reader(bytes)),
        };
        if let Some(kind) = kind {
            request = request.header(header::CONTENT_TYPE, kind);
        }
        if let Some(length) = length {
            request = request.header(header::CONTENT_LENGTH, length);
        }
        let request = request.body(body).map_err(bad_request)?;
        let request = self.0.configure_request(request);
        let answer = self.0.run(request.timeout_global(Some(timeout)).build());
        let mut answer = answer.map_err(|e| NetError::Unreachable(e.to_string()))?;
        if answer.status().is_success() {
            return Ok(answer);
        }
        let header_wait = answer
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()?.parse::<f64>().ok());
        let error = read(&mut answer, MAX_BODY)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<ApiError>(&bytes).ok());
        let wait = error.as_ref().and_then(|e| e.retry_after).or(header_wait);
        Err(NetError::Api {
            status: answer.status().as_u16(),
            code: error.map(|e| e.code).unwrap_or_default(),
            retry_after: wait.and_then(|s| Duration::try_from_secs_f64(s).ok()),
        })
    }
}

pub(crate) fn user_agent() -> String {
    let system = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "Macintosh",
        "windows" => "Windows NT 10.0",
        other => other,
    };
    format!("fluxer-red/{} ({system})", env!("CARGO_PKG_VERSION"))
}

fn parse<T: DeserializeOwned>(mut answer: Response<Body>) -> Result<T, NetError> {
    // The error text could quote the body, and so a token. Keep only where it went wrong.
    serde_json::from_slice(&read(&mut answer, MAX_BODY)?).map_err(|e| {
        NetError::BadAnswer(format!("{:?} at {}:{}", e.classify(), e.line(), e.column()))
    })
}

fn read(answer: &mut Response<Body>, limit: u64) -> Result<Vec<u8>, NetError> {
    answer
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| NetError::Unreachable(e.to_string()))
}
