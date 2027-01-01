//! Spotify sign-in and Web API client.
use crate::platform::sign_in;
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::{SignedDuration, ZonedDateTime};
use reqwest::{Client, Method};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::{Mutex, Semaphore},
};

/// Matches Spotifast, so a Spotify app registered for it works here too.
pub const REDIRECT: &str = "http://127.0.0.1:8989/login";
const PORT: u16 = 8989;
const API: &str = "https://api.spotify.com/v1";
const WEBSITE: &str = "https://open.spotify.com";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const SCOPES: &str = "\
    ugc-image-upload playlist-modify-private playlist-modify-public playlist-read-collaborative \
    playlist-read-private user-follow-modify user-follow-read user-library-modify \
    user-library-read user-modify-playback-state user-read-playback-state user-read-private \
    user-read-recently-played user-top-read";

#[derive(Clone, Debug, PartialEq)]
pub enum ApiError {
    SignedOut,
    Offline,
    Busy(u64),
    Refused(u16, String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::SignedOut => f.write_str("Sign in to Spotify again."),
            Self::Offline => f.write_str("Can't reach Spotify. Check your internet connection."),
            Self::Busy(s) => f.write_str(&describe_break(*s, &ZonedDateTime::now())),
            Self::Refused(code, why) => write!(f, "Spotify said no: {why} ({code})"),
        }
    }
}

impl std::error::Error for ApiError {}

/// Exponential backoff up to a limit.
#[derive(Clone, Debug)]
pub struct Backoff {
    first: Duration,
    max: Duration,
    failures: u32,
}

impl Backoff {
    pub fn new(first: Duration, max: Duration) -> Self {
        Self {
            first,
            max,
            failures: 0,
        }
    }

    pub fn next_delay(&mut self) -> Duration {
        let wait = self
            .first
            .saturating_mul(1 << self.failures.min(16))
            .min(self.max);
        self.failures += 1;
        wait
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }
}

enum Body {
    Json(Value),
    Picture(String),
}

struct Session {
    client_id: String,
    refresh: String,
    access: String,
    expires_at: Instant,
    retry_at: Option<Instant>,
    backoff: Backoff,
}

#[derive(Clone)]
pub struct Spotify {
    pub http: Client,
    session: Arc<Mutex<Option<Session>>>,
    rate_limited_until: Arc<Mutex<Option<Instant>>>,
    request_slots: Arc<Semaphore>,
    api: String,
    accounts: String,
    pub website: String,
}

