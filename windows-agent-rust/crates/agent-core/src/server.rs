//! Direct LAN server (WS + legacy HTTP on one port, default 8765) and
//! the shared phone-session core also used by the relay bridge.
//!
//! Per-session: command/action/legacy work runs one at a time in
//! arrival order; hello/ping/status/confirm/brain_answer/stream/stop
//! bypass the queue. Status is polled every 3 s and pushed only on
//! change. Outbound hub broadcasts (confirm, brain_progress,
//! brain_question, ...) go to sessions verbatim — no type whitelist.

use crate::catalog;
use crate::delivery::Begin;
use crate::dispatcher::Dispatcher;
use crate::files;
use crate::protocol::*;
use crate::secure::{self, Opener, Sealer};
use crate::stream::{AdaptiveStream, StreamParams};
use crate::video::{encode_frame, video_message, RateControl, VideoEvent, VideoWanted};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

/// Frames that may wait for one phone. Results always fit because
/// live screen frames stop at `MAX_WAITING_FOR_STREAM`.
const OUTBOUND_CAPACITY: usize = 512;
/// Frames already handed to the network writer. Small, so a slow
/// network shows up as waiting frames instead of a hidden backlog.
pub const WIRE_CAPACITY: usize = 2;
/// A live screen frame is skipped while this many frames still wait:
/// an old picture is worthless, a lost result is not.
const MAX_WAITING_FOR_STREAM: usize = 3;
/// Server ping interval, and how long a silent phone counts as alive.
const LAN_PING_EVERY: Duration = Duration::from_secs(20);
const LAN_SILENCE_LIMIT: Duration = Duration::from_secs(60);

/// Wait for room instead of dropping the frame. Only a dead or stuck
/// connection gives up, and the ledger still holds the result then.
async fn deliver(to: &mpsc::Sender<Frame>, frame: String) {
    let _ = tokio::time::timeout(Duration::from_secs(20), to.send(Frame::Text(frame))).await;
}

fn hello_reply(dispatcher: &Dispatcher, pc_name: &str, state: PcState, encrypted: bool) -> String {
    let mut reply: Value =
        serde_json::from_str(&hello_ack(pc_name, state)).unwrap_or_else(|_| json!({}));
    // The phone resends unanswered commands only to a PC that knows ids.
    reply["acks"] = json!(true);
    reply["secure"] = json!(1);
    reply["kx"] = json!(1);
    // It can answer in Bangla (words.rs), and change that on the way.
    reply["words"] = json!(1);
    // The router can give this PC a new address; the phone saves it.
    let port = dispatcher.lan_port();
    if let (true, Some(host)) = (port != 0, lan_ipv4()) {
        reply["lanHost"] = json!(host);
        reply["lanPort"] = json!(port);
        // With this the phone can wake the PC at home.
        if let Some(mac) = lan_mac() {
            reply["lanMac"] = json!(mac);
        }
    }
    // A phone paired on Wi-Fi learns the way in from outside too.
    if let (true, Some(url)) = (encrypted, dispatcher.relay_url()) {
        reply["relayUrl"] = json!(url);
    }
    reply.to_string()
}

fn reads_bangla(message: Option<&serde_json::Map<String, Value>>) -> bool {
    message.and_then(|m| m.get("lang")).and_then(Value::as_str) == Some("bn")
}

#[derive(Clone)]
pub enum SessionAuth {
    /// Pairing code required in hello (fixed-time compare).
    RequireCode(String),
    /// Relay bridge: already authenticated by relay proof.
    PreAuthenticated,
    /// Relay frames that waited for this PC while no phone is there:
    /// commands run, but nobody can be asked a question.
    PhoneAway,
    /// Console loopback with no token.
    NoToken,
}

pub struct SessionConfig {
    pub auth: SessionAuth,
    pub pc_name: String,
    pub source: &'static str,
    /// Pairing code, for the encrypted link.
    pub code: Option<String>,
    /// Turns true when the phone has proved it knows the code. Until
    /// then the reader takes only short messages.
    pub let_in: Arc<AtomicBool>,
}

const NEEDS_NEW_PHONE_APP: &str =
    "This PC only accepts the encrypted connection now. Update SayDesk on the phone.";

/// Move frames to the network, encrypted once the link is secure. The
/// lock is held while sending so `secure_ready` and the first
/// encrypted frame can never swap places.
async fn forward(
    mut from: mpsc::Receiver<Frame>,
    wire: mpsc::Sender<Frame>,
    sealer: Arc<tokio::sync::Mutex<Option<Sealer>>>,
    bangla: Arc<AtomicBool>,
) {
    loop {
        let frame = tokio::select! {
            _ = wire.closed() => break,
            frame = from.recv() => match frame {
                Some(frame) => frame,
                None => break,
            },
        };
        let frame = match frame {
            Frame::Text(text) if bangla.load(Ordering::Relaxed) => {
                Frame::Text(crate::words::for_phone(text))
            }
            other => other,
        };
        let mut sealer = sealer.lock().await;
        let frame = match sealer.as_mut() {
            Some(sealer) => sealer.seal(&frame),
            None => frame,
        };
        if wire.send(frame).await.is_err() {
            break;
        }
    }
}

