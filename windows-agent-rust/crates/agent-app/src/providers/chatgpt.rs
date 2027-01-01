//! Official "Sign in with ChatGPT" (plan usage) for open-source /
//! locally hosted apps.
//!
//! Flow (verified 2026-12-20 against
//! developers.openai.com/siwc/token-sharing-open-source/sign-in):
//! - First sign-in: `client_id=dynamic_agent_client` + `agent_name_hint`
//!   + a stable per-host `ext_agent_host_id`; the loopback callback
//!   returns the issued `client_id` (oaiapp_...), which we save and
//!   reuse. `dynamic_agent_client` itself is never saved or exchanged.
//! - Authorize: https://auth.openai.com/api/accounts/authorize
//! - Token: POST form to https://auth.openai.com/api/accounts/oauth/token
//! - Redirect: http://127.0.0.1:1455/auth/callback (127.0.0.1, not
//!   localhost; only the port may vary). Listener starts before the
//!   browser opens. Fresh state + nonce + PKCE S256 per attempt.
//! - Scopes: openid profile email offline_access resource.invoke
//!   chatgpt.tokens.use.direct, resource=https://api.openai.com/v1
//! - ID token: RS256 signature checked against OpenAI's JWKS, plus
//!   issuer / audience / expiry / nonce. Plan usage is enabled only if
//!   the granted scopes include chatgpt.tokens.use.direct.
//! - Inference: Responses API on the user's plan with the access token.
//!
//! Tokens live only in the secret store and are never logged.
//!
//! The request rules of the plan route, the refresh fields and the model
//! list were checked against the official pages on 2026-12-25.

use std::io::{BufRead, BufReader, Write};
#[cfg(test)]
use std::io::Read;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use sha2::Digest;

use super::secret_store::{KEY_CHATGPT_HOST_ID, KEY_CHATGPT_RECORD};
use super::SecretStore;

pub const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
pub const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
pub const ISSUER: &str = "https://auth.openai.com";
/// Published in the issuer’s OpenID discovery metadata.
pub const JWKS_URL: &str = "https://auth.openai.com/.well-known/jwks.json";
pub const RESOURCE: &str = "https://api.openai.com/v1";
pub const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
pub const AGENT_NAME_HINT: &str = "SayDesk";
pub const CALLBACK_PORT: u16 = 1455;
/// Used until the user picks another model from their own list.
pub const CHATGPT_PLAN_MODEL: &str = "gpt-6-luna";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ChatGptRecord {
    pub email: String,
    pub subject: String,
    pub client_id: String,
    pub ext_agent_host_id: String,
    pub id_token: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_unix: u64,
    pub scopes: Vec<String>,
}

impl ChatGptRecord {
    pub fn plan_usage_enabled(&self) -> bool {
        self.scopes.iter().any(|s| s == "chatgpt.tokens.use.direct")
    }
    pub fn access_token_fresh(&self) -> bool {
        now_unix() + 60 < self.expires_at_unix
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_b64url(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|_| "Could not make a safe random value.".to_string())?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn host_id(store: &Arc<dyn SecretStore>) -> Result<String, String> {
    if let Some(id) = store.get(KEY_CHATGPT_HOST_ID) {
        return Ok(id);
    }
    // Stable opaque per-host ID, created once and kept in the safe store.
    let id = format!("urn:uuid:{}", uuid_like()?);
    store.set(KEY_CHATGPT_HOST_ID, &id)?;
    Ok(id)
}

fn uuid_like() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| "Could not make a safe random value.".to_string())?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12],
        b[13], b[14], b[15]
    ))
}

pub fn saved_record(store: &Arc<dyn SecretStore>) -> Option<ChatGptRecord> {
    store
        .get(KEY_CHATGPT_RECORD)
        .and_then(|s| serde_json::from_str(&s).ok())
}

pub fn sign_out(store: &Arc<dyn SecretStore>) -> Result<(), String> {
    store.delete(KEY_CHATGPT_RECORD)
}

struct Callback {
    code: String,
    client_id: Option<String>,
    browser: std::net::TcpStream,
}