impl Spotify {
    pub fn new() -> Result<Self> {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("Ghostify/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            session: Default::default(),
            rate_limited_until: Default::default(),
            request_slots: Arc::new(Semaphore::new(4)),
            api: API.into(),
            accounts: TOKEN_URL.into(),
            website: WEBSITE.into(),
        })
    }

    #[cfg(test)]
    pub fn with_address(address: &str) -> Self {
        Self {
            api: address.into(),
            accounts: format!("{address}/token"),
            website: address.into(),
            ..Self::new().unwrap()
        }
    }

    /// Whether Spotify answers at all. Uses a new connection, since an old one may be dead.
    pub async fn is_reachable(&self) -> bool {
        const LONGEST_ANSWER: Duration = Duration::from_secs(5);
        let request = Client::new().get(&self.api).timeout(LONGEST_ANSWER);
        request.send().await.is_ok()
    }

    pub async fn resume(&self, client_id: &str, refresh: String) {
        *self.session.lock().await = Some(Session {
            client_id: client_id.into(),
            refresh,
            access: String::new(),
            expires_at: Instant::now(),
            retry_at: None,
            // A longer limit would keep the app offline for minutes after the connection returns.
            backoff: Backoff::new(Duration::from_secs(3), Duration::from_secs(30)),
        });
    }

    pub async fn sign_out(&self) {
        *self.session.lock().await = None;
        if let Err(error) = sign_in::delete_token().await {
            log::warn!("Couldn't remove the saved sign-in: {error}");
        }
    }

    async fn access_token(&self) -> Result<String, ApiError> {
        let mut guard = self.session.lock().await;
        let session = guard.as_mut().ok_or(ApiError::SignedOut)?;
        let now = Instant::now();
        if now < session.expires_at {
            return Ok(session.access.clone());
        }
        if session.retry_at.is_some_and(|at| now < at) {
            return Err(ApiError::Offline);
        }
        let form = [
            ("client_id", session.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", session.refresh.as_str()),
        ];
        let answer = async {
            let response = self.http.post(&self.accounts).form(&form).send().await?;
            let status = response.status();
            Ok::<_, reqwest::Error>((status, response.json::<Value>().await.unwrap_or_default()))
        }
        .await;
        match answer {
            Ok((status, body)) if status.is_success() && body["access_token"].is_string() => {
                session.access = body["access_token"].as_str().unwrap_or_default().into();
                session.expires_at = now
                    + Duration::from_secs(
                        body["expires_in"]
                            .as_u64()
                            .unwrap_or(3600)
                            .saturating_sub(90),
                    );
                session.retry_at = None;
                session.backoff.reset();
                if let Some(next) = body["refresh_token"]
                    .as_str()
                    .filter(|t| *t != session.refresh)
                {
                    session.refresh = next.into();
                    if let Err(error) = sign_in::save_token(next).await {
                        log::error!("Couldn't save the renewed sign-in: {error}");
                    }
                }
                Ok(session.access.clone())
            }
            Ok((_, body)) if body["error"] == "invalid_grant" => {
                log::warn!("Spotify no longer accepts the saved sign-in");
                *guard = None;
                Err(ApiError::SignedOut)
            }
            other => {
                let first = session.backoff.failures() == 0;
                let wait = session.backoff.next_delay();
                session.retry_at = Some(Instant::now() + wait);
                if first {
                    let why = other
                        .map(|(s, _)| s.to_string())
                        .unwrap_or_else(|e| e.without_url().to_string());
                    log::warn!("Couldn't renew the Spotify sign-in, will keep trying: {why}");
                }
                Err(ApiError::Offline)
            }
        }
    }

    pub async fn get(&self, path: &str) -> Result<Value, ApiError> {
        self.call(Method::GET, path, None).await
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, ApiError> {
        self.request(method, path, body.map(Body::Json)).await
    }

    /// `picture` is a JPEG in Base64.
    pub async fn upload_picture(&self, path: &str, picture: String) -> Result<Value, ApiError> {
        self.request(Method::PUT, path, Some(Body::Picture(picture)))
            .await
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Body>,
    ) -> Result<Value, ApiError> {
        let _slot = self
            .request_slots
            .acquire()
            .await
            .map_err(|_| ApiError::Offline)?;
        let reads = method == Method::GET;
        let mut tries = 0;
        let mut renewed = false;
        loop {
            tries += 1;
            let quiet = self
                .rate_limited_until
                .lock()
                .await
                .map(|at| at.saturating_duration_since(Instant::now()))
                .unwrap_or_default();
            if quiet > Duration::from_secs(8) {
                return Err(ApiError::Busy(quiet.as_secs()));
            }
            tokio::time::sleep(quiet).await;
            let token = self.access_token().await?;
            let mut request = self
                .http
                .request(method.clone(), format!("{}{path}", self.api))
                .bearer_auth(&token);
            request = match &body {
                Some(Body::Json(value)) => request.json(value),
                Some(Body::Picture(picture)) => request
                    .header("content-type", "image/jpeg")
                    .body(picture.clone()),
                None if !reads => request.header("content-length", "0"),
                None => request,
            };
            let response = match request.send().await {
                Ok(response) => response,
                Err(_) if reads && tries < 3 => {
                    tokio::time::sleep(Duration::from_millis(400 * tries)).await;
                    continue;
                }
                Err(_) => return Err(ApiError::Offline),
            };
            let status = response.status();
            let wait = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            let text = match response.text().await {
                Ok(text) => text,
                Err(_) if reads && tries < 3 => continue,
                Err(_) if status.is_success() => String::new(),
                Err(_) => return Err(ApiError::Offline),
            };
            if status.is_success() {
                // Player commands don't reliably reply with JSON; only the status matters.
                return Ok(serde_json::from_str(&text).unwrap_or(Value::Null));
            }
            match status.as_u16() {
                401 if !renewed => {
                    renewed = true;
                    if let Some(session) = self
                        .session
                        .lock()
                        .await
                        .as_mut()
                        .filter(|s| s.access == token)
                    {
                        session.expires_at = Instant::now();
                    }
                }
                429 => {
                    let wait = wait.unwrap_or(3).max(1);
                    *self.rate_limited_until.lock().await =
                        Some(Instant::now() + Duration::from_secs(wait));
                    log::warn!("Spotify asked for a {wait} s break");
                    if tries >= 3 {
                        return Err(ApiError::Busy(wait));
                    }
                }
                500..=599 if reads && tries < 3 => {
                    tokio::time::sleep(Duration::from_millis(500 * tries)).await
                }
                code => {
                    let why = serde_json::from_str::<Value>(&text)
                        .ok()
                        .and_then(|v| Some(v["error"]["message"].as_str()?.to_owned()));
                    return Err(ApiError::Refused(
                        code,
                        why.unwrap_or_else(|| status.canonical_reason().unwrap_or("error").into()),
                    ));
                }
            }
        }
    }

    pub async fn sign_in(&self, client_id: &str) -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", PORT))
            .await
            .context("Port 8989 is in use. Close Spotifast's sign-in, then try again.")?;
        let verifier = random_token(48);
        let state = random_token(18);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let url = format!(
            "https://accounts.spotify.com/authorize?client_id={client_id}&response_type=code\
             &redirect_uri={}&code_challenge_method=S256&code_challenge={challenge}\
             &state={state}&scope={}",
            urlencoding::encode(REDIRECT),
            urlencoding::encode(SCOPES)
        );
        open_in_browser(&url);
        let code = tokio::time::timeout(Duration::from_secs(600), wait_for_code(listener, &state))
            .await
            .context("The sign-in took too long. Try again.")??;
        let form = [
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("code_verifier", &verifier),
        ];
        let response = self
            .http
            .post(&self.accounts)
            .form(&form)
            .send()
            .await
            .map_err(|_| ApiError::Offline)?;
        let body: Value = response.json().await.unwrap_or_default();
        let Some(refresh) = body["refresh_token"].as_str() else {
            bail!(
                "Spotify didn't finish the sign-in: {}",
                body["error_description"]
                    .as_str()
                    .unwrap_or("no reason given")
            );
        };
        sign_in::save_token(refresh)
            .await
            .context("Couldn't save the sign-in in your keyring")?;
        self.resume(client_id, refresh.into()).await;
        Ok(())
    }
}

