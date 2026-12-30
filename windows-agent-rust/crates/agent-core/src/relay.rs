//! Relay client: exact v1 HMAC scheme (inventory §10.1), register +
//! challenge/proof auth, keepalive, reconnect backoff, and the bridge
//! into a local phone session. The pairing code itself never reaches
//! the server; room/verifier are SHA-256 derivations of it.
//!
//! With a phone app that knows `secure.rs`, everything after the two
//! greetings is encrypted end to end; the Worker sees sizes and times.
//! An older phone app still talks in plain text until the first
//! encrypted connection; after that plain text is refused.

use crate::dispatcher::Dispatcher;
use crate::protocol::*;
use crate::server::{run_session, SessionAuth, SessionConfig};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

type HmacSha256 = Hmac<Sha256>;

fn sha256_hex(data: &str) -> String {
    let digest = Sha256::digest(data.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn hmac_hex(key: &[u8], data: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// roomId = first 32 hex chars of SHA256("rpca-relay-room-v1:" + code)
pub fn room_id(code: &str) -> String {
    sha256_hex(&format!("rpca-relay-room-v1:{}", code.trim()))[..32].to_string()
}

/// verifier = full 64 hex chars of SHA256("rpca-relay-verifier-v1:" + code)
pub fn verifier(code: &str) -> String {
    sha256_hex(&format!("rpca-relay-verifier-v1:{}", code.trim()))
}

fn verifier_bytes(code: &str) -> Vec<u8> {
    hex_decode(&verifier(code))
}

/// WS auth proof: HMAC(verifierBytes, "<role>:<ts>:<nonce>")
pub fn auth_proof(code: &str, role: &str, ts_ms: i64, nonce: &str) -> String {
    hmac_hex(&verifier_bytes(code), &format!("{role}:{ts_ms}:{nonce}"))
}

/// Register proof: HMAC(verifierBytes, "register:<ts>")
pub fn register_proof(code: &str, ts_ms: i64) -> String {
    hmac_hex(&verifier_bytes(code), &format!("register:{ts_ms}"))
}

/// HTTP proof (purge/turn): HMAC(verifierBytes, "<role>:<ts>")
pub fn http_proof(code: &str, role: &str, ts_ms: i64) -> String {
    hmac_hex(&verifier_bytes(code), &format!("{role}:{ts_ms}"))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Normalize a relay base URL to https origin (accepts wss/ws/http).
pub fn relay_https_base(relay_url: &str) -> String {
    let url = relay_url.trim().trim_end_matches('/');
    if let Some(rest) = url.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = url.strip_prefix("ws://") {
        format!("http://{rest}")
    } else if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

pub fn relay_ws_url(relay_url: &str, code: &str) -> String {
    let base = relay_https_base(relay_url);
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base
    };
    format!("{ws_base}/agent?room={}", room_id(code))
}

/// POST /register (blocking HTTP; run in spawn_blocking). Only the PC
/// registers, on every reconnect attempt before connecting the WS.
pub fn register_blocking(relay_url: &str, code: &str) -> Result<(), String> {
    let ts = now_ms();
    let url = format!("{}/register?room={}", relay_https_base(relay_url), room_id(code));
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    match agent.post(&url).send_json(json!({
        "verifier": verifier(code),
        "ts": ts,
        "proof": register_proof(code, ts),
    })) {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(code_status, response)) => {
            let body = response.into_string().unwrap_or_default();
            Err(format!("relay register failed (HTTP {code_status}): {body}"))
        }
        Err(e) => Err(format!("relay register failed: {e}")),
    }
}

/// Is this a relay control frame? (<=4096 bytes, starts `{"__relay"`)
pub fn relay_control(frame: &str) -> Option<Value> {
    if frame.len() > 4096 || !frame.starts_with("{\"__relay\"") {
        return None;
    }
    serde_json::from_str(frame).ok()
}

/// Inject pairingCode into a relay hello that lacks it (v1 bridge).
pub fn inject_pairing_code(frame: &str, code: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(frame) else {
        return frame.to_string();
    };
    if let Some(obj) = value.as_object_mut() {
        if obj.get("type").and_then(|t| t.as_str()) == Some("hello")
            && !obj.contains_key("pairingCode")
        {
            obj.insert("pairingCode".into(), json!(code));
            return value.to_string();
        }
    }
    frame.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayState {
    Disconnected,
    Connecting,
    Connected,
    PeerOnline,
    PeerOffline,
}

pub struct RelayHandle {
    shutdown: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
    pub state: watch::Receiver<RelayState>,
    /// Why the relay is not connected, in plain words. Empty while it
    /// is connected or on its first try.
    pub problem: watch::Receiver<String>,
}

impl RelayHandle {
    pub async fn stop(self) {
        let _ = self.shutdown.send(true);
        let _ = self.task.await;
    }
    pub fn is_connected(&self) -> bool {
        self.state.borrow().is_connected()
    }
}

impl RelayState {
    /// The PC can be reached through the relay right now, whether or
    /// not a phone is there.
    pub fn is_connected(self) -> bool {
        matches!(
            self,
            RelayState::Connected | RelayState::PeerOnline | RelayState::PeerOffline
        )
    }
}

/// Ping interval, and how long the relay may stay silent before the
/// connection counts as dead. A socket that survived sleep or a
/// network change looks open and never answers.
#[derive(Debug, Clone, Copy)]
pub struct RelayTiming {
    pub ping_every: Duration,
    pub silence_limit: Duration,
    /// How often sleep and network changes are looked for.
    pub watch_every: Duration,
}

impl Default for RelayTiming {
    fn default() -> Self {
        Self {
            ping_every: Duration::from_secs(20),
            silence_limit: Duration::from_secs(45),
            watch_every: Duration::from_secs(3),
        }
    }
}

/// Notices that the PC slept or moved to another network.
struct ChangeWatch {
    wall: std::time::SystemTime,
    address: Option<String>,
    every: Duration,
}

impl ChangeWatch {
    fn new(every: Duration) -> Self {
        Self { wall: std::time::SystemTime::now(), address: lan_ipv4(), every }
    }
    /// Call every `every`. `Some(reason)` = reconnect now.
    fn check(&mut self) -> Option<&'static str> {
        let now = std::time::SystemTime::now();
        let gap = now.duration_since(self.wall).unwrap_or_default();
        self.wall = now;
        let address = lan_ipv4();
        let moved = address.is_some() && address != self.address;
        if address.is_some() {
            self.address = address;
        }
        if gap > self.every + Duration::from_secs(20) {
            Some("the PC woke up from sleep")
        } else if moved {
            Some("the network changed")
        } else {
            None
        }
    }
}

/// How one relay connection ended.
struct RelayEnd {
    /// It got as far as an authenticated connection.
    authed: bool,
    /// Plain words for the user and the connection log.
    why: String,
    /// Try again at once: sleep or a network change, not a failure.
    retry_now: bool,
}

impl RelayEnd {
    fn failed(why: impl Into<String>) -> Self {
        Self { authed: false, why: why.into(), retry_now: false }
    }
}

/// Turn a register error into words that say what to do.
fn plain_register_error(error: &str) -> String {
    if error.contains("stale_proof") {
        "This PC's clock is wrong, so the relay refused it. Set the time in Windows Settings."
            .into()
    } else if error.contains("already_registered") {
        "The relay already has another PC on this pairing code. Make a new pairing code.".into()
    } else if error.contains("(HTTP ") {
        let status = error
            .split("(HTTP ")
            .nth(1)
            .and_then(|r| r.split(')').next())
            .unwrap_or("?");
        format!("The relay answered with an error (HTTP {status}).")
    } else {
        "Could not reach the relay. Check this PC's internet.".into()
    }
}

/// Start the relay client: register, connect, auth, bridge frames into
/// a local phone session, reconnect forever with backoff
/// 1/2/5/10/20/30/60 s + up to 30% jitter (v1). Waking from sleep or
/// changing network skips the wait.
pub fn start_relay(
    dispatcher: Arc<Dispatcher>,
    relay_url: String,
    pairing_code: String,
    pc_name: String,
) -> RelayHandle {
    start_relay_with(dispatcher, relay_url, pairing_code, pc_name, RelayTiming::default())
}

pub fn start_relay_with(
    dispatcher: Arc<Dispatcher>,
    relay_url: String,
    pairing_code: String,
    pc_name: String,
    timing: RelayTiming,
) -> RelayHandle {
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (state_tx, state_rx) = watch::channel(RelayState::Disconnected);
    let (problem_tx, problem_rx) = watch::channel(String::new());
    let task = tokio::spawn(async move {
        let backoffs = [1u64, 2, 5, 10, 20, 30, 60];
        let mut attempt = 0usize;
        // A dropped handle also means stop.
        let stopping = |rx: &watch::Receiver<bool>| *rx.borrow() || rx.has_changed().is_err();
        loop {
            if stopping(&shutdown_rx) {
                break;
            }
            let _ = state_tx.send(RelayState::Connecting);
            let end = run_relay_once(
                &dispatcher,
                &relay_url,
                &pairing_code,
                &pc_name,
                &state_tx,
                &problem_tx,
                &mut shutdown_rx,
                timing,
            )
            .await;
            let _ = state_tx.send(RelayState::Disconnected);
            if stopping(&shutdown_rx) {
                break;
            }
            let _ = problem_tx.send(end.why.clone());
            if end.authed {
                attempt = 0;
            }
            if end.retry_now {
                attempt = 0;
                dispatcher.log_connection("relay_lost", &format!("{} Reconnecting now.", end.why));
                continue;
            }
            let base = backoffs[attempt.min(backoffs.len() - 1)] as f64;
            attempt += 1;
            let jitter = {
                let mut b = [0u8; 2];
                let _ = getrandom::fill(&mut b);
                (u16::from_le_bytes(b) as f64 / u16::MAX as f64) * 0.3
            };
            let wait = Duration::from_secs_f64(base * (1.0 + jitter));
            dispatcher.log_connection(
                if end.authed { "relay_lost" } else { "relay_failed" },
                &format!("{} Trying again in {} s.", end.why, wait.as_secs().max(1)),
            );
            let until = tokio::time::Instant::now() + wait;
            let mut watch = ChangeWatch::new(timing.watch_every);
            loop {
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                tokio::select! {
                    _ = shutdown_rx.changed() => break,
                    _ = tokio::time::sleep(left.min(timing.watch_every)) => {}
                }
                if stopping(&shutdown_rx) {
                    break;
                }
                if watch.check().is_some() {
                    attempt = 0;
                    break;
                }
            }
        }
    });
    RelayHandle { shutdown: shutdown_tx, task, state: state_rx, problem: problem_rx }
}

/// One phone session on the relay connection. It exists only while a
/// phone is really there, so the PC never shows a phone that is not.
struct PhoneSession {
    to_session: mpsc::Sender<Frame>,
    phone_here: bool,
}

/// One relay connection, until it ends for any reason.
#[allow(clippy::too_many_arguments)]
async fn run_relay_once(
    dispatcher: &Arc<Dispatcher>,
    relay_url: &str,
    pairing_code: &str,
    pc_name: &str,
    state_tx: &watch::Sender<RelayState>,
    problem_tx: &watch::Sender<String>,
    shutdown_rx: &mut watch::Receiver<bool>,
    timing: RelayTiming,
) -> RelayEnd {
    // Register first (blocking HTTP off the async runtime).
    let register = {
        let relay_url = relay_url.to_string();
        let code = pairing_code.to_string();
        tokio::task::spawn_blocking(move || register_blocking(&relay_url, &code))
    };
    let register = tokio::select! {
        _ = shutdown_rx.changed() => return RelayEnd::failed("Stopped."),
        result = register => result,
    };
    match register {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return RelayEnd::failed(plain_register_error(&e)),
        Err(_) => return RelayEnd::failed("Could not start the relay check."),
    }

    let ws_url = relay_ws_url(relay_url, pairing_code);
    let connect = tokio_tungstenite::connect_async(&ws_url);
    let (ws, _) = match tokio::time::timeout(Duration::from_secs(15), connect).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(response))) => {
            return RelayEnd::failed(match response.status().as_u16() {
                429 => "The relay blocked this network for a few minutes after wrong tries.".into(),
                status => format!("The relay answered with an error (HTTP {status})."),
            });
        }
        Ok(Err(_)) => return RelayEnd::failed("Could not open the relay connection."),
        Err(_) => return RelayEnd::failed("The relay took too long to answer."),
    };
    let (mut sink, mut source) = ws.split();

    // The writer is its own task: a slow upload must not stop this
    // loop from reading, or both sides would wait for each other.
    let (control_tx, mut control_rx) = mpsc::channel::<Message>(16);
    let (out_tx, mut out_rx) = mpsc::channel::<Frame>(crate::server::WIRE_CAPACITY);
    let mut writer = tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                biased;
                control = control_rx.recv() => match control {
                    Some(message) => message,
                    None => break,
                },
                Some(frame) = out_rx.recv() => match frame {
                    Frame::Text(text) => Message::Text(text.into()),
                    // Binary (voice reply) forwarded verbatim.
                    Frame::Binary(data) => Message::Binary(data.into()),
                },
            };
            if sink.send(message).await.is_err() {
                break;
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), sink.close()).await;
    });

    let open_session = |phone_here: bool| {
        let (to_session, in_rx) = mpsc::channel::<Frame>(64);
        tokio::spawn(run_session(
            in_rx,
            out_tx.clone(),
            dispatcher.clone(),
            SessionConfig {
                auth: if phone_here { SessionAuth::PreAuthenticated } else { SessionAuth::PhoneAway },
                pc_name: pc_name.to_string(),
                source: "phone",
                code: Some(pairing_code.to_string()),
                let_in: Default::default(),
            },
        ));
        PhoneSession { to_session, phone_here }
    };
    let mut session: Option<PhoneSession> = None;

    let mut authed_at: Option<tokio::time::Instant> = None;
    let auth_deadline = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(auth_deadline);
    let mut keepalive = tokio::time::interval(timing.ping_every);
    keepalive.tick().await; // consume immediate tick
    let mut watch_tick = tokio::time::interval(timing.watch_every);
    watch_tick.tick().await;
    let mut changes = ChangeWatch::new(timing.watch_every);
    let mut last_heard = tokio::time::Instant::now();
    let mut retry_now = false;

    let why: String = loop {
        tokio::select! {
            _ = shutdown_rx.changed() => break "Stopped.".into(),
            _ = &mut auth_deadline, if authed_at.is_none() => {
                break "The relay did not finish the sign-in.".into();
            }
            _ = &mut writer => break "The relay connection broke while sending.".into(),
            _ = keepalive.tick() => {
                let _ = control_tx.try_send(Message::Text("{\"__relay\":\"ping\"}".into()));
            }
            _ = watch_tick.tick() => {
                if let Some(reason) = changes.check() {
                    retry_now = true;
                    break format!("Reconnected because {reason}.");
                }
                if last_heard.elapsed() > timing.silence_limit {
                    retry_now = authed_at.is_some();
                    break format!(
                        "The relay did not answer for {} seconds.",
                        timing.silence_limit.as_secs()
                    );
                }
            }
            message = source.next() => {
                let message = match message {
                    Some(Ok(message)) => message,
                    Some(Err(_)) => break "The network dropped the relay connection.".into(),
                    None => break "The relay closed the connection.".into(),
                };
                last_heard = tokio::time::Instant::now();
                let frame = match message {
                    Message::Text(text) => Frame::Text(text.to_string()),
                    Message::Binary(data) => Frame::Binary(data.to_vec()),
                    Message::Close(close) => {
                        break match close.map(|c| u16::from(c.code)) {
                            Some(4001) => "The pairing was removed on the relay.".into(),
                            Some(4002) => "Another copy of SayDesk connected with the same code.".into(),
                            Some(4004) => "The relay refused the sign-in.".into(),
                            Some(4005) => "Too many messages in a minute, so the relay paused us.".into(),
                            _ => "The relay closed the connection.".to_string(),
                        };
                    }
                    _ => continue,
                };
                let size = match &frame {
                    Frame::Text(text) => text.len(),
                    Frame::Binary(data) => data.len(),
                };
                if size > MAX_RELAY_FRAME_BYTES {
                    break "The relay sent a message that is too large.".into();
                }
                if let Frame::Text(text) = &frame {
                    if let Some(control) = relay_control(text) {
                        match control.get("__relay").and_then(|v| v.as_str()) {
                            Some("challenge") => {
                                let nonce = control.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
                                let ts = now_ms();
                                let proof = auth_proof(pairing_code, "pc", ts, nonce);
                                let auth = json!({"type": "auth", "ts": ts, "proof": proof});
                                let _ = control_tx.try_send(Message::Text(auth.to_string().into()));
                            }
                            Some("authed") => {
                                authed_at = Some(tokio::time::Instant::now());
                                let _ = state_tx.send(RelayState::Connected);
                                let _ = problem_tx.send(String::new());
                                dispatcher.log_connection("relay_connected", "");
                            }
                            Some("peer_online") => {
                                // A new phone connection: start clean.
                                session = Some(open_session(true));
                                let _ = state_tx.send(RelayState::PeerOnline);
                                dispatcher.log_connection("phone_online", "through the relay");
                            }
                            Some("peer_status")
                                if control.get("online").and_then(|v| v.as_bool()) == Some(true) =>
                            {
                                if session.is_none() {
                                    session = Some(open_session(true));
                                }
                                let _ = state_tx.send(RelayState::PeerOnline);
                                dispatcher.log_connection("phone_online", "through the relay");
                            }
                            Some("peer_offline") => {
                                session = None;
                                let _ = state_tx.send(RelayState::PeerOffline);
                                dispatcher.log_connection("phone_offline", "left the relay");
                            }
                            _ => {} // queued/pong
                        }
                        continue;
                    }
                }
                let Some(since) = authed_at else {
                    break "The relay sent data before the sign-in.".into();
                };
                // Frames right after sign-in with no phone there are
                // the ones that waited for this PC. Later ones prove a
                // phone is there even if the relay said it left.
                let live = since.elapsed() > Duration::from_secs(5);
                let need_new = match &session {
                    None => true,
                    Some(s) => (live && !s.phone_here) || s.to_session.is_closed(),
                };
                if need_new {
                    session = Some(open_session(live));
                    if live {
                        let _ = state_tx.send(RelayState::PeerOnline);
                    }
                }
                let frame = match frame {
                    Frame::Text(text) => Frame::Text(inject_pairing_code(&text, pairing_code)),
                    binary => binary,
                };
                if let Some(s) = &session {
                    let _ = s.to_session.send(frame).await;
                }
            }
        }
    };
    // Ending the session does not stop a running command; its result
    // waits in the ledger for the phone's next connection.
    drop(session);
    drop(control_tx);
    if tokio::time::timeout(Duration::from_millis(500), &mut writer).await.is_err() {
        writer.abort();
    }
    RelayEnd { authed: authed_at.is_some(), why, retry_now }
}