/// Run the full sign-in. Blocking: call from a worker thread.
/// `on_status` receives simple-English progress lines for the UI.
pub fn sign_in(
    store: &Arc<dyn SecretStore>,
    on_status: &dyn Fn(&str),
) -> Result<ChatGptRecord, String> {
    let existing = saved_record(store);
    let host = host_id(store)?;
    let state = random_b64url(32)?;
    let nonce = random_b64url(32)?;
    let verifier = random_b64url(64)?;
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()));

    // Listener first, then browser (per the official flow).
    let listener = TcpListener::bind(("127.0.0.1", CALLBACK_PORT))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .map_err(|_| "Could not start the sign-in listener on this PC.".to_string())?;
    let port = listener
        .local_addr()
        .map_err(|_| "Could not start the sign-in listener on this PC.".to_string())?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");

    let (client_id_param, is_registration) = match &existing {
        Some(rec) => (rec.client_id.clone(), false),
        None => ("dynamic_agent_client".to_string(), true),
    };
    let mut params: Vec<(&str, String)> = vec![
        ("client_id", client_id_param.clone()),
        ("ext_agent_host_id", host.clone()),
        ("response_type", "code".into()),
        ("redirect_uri", redirect_uri.clone()),
        ("scope", SCOPES.into()),
        ("resource", RESOURCE.into()),
        ("state", state.clone()),
        ("nonce", nonce.clone()),
        ("code_challenge_method", "S256".into()),
        ("code_challenge", challenge),
    ];
    if is_registration {
        params.push(("agent_name_hint", AGENT_NAME_HINT.into()));
    } else if let Some(rec) = &existing {
        if !rec.id_token.is_empty() {
            params.push(("id_token_hint", rec.id_token.clone()));
        }
        if !rec.email.is_empty() {
            params.push(("login_hint", rec.email.clone()));
        }
    }
    let query = params
        .iter()
        .map(|(k, v)| format!("{}={}", k, url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let auth_url = format!("{AUTHORIZE_URL}?{query}");

    on_status("Your browser is opening. Sign in with ChatGPT there.");
    super::open_url(&auth_url)?;
    on_status("Waiting for you to finish signing in in the browser...");

    let mut callback = wait_for_callback(&listener, &state)?;
    // A valid redirect only starts the exchange. The browser must not
    // claim success until the verified record survives a store read-back.
    let result = (|| -> Result<ChatGptRecord, String> {
    let issued_client_id = if is_registration {
        callback.client_id.clone().ok_or_else(|| {
            "Sign-in did not finish. OpenAI did not return the app ID. Please try again."
                .to_string()
        })?
    } else {
        if let Some(cb_id) = &callback.client_id {
            if cb_id != &client_id_param {
                return Err(
                    "Sign-in returned a different account. Nothing was saved.".into(),
                );
            }
        }
        client_id_param.clone()
    };

    on_status("Finishing sign-in...");
    let token = exchange_code(&issued_client_id, &callback.code, &verifier, &redirect_uri)?;
    let record = record_from_token(token, &issued_client_id, &host, &nonce, existing.as_ref())?;
    if !record.plan_usage_enabled() {
        return Err(
            "You signed in, but ChatGPT plan use is not turned on for this app. \
             Check ChatGPT Settings, then try again."
                .into(),
        );
    }
    let json = serde_json::to_string(&record)
        .map_err(|_| "Could not save the sign-in safely.".to_string())?;
    store.set(KEY_CHATGPT_RECORD, &json)?;
    Ok(record)
    })();
    let _ = callback.browser.set_write_timeout(Some(Duration::from_secs(2)));
    if result.is_ok() {
        reply(&mut callback.browser, 200, "ChatGPT is connected. Return to SayDesk.");
    } else {
        reply(&mut callback.browser, 400, "Connection incomplete. Return to SayDesk for details and retry.");
    }
    result
}

fn wait_for_callback(listener: &TcpListener, expected_state: &str) -> Result<Callback, String> {
    listener
        .set_nonblocking(true)
        .map_err(|_| "Sign-in listener failed.".to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    loop {
        if std::time::Instant::now() > deadline {
            return Err("Sign-in took too long. Please try again.".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut reader = BufReader::new(stream.try_clone().map_err(|_| "Sign-in failed.")?);
                let mut request_line = String::new();
                let _ = reader.read_line(&mut request_line);
                // Drain headers.
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) if line == "\r\n" || line == "\n" => break,
                        Ok(_) => continue,
                        Err(_) => break,
                    }
                }
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                if path.split('?').next() != Some("/auth/callback") {
                    reply(&mut stream, 404, "Not found.");
                    continue;
                }
                let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
                let mut code = None;
                let mut state = None;
                let mut client_id = None;
                let mut error = None;
                for pair in query.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        match k {
                            "code" => code = Some(url_decode(v)),
                            "state" => state = Some(url_decode(v)),
                            "client_id" => client_id = Some(url_decode(v)),
                            "error" => error = Some(url_decode(v)),
                            _ => {}
                        }
                    }
                }
                if state.as_deref() != Some(expected_state) {
                    // Wrong state: answer 400 and keep waiting, so another
                    // local process cannot finish this sign-in.
                    reply(&mut stream, 400, "This sign-in link is not valid.");
                    continue;
                }
                if let Some(err) = error {
                    reply(
                        &mut stream,
                        200,
                        "Sign-in was not finished. You can close this tab and go back to the app.",
                    );
                    return Err(if err == "access_denied" {
                        "You did not allow access, so nothing was connected.".into()
                    } else {
                        "Sign-in did not finish. Please try again.".into()
                    });
                }
                match code {
                    Some(code) => {
                        return Ok(Callback { code, client_id, browser: stream });
                    }
                    None => {
                        reply(&mut stream, 400, "This sign-in link is not valid.");
                        continue;
                    }
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return Err("Sign-in listener failed.".into()),
        }
    }
}