/// Spotify's breaks last from a second to most of a day, so long ones are told as a time.
fn describe_break(seconds: u64, now: &ZonedDateTime) -> String {
    const LONGEST_COUNTED: u64 = 90;
    if seconds <= LONGEST_COUNTED {
        return format!("Spotify wants a short break. Try again in {seconds} s.");
    }
    // Rounded up, because a minute too early is still refused.
    let rounded_up = i64::try_from(seconds)
        .unwrap_or(i64::MAX)
        .saturating_add(59);
    let Ok(end) = now.checked_add(SignedDuration::from_secs(rounded_up)) else {
        return "Spotify wants a long break. Try again another day.".into();
    };
    let format = if end.date() == now.date() {
        "%-I:%M %p"
    } else if now.tomorrow().is_ok_and(|t| t.date() == end.date()) {
        "%-I:%M %p tomorrow"
    } else {
        "%-I:%M %p on %B %-d"
    };
    format!("Spotify wants a break until {}.", end.strftime(format))
}

fn random_token(bytes: usize) -> String {
    let bytes: Vec<u8> = (0..bytes).map(|_| rand::random()).collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn is_valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn open_in_browser(url: &str) {
    // The random-input test clicks every button.
    if cfg!(test) {
        return;
    }
    if let Err(error) = crate::platform::open_in_browser(url) {
        log::warn!("Couldn't open the browser: {error}");
    }
}

async fn wait_for_code(listener: TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut line = String::new();
        let mut reader = BufReader::new(&mut stream).take(8192);
        let read = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line)).await;
        if !matches!(read, Ok(Ok(length)) if length > 0) {
            continue;
        }
        let result = parse_redirect(&line, state);
        let message = match &result {
            Some(Ok(_)) => "You're signed in. You can close this tab and go back to Ghostify.",
            Some(Err(_)) => "The sign-in was cancelled. Go back to Ghostify to try again.",
            None => "Nothing here.",
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>Ghostify</title>\
             <body style='font:18px sans-serif;background:#000;color:#fff;\
             display:grid;place-items:center;height:90vh'>{message}"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\
             Content-Length: {}\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        if let Some(result) = result {
            return result;
        }
    }
}