/// Run one phone session over text-frame channels until inbound closes
/// or auth fails. Outbound frames are JSON text, v1 shapes. Returns
/// true when it ended because of a wrong pairing code.
pub async fn run_session(
    mut inbound: mpsc::Receiver<Frame>,
    wire: mpsc::Sender<Frame>,
    dispatcher: Arc<Dispatcher>,
    config: SessionConfig,
) -> bool {
    let mut wrong_code = false;
    let session_id = NEXT_SESSION_ID.fetch_add(1, Ordering::SeqCst);
    // Register with the confirm hub only once authenticated (below,
    // or immediately for the pre-authenticated relay bridge): an
    // unauthenticated LAN client must not receive confirm prompts,
    // brain questions, or count as a present phone.
    let (outbound, waiting) = mpsc::channel::<Frame>(OUTBOUND_CAPACITY);
    let sealer = Arc::new(tokio::sync::Mutex::new(None::<Sealer>));
    // The language the phone is set to.
    let bangla = Arc::new(AtomicBool::new(false));
    let forwarder =
        tokio::spawn(forward(waiting, wire.clone(), sealer.clone(), bangla.clone()));
    let mut opener: Option<Opener> = None;
    let send = |frame: String| {
        let _ = outbound.try_send(Frame::Text(frame));
    };

    // With an encrypting phone paired, being let in by the relay is not
    // enough: the first frame that decrypts is the proof.
    let secure_only = dispatcher.secure_only();
    let mut authed = !secure_only
        && matches!(config.auth, SessionAuth::PreAuthenticated | SessionAuth::PhoneAway);
    if authed && matches!(config.auth, SessionAuth::PreAuthenticated) {
        if let Some(hub) = dispatcher.hub() {
            hub.register_session(session_id, outbound.clone());
        }
        // Pre-authenticated bridge socket gets status immediately (v1).
        send(status_msg(&config.pc_name, dispatcher.platform().pc_state(), None));
    }
    let auth_deadline = tokio::time::sleep(Duration::from_secs(30));
    tokio::pin!(auth_deadline);

    // Sequential work queue.
    let (job_tx, mut job_rx) = mpsc::channel::<QueuedJob>(64);
    let session_over = Arc::new(AtomicBool::new(false));
    {
        let dispatcher = dispatcher.clone();
        let outbound = outbound.clone();
        let pc_name = config.pc_name.clone();
        let source = config.source;
        let session_over = session_over.clone();
        // Not tied to the connection: a dropped phone must not kill
        // the command it asked for. The task ends by itself when the
        // session closes the queue and the last job is done.
        tokio::spawn(async move {
            while let Some(QueuedJob { job, ledger_id, stop_epoch }) = job_rx.recv().await {
                let turn = dispatcher.job_lock().lock().await;
                let skipped = if job.is_stop() {
                    None
                } else if stop_epoch != dispatcher.stop_epoch() {
                    Some("Stopped before it started.")
                } else if session_over.load(Ordering::SeqCst) && job.is_pointer() {
                    // The screen may have changed since that tap.
                    Some("The connection dropped, so this tap was not done.")
                } else {
                    None
                };
                let outcome = match skipped {
                    Some(why) => JobOutcome {
                        frames: vec![phone_frame(&CommandResult::err(
                            &job.id(), None, "cancelled", why, None,
                        ))],
                        synthetic_state: None,
                    },
                    None => run_job(&dispatcher, job, source).await,
                };
                drop(turn);
                dispatcher.persist_usage();
                let targets = match &ledger_id {
                    Some(id) => dispatcher.ledger().finish(id, &outcome.frames),
                    None => vec![outbound.clone()],
                };
                if targets.is_empty() {
                    dispatcher.log_connection(
                        "result_kept",
                        "Phone was away when a command finished; it gets the result when it asks again.",
                    );
                }
                for target in &targets {
                    for frame in &outcome.frames {
                        deliver(target, frame.clone()).await;
                    }
                    if let Some(state) = outcome.synthetic_state {
                        deliver(target, status_msg(&pc_name, state, None)).await;
                    }
                }
            }
        });
    }
    // Queue one job, or say plainly that the queue is full.
    let queue = |job: Job, ledger_id: Option<String>| {
        let id = job.id();
        let queued = QueuedJob {
            job,
            ledger_id: ledger_id.clone(),
            stop_epoch: dispatcher.stop_epoch(),
        };
        if job_tx.try_send(queued).is_err() {
            let result = phone_frame(&CommandResult::err(
                &id, None, "busy",
                "Too many commands are waiting. Press Stop, then try again.", None,
            ));
            if let Some(id) = ledger_id {
                dispatcher.ledger().finish(&id, std::slice::from_ref(&result));
            }
            send(result);
        }
    };

    // Status poller: push only on change.
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let poller = {
        let dispatcher = dispatcher.clone();
        let outbound = outbound.clone();
        let pc_name = config.pc_name.clone();
        tokio::spawn(async move {
            let mut last: Option<PcState> = None;
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => break,
                    _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                }
                if *stop_rx.borrow() {
                    break;
                }
                let state = dispatcher.platform().pc_state();
                if last != Some(state) {
                    if last.is_some() {
                        let _ = outbound.try_send(Frame::Text(status_msg(&pc_name, state, None)));
                    }
                    last = Some(state);
                }
            }
        })
    };

    let mut stream_task: Option<tokio::task::JoinHandle<()>> = None;
    let close = false;
    // Voice: one session per connection; fps drops while active so
    // mic+reply+live-screen stays under the relay 1800 msg/min cap.
    let (voice_active_tx, voice_active_rx) = watch::channel(false);
    let mut voice_session: Option<u32> = None;
    let (voice_audio_tx, mut voice_audio_rx) =
        mpsc::channel::<crate::voice::VoiceFrame>(256);
    let voice_worker = {
        let dispatcher = dispatcher.clone();
        tokio::spawn(async move {
            while let Some(frame) = voice_audio_rx.recv().await {
                if let Some(handler) = dispatcher.live_voice() {
                    handler
                        .audio(frame.session_id, frame.sequence, frame.end_of_turn, frame.pcm)
                        .await;
                }
            }
        })
    };

    while !close {
        let incoming = tokio::select! {
            _ = &mut auth_deadline, if !authed && !matches!(config.auth, SessionAuth::PreAuthenticated | SessionAuth::PhoneAway) => {
                break; // unauthenticated deadline 30 s
            }
            frame = inbound.recv() => match frame {
                Some(frame) => frame,
                None => break,
            }
        };
        let incoming = match incoming {
            Frame::Binary(data) if data.starts_with(secure::MAGIC) => {
                match opener.as_mut().and_then(|o| o.open(&data)) {
                    Some(frame) => {
                        if !authed {
                            authed = true;
                            config.let_in.store(true, Ordering::SeqCst);
                            if let Some(hub) = dispatcher.hub() {
                                if !matches!(config.auth, SessionAuth::PhoneAway) {
                                    hub.register_session(session_id, outbound.clone());
                                }
                            }
                        }
                        dispatcher.remember_secure_phone();
                        frame
                    }
                    None if opener.is_some() && !authed => {
                        // Keys never matched: the codes are different.
                        wrong_code = true;
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        let _ = wire.send(Frame::Text(auth_error("Pairing code is wrong."))).await;
                        dispatcher.log_connection("phone_refused", "A phone used a wrong pairing code.");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        break;
                    }
                    None => {
                        // This PC restarted or reconnected, so the
                        // phone's keys are old. Ask for new ones.
                        let _ = wire
                            .send(Frame::Text(json!({"type": "secure_restart"}).to_string()))
                            .await;
                        continue;
                    }
                }
            }
            Frame::Text(text) if text.starts_with("{\"type\":\"secure_hello\"") => {
                let hello: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let Some(code) = &config.code else { continue };
                if let Some((ready, new_sealer, new_opener)) = secure::accept(code, &hello) {
                    let mut sealer = sealer.lock().await;
                    if wire.send(Frame::Text(ready)).await.is_err() {
                        break;
                    }
                    *sealer = Some(new_sealer);
                    opener = Some(new_opener);
                }
                continue;
            }
            Frame::Text(text) if secure_only || opener.is_some() => {
                // Only a command saved for a sleeping PC may come
                // outside the link, and it carries its own encryption.
                let saved = serde_json::from_str::<Value>(&text).ok().and_then(|v| {
                    let sealed = v.get("sealed")?.as_str()?;
                    let now = chrono::Utc::now().timestamp_millis();
                    secure::open_saved_command(config.code.as_deref()?, sealed, now)
                });
                match saved {
                    Some(command) => {
                        let id = command.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let text = command.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        let command = json!({"type": "command", "id": id, "text": text, "needAck": true});
                        let obj = command.as_object().cloned().unwrap_or_default();
                        if let Some(ledger_id) = accept(&dispatcher, Some(&obj), &outbound) {
                            queue(Job::Command(obj), ledger_id);
                        }
                    }
                    None if !text.contains("\"sealed\"") => {
                        // `secure` tells a new phone app to encrypt; an
                        // older one shows the message.
                        let refusal = json!({"type": "auth_error", "secure": 1,
                                             "message": NEEDS_NEW_PHONE_APP});
                        let _ = wire.send(Frame::Text(refusal.to_string())).await;
                    }
                    None => dispatcher.log_connection("saved_command_refused", "Too old or not from this phone."),
                }
                continue;
            }
            other => other,
        };
        let frame = match incoming {
                Frame::Text(f) => f,
                Frame::Binary(data) => {
                    // Voice mic audio; unknown/malformed binary and
                    // frames for a stale session safe-drop (old-client
                    // compatible). Binary before auth also drops.
                    if authed && data.starts_with(files::MAGIC) {
                        if let Some((id, offset, bytes)) = files::read_piece(&data) {
                            if let Some(answer) = dispatcher.files().take(id, offset, bytes) {
                                file_news(&dispatcher, &answer);
                                deliver(&outbound, answer.to_string()).await;
                            }
                        }
                    } else if authed {
                        if let Some(vf) = crate::voice::VoiceFrame::decode(&data) {
                            if vf.kind == crate::voice::KIND_MIC
                                && Some(vf.session_id) == voice_session
                            {
                                let _ = voice_audio_tx.try_send(vf);
                            }
                        }
                    }
                    continue;
                }
        };
        if frame.len() > MAX_WS_MESSAGE_BYTES {
            send(json!({"ok": false, "error": "too_large",
                        "message": "Message too large."}).to_string());
            break;
        }
        let parsed: Option<Value> = serde_json::from_str(&frame).ok();
        let obj = parsed.as_ref().and_then(|v| v.as_object());
        let msg_type = obj.and_then(|o| o.get("type")).and_then(|t| t.as_str());

        match msg_type {
            Some("hello") => {
                if !authed {
                    let code = obj.and_then(|o| {
                        o.get("pairingCode")
                            .or_else(|| o.get("token"))
                            .or_else(|| o.get("code"))
                            .and_then(|v| v.as_str())
                    });
                    let ok = match &config.auth {
                        SessionAuth::NoToken => true,
                        SessionAuth::PreAuthenticated | SessionAuth::PhoneAway => true,
                        SessionAuth::RequireCode(expected) => {
                            code.is_some_and(|c| fixed_time_eq(c, expected))
                        }
                    };
                    if !ok {
                        wrong_code = true;
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        send(auth_error("Pairing code is wrong."));
                        dispatcher.log_connection(
                            "phone_refused",
                            "A phone on this Wi-Fi used a wrong pairing code.",
                        );
                        // Let the answer reach the phone before closing.
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        break; // one attempt per socket
                    }
                    authed = true;
                    config.let_in.store(true, Ordering::SeqCst);
                    if let Some(hub) = dispatcher.hub() {
                        hub.register_session(session_id, outbound.clone());
                    }
                }
                bangla.store(reads_bangla(obj), Ordering::Relaxed);
                if let (Some(hello), true) = (obj, opener.is_some()) {
                    dispatcher.phones().arrived(session_id, hello, outbound.clone());
                }
                let state = dispatcher.platform().pc_state();
                send(hello_reply(&dispatcher, &config.pc_name, state, opener.is_some()));
                send(status_msg(&config.pc_name, state, None));
                // Files that waited for the phone.
                if dispatcher.gui_permission_enabled("files") && !matches!(config.auth, SessionAuth::PhoneAway) {
                    for offer in dispatcher.files().open_offers() {
                        send(offer.to_string());
                    }
                }
            }
            Some(_) if !authed => {
                send(auth_error("Pairing required. Send hello first."));
                // Socket stays open until deadline/close (v1).
            }
            None if !authed => {
                send(json!({"ok": false, "error": "unauthorized",
                            "message": "Pairing required."}).to_string());
            }
            Some("language") => bangla.store(reads_bangla(obj), Ordering::Relaxed),
            Some("ping") => {
                let id = obj.and_then(|o| o.get("id")).and_then(|v| v.as_str());
                send(pong(id));
            }
            Some("status_request") => {
                let id = obj.and_then(|o| o.get("id")).and_then(|v| v.as_str());
                send(status_msg(&config.pc_name, dispatcher.platform().pc_state(), id));
            }
            Some("confirm_result") | Some("routine_result") => {
                if let (Some(hub), Some(o)) = (dispatcher.hub(), obj) {
                    if let Some(id) = o.get("id").and_then(|v| v.as_str()) {
                        let approved = o.get("approved").and_then(|v| v.as_bool()).unwrap_or(false);
                        hub.resolve(id, approved);
                    }
                }
            }
            Some("brain_answer") => {
                // Brain clarification reply; first answer wins, an
                // unknown/stale id resolves nothing (hub returns false).
                if let (Some(hub), Some(o)) = (dispatcher.hub(), obj) {
                    if let (Some(id), Some(answer)) = (
                        o.get("id").and_then(|v| v.as_str()),
                        o.get("answer").and_then(|v| v.as_str()),
                    ) {
                        hub.resolve_text(id, answer);
                    }
                }
            }
            Some("stream") | Some("stream_start") | Some("stream_stop") => {
                let params = stream_params(msg_type.unwrap(), obj);
                if let Some(task) = stream_task.take() {
                    task.abort();
                }
                if params.enabled {
                    let video = obj
                        .filter(|o| o.get("video").and_then(|v| v.as_str()) == Some("h264"))
                        .map(|o| {
                            let number = |key| o.get(key).and_then(|v| v.as_i64());
                            VideoWanted::clamped(number("fps"), number("maxWidth").or(number("width")))
                        });
                    stream_task = Some(spawn_stream(
                        dispatcher.clone(),
                        outbound.clone(),
                        config.pc_name.clone(),
                        params,
                        video,
                        voice_active_rx.clone(),
                    ));
                }
            }
            Some("action") => {
                let action = obj
                    .and_then(|o| o.get("action"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let Some(ledger_id) = accept(&dispatcher, obj, &outbound) else { continue };
                if action == "stop" {
                    if let Some(task) = stream_task.take() {
                        task.abort();
                    }
                    queue(Job::Action(obj.cloned().unwrap_or_default()), ledger_id);
                    // Stop bypasses the queue in v1; run it inline too.
                    dispatcher.stop_current();
                } else if is_volume_action(&action) && dispatcher.brain_control().is_running() {
                    // Volume does not touch what the AI is doing, so it
                    // must not wait behind a long task.
                    let dispatcher = dispatcher.clone();
                    let outbound = outbound.clone();
                    let obj = obj.cloned().unwrap_or_default();
                    let source = config.source;
                    tokio::spawn(async move {
                        let outcome = run_action(&dispatcher, &obj, source).await;
                        if let Some(id) = &ledger_id {
                            dispatcher.ledger().finish(id, &outcome.frames);
                        }
                        for frame in outcome.frames {
                            deliver(&outbound, frame).await;
                        }
                    });
                } else {
                    // Only kill the live stream when the action will
                    // really run: an unconfirmed lock/sleep still has
                    // to pass the confirm gate, and a "no" there must
                    // not leave the phone with a dead stream.
                    let confirmed = obj
                        .and_then(|o| o.get("confirmed"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if confirmed && matches!(action.as_str(), "sleep" | "lock") {
                        if let Some(task) = stream_task.take() {
                            task.abort();
                        }
                    }
                    queue(Job::Action(obj.cloned().unwrap_or_default()), ledger_id);
                }
            }
            Some("voice_start") => {
                let Some(session_id) = obj
                    .and_then(|o| o.get("sessionId"))
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|id| *id != 0) else {
                    send(json!({"type":"voice_error", "sessionId":0,
                        "message":"Choose a valid voice session."}).to_string());
                    continue;
                };
                // Second voice_start replaces the first.
                if let (Some(old), Some(handler)) = (voice_session.take(), dispatcher.live_voice()) {
                    tokio::spawn(async move { handler.stop(old).await });
                }
                match dispatcher.live_voice() {
                    None => {
                        send(json!({
                            "type": "voice_error", "sessionId": session_id,
                            "message": "Voice is not set up on the PC yet. Connect Gemini in the PC app, then try again.",
                        }).to_string());
                    }
                    Some(handler) => {
                        // Live voice is a cloud session (Gemini):
                        // private mode blocks it honestly, first use
                        // asks the one-time screen/voice consent on
                        // the phone, and the session counts for today.
                        if dispatcher.private_mode() {
                            send(json!({
                                "type": "voice_error", "sessionId": session_id,
                                "message": crate::dispatcher::PRIVATE_MODE_MESSAGE,
                            }).to_string());
                            continue;
                        }
                        voice_session = Some(session_id);
                        let _ = voice_active_tx.send(true);
                        let start = crate::voice::VoiceStart {
                            session_id,
                            format: obj.and_then(|o| o.get("format"))
                                .and_then(|v| v.as_str()).unwrap_or("pcm_s16le").to_string(),
                            sample_rate: obj.and_then(|o| o.get("sampleRate"))
                                .and_then(|v| v.as_u64()).unwrap_or(16000) as u32,
                            channels: obj.and_then(|o| o.get("channels"))
                                .and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                            chunk_ms: obj.and_then(|o| o.get("chunkMs"))
                                .and_then(|v| v.as_u64()).unwrap_or(40) as u32,
                            quiet: obj.and_then(|o| o.get("quiet"))
                                .and_then(|v| v.as_bool()).unwrap_or(false),
                        };
                        let sink = crate::voice::VoiceSink::new(outbound.clone(), session_id);
                        let dispatcher = dispatcher.clone();
                        // No consent confirm here: pressing Talk on
                        // the phone is the user's own action, and a
                        // confirm frame before voice_ready would
                        // break the voice protocol. The one-time
                        // consent is asked in the PC app (live voice
                        // + first cloud screen share) and stored.
                        tokio::spawn(async move {
                            dispatcher.record_live_session_started();
                            dispatcher.persist_usage();
                            if let Err(err) = handler.start(start, sink.clone()).await {
                                sink.error(&err.user_message());
                            }
                        });
                    }
                }
            }
            // Ignore delayed controls from the previous conversation.
            // Older phones that omit the id still control their current session.
            Some("voice_interrupt" | "voice_stop")
                if obj.and_then(|o| o.get("sessionId")).is_some_and(|id|
                    id.as_u64() != voice_session.map(u64::from)) => continue,
            Some("voice_interrupt") => {
                if let (Some(sid), Some(handler)) = (voice_session, dispatcher.live_voice()) {
                    // Phone already flushed locally; cover in-flight audio.
                    send(json!({"type": "voice_flush", "sessionId": sid}).to_string());
                    tokio::spawn(async move { handler.interrupt(sid).await });
                }
            }
            Some("voice_stop") => {
                if let Some(sid) = voice_session.take() {
                    let _ = voice_active_tx.send(false);
                    if let Some(handler) = dispatcher.live_voice() {
                        tokio::spawn(async move { handler.stop(sid).await });
                    }
                }
            }
            Some("command") => {
                // A new instruction while a brain task runs changes
                // that task now; it must not wait in the job queue
                // behind the task it is meant to redirect.
                let text = obj
                    .and_then(|o| o.get("text"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                // A resend is answered here and never reaches the task
                // below as a "new instruction".
                let Some(ledger_id) = accept(&dispatcher, obj, &outbound) else { continue };
                if dispatcher.redirect_if_running(&text) {
                    let id = obj
                        .and_then(|o| o.get("id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let result = CommandResult::ok(
                        &id, "brain",
                        format!("OK, changing to: {}", text.trim()),
                        Some(json!({"redirected": true})),
                    );
                    let frame = phone_frame(&result);
                    if let Some(id) = &ledger_id {
                        dispatcher.ledger().finish(id, std::slice::from_ref(&frame));
                    }
                    send(frame);
                } else {
                    queue(Job::Command(obj.cloned().unwrap_or_default()), ledger_id);
                }
            }
            Some(kind @ ("file_put" | "file_get" | "file_got" | "file_cancel")) => {
                let Some(o) = obj else { continue };
                let id = o.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                if !dispatcher.gui_permission_enabled("files") {
                    send(json!({"type": "file_failed", "id": id,
                        "message": "Sending files is turned off in SayDesk on the PC."}).to_string());
                    continue;
                }
                match kind {
                    "file_put" => {
                        send(dispatcher.files().put(o).to_string());
                        if let Some(answer) = dispatcher.files().finish_if_empty(id) {
                            file_news(&dispatcher, &answer);
                            send(answer.to_string());
                        }
                    }
                    "file_get" => {
                        let offset = o.get("offset").and_then(|v| v.as_u64()).unwrap_or(0);
                        let (dispatcher, outbound) = (dispatcher.clone(), outbound.clone());
                        tokio::spawn(async move {
                            let read = tokio::task::spawn_blocking(move || dispatcher.files().get(id, offset));
                            let frame = match read.await {
                                Ok(Ok(piece)) => Frame::Binary(piece),
                                Ok(Err(answer)) => Frame::Text(answer.to_string()),
                                Err(_) => return,
                            };
                            let _ = tokio::time::timeout(Duration::from_secs(20), outbound.send(frame)).await;
                        });
                    }
                    "file_got" => dispatcher.files().got(id),
                    _ => dispatcher.files().cancel(id),
                }
            }
            Some("clipboard") => {
                let text = obj.and_then(|o| o.get("text")).and_then(|v| v.as_str()).unwrap_or("");
                if dispatcher.settings().clipboard_sync && dispatcher.clipboard().from_phone(text) {
                    let mut params = Map::new();
                    params.insert("text".into(), json!(text));
                    let dispatcher = dispatcher.clone();
                    tokio::spawn(async move {
                        let stop = crate::platform::CancelToken::new();
                        let _ = dispatcher.platform().execute("clipboard_set", &params, stop).await;
                    });
                }
            }
            Some("settings_request") => {
                send(json!({
                    "type": "settings",
                    "settings": dispatcher.settings_json(),
                }).to_string());
            }
            Some("settings_update") => {
                let update = obj
                    .and_then(|o| o.get("settings"))
                    .and_then(|v| v.as_object())
                    .cloned()
                    .unwrap_or_default();
                let settings = dispatcher.apply_settings_update(&update);
                send(json!({"type": "settings", "settings": settings}).to_string());
            }
            Some("brain_pause") => {
                dispatcher.brain_control().pause();
            }
            Some("brain_resume") => {
                dispatcher.brain_control().resume();
            }
            Some("brain_redirect") => {
                let goal = obj
                    .and_then(|o| o.get("goal"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !goal.is_empty() && !dispatcher.redirect_if_running(&goal) {
                    // Nothing running to redirect: run it as a new
                    // phone command instead of dropping it.
                    let id = obj
                        .and_then(|o| o.get("id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    queue(
                        Job::Command(
                            json!({"id": id, "text": goal})
                                .as_object()
                                .cloned()
                                .unwrap_or_default(),
                        ),
                        None,
                    );
                }
            }
            Some(other) => {
                let id = obj
                    .and_then(|o| o.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let result = CommandResult::err(
                    &id, None, "unknown_type",
                    format!("Unknown message type '{other}'."),
                    None,
                );
                send(phone_frame(&result));
            }
            None => {
                // Legacy untyped structured/free-text request.
                queue(Job::Legacy(frame.clone()), None);
            }
        }
    }

    if let Some(task) = stream_task.take() {
        task.abort();
    }
    if let (Some(sid), Some(handler)) = (voice_session.take(), dispatcher.live_voice()) {
        tokio::spawn(async move { handler.stop(sid).await });
    }
    voice_worker.abort();
    let _ = stop_tx.send(true);
    poller.abort();
    session_over.store(true, Ordering::SeqCst);
    drop(job_tx);
    if let Some(hub) = dispatcher.hub() {
        hub.unregister_session(session_id);
    }
    dispatcher.phones().left(session_id);
    if opener.is_some() {
        // The phone's next connection has new keys, so nothing more can
        // be read on this one. Results wait in the ledger instead.
        tokio::time::sleep(Duration::from_millis(50)).await;
        forwarder.abort();
    }
    wrong_code
}

/// Who may knock on the Wi-Fi port. A device that keeps giving wrong
/// codes has to wait, and nobody can open connections without end.
#[derive(Default)]
struct Door {
    wrong: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    inside: Mutex<HashMap<IpAddr, usize>>,
}

/// One open connection; gives its place back when dropped.
struct Place {
    door: Arc<Door>,
    who: IpAddr,
    _seat: tokio::sync::OwnedSemaphorePermit,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut inside = self.door.inside.lock().unwrap();
        if let Some(count) = inside.get_mut(&self.who) {
            *count -= 1;
            if *count == 0 {
                inside.remove(&self.who);
            }
        }
    }
}

const WRONG_CODES_ALLOWED: u32 = 10;
const WAIT_AFTER_WRONG_CODES: Duration = Duration::from_secs(60);
const MAX_OPEN_CONNECTIONS: usize = 48;
/// A phone needs one, and a few more while it changes networks.
const MAX_FROM_ONE_DEVICE: usize = 12;
/// A hello is a few hundred bytes.
const MAX_BEFORE_PAIRING: usize = 16 * 1024;
/// For a whole HTTP request, headers and body.
const HTTP_REQUEST_LIMIT: Duration = Duration::from_secs(15);

impl Door {
    fn enter(
        self: &Arc<Self>,
        who: IpAddr,
        seats: &Arc<tokio::sync::Semaphore>,
    ) -> Option<Place> {
        let _seat = seats.clone().try_acquire_owned().ok()?;
        let mut inside = self.inside.lock().unwrap();
        let count = inside.entry(who).or_insert(0);
        if *count >= MAX_FROM_ONE_DEVICE {
            return None;
        }
        *count += 1;
        Some(Place { door: self.clone(), who, _seat })
    }
    fn must_wait(&self, who: IpAddr) -> bool {
        let mut wrong = self.wrong.lock().unwrap();
        wrong.retain(|_, (_, last)| last.elapsed() < WAIT_AFTER_WRONG_CODES);
        wrong.get(&who).is_some_and(|(times, _)| *times >= WRONG_CODES_ALLOWED)
    }
    fn wrong_code(&self, who: IpAddr) {
        let mut wrong = self.wrong.lock().unwrap();
        let entry = wrong.entry(who).or_insert((0, Instant::now()));
        *entry = (entry.0 + 1, Instant::now());
    }
}

/// Phone result frame: protocol whitelist plus the parity keys
/// (help catalog, usage counters) the phone renders. Values come
/// from the handler's own data; nothing else is forwarded.
fn phone_frame(result: &CommandResult) -> String {
    let mut obj: Value =
        serde_json::from_str(&result.to_phone_result()).unwrap_or_else(|_| json!({}));
    if let (Some(map), Some(data)) = (
        obj.as_object_mut(),
        result.data.as_ref().and_then(|d| d.as_object()),
    ) {
        for key in ["commands", "commandsToday", "liveSessionsToday", "date",
                    "redirected", "shown", "annotation"] {
            if let Some(v) = data.get(key) {
                map.insert(key.into(), v.clone());
            }
        }
    }
    obj.to_string()
}

/// Tell the user at the PC that a file from the phone is there.
fn file_news(dispatcher: &Dispatcher, answer: &Value) {
    if answer["type"] == "file_saved" {
        let word = |key: &str| answer[key].as_str().unwrap_or_default().to_string();
        dispatcher.tell("file_from_phone", &format!("{} from your phone is in {}.", word("name"), word("folder")));
    }
}

enum Job {
    Command(Map<String, Value>),
    Action(Map<String, Value>),
    Legacy(String),
}

impl Job {
    fn id(&self) -> String {
        match self {
            Job::Command(obj) | Job::Action(obj) => {
                obj.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string()
            }
            Job::Legacy(_) => String::new(),
        }
    }
    fn action(&self) -> &str {
        match self {
            Job::Action(obj) => obj.get("action").and_then(|v| v.as_str()).unwrap_or(""),
            _ => "",
        }
    }
    fn is_stop(&self) -> bool {
        self.action() == "stop"
    }
    /// Aimed at what the phone's picture showed at that moment.
    fn is_pointer(&self) -> bool {
        matches!(
            self.action(),
            "click" | "double_click" | "scroll" | "drag" | "type_text" | "key_press"
        )
    }
}

struct QueuedJob {
    job: Job,
    /// Set when the phone asked for an ack and may resend this id.
    ledger_id: Option<String>,
    stop_epoch: u64,
}

fn is_volume_action(action: &str) -> bool {
    matches!(
        action,
        "volume_up" | "volume_down" | "volume_mute" | "mute" | "volume_unmute" | "unmute"
    )
}

/// Ack a command and look its id up. `None` = already handled (it is
/// running, or its result was just sent again). `Some(id)` = run it.
fn accept(
    dispatcher: &Dispatcher,
    obj: Option<&Map<String, Value>>,
    outbound: &mpsc::Sender<Frame>,
) -> Option<Option<String>> {
    let wants_ack = obj
        .and_then(|o| o.get("needAck"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let id = obj
        .and_then(|o| o.get("id"))
        .and_then(|v| v.as_str())
        .filter(|id| wants_ack && !id.is_empty() && id.len() <= 64);
    let Some(id) = id else { return Some(None) };
    let ack = |state: &str| {
        let _ = outbound.try_send(Frame::Text(
            json!({"type": "ack", "id": id, "state": state}).to_string(),
        ));
    };
    // The phone saw this command start, but this run of SayDesk never
    // did: the app or the PC restarted in between. Running it again
    // could restart the PC forever, so the phone is told instead.
    let seen = obj.and_then(|o| o.get("seen")).and_then(|v| v.as_bool()).unwrap_or(false);
    if seen && !dispatcher.ledger().knows(id) {
        ack("finished");
        let _ = outbound.try_send(Frame::Text(
            json!({"type": "result", "id": id, "ok": false, "error": "pc_restarted",
                   "message": "SayDesk on the PC restarted before this finished. Check the PC, then send it again if you still need it."})
            .to_string(),
        ));
        return None;
    }
    match dispatcher.ledger().begin(id, outbound) {
        Begin::New => {
            ack("received");
            Some(Some(id.to_string()))
        }
        Begin::Running => {
            ack("running");
            dispatcher.log_connection("resend", "The phone asked again for a command that is still running.");
            None
        }
        Begin::Finished(frames) => {
            ack("finished");
            dispatcher.log_connection("resend", "The phone asked again for a finished command; its result was sent again.");
            for frame in frames {
                let _ = outbound.try_send(Frame::Text(frame));
            }
            None
        }
    }
}

struct JobOutcome {
    frames: Vec<String>,
    synthetic_state: Option<PcState>,
}

async fn run_job(dispatcher: &Dispatcher, job: Job, source: &str) -> JobOutcome {
    match job {
        Job::Legacy(frame) => {
            let result = match CommandRequest::from_json(&frame) {
                Ok(request) => dispatcher.execute(request, "websocket").await,
                Err(e) => CommandResult::err("", None, &e.code, e.message, None),
            };
            JobOutcome { frames: vec![result.to_json()], synthetic_state: None }
        }
        Job::Command(obj) => {
            let id = obj.get("id").and_then(|v| v.as_str())
                .map(|s| s.to_string()).unwrap_or_else(short_id);
            let text = obj.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let request = CommandRequest {
                id, command: None, text: Some(text), params: Map::new(),
            };
            let result = dispatcher.execute(request, source).await;
            let synthetic = synthetic_state_for(&result);
            let mut frames = vec![phone_frame(&result)];
            if let Some(frame) = screenshot_followup(&result) {
                frames.push(frame);
            }
            JobOutcome { frames, synthetic_state: synthetic }
        }
        Job::Action(obj) => run_action(dispatcher, &obj, source).await,
    }
}

fn synthetic_state_for(result: &CommandResult) -> Option<PcState> {
    if !result.ok {
        return None;
    }
    match result.command.as_deref() {
        Some("sleep") => Some(PcState::Sleeping),
        Some("lock") => Some(PcState::Locked),
        _ => None,
    }
}

fn screenshot_followup(result: &CommandResult) -> Option<String> {
    if result.command.as_deref() != Some("screenshot") || !result.ok {
        return None;
    }
    let data = result.data.as_ref()?;
    let base64 = data.get("imageBase64")?.as_str()?;
    Some(screenshot_frame(
        data.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        data.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        data.get("masked").and_then(|v| v.as_bool()).unwrap_or(false),
        data.get("maskReason").and_then(|v| v.as_str()),
        base64,
    ))
}

async fn run_action(dispatcher: &Dispatcher, obj: &Map<String, Value>, source: &str) -> JobOutcome {
    let id = obj.get("id").and_then(|v| v.as_str())
        .map(|s| s.to_string()).unwrap_or_else(short_id);
    let action = obj.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let mut params = Map::new();
    let command: &str = match action {
        "screenshot" => {
            params.insert("format".into(), json!("jpeg"));
            params.insert("quality".into(), json!(70));
            params.insert("maxWidth".into(), json!(1280));
            "screenshot"
        }
        "sleep" => "sleep",
        "lock" => "lock",
        "volume_up" => {
            params.insert("action".into(), json!("up"));
            params.insert("amount".into(), json!(10));
            "volume"
        }
        "volume_down" => {
            params.insert("action".into(), json!("down"));
            params.insert("amount".into(), json!(10));
            "volume"
        }
        "volume_mute" | "mute" => {
            params.insert("action".into(), json!("toggle"));
            "volume"
        }
        "volume_unmute" | "unmute" => {
            params.insert("action".into(), json!("unmute"));
            "volume"
        }
        "stop" => "stop",
        // From the phone's full screen view: letters and keys for the
        // app in front, exactly as given.
        "type_text" | "key_press" => {
            let field = if action == "type_text" { "text" } else { "keys" };
            let value = obj.get(field).and_then(|v| v.as_str()).unwrap_or("");
            if value.chars().count() > 2_000 {
                let result = CommandResult::err(
                    &id, None, "too_long", "That text is too long. Send it in parts.", None,
                );
                return JobOutcome { frames: vec![phone_frame(&result)], synthetic_state: None };
            }
            params.insert(field.into(), json!(value));
            action
        }
        "click" | "double_click" | "drag" => {
            let (left, top, width, height) = dispatcher.platform().virtual_screen();
            let place = |name: &str, start: i64, size: i64| {
                let part = obj.get(name).and_then(|v| v.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0);
                start + (part * (size - 1).max(0) as f64).round() as i64
            };
            let (x, y) = (place("x", left, width), place("y", top, height));
            if action == "drag" {
                params.insert("toX".into(), json!(place("toX", left, width)));
                params.insert("toY".into(), json!(place("toY", top, height)));
            }
            let button = obj.get("button").and_then(|v| v.as_str()).unwrap_or("left");
            let button = if matches!(button, "left" | "right" | "middle") { button } else { "left" };
            params.insert("button".into(), json!(button));
            params.insert("x".into(), json!(x));
            params.insert("y".into(), json!(y));
            if action == "double_click"
                || obj.get("double").and_then(|v| v.as_bool()).unwrap_or(false)
            {
                params.insert("double".into(), json!(true));
            }
            "mouse_click"
        }
        "scroll" => {
            let amount = obj.get("amount")
                .or_else(|| obj.get("notches"))
                .and_then(|v| v.as_i64())
                .or_else(|| obj.get("delta").and_then(|v| v.as_f64())
                    .map(|d| (d / 120.0).round() as i64))
                .unwrap_or(-3)
                .clamp(-50, 50);
            params.insert("amount".into(), json!(amount));
            // Optional fraction position: move cursor there first.
            if let (Some(fx), Some(fy)) = (
                obj.get("x").and_then(|v| v.as_f64()),
                obj.get("y").and_then(|v| v.as_f64()),
            ) {
                let (left, top, width, height) = dispatcher.platform().virtual_screen();
                let mut move_params = Map::new();
                move_params.insert("x".into(), json!(
                    left + (fx.clamp(0.0, 1.0) * (width - 1).max(0) as f64).round() as i64
                ));
                move_params.insert("y".into(), json!(
                    top + (fy.clamp(0.0, 1.0) * (height - 1).max(0) as f64).round() as i64
                ));
                let _ = dispatcher
                    .execute_structured("mouse_move", move_params, source)
                    .await;
            }
            "mouse_scroll"
        }
        other => {
            let result = CommandResult::err(
                &id, None, "unknown_action",
                format!("Unknown action '{other}'."),
                None,
            );
            return JobOutcome { frames: vec![phone_frame(&result)], synthetic_state: None };
        }
    };

    let request = CommandRequest {
        id: id.clone(),
        command: Some(command.to_string()),
        text: None,
        params: params.clone(),
    };
    // Phone quick buttons already showed their own lock/sleep
    // confirmation; asking again here made the user confirm twice.
    let confirmed = obj.get("confirmed").and_then(|v| v.as_bool()).unwrap_or(false);
    let source = if confirmed && matches!(action, "sleep" | "lock") {
        "brain-confirmed"
    } else {
        source
    };
    let result = dispatcher.execute(request, source).await;
    // Scroll success is silent (v1); failure sends a result.
    if action == "scroll" && result.ok {
        return JobOutcome { frames: vec![], synthetic_state: None };
    }
    let synthetic = synthetic_state_for(&result);
    let mut frames = vec![phone_frame(&result)];
    if let Some(frame) = screenshot_followup(&result) {
        frames.push(frame);
    }
    JobOutcome { frames, synthetic_state: synthetic }
}

fn stream_params(msg_type: &str, obj: Option<&Map<String, Value>>) -> StreamParams {
    let get_i64 = |key: &str| obj.and_then(|o| o.get(key)).and_then(|v| v.as_i64());
    let enabled = match msg_type {
        "stream_stop" => false,
        "stream_start" => obj
            .and_then(|o| o.get("enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        _ => obj
            .and_then(|o| o.get("enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    };
    StreamParams::clamped(
        enabled,
        get_i64("fps"),
        get_i64("width").or_else(|| get_i64("maxWidth")),
        get_i64("quality"),
    )
}

/// The phone takes no taps on a picture older than 5 seconds.
const UNCHANGED_EVERY: Duration = Duration::from_secs(2);

/// The screen as video until the phone stops it. False = single
/// pictures have to do.
async fn send_video(
    dispatcher: &Arc<Dispatcher>,
    outbound: &mpsc::Sender<Frame>,
    wanted: VideoWanted,
    voice_active: &watch::Receiver<bool>,
) -> bool {
    /// The thread ends when the task that waits for it is stopped.
    struct StopOnDrop(Arc<AtomicBool>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    let _guard = StopOnDrop(stop.clone());
    let (dispatcher, outbound) = (dispatcher.clone(), outbound.clone());
    let voice_active = voice_active.clone();
    let (done, ended) = tokio::sync::oneshot::channel();
    // The encoder belongs to the thread that made it.
    std::thread::spawn(move || {
        let _ = done.send(film(&dispatcher, &outbound, wanted, &voice_active, &stop));
    });
    ended.await.unwrap_or(false)
}

fn film(
    dispatcher: &Dispatcher,
    outbound: &mpsc::Sender<Frame>,
    wanted: VideoWanted,
    voice_active: &watch::Receiver<bool>,
    stop: &AtomicBool,
) -> bool {
    let Ok(mut video) = dispatcher.platform().open_video(wanted) else { return false };
    let (width, height) = video.size();
    let began = Instant::now();
    let mut rate = RateControl::new(wanted.best_rate(), began);
    let (mut sequence, mut fresh, mut told, mut hidden) = (0u32, true, false, false);
    let mut last_sign = began;
    while !stop.load(Ordering::SeqCst) && !outbound.is_closed() {
        let started = Instant::now();
        // A frame that waits would only make the picture late, and none
        // may be left out: so nothing new is filmed meanwhile.
        if outbound.max_capacity() - outbound.capacity() > 2 {
            if let Some(rate) = rate.crowded(started) {
                video.set_rate(rate);
            }
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        if let Some(rate) = rate.clear(started) {
            video.set_rate(rate);
        }
        let Ok(privacy) = dispatcher.view_privacy() else { return false };
        let mut pause = wanted.interval();
        match video.next(&privacy, fresh) {
            Ok(VideoEvent::Frame { key, data }) => {
                if !told || hidden {
                    let hello = video_message(width, height, wanted.fps);
                    if outbound.try_send(Frame::Text(hello)).is_err() {
                        return true;
                    }
                    (told, hidden) = (true, false);
                }
                let at = began.elapsed().as_millis() as u32;
                let frame = encode_frame(key, sequence, at, &data);
                sequence = sequence.wrapping_add(1);
                // Without this frame the next ones cannot be shown.
                fresh = outbound.try_send(Frame::Binary(frame)).is_err();
                last_sign = started;
            }
            Ok(VideoEvent::Still) => {
                if told && !hidden && last_sign.elapsed() >= UNCHANGED_EVERY {
                    let at = began.elapsed().as_millis() as u32;
                    let _ = outbound.try_send(Frame::Binary(encode_frame(false, sequence, at, &[])));
                    last_sign = started;
                }
            }
            Ok(VideoEvent::Hidden(reason)) => {
                if !hidden {
                    let _ = outbound.try_send(Frame::Text(stream_frame(
                        width, height, wanted.fps, 0, true, Some(reason.as_str()), "",
                    )));
                }
                (hidden, fresh) = (true, true);
                pause = Duration::from_millis(300);
            }
            Err(_) => return false,
        }
        if *voice_active.borrow() {
            // The relay carries 1800 messages a minute, and the voice
            // needs 1500 of them.
            pause = pause.max(Duration::from_millis(250));
        }
        std::thread::sleep(pause.saturating_sub(started.elapsed()));
    }
    true
}

fn spawn_stream(
    dispatcher: Arc<Dispatcher>,
    outbound: mpsc::Sender<Frame>,
    pc_name: String,
    params: StreamParams,
    video: Option<VideoWanted>,
    voice_active: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        use base64::Engine;
        if let Some(wanted) = video {
            if send_video(&dispatcher, &outbound, wanted, &voice_active).await {
                return;
            }
            // No video here, or no screen to film (the PC is locked):
            // the pictures below show it, or tell why not.
        }
        let mut adaptive = AdaptiveStream::new(params);
        loop {
            if outbound.is_closed() {
                break;
            }
            let waiting = outbound.max_capacity() - outbound.capacity();
            if waiting > MAX_WAITING_FOR_STREAM {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
            let started = Instant::now();
            match dispatcher
                .capture_frame(adaptive.width, adaptive.quality as u8)
                .await
            {
                Ok(capture) => {
                    // During voice, cap live screen at 2 fps: mic
                    // (1500/min) + reply + frames must stay under the
                    // relay 1800 messages/minute/socket limit.
                    let effective_fps = if *voice_active.borrow() {
                        adaptive.params().fps.min(2)
                    } else {
                        adaptive.params().fps
                    };
                    let frame = stream_frame(
                        capture.width,
                        capture.height,
                        effective_fps,
                        adaptive.quality,
                        capture.masked,
                        capture.mask_reason.map(|r| r.as_str()),
                        &base64::engine::general_purpose::STANDARD.encode(&capture.bytes),
                    );
                    // A full queue skips this picture; a closed one
                    // ends the loop above.
                    let _ = outbound.try_send(Frame::Text(frame));
                }
                Err(e) => {
                    let _ = outbound.try_send(Frame::Text(status_msg(
                        &pc_name,
                        dispatcher.platform().pc_state(),
                        None,
                    )));
                    let result = CommandResult::err("", None, &e.code, e.message, None);
                    let mut obj: Value = serde_json::from_str(&phone_frame(&result))
                        .unwrap_or_else(|_| json!({}));
                    obj["id"] = Value::Null;
                    let _ = outbound.try_send(Frame::Text(obj.to_string()));
                    break;
                }
            }
            let mut wait = adaptive.on_frame_cost(started.elapsed());
            if *voice_active.borrow() {
                // 2 fps floor while voice is active.
                wait = wait.max(Duration::from_millis(500).saturating_sub(started.elapsed()));
            }
            tokio::time::sleep(wait).await;
        }
    })
}

// ---- direct TCP server (WS upgrade + legacy HTTP) ------------------------

pub struct ServerHandle {
    pub addr: SocketAddr,
    shutdown: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl ServerHandle {
    pub async fn stop(self) {
        let _ = self.shutdown.send(true);
        let _ = self.task.await;
    }
}

pub struct ServerConfig {
    pub bind: SocketAddr,
    /// Pairing code / token. None = no token (console loopback only).
    pub token: Option<String>,
    pub pc_name: String,
}

pub async fn start_server(
    dispatcher: Arc<Dispatcher>,
    config: ServerConfig,
) -> std::io::Result<ServerHandle> {
    let listener = TcpListener::bind(config.bind).await?;
    let addr = listener.local_addr()?;
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let token = Arc::new(config.token);
    let pc_name = Arc::new(config.pc_name);
    let door = Arc::new(Door::default());
    let places = Arc::new(tokio::sync::Semaphore::new(MAX_OPEN_CONNECTIONS));
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, peer)) => {
                            if door.must_wait(peer.ip()) {
                                continue;
                            }
                            let Some(place) = door.enter(peer.ip(), &places) else {
                                dispatcher.log_connection("wifi_full", "Too many open connections.");
                                continue;
                            };
                            let _ = stream.set_nodelay(true);
                            let door = door.clone();
                            let dispatcher = dispatcher.clone();
                            let token = token.clone();
                            let pc_name = pc_name.clone();
                            tokio::spawn(async move {
                                if handle_connection(stream, dispatcher, token, pc_name).await {
                                    door.wrong_code(peer.ip());
                                }
                                drop(place);
                            });
                        }
                        Err(e) => {
                            // One failed accept (a phone that vanished
                            // mid-connect) must not close the port.
                            dispatcher.log_connection("accept_failed", &e.to_string());
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                    }
                }
            }
        }
    });
    Ok(ServerHandle { addr, shutdown: shutdown_tx, task })
}

/// Returns true when a wrong pairing code was used.
async fn handle_connection(
    stream: TcpStream,
    dispatcher: Arc<Dispatcher>,
    token: Arc<Option<String>>,
    pc_name: Arc<String>,
) -> bool {
    // Peek to distinguish WS upgrade from plain HTTP without consuming.
    // Weak Wi-Fi can split the request over several packets, so wait
    // for the whole header (a few seconds at most).
    let mut peek = [0u8; 4096];
    let mut n = 0;
    let header_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = header_deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, stream.peek(&mut peek)).await {
            Ok(Ok(0)) | Ok(Err(_)) => return false,
            Ok(Ok(got)) => n = got,
            Err(_) if n == 0 => return false,
            Err(_) => break,
        }
        if n == peek.len() || find_subslice(&peek[..n], b"\r\n\r\n").is_some() {
            break;
        }
        if left.is_zero() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let head = String::from_utf8_lossy(&peek[..n]).to_lowercase();
    if head.contains("upgrade: websocket") {
        // Path must be / or /ws (v1).
        let first_line = head.lines().next().unwrap_or("").to_string();
        let path = first_line.split_whitespace().nth(1).unwrap_or("/").to_string();
        // A code in the address would end up in logs and history, so
        // only the hello message can carry it.
        let route = path.split('?').next().unwrap_or("/");
        if route != "/" && route != "/ws" {
            refuse_upgrade(stream, n, "404 Not Found").await;
            return false;
        }
        // The phone app never sends an Origin; a browser always does, so
        // this is a web page trying to reach the PC.
        if head.lines().any(|line| line.starts_with("origin:")) {
            refuse_upgrade(stream, n, "403 Forbidden").await;
            return false;
        }
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_WS_MESSAGE_BYTES + 1024))
            .max_frame_size(Some(MAX_WS_MESSAGE_BYTES + 1024));
        let opening = tokio_tungstenite::accept_async_with_config(stream, Some(limits));
        let Ok(Ok(ws)) = tokio::time::timeout(HTTP_REQUEST_LIMIT, opening).await else {
            return false;
        };
        let let_in = Arc::new(AtomicBool::new(false));
        let (mut sink, mut source) = ws.split();
        let (in_tx, in_rx) = mpsc::channel::<Frame>(64);
        let (out_tx, mut out_rx) = mpsc::channel::<Frame>(WIRE_CAPACITY);
        let auth = match &*token {
            Some(code) => SessionAuth::RequireCode(code.clone()),
            None => SessionAuth::NoToken,
        };
        dispatcher.log_connection("wifi_open", "A phone opened a connection on this Wi-Fi.");
        let log = dispatcher.clone();
        let session = tokio::spawn(run_session(
            in_rx,
            out_tx,
            dispatcher,
            SessionConfig {
                auth,
                pc_name: (*pc_name).clone(),
                source: "phone",
                code: (*token).clone(),
                let_in: let_in.clone(),
            },
        ));
        let writer = tokio::spawn(async move {
            let mut ping = tokio::time::interval(LAN_PING_EVERY);
            ping.tick().await;
            loop {
                let message = tokio::select! {
                    frame = out_rx.recv() => match frame {
                        Some(Frame::Text(text)) => Message::Text(text.into()),
                        Some(Frame::Binary(data)) => Message::Binary(data.into()),
                        None => break,
                    },
                    // Phones answer this by themselves (WebSocket pong).
                    _ = ping.tick() => Message::Ping(Vec::new().into()),
                };
                if sink.send(message).await.is_err() {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        let mut why = "the phone closed it";
        loop {
            let message = match tokio::time::timeout(LAN_SILENCE_LIMIT, source.next()).await {
                Ok(Some(message)) => message,
                Ok(None) => break,
                Err(_) => {
                    // Asleep, out of range, or on another network: a
                    // socket nobody answers on is not a connection.
                    why = "the phone went silent for 60 seconds";
                    break;
                }
            };
            if message.as_ref().is_ok_and(|m| m.len() > MAX_BEFORE_PAIRING)
                && !let_in.load(Ordering::SeqCst)
            {
                why = "it sent far too much before pairing";
                break;
            }
            match message {
                Ok(Message::Text(text)) => {
                    if in_tx.send(Frame::Text(text.to_string())).await.is_err() {
                        break;
                    }
                }
                Ok(Message::Binary(data)) => {
                    // Voice audio; session safe-drops unknown binary.
                    if in_tx.send(Frame::Binary(data.to_vec())).await.is_err() {
                        break;
                    }
                }
                Ok(Message::Close(_)) => break,
                Err(_) => {
                    why = "the network dropped it";
                    break;
                }
                _ => {}
            }
        }
        drop(in_tx);
        let wrong_code = session.await.unwrap_or(false);
        writer.abort();
        log.log_connection("wifi_closed", why);
        wrong_code
    } else {
        handle_http(stream, dispatcher, token, pc_name).await
    }
}

/// Says no to an upgrade whose first `peeked` bytes were only looked at.
/// They are read first: closing with unread bytes makes Windows reset the
/// connection, and the other side would never see the answer.
async fn refuse_upgrade(mut stream: TcpStream, peeked: usize, status: &str) {
    let mut seen = vec![0u8; peeked];
    let _ = stream.read_exact(&mut seen).await;
    let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Headers, then as much body as Content-Length says (1 MB at most).
async fn read_http(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        match stream.read(&mut chunk).await {
            Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return None,
        }
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    };
    let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let content_length: usize = headers
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse().ok())
                .flatten()
        })
        .unwrap_or(0)
        .min(MAX_WS_MESSAGE_BYTES);
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut chunk).await {
            Ok(n) if n > 0 => body.extend_from_slice(&chunk[..n]),
            _ => break,
        }
    }
    body.truncate(content_length);
    Some((headers, body))
}

/// Returns true when a wrong pairing code was used.
async fn handle_http(
    mut stream: TcpStream,
    dispatcher: Arc<Dispatcher>,
    token: Arc<Option<String>>,
    pc_name: Arc<String>,
) -> bool {
    let request = tokio::time::timeout(HTTP_REQUEST_LIMIT, read_http(&mut stream)).await;
    let Ok(Some((headers, body))) = request else { return false };
    let mut lines = headers.lines();
    let request_line = lines.next().unwrap_or("").to_string();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let route = path.split('?').next().unwrap_or("/");
    let mut wrong_code = false;

    let (status, content_type, payload): (u16, &str, String) = match (method.as_str(), route) {
        ("OPTIONS", _) => (204, "text/plain", String::new()),
        ("GET", "/") => (200, "text/html; charset=utf-8", test_page()),
        ("GET", "/health") => (200, "application/json", json!({
            "ok": true, "agent": AGENT_NAME, "version": AGENT_VERSION,
            "machineName": (*pc_name).clone(), "time": now_iso8601(),
        }).to_string()),
        ("GET", "/commands") => (200, "application/json", json!({
            "ok": true, "commands": catalog::to_json(),
        }).to_string()),
        ("POST", "/command") => {
            let header_token = headers.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim().eq_ignore_ascii_case("x-agent-token")
                    .then(|| v.trim().to_string())
            });
            let local = stream.peer_addr().is_ok_and(|a| a.ip().is_loopback());
            let authorized = match &*token {
                None => true,
                // The code would cross the Wi-Fi unencrypted.
                Some(_) if dispatcher.secure_only() && !local => false,
                Some(expected) => {
                    let right = header_token.as_ref().is_some_and(|given| fixed_time_eq(given, expected));
                    wrong_code = header_token.is_some() && !right;
                    right
                }
            };
            if !authorized {
                (401, "application/json", json!({
                    "ok": false, "error": "unauthorized",
                    "message": "That code is not right.",
                }).to_string())
            } else {
                match CommandRequest::from_json(&String::from_utf8_lossy(&body)) {
                    Ok(request) => {
                        let result = dispatcher.execute(request, "http").await;
                        (if result.ok { 200 } else { 400 }, "application/json", result.to_json())
                    }
                    Err(e) => (400, "application/json", json!({
                        "ok": false, "error": e.code, "message": e.message,
                    }).to_string()),
                }
            }
        }
        _ => (404, "application/json", json!({
            "ok": false, "error": "not_found", "message": "Not found.",
        }).to_string()),
    };

    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{payload}",
        match status {
            200 => "OK", 204 => "No Content", 400 => "Bad Request",
            401 => "Unauthorized", 404 => "Not Found", _ => "Error",
        },
        payload.len(),
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
    wrong_code
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn test_page() -> String {
    r#"<!DOCTYPE html><html><head><meta charset="utf-8">
<title>SayDesk</title></head><body>
<h1>SayDesk</h1>
<label>Token <input id="token" type="password"></label><br>
<label>Command <input id="cmd" size="50" placeholder="open chrome"></label>
<button onclick="send()">Send</button>
<button onclick="stop()">Stop</button>
<pre id="out"></pre><img id="shot" style="max-width:100%">
<script>
async function post(body){
  const r = await fetch('/command', {method:'POST',
    headers:{'Content-Type':'application/json','X-Agent-Token':document.getElementById('token').value},
    body: JSON.stringify(body)});
  const j = await r.json();
  if (j.data && j.data.imageBase64){
    document.getElementById('shot').src = 'data:image/jpeg;base64,' + j.data.imageBase64;
    j.data.imageBase64 = '[image]';
  }
  document.getElementById('out').textContent = JSON.stringify(j, null, 2);
}
function send(){ post({id: Date.now().toString(), text: document.getElementById('cmd').value}); }
function stop(){ post({id: Date.now().toString(), command: 'stop'}); }
</script></body></html>"#.to_string()
}

#[cfg(test)]
mod phone_frame_tests {
    use super::*;

    #[test]
    fn phone_frame_forwards_parity_keys_only() {
        let result = CommandResult::ok(
            "1",
            "usage_status",
            "Today: 3 commands.",
            Some(json!({
                "commandsToday": 3,
                "liveSessionsToday": 1,
                "date": "2026-12-20",
                "commands": [{"name": "timer_set"}],
                "secretInternal": "must not forward",
            })),
        );
        let frame: Value = serde_json::from_str(&phone_frame(&result)).unwrap();
        assert_eq!(frame["commandsToday"], 3);
        assert_eq!(frame["liveSessionsToday"], 1);
        assert_eq!(frame["date"], "2026-12-20");
        assert_eq!(frame["commands"][0]["name"], "timer_set");
        assert!(frame.get("secretInternal").is_none());
    }
}