#[test]
fn callback_waits_for_storage_result() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        stream.write_all(b"GET /auth/callback?state=test&client_id=sample&code=example HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    });
    let mut cb = wait_for_callback(&listener, "test").unwrap();
    assert_eq!(cb.client_id.as_deref(), Some("sample"));
    reply(&mut cb.browser, 400, "Connection incomplete.");
    drop(cb);
    let page = client.join().unwrap();
    assert!(page.contains("Connection incomplete."));
    assert!(!page.contains("Signed in"));
}

fn reply(stream: &mut std::net::TcpStream, status: u16, message: &str) {
    let message = crate::language::say(message);
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>SayDesk</title></head>\
         <body style=\"font-family:sans-serif;padding:40px\"><h2>SayDesk</h2><p>{message}</p></body></html>"
    );
    let resp = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn exchange_code(
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<serde_json::Value, String> {
    let resp = ureq::post(TOKEN_URL)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .timeout(Duration::from_secs(30))
        .send_form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
            ("resource", RESOURCE),
        ]);
    token_response(resp)
}

fn token_response(
    resp: Result<ureq::Response, ureq::Error>,
) -> Result<serde_json::Value, String> {
    match resp {
        Ok(r) => r
            .into_json()
            .map_err(|_| "OpenAI answered, but the answer was not clear.".to_string()),
        Err(ureq::Error::Status(code, resp)) => Err(super::format_provider_error(
            "ChatGPT sign-in",
            code,
            &resp.into_string().unwrap_or_default(),
            "",
        )),
        Err(_) => Err("No internet connection, or OpenAI is not answering.".into()),
    }
}