/// Returns `None` for unrelated requests, such as a favicon.
fn parse_redirect(line: &str, state: &str) -> Option<Result<String>> {
    let (path, query) = line.split_whitespace().nth(1)?.split_once('?')?;
    if path != "/login" {
        return None;
    }
    let get = |key: &str| {
        query
            .split('&')
            .find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key))
            .map(|(_, v)| {
                urlencoding::decode(v)
                    .map(|v| v.into_owned())
                    .unwrap_or_default()
            })
    };
    if get("state").as_deref() != Some(state) {
        return None;
    }
    match get("code") {
        Some(code) => Some(Ok(code)),
        None => Some(Err(anyhow::anyhow!("The sign-in was cancelled."))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_break_says_when_it_ends() {
        let now: ZonedDateTime = "2026-12-24T15:50:10+08:00[Asia/Ulaanbaatar]"
            .parse()
            .unwrap();
        for (seconds, end) in [
            (5, "a short break. Try again in 5 s."),
            (12_902, "a break until 7:26 PM."),
            (68_167, "a break until 10:47 AM tomorrow."),
            (200_000, "a break until 11:24 PM on December 26."),
            (u64::MAX, "a long break. Try again another day."),
        ] {
            assert_eq!(
                describe_break(seconds, &now),
                format!("Spotify wants {end}")
            );
        }
    }

    #[test]
    fn waits_grow_then_level_off() {
        let mut backoff = Backoff::new(Duration::from_secs(3), Duration::from_secs(300));
        let waits: Vec<_> = (0..9).map(|_| backoff.next_delay().as_secs()).collect();
        assert_eq!(waits, [3, 6, 12, 24, 48, 96, 192, 300, 300]);
        for _ in 0..100 {
            backoff.next_delay();
        }
        backoff.reset();
        assert_eq!(backoff.next_delay().as_secs(), 3);
    }

    #[test]
    fn only_our_own_redirect_counts() {
        assert_eq!(
            parse_redirect("GET /login?code=a%2Fb&state=s HTTP/1.1", "s")
                .unwrap()
                .unwrap(),
            "a/b"
        );
        assert!(
            parse_redirect("GET /login?error=access_denied&state=s HTTP/1.1", "s")
                .unwrap()
                .is_err()
        );
        assert!(parse_redirect("GET /login?code=a&state=other HTTP/1.1", "s").is_none());
        assert!(parse_redirect("GET /favicon.ico HTTP/1.1", "s").is_none());
        assert!(parse_redirect("", "s").is_none());
    }

    #[tokio::test]
    async fn signed_out_requests_fail_at_once() {
        assert_eq!(
            Spotify::new().unwrap().get("/me").await,
            Err(ApiError::SignedOut)
        );
    }
}
