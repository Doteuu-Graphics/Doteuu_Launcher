//! Microsoft sign-in for Minecraft: Java Edition (L1-4).
//! Guide: docs/guides/MICROSOFT_LOGIN_SETUP.md §5.
//!
//! Flow: system browser → `login.microsoftonline.com/consumers` (authorization code + PKCE S256 + state,
//! loopback redirect `http://localhost:<port>`) → Microsoft tokens → Xbox Live → XSTS
//! (`rp://api.minecraftservices.com/`) → `login_with_xbox` → entitlements (game ownership) → profile.
//! The device code flow is the alternative when no browser can be opened on this machine.
//!
//! Tokens never leave this machine except to the Microsoft/Xbox/Minecraft endpoints above, and are
//! never logged. Only the refresh token is stored (see [`crate::accounts`]).

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const AUTHORIZE: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
const TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const DEVICE_CODE: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const XBOX_AUTH: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_AUTH: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_ENTITLEMENTS: &str = "https://api.minecraftservices.com/entitlements/mcstore";
const MC_PROFILE: &str = "https://api.minecraftservices.com/minecraft/profile";
/// Scopes for Minecraft sign-in: Xbox Live plus a refresh token.
pub const SCOPE: &str = "XboxLive.signin offline_access";
/// How long the browser sign-in waits for the player.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

/// Why a sign-in failed. The app turns these into player-facing text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("this build has no Microsoft client ID (DL_MS_CLIENT_ID)")]
    NotConfigured,
    #[error("sign-in was cancelled")]
    Cancelled,
    #[error("sign-in timed out")]
    TimedOut,
    #[error("network error: {0}")]
    Network(String),
    /// Microsoft refused (`invalid_grant` means the saved sign-in expired or was revoked)
    #[error("Microsoft refused the sign-in: {0}")]
    Rejected(String),
    /// `login_with_xbox` answered 403: Mojang has not approved this app ID yet
    #[error("this app is not approved for Minecraft sign-in yet")]
    NotApproved,
    #[error("Xbox Live refused the account ({0:?})")]
    Xbox(XboxProblem),
    #[error("this account does not own Minecraft: Java Edition")]
    NoGame,
    /// The game is owned but no player name was chosen yet
    #[error("this account has no Minecraft profile yet")]
    NoProfile,
    #[error("unexpected answer from {0}")]
    Unexpected(&'static str),
}

/// Xbox Live refusal (`XErr` in the XSTS answer; codes from the community documentation)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XboxProblem {
    NoXboxAccount,
    CountryNotAllowed,
    AdultVerificationNeeded,
    ChildAccount,
    Banned,
    Other(u64),
}

impl XboxProblem {
    pub fn from_code(code: u64) -> Self {
        match code {
            2_148_916_233 => Self::NoXboxAccount,
            2_148_916_235 => Self::CountryNotAllowed,
            2_148_916_236 | 2_148_916_237 => Self::AdultVerificationNeeded,
            2_148_916_238 => Self::ChildAccount,
            2_148_916_227 => Self::Banned,
            other => Self::Other(other),
        }
    }
}

pub type AuthResult<T> = Result<T, AuthError>;

/// The Microsoft application (client) ID this launcher was built with.
/// Official builds get it from `.env` at build time; it is never committed (guide §5.4).
pub fn client_id() -> Option<&'static str> {
    option_env!("DL_MS_CLIENT_ID").map(str::trim).filter(|id| is_guid(id))
}

fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && [8, 4, 4, 4, 12].iter().zip(&parts).all(|(n, p)| p.len() == *n)
        && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// URL-safe base64 without padding (RFC 4648 §5), for PKCE and state.
fn b64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the OS random generator is available");
    b64url(&buf)
}

/// PKCE pair (RFC 7636, S256)
#[derive(Debug, Clone)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Self {
        Self::from_verifier(random_token(32))
    }

    fn from_verifier(verifier: String) -> Self {
        let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
        Self { verifier, challenge }
    }
}

impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent(concat!("DotLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Reads a JSON answer: (status, body). Bodies are small; cap them anyway.
fn read_json(mut response: ureq::http::Response<ureq::Body>, what: &'static str) -> AuthResult<(u16, Value)> {
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .map_err(|e| AuthError::Network(e.to_string()))?;
    if text.trim().is_empty() {
        return Ok((status, Value::Null));
    }
    serde_json::from_str(&text).map(|v| (status, v)).map_err(|_| AuthError::Unexpected(what))
}

fn net(e: ureq::Error) -> AuthError {
    AuthError::Network(e.to_string())
}

// ---------- Microsoft OAuth ----------

/// Microsoft tokens
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsTokens {
    pub access_token: String,
    pub refresh_token: String,
}

fn parse_token_answer(status: u16, body: &Value) -> AuthResult<MsTokens> {
    if status == 200 {
        let access = body["access_token"].as_str().ok_or(AuthError::Unexpected("Microsoft"))?;
        let refresh = body["refresh_token"].as_str().ok_or(AuthError::Unexpected("Microsoft"))?;
        return Ok(MsTokens { access_token: access.to_owned(), refresh_token: refresh.to_owned() });
    }
    match body["error"].as_str() {
        Some("authorization_declined" | "access_denied") => Err(AuthError::Cancelled),
        Some("expired_token") => Err(AuthError::TimedOut),
        Some(code) => Err(AuthError::Rejected(code.to_owned())),
        None => Err(AuthError::Rejected(format!("HTTP {status}"))),
    }
}

fn post_token(form: &[(&str, &str)]) -> AuthResult<(u16, Value)> {
    let response = agent().post(TOKEN).send_form(form.iter().copied()).map_err(net)?;
    read_json(response, "Microsoft")
}

/// Uses a saved refresh token. Microsoft may rotate it: store the returned one.
pub fn refresh(client_id: &str, refresh_token: &str) -> AuthResult<MsTokens> {
    let (status, body) = post_token(&[
        ("client_id", client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("scope", SCOPE),
    ])?;
    parse_token_answer(status, &body)
}

/// A browser sign-in waiting for the loopback redirect
pub struct BrowserLogin {
    listeners: Vec<TcpListener>,
    redirect_uri: String,
    state: String,
    pkce: Pkce,
    /// Open this in the system browser
    pub url: String,
}

impl BrowserLogin {
    /// Opens the loopback listener (127.0.0.1 and, when possible, ::1 on the same port)
    pub fn start(client_id: &str) -> AuthResult<Self> {
        let v4 = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| AuthError::Network(e.to_string()))?;
        let port = v4.local_addr().map_err(|e| AuthError::Network(e.to_string()))?.port();
        let mut listeners = vec![v4];
        // Browsers may resolve `localhost` to ::1 first
        if let Ok(v6) = TcpListener::bind(("::1", port)) {
            listeners.push(v6);
        }
        for l in &listeners {
            l.set_nonblocking(true).map_err(|e| AuthError::Network(e.to_string()))?;
        }
        let redirect_uri = format!("http://localhost:{port}");
        let state = random_token(16);
        let pkce = Pkce::new();
        let mut url = url::Url::parse(AUTHORIZE).expect("constant URL");
        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("response_mode", "query")
            .append_pair("scope", SCOPE)
            .append_pair("state", &state)
            .append_pair("code_challenge", &pkce.challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("prompt", "select_account");
        Ok(Self { listeners, redirect_uri, state, pkce, url: url.into() })
    }

    /// Waits for the browser to come back, then exchanges the code for tokens.
    pub fn finish(self, client_id: &str, cancel: &AtomicBool) -> AuthResult<MsTokens> {
        let code = self.wait_for_code(cancel)?;
        let (status, body) = post_token(&[
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &self.redirect_uri),
            ("code_verifier", &self.pkce.verifier),
            ("scope", SCOPE),
        ])?;
        parse_token_answer(status, &body)
    }

    fn wait_for_code(&self, cancel: &AtomicBool) -> AuthResult<String> {
        let deadline = Instant::now() + LOGIN_TIMEOUT;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AuthError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(AuthError::TimedOut);
            }
            for listener in &self.listeners {
                if let Ok((stream, _)) = listener.accept() {
                    // Favicon and other stray requests do not end the sign-in
                    if let Some(result) = handle_redirect(stream, &self.state) {
                        return result;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Reads one HTTP request on the loopback. `None` when it is not the sign-in redirect.
fn handle_redirect(mut stream: TcpStream, state: &str) -> Option<AuthResult<String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 8192];
    let mut len = 0;
    while len < buf.len() {
        match stream.read(&mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => {
                len += n;
                if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let request = String::from_utf8_lossy(&buf[..len]);
    let result = parse_redirect(request.lines().next().unwrap_or(""), state);
    let (title, text) = match &result {
        Some(Ok(_)) => ("로그인 완료", "도트 런처로 돌아가세요. 이 창은 닫아도 돼요."),
        Some(Err(_)) => ("로그인하지 못했어요", "도트 런처에서 다시 시도해 주세요."),
        None => ("", ""),
    };
    let reply = if result.is_some() {
        let html = format!(
            "<!doctype html><meta charset=utf-8><title>{title}</title>\
             <body style=\"font-family:sans-serif;background:#111;color:#eee;display:grid;place-items:center;height:90vh\">\
             <div><h2>{title}</h2><p>{text}</p></div>"
        );
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
            html.len()
        )
    } else {
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
    };
    let _ = stream.write_all(reply.as_bytes());
    result
}

/// `GET /?code=…&state=… HTTP/1.1` → the code (state must match)
fn parse_redirect(request_line: &str, state: &str) -> Option<AuthResult<String>> {
    let mut parts = request_line.split_whitespace();
    if parts.next() != Some("GET") {
        return None;
    }
    let target = parts.next()?;
    let url = url::Url::parse(&format!("http://localhost{target}")).ok()?;
    if url.path() != "/" {
        return None;
    }
    let get = |key: &str| url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned());
    if get("state").as_deref() != Some(state) {
        // Not ours (or forged): ignore and keep waiting
        return None;
    }
    if let Some(error) = get("error") {
        return Some(Err(if error == "access_denied" { AuthError::Cancelled } else { AuthError::Rejected(error) }));
    }
    get("code").filter(|c| !c.is_empty()).map(Ok)
}

/// Device code sign-in (enter a code on another device)
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    #[serde(default = "five")]
    pub interval: u64,
}

fn five() -> u64 {
    5
}

pub fn device_code_start(client_id: &str) -> AuthResult<DeviceCode> {
    let response = agent()
        .post(DEVICE_CODE)
        .send_form([("client_id", client_id), ("scope", SCOPE)])
        .map_err(net)?;
    let (status, body) = read_json(response, "Microsoft")?;
    if status != 200 {
        return Err(AuthError::Rejected(body["error"].as_str().unwrap_or("devicecode").to_owned()));
    }
    serde_json::from_value(body).map_err(|_| AuthError::Unexpected("Microsoft"))
}

pub fn device_code_finish(client_id: &str, code: &DeviceCode, cancel: &AtomicBool) -> AuthResult<MsTokens> {
    let deadline = Instant::now() + Duration::from_secs(code.expires_in.min(900));
    let mut interval = code.interval.clamp(1, 30);
    loop {
        for _ in 0..interval * 10 {
            if cancel.load(Ordering::Relaxed) {
                return Err(AuthError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if Instant::now() >= deadline {
            return Err(AuthError::TimedOut);
        }
        let (status, body) = post_token(&[
            ("client_id", client_id),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", &code.device_code),
        ])?;
        match body["error"].as_str() {
            Some("authorization_pending") => continue,
            Some("slow_down") => interval += 5,
            _ => return parse_token_answer(status, &body),
        }
    }
}

// ---------- Xbox Live and Minecraft ----------

/// The Minecraft profile
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// UUID without dashes, as Minecraft Services returns it
    pub id: String,
    pub name: String,
}

/// A signed-in Minecraft session (memory only)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McSession {
    pub access_token: String,
    /// Unix seconds
    pub expires_at: u64,
    pub profile: Profile,
    /// Xbox user ID (for the `--xuid` launch argument), when Xbox returns it
    pub xuid: Option<String>,
}

fn post_json(url: &str, body: &Value, what: &'static str) -> AuthResult<(u16, Value)> {
    let response = agent()
        .post(url)
        .header("Accept", "application/json")
        .header("x-xbl-contract-version", "1")
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(net)?;
    read_json(response, what)
}

fn get_bearer(url: &str, token: &str, what: &'static str) -> AuthResult<(u16, Value)> {
    let response = agent()
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(net)?;
    read_json(response, what)
}

/// Xbox answer → (token, user hash, xuid)
fn parse_xbox(status: u16, body: &Value, what: &'static str) -> AuthResult<(String, String, Option<String>)> {
    if status == 401 {
        let code = body["XErr"].as_u64().unwrap_or(0);
        return Err(AuthError::Xbox(XboxProblem::from_code(code)));
    }
    if status != 200 {
        return Err(AuthError::Rejected(format!("{what} HTTP {status}")));
    }
    let token = body["Token"].as_str().ok_or(AuthError::Unexpected(what))?;
    let claims = &body["DisplayClaims"]["xui"][0];
    let uhs = claims["uhs"].as_str().ok_or(AuthError::Unexpected(what))?;
    let xuid = claims["xid"].as_str().map(str::to_owned);
    Ok((token.to_owned(), uhs.to_owned(), xuid))
}

/// Does the entitlements answer include the Java Edition game?
pub fn owns_game(body: &Value) -> bool {
    body["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(|i| matches!(i["name"].as_str(), Some("game_minecraft" | "product_minecraft"))))
}

/// From a Microsoft access token to a Minecraft session with ownership checked.
pub fn minecraft_login(ms_access_token: &str) -> AuthResult<McSession> {
    let (status, body) = post_json(
        XBOX_AUTH,
        &json!({
            "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={ms_access_token}") },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        }),
        "Xbox Live",
    )?;
    let (xbl, _, _) = parse_xbox(status, &body, "Xbox Live")?;

    let (status, body) = post_json(
        XSTS_AUTH,
        &json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        }),
        "XSTS",
    )?;
    let (xsts, uhs, xuid) = parse_xbox(status, &body, "XSTS")?;

    let (status, body) = post_json(MC_LOGIN, &json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts}") }), "Minecraft")?;
    if status == 403 {
        return Err(AuthError::NotApproved);
    }
    if status != 200 {
        return Err(AuthError::Rejected(format!("Minecraft HTTP {status}")));
    }
    let access = body["access_token"].as_str().ok_or(AuthError::Unexpected("Minecraft"))?.to_owned();
    let expires_in = body["expires_in"].as_u64().unwrap_or(86_400);

    let (status, body) = get_bearer(MC_ENTITLEMENTS, &access, "Minecraft")?;
    if status != 200 {
        return Err(AuthError::Rejected(format!("entitlements HTTP {status}")));
    }
    if !owns_game(&body) {
        return Err(AuthError::NoGame);
    }

    let (status, body) = get_bearer(MC_PROFILE, &access, "Minecraft")?;
    if status == 404 {
        return Err(AuthError::NoProfile);
    }
    if status != 200 {
        return Err(AuthError::Rejected(format!("profile HTTP {status}")));
    }
    let id = body["id"].as_str().ok_or(AuthError::Unexpected("Minecraft"))?;
    let name = body["name"].as_str().ok_or(AuthError::Unexpected("Minecraft"))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Ok(McSession {
        access_token: access,
        expires_at: now + expires_in,
        profile: Profile { id: id.to_owned(), name: name.to_owned() },
        xuid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc_examples() {
        assert_eq!(b64url(b""), "");
        assert_eq!(b64url(b"f"), "Zg");
        assert_eq!(b64url(b"fo"), "Zm8");
        assert_eq!(b64url(b"foo"), "Zm9v");
        assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn pkce_s256_matches_rfc7636_appendix_b() {
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(p.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let fresh = Pkce::new();
        assert_eq!(fresh.verifier.len(), 43);
        assert_ne!(fresh.verifier, Pkce::new().verifier);
    }

    #[test]
    fn guid_check() {
        assert!(is_guid("00000000-0000-4000-8000-000000000001"));
        assert!(!is_guid(""));
        assert!(!is_guid("not-a-guid"));
    }

    #[test]
    fn redirect_parsing() {
        assert_eq!(parse_redirect("GET /?code=abc&state=s1 HTTP/1.1", "s1"), Some(Ok("abc".into())));
        assert_eq!(parse_redirect("GET /?code=abc&state=evil HTTP/1.1", "s1"), None);
        assert_eq!(parse_redirect("GET /favicon.ico HTTP/1.1", "s1"), None);
        assert_eq!(parse_redirect("POST /?code=abc&state=s1 HTTP/1.1", "s1"), None);
        assert_eq!(
            parse_redirect("GET /?error=access_denied&state=s1 HTTP/1.1", "s1"),
            Some(Err(AuthError::Cancelled))
        );
    }

    #[test]
    fn loopback_end_to_end() {
        let login = BrowserLogin::start("00000000-0000-4000-8000-000000000001").unwrap();
        assert!(login.url.starts_with(AUTHORIZE));
        assert!(login.url.contains("code_challenge_method=S256"));
        let port: u16 = login.redirect_uri.rsplit(':').next().unwrap().parse().unwrap();
        let state = login.state.clone();
        let browser = std::thread::spawn(move || {
            // A stray request first, then the real redirect
            for path in ["/favicon.ico".to_owned(), format!("/?code=the-code&state={state}")] {
                let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
                let mut reply = String::new();
                let _ = s.read_to_string(&mut reply);
            }
        });
        let code = login.wait_for_code(&AtomicBool::new(false)).unwrap();
        browser.join().unwrap();
        assert_eq!(code, "the-code");
    }

    #[test]
    fn cancel_stops_waiting() {
        let login = BrowserLogin::start("00000000-0000-4000-8000-000000000001").unwrap();
        assert_eq!(login.wait_for_code(&AtomicBool::new(true)), Err(AuthError::Cancelled));
    }

    #[test]
    fn token_answers() {
        let ok = json!({"access_token": "a", "refresh_token": "r"});
        assert_eq!(parse_token_answer(200, &ok).unwrap().refresh_token, "r");
        assert_eq!(parse_token_answer(400, &json!({"error": "invalid_grant"})), Err(AuthError::Rejected("invalid_grant".into())));
        assert_eq!(parse_token_answer(400, &json!({"error": "authorization_declined"})), Err(AuthError::Cancelled));
        assert_eq!(parse_token_answer(400, &json!({"error": "expired_token"})), Err(AuthError::TimedOut));
    }

    #[test]
    fn xbox_answers() {
        let ok = json!({"Token": "t", "DisplayClaims": {"xui": [{"uhs": "h", "xid": "123"}]}});
        assert_eq!(parse_xbox(200, &ok, "XSTS").unwrap(), ("t".into(), "h".into(), Some("123".into())));
        assert_eq!(
            parse_xbox(401, &json!({"XErr": 2_148_916_236u64}), "XSTS"),
            Err(AuthError::Xbox(XboxProblem::AdultVerificationNeeded))
        );
        assert_eq!(XboxProblem::from_code(1), XboxProblem::Other(1));
    }

    #[test]
    fn ownership() {
        assert!(owns_game(&json!({"items": [{"name": "product_minecraft"}, {"name": "game_minecraft"}]})));
        assert!(!owns_game(&json!({"items": []})));
        assert!(!owns_game(&json!({})));
    }
}