/// Refresh the access token (and the rotating refresh token).
pub fn refresh(
    store: &Arc<dyn SecretStore>,
    record: &ChatGptRecord,
) -> Result<ChatGptRecord, String> {
    if record.refresh_token.is_empty() {
        return Err("Please sign in with ChatGPT again.".into());
    }
    let resp = ureq::post(TOKEN_URL)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .timeout(Duration::from_secs(30))
        .send_form(&[
            ("grant_type", "refresh_token"),
            ("client_id", &record.client_id),
            ("refresh_token", &record.refresh_token),
            ("resource", RESOURCE),
        ]);
    // Only a refused refresh token means signing in again; a dropped
    // connection must not look like a lost account.
    let token = token_response(resp).map_err(|e| {
        if ["error 400", "error 401", "error 403"].iter().any(|c| e.contains(c)) {
            "ChatGPT sign-in ended. Press Sign in again.".to_string()
        } else {
            e
        }
    })?;
    let mut updated = record.clone();
    if let Some(at) = token["access_token"].as_str() {
        updated.access_token = at.to_string();
    }
    if let Some(rt) = token["refresh_token"].as_str() {
        if !rt.is_empty() {
            updated.refresh_token = rt.to_string();
        }
    }
    if let Some(idt) = token["id_token"].as_str() {
        if !idt.is_empty() {
            updated.id_token = idt.to_string();
        }
    }
    let expires_in = token["expires_in"].as_u64().unwrap_or(3600);
    updated.expires_at_unix = now_unix() + expires_in;
    if let Some(scope) = token["scope"].as_str() {
        updated.scopes = scope.split_whitespace().map(|s| s.to_string()).collect();
    }
    let json = serde_json::to_string(&updated)
        .map_err(|_| "Could not save the sign-in safely.".to_string())?;
    store.set(KEY_CHATGPT_RECORD, &json)?;
    Ok(updated)
}

fn record_from_token(
    token: serde_json::Value,
    client_id: &str,
    host: &str,
    nonce: &str,
    existing: Option<&ChatGptRecord>,
) -> Result<ChatGptRecord, String> {
    let access_token = token["access_token"]
        .as_str()
        .ok_or("OpenAI did not return an access token. Please try again.")?
        .to_string();
    let refresh_token = token["refresh_token"].as_str().unwrap_or("").to_string();
    let id_token = token["id_token"].as_str().unwrap_or("").to_string();
    let expires_in = token["expires_in"].as_u64().unwrap_or(3600);
    let scopes: Vec<String> = token["scope"]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();

    let (subject, email) = validate_id_token(&id_token, client_id, nonce)?;
    if subject.is_empty() || access_token.is_empty() {
        return Err("OpenAI did not return a verified account. Sign in again.".into());
    }
    if let Some(prev) = existing {
        if !prev.subject.is_empty() && !subject.is_empty() && prev.subject != subject {
            return Err(
                "That is a different ChatGPT account. Nothing was saved.".into(),
            );
        }
    }
    Ok(ChatGptRecord {
        email,
        subject,
        client_id: client_id.to_string(),
        ext_agent_host_id: host.to_string(),
        id_token,
        access_token,
        refresh_token,
        expires_at_unix: now_unix() + expires_in,
        scopes,
    })
}

/// Verify an RS256 ID token against OpenAI's JWKS and check claims.
fn validate_id_token(
    id_token: &str,
    client_id: &str,
    nonce: &str,
) -> Result<(String, String), String> {
    let parts: Vec<&str> = id_token.split('.').collect();
    if parts.len() != 3 {
        return Err("The sign-in answer was not valid. Please try again.".into());
    }
    let decode = |s: &str| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(s)
            .map_err(|_| "The sign-in answer was not valid. Please try again.".to_string())
    };
    let header: serde_json::Value =
        serde_json::from_slice(&decode(parts[0])?).map_err(|_| "Bad sign-in answer.")?;
    let claims: serde_json::Value =
        serde_json::from_slice(&decode(parts[1])?).map_err(|_| "Bad sign-in answer.")?;
    let signature = decode(parts[2])?;
    if header["alg"].as_str() != Some("RS256") {
        return Err("The sign-in answer used an unexpected method.".into());
    }
    let kid = header["kid"].as_str().unwrap_or("");

    let jwks: serde_json::Value = ureq::get(JWKS_URL)
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|_| "Could not check the sign-in with OpenAI. Check your internet.".to_string())?
        .into_json()
        .map_err(|_| "Could not check the sign-in with OpenAI.".to_string())?;
    let key = jwks["keys"]
        .as_array()
        .and_then(|keys| {
            keys.iter()
                .find(|k| kid.is_empty() || k["kid"].as_str() == Some(kid))
        })
        .ok_or("Could not check the sign-in with OpenAI.")?;
    let n = decode(key["n"].as_str().ok_or("Bad sign-in key.")?)?;
    let e = decode(key["e"].as_str().ok_or("Bad sign-in key.")?)?;
    let public = rsa::RsaPublicKey::new(
        rsa::BigUint::from_bytes_be(&n),
        rsa::BigUint::from_bytes_be(&e),
    )
    .map_err(|_| "Bad sign-in key.".to_string())?;
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let hashed = sha2::Sha256::digest(signing_input.as_bytes());
    public
        .verify(
            rsa::Pkcs1v15Sign::new::<sha2::Sha256>(),
            &hashed,
            &signature,
        )
        .map_err(|_| "The sign-in answer could not be trusted. Please try again.".to_string())?;

    if claims["iss"].as_str() != Some(ISSUER) {
        return Err("The sign-in answer came from the wrong place.".into());
    }
    let aud_ok = match &claims["aud"] {
        serde_json::Value::String(s) => s == client_id,
        serde_json::Value::Array(a) => a.iter().any(|v| v.as_str() == Some(client_id)),
        _ => false,
    };
    if !aud_ok {
        return Err("The sign-in answer was for a different app.".into());
    }
    if claims["exp"].as_u64().unwrap_or(0) < now_unix() {
        return Err("The sign-in answer already ended. Please try again.".into());
    }
    if claims["nonce"].as_str() != Some(nonce) {
        return Err("The sign-in answer did not match this try. Please try again.".into());
    }
    Ok((
        claims["sub"].as_str().unwrap_or("").to_string(),
        claims["email"].as_str().unwrap_or("").to_string(),
    ))
}