/// Wake-poll relay collection: connect as pc WITHOUT registering
/// (depends on the main client having registered earlier, v1 §11),
/// collect queued frames through the same bridge session, report how
/// many phone frames were delivered. Overall cap 5 min.
pub async fn wake_poll_collect(
    dispatcher: Arc<Dispatcher>,
    relay_url: &str,
    pairing_code: &str,
    pc_name: &str,
) -> Result<usize, String> {
    let ws_url = relay_ws_url(relay_url, pairing_code);
    let (ws, _) = tokio::time::timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async(&ws_url),
    )
    .await
    .map_err(|_| "wake poll connect timed out".to_string())?
    .map_err(|e| format!("wake poll connect failed: {e}"))?;
    let (mut sink, mut source) = ws.split();
    let (in_tx, in_rx) = mpsc::channel::<Frame>(64);
    let (out_tx, mut out_rx) = mpsc::channel::<Frame>(crate::server::WIRE_CAPACITY);
    let session = tokio::spawn(run_session(
        in_rx,
        out_tx,
        dispatcher,
        SessionConfig {
            auth: SessionAuth::PhoneAway,
            pc_name: pc_name.to_string(),
            source: "phone",
            code: Some(pairing_code.to_string()),
            let_in: Default::default(),
        },
    ));

    let collector = crate::wake::PollCollector::default();
    let started = tokio::time::Instant::now();
    let mut last_frame = tokio::time::Instant::now();
    let mut authed = false;
    let mut delivered = 0usize;

    loop {
        let elapsed = started.elapsed();
        let since = last_frame.elapsed();
        let mut probe = collector.clone();
        probe.frames_delivered = delivered;
        if probe.should_stop(elapsed, since, authed) {
            break;
        }
        tokio::select! {
            Some(frame) = out_rx.recv() => {
                if authed {
                    let message = match frame {
                        Frame::Text(text) => Message::Text(text.into()),
                        Frame::Binary(data) => Message::Binary(data.into()),
                    };
                    let _ = sink.send(message).await;
                    last_frame = tokio::time::Instant::now();
                }
            }
            message = tokio::time::timeout(Duration::from_millis(250), source.next()) => {
                let Ok(Some(Ok(Message::Text(text)))) = message else { continue };
                let text = text.to_string();
                if text.len() > MAX_RELAY_FRAME_BYTES {
                    break;
                }
                if let Some(control) = relay_control(&text) {
                    match control.get("__relay").and_then(|v| v.as_str()) {
                        Some("challenge") => {
                            let nonce = control.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
                            let ts = now_ms();
                            let proof = auth_proof(pairing_code, "pc", ts, nonce);
                            let auth = json!({"type": "auth", "ts": ts, "proof": proof});
                            let _ = sink.send(Message::Text(auth.to_string().into())).await;
                        }
                        Some("authed") => {
                            authed = true;
                            last_frame = tokio::time::Instant::now();
                        }
                        _ => {}
                    }
                    continue;
                }
                if authed {
                    delivered += 1;
                    last_frame = tokio::time::Instant::now();
                    let frame = inject_pairing_code(&text, pairing_code);
                    let _ = in_tx.send(Frame::Text(frame)).await;
                }
            }
        }
    }
    drop(in_tx);
    session.abort();
    let _ = sink.close().await;
    Ok(delivered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivation_shapes() {
        let code = "ABCDEFGHJKLMNPQRSTUV";
        assert_eq!(room_id(code).len(), 32);
        assert_eq!(verifier(code).len(), 64);
        assert_eq!(auth_proof(code, "pc", 123, "abc").len(), 64);
        // Trimmed code derives identically.
        assert_eq!(room_id("  ABCDEFGHJKLMNPQRSTUV  "), room_id(code));
        // Different code, different room.
        assert_ne!(room_id(code), room_id("ABCDEFGHJKLMNPQRSTUW"));
    }

    #[test]
    fn derivation_known_vector() {
        // Vectors cross-checked with node + C# in the phone app tests
        // (phone-app/test/relay_connection_test.dart).
        let code = "test-pairing-code-0123456789abcdef";
        assert_eq!(room_id(code), "b7bdaf6d9a8f61bf8be48b19d57f0f03");
        assert_eq!(
            verifier(code),
            "d586acae01a2baff81342df2be3c99e68f7c1fd817b3944272cdd73831f49276"
        );
    }

    #[test]
    fn control_and_injection() {
        assert!(relay_control("{\"__relay\":\"pong\",\"ts\":1}").is_some());
        assert!(relay_control("{\"type\":\"command\"}").is_none());
        let hello = r#"{"type":"hello","app":"remote-pc-agent","role":"phone","version":"1.0.0","via":"relay"}"#;
        let injected = inject_pairing_code(hello, "CODE123");
        assert!(injected.contains("\"pairingCode\":\"CODE123\""));
        let with_code = r#"{"type":"hello","pairingCode":"KEEP"}"#;
        assert_eq!(inject_pairing_code(with_code, "OTHER"), with_code);
    }

    #[test]
    fn ws_url_building() {
        assert!(relay_ws_url("https://x.workers.dev", "CODE")
            .starts_with("wss://x.workers.dev/agent?room="));
        assert!(relay_ws_url("x.workers.dev", "CODE").starts_with("wss://"));
    }
}