/// One Responses API call on the user's ChatGPT plan.
///
/// The plan route is stricter than the pay-per-use API: `input` must be
/// a list, `store` false and `stream` true, and `temperature` or
/// `max_output_tokens` are refused (developers.openai.com/siwc/
/// token-sharing-open-source/preview-limitations).
pub fn plan_text(
    store: &Arc<dyn SecretStore>,
    instructions: &str,
    input: serde_json::Value,
) -> Result<String, String> {
    let record = fresh_record(store, false)?;
    let body = plan_body(&plan_model(), instructions, input);
    let url = format!("{RESOURCE}/responses");
    let quiet = if super::is_hard() { [40, 90] } else { [20, 60] };
    let send = |access: &str| ask_patiently(&url, access, &body, quiet);
    match send(&record.access_token) {
        // Not every plan has every model: then the everyday one does it.
        Err(e) if body["model"] != CHATGPT_PLAN_MODEL && super::is_hard() && no_such_model(&e)
            && !NO_STRONG.swap(true, std::sync::atomic::Ordering::Relaxed) =>
        {
            plan_text(store, body["instructions"].as_str().unwrap_or(""), body["input"].clone())
        }
        // The token ended early: take a new one once, then ask again.
        Err(e) if e.contains("error 401") => {
            let record = fresh_record(store, true)?;
            send(&record.access_token).map_err(|e| {
                format!("{e} Press Sign in again if this keeps happening.")
            })
        }
        other => other,
    }
}

/// The line to the service stays open from step to step. How long it may
/// be silent belongs to the line, so there is one for each patience.
fn line_for(quiet: u64) -> ureq::Agent {
    static LINES: std::sync::Mutex<Vec<(u64, ureq::Agent)>> = std::sync::Mutex::new(Vec::new());
    let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, line)) = lines.iter().find(|(q, _)| *q == quiet) {
        return line.clone();
    }
    let line = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(quiet))
        .timeout_write(Duration::from_secs(60))
        .build();
    lines.push((quiet, line.clone()));
    line
}

/// Now and then the service takes a question and then says nothing. An
/// answer normally starts within seconds, so after `quiet` seconds of
/// silence the question is asked anew, once, with more patience.
fn ask_patiently(
    url: &str,
    access: &str,
    body: &serde_json::Value,
    quiet: [u64; 2],
) -> Result<String, String> {
    let ask = |quiet: u64| {
        let agent = line_for(quiet);
        let resp = super::call_with_retry("ChatGPT", access, &super::log_provider_error, || {
            agent.post(url).set("Authorization", &format!("Bearer {access}")).send_json(body.clone())
        })?;
        read_answer(BufReader::new(resp.into_reader()))
    };
    match ask(quiet[0]) {
        Err(e) if ["stopped early", "timed out", "did not answer in time"].iter().any(|w| e.contains(w)) => {
            super::log_provider_error("ChatGPT went quiet; asking again");
            ask(quiet[1])
        }
        other => other,
    }
}

fn plan_body(model: &str, instructions: &str, input: serde_json::Value) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model,
        "input": input,
        // One small step at a time needs no long thinking; a design,
        // a film or a job that got stuck does.
        "reasoning": { "effort": if super::is_hard() { "medium" } else { "low" } },
        "store": false,
        "stream": true,
    });
    if !instructions.trim().is_empty() {
        body["instructions"] = instructions.into();
    }
    body
}

/// For design, films, 3D and jobs that got stuck: made for seeing and
/// for working on a computer.
pub const CHATGPT_STRONG_MODEL: &str = "gpt-6.1-terra";

fn no_such_model(error: &str) -> bool {
    let error = error.to_lowercase();
    error.contains("model") && ["not supported", "not found", "does not exist", "not available", "no access", "not have access", "unsupported"].iter().any(|w| error.contains(w))
}

/// This account may not use the strong one.
static NO_STRONG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The model the user picked, or the everyday one. Hard work gets the
/// strong one, unless the user picked something else than usual.
pub fn plan_model() -> String {
    let picked = super::model_choice("chatgpt").unwrap_or_else(|| CHATGPT_PLAN_MODEL.to_string());
    let strong = super::is_hard() && picked == CHATGPT_PLAN_MODEL && !NO_STRONG.load(std::sync::atomic::Ordering::Relaxed);
    match strong {
        true => super::model_choice("chatgpt_strong").unwrap_or_else(|| CHATGPT_STRONG_MODEL.to_string()),
        false => picked,
    }
}

/// The saved sign-in with an access token that still works. Refreshing
/// swaps the refresh token too, so only one caller may do it at a time.
fn fresh_record(store: &Arc<dyn SecretStore>, force: bool) -> Result<ChatGptRecord, String> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let before = saved_record(store).map(|r| r.access_token);
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let record = saved_record(store)
        .ok_or("ChatGPT is not connected. Press Sign in with ChatGPT first.")?;
    if !record.plan_usage_enabled() {
        return Err("ChatGPT plan use is not turned on for this app.".into());
    }
    let already_new = before.as_ref() != Some(&record.access_token);
    if record.access_token_fresh() && (!force || already_new) {
        return Ok(record);
    }
    refresh(store, &record)
}

/// The models this account may use: (name to send, name to show).
pub fn plan_models(store: &Arc<dyn SecretStore>) -> Result<Vec<(String, String)>, String> {
    let record = fresh_record(store, false)?;
    let resp = super::call_with_retry("ChatGPT", &record.access_token, &|_| {}, || {
        ureq::get(&format!("{RESOURCE}/models"))
            .set("Authorization", &format!("Bearer {}", record.access_token))
            .timeout(Duration::from_secs(20))
            .call()
    })?;
    let v: serde_json::Value = resp.into_json().unwrap_or_default();
    Ok(models_from(&v))
}

fn models_from(v: &serde_json::Value) -> Vec<(String, String)> {
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"].as_str().is_none_or(|shown| shown == "list"))
        .filter_map(|m| {
            let slug = m["slug"].as_str()?;
            Some((slug.to_string(), m["display_name"].as_str().unwrap_or(slug).to_string()))
        })
        .collect()
}

/// Collect the streamed text. Only `response.completed` means the
/// answer is whole; anything else is an error the user should see.
fn read_answer(reader: impl BufRead) -> Result<String, String> {
    let mut text = String::new();
    let began = std::time::Instant::now();
    for line in reader.lines() {
        // Signs of life without an answer do not count for ever.
        if began.elapsed() > Duration::from_secs(if super::is_hard() { 300 } else { 120 }) {
            return Err("ChatGPT took too long. Try again.".into());
        }
        let line = line.map_err(|_| "The ChatGPT answer stopped early. Try again.".to_string())?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<serde_json::Value>(data.trim()) else { continue };
        match event["type"].as_str().unwrap_or("") {
            "response.output_text.delta" => {
                text.push_str(event["delta"].as_str().unwrap_or(""));
                super::listen::heard(&text);
            }
            "response.completed" => {
                return match text.trim() {
                    "" => Err("ChatGPT gave no answer. Please try again.".into()),
                    answer => Ok(answer.to_string()),
                };
            }
            "response.failed" | "error" => {
                let error = [&event["response"]["error"], &event["error"], &event]
                    .into_iter()
                    .find(|e| e["message"].is_string() || e["code"].is_string())
                    .cloned()
                    .unwrap_or_default();
                let code = error["code"].as_str().unwrap_or("");
                let said = super::plan_problem(code).map(str::to_string).unwrap_or_else(|| {
                    let message = error["message"].as_str().unwrap_or("no reason given");
                    format!("ChatGPT could not answer: {}", super::sanitize_provider_text(message, ""))
                });
                super::log_provider_error(&format!("ChatGPT stream failed {code}: {said}"));
                return Err(said);
            }
            "response.incomplete" => {
                return Err("ChatGPT stopped before the answer was whole. Try again.".into());
            }
            _ => {}
        }
    }
    Err("The ChatGPT answer stopped early. Try again.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_request_has_the_shape_the_service_asks_for() {
        let body = plan_body("m", "be brief", super::super::planner::openai_input("hi", None));
        assert!(body["input"].is_array(), "a bare text is refused with error 400");
        assert_eq!(body["input"][0]["content"][0]["text"], "hi");
        assert_eq!(body["instructions"], "be brief");
        assert_eq!((&body["store"], &body["stream"]), (&false.into(), &true.into()));
        for refused in ["temperature", "max_output_tokens", "top_p", "user", "metadata"] {
            assert!(body.get(refused).is_none(), "{refused} is refused on the plan route");
        }
    }

    #[test]
    fn only_a_completed_answer_counts() {
        let read = |lines: &str| read_answer(std::io::Cursor::new(lines.to_string()));
        let delta = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"OK\"}\n";
        let done = "data: {\"type\":\"response.completed\"}\n";
        assert_eq!(read(&format!("{delta}\n{done}")).unwrap(), "OK");
        assert!(read(delta).unwrap_err().contains("stopped early"));
        let limit = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\",\"message\":\"x\"}}}\n";
        assert!(read(limit).unwrap_err().contains("limit"));
        assert!(read("data: {\"type\":\"error\",\"message\":\"bad\"}\n").unwrap_err().contains("bad"));
    }

    /// The service takes the first question, starts and goes silent.
    /// The second one is answered.
    #[test]
    fn a_silent_service_is_asked_again() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/responses", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for (nth, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0u8; 8192]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"type\":\"response.created\"}\n");
                if nth > 0 {
                    let _ = stream.write_all(b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"OK\"}\ndata: {\"type\":\"response.completed\"}\n");
                }
                // Closing with part of the question unread would reset the
                // connection and could lose the answer.
                open.push(stream);
            }
        });
        let began = std::time::Instant::now();
        let answer = ask_patiently(&url, "x", &serde_json::json!({}), [1, 5]);
        assert_eq!(answer.unwrap(), "OK");
        assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
    }

    #[test]
    fn hidden_models_are_left_out() {
        let v = serde_json::json!({ "models": [
            { "slug": "a", "display_name": "A", "visibility": "list" },
            { "slug": "b", "display_name": "B", "visibility": "hide" }
        ] });
        assert_eq!(models_from(&v), [("a".to_string(), "A".to_string())]);
    }

    /// The saved sign-in answers, with and without a picture.
    #[test]
    #[ignore = "uses the ChatGPT plan saved on this PC"]
    fn real_chatgpt_answers() {
        let store = super::super::default_store();
        println!("models: {:?}", plan_models(&store));
        for _ in 0..3 {
            let began = std::time::Instant::now();
            let said = plan_text(
                &store,
                "Reply with one word.",
                super::super::planner::openai_input("Reply with only: OK", None),
            );
            println!("{:?} {said:?}", began.elapsed());
            assert!(said.unwrap().contains("OK"));
        }
    }
}
