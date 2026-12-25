//! End-to-end session test over a real WebSocket: hello auth, command,
//! ping, confirm gate broadcast, brain_progress/brain_question
//! pass-through + brain_answer routing, voice_* routing + binary
//! audio, unknown binary safe-drop, and legacy HTTP routes.

use agent_core::action_log::ActionLog;
use agent_core::dispatcher::{ConfirmHub, Dispatcher};
use agent_core::masking::MaskToggle;
use agent_core::platform::{BoxFuture, StubPlatform};
use agent_core::protocol::Frame;
use agent_core::routines::RoutineStore;
use agent_core::server::{start_server, ServerConfig};
use agent_core::voice::{LiveVoiceHandler, VoiceFrame, VoiceSink, VoiceStart, KIND_MIC};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio_tungstenite::tungstenite::Message;

#[derive(Default)]
struct FakeVoice {
    started: Mutex<Vec<u32>>,
    audio_bytes: Mutex<usize>,
    stopped: Mutex<Vec<u32>>,
}

impl LiveVoiceHandler for FakeVoice {
    fn start<'a>(
        &'a self,
        start: VoiceStart,
        sink: VoiceSink,
    ) -> BoxFuture<'a, Result<(), agent_core::ProviderError>> {
        Box::pin(async move {
            self.started.lock().unwrap().push(start.session_id);
            sink.ready();
            sink.transcript("user", "chrome খোলো", true);
            sink.send_reply_pcm(&vec![0u8; 1920], true);
            Ok(())
        })
    }
    fn audio<'a>(
        &'a self,
        _session_id: u32,
        _sequence: u32,
        _end: bool,
        pcm: Vec<u8>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            *self.audio_bytes.lock().unwrap() += pcm.len();
        })
    }
    fn interrupt<'a>(&'a self, _session_id: u32) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn stop<'a>(&'a self, session_id: u32) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.stopped.lock().unwrap().push(session_id);
        })
    }
}

async fn next_json<S>(source: &mut S) -> Value
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        match source.next().await {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(&text).unwrap();
            }
            Some(Ok(_)) => continue,
            other => panic!("socket closed waiting for JSON: {other:?}"),
        }
    }
}

#[tokio::test]
async fn ws_session_end_to_end() {
    let dir = std::env::temp_dir().join(format!("rpca-it-{}", agent_core::protocol::short_id()));
    let hub = ConfirmHub::new();
    let dispatcher = Dispatcher::new(
        Arc::new(StubPlatform),
        Arc::new(RoutineStore::new(dir.join("history.json"))),
        Arc::new(ActionLog::new(dir.join("logs"))),
        Some(hub.clone()),
        Arc::new(MaskToggle::new(dir.join("config.json"))),
    );
    let voice = Arc::new(FakeVoice::default());
    dispatcher.set_live_voice(Some(voice.clone()));

    let server = start_server(
        dispatcher,
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some("TESTCODE1234567890AB".into()),
            pc_name: "TEST-PC".into(),
        },
    )
    .await
    .unwrap();
    let addr = server.addr;

    // Legacy HTTP: health + commands + unauthorized command.
    let health = http_get(addr, "/health").await;
    assert!(health.contains("\"ok\":true"), "{health}");
    let commands = http_get(addr, "/commands").await;
    assert!(commands.contains("empty_recycle_bin"), "catalog over HTTP");
    let unauthorized = http_post(addr, "/command", r#"{"id":"1","command":"ping"}"#, None).await;
    assert!(unauthorized.contains("401"), "{unauthorized}");
    let pong = http_post(
        addr, "/command", r#"{"id":"1","command":"ping"}"#,
        Some("TESTCODE1234567890AB"),
    )
    .await;
    assert!(pong.contains("\"ok\":true"), "{pong}");

    // Wrong code -> auth_error + close.
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/"))
        .await
        .unwrap();
    ws.send(Message::Text(
        json!({"type":"hello","app":"remote-pc-agent","role":"phone","version":"1.0.0","pairingCode":"WRONG"})
            .to_string().into(),
    ))
    .await
    .unwrap();
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "auth_error");
    drop(ws);

    // Good session.
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/"))
        .await
        .unwrap();
    ws.send(Message::Text(
        json!({"type":"hello","app":"remote-pc-agent","role":"phone","version":"1.0.0","pairingCode":"TESTCODE1234567890AB"})
            .to_string().into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "hello_ack");
    assert_eq!(next_json(&mut ws).await["type"], "status");

    // Ping bypass.
    ws.send(Message::Text(json!({"type":"ping","id":"p1"}).to_string().into()))
        .await
        .unwrap();
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "pong");
    assert_eq!(msg["id"], "p1");

    // Free-text command through parser.
    ws.send(Message::Text(
        json!({"type":"command","id":"p2","text":"আছো কি"}).to_string().into(),
    ))
    .await
    .unwrap();
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "result");
    assert_eq!(msg["ok"], true);

    // Unknown text, no provider: plain English + suggestions.
    ws.send(Message::Text(
        json!({"type":"command","id":"p3","text":"আজ আবহাওয়া কেমন"}).to_string().into(),
    ))
    .await
    .unwrap();
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["ok"], false);
    assert!(msg["message"].as_str().unwrap().contains("Connect Gemini or ChatGPT"));
    assert!(msg["suggestions"].as_array().is_some_and(|a| !a.is_empty()));

    // Full screen view on the phone: typing, keys and drag are known,
    // and a text that is too long is refused.
    for (action, extra) in [
        ("type_text", json!({"text": "আসসালামু আলাইকুম"})),
        ("key_press", json!({"keys": "ctrl+c"})),
        ("drag", json!({"x": 0.1, "y": 0.1, "toX": 0.5, "toY": 0.5})),
        ("type_text", json!({"text": "x".repeat(2_001)})),
    ] {
        let mut msg = json!({"type": "action", "id": "fs", "action": action});
        msg.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let long = msg["text"].as_str().is_some_and(|t| t.len() > 2_000);
        ws.send(Message::Text(msg.to_string().into())).await.unwrap();
        let reply = next_json(&mut ws).await;
        assert_eq!(reply["type"], "result", "{reply}");
        assert_ne!(reply["error"], "unknown_action", "{reply}");
        assert_eq!(reply["error"] == "too_long", long, "{reply}");
    }

    // Gated command: confirm broadcast, answer no -> permission_denied.
    ws.send(Message::Text(
        json!({"type":"command","id":"p4","text":"Recycle Bin clear করো"}).to_string().into(),
    ))
    .await
    .unwrap();
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "confirm", "{msg}");
    let confirm_id = msg["id"].as_str().unwrap().to_string();
    ws.send(Message::Text(
        json!({"type":"confirm_result","id":confirm_id,"approved":false}).to_string().into(),
    ))
    .await
    .unwrap();
    // Every phone is told the question is over.
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "question_closed", "{msg}");
    assert_eq!(msg["id"], confirm_id);
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "result");
    assert_eq!(msg["error"], "permission_denied");

    // Brain: progress + question broadcasts pass through verbatim;
    // the phone's brain_answer resolves the hub's pending question.
    hub.broadcast(
        &json!({"type":"brain_progress","message":"Looking at the screen"}).to_string(),
    );
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "brain_progress", "{msg}");
    assert_eq!(msg["message"], "Looking at the screen");
    let ask_hub = hub.clone();
    let ask = tokio::spawn(async move {
        ask_hub
            .ask_text("Which file?", std::time::Duration::from_secs(5))
            .await
    });
    let msg = next_json(&mut ws).await;
    assert_eq!(msg["type"], "brain_question", "{msg}");
    assert_eq!(msg["question"], "Which file?");
    let question_id = msg["id"].as_str().unwrap().to_string();
    // Stale id resolves nothing; the real answer wins.
    ws.send(Message::Text(
        json!({"type":"brain_answer","id":"stale","answer":"wrong"}).to_string().into(),
    ))
    .await
    .unwrap();
    ws.send(Message::Text(
        json!({"type":"brain_answer","id":question_id,"answer":"the second one"})
            .to_string().into(),
    ))
    .await
    .unwrap();
    assert_eq!(ask.await.unwrap().as_deref(), Some("the second one"));
    assert_eq!(next_json(&mut ws).await["type"], "question_closed");

    // Voice: start -> ready + transcript + binary reply; mic binary up;
    // unknown binary safe-dropped (session survives).
    ws.send(Message::Text(
        json!({"type":"voice_start","id":"v1","sessionId":123456,
               "format":"pcm_s16le","sampleRate":16000,"channels":1,"chunkMs":40})
            .to_string().into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "voice_ready");
    assert_eq!(next_json(&mut ws).await["type"], "voice_transcript");
    // Binary reply frame.
    match ws.next().await {
        Some(Ok(Message::Binary(data))) => {
            let frame = VoiceFrame::decode(&data).expect("RPA1 reply frame");
            assert_eq!(frame.kind, 2);
            assert_eq!(frame.session_id, 123456);
            assert_eq!(frame.pcm.len(), 1920);
        }
        other => panic!("expected binary reply, got {other:?}"),
    }
    // A delayed Stop or interrupt for an old call cannot affect this call.
    for kind in ["voice_interrupt", "voice_stop"] {
        ws.send(Message::Text(
            json!({"type":kind,"sessionId":123455}).to_string().into(),
        )).await.unwrap();
    }
    ws.send(Message::Text(json!({"type":"ping","id":"fresh"}).to_string().into()))
        .await.unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "pong");
    assert!(voice.stopped.lock().unwrap().is_empty());
    let mic = VoiceFrame {
        kind: KIND_MIC, end_of_turn: false, sequence: 0,
        session_id: 123456, pcm: vec![0u8; 1280],
    };
    ws.send(Message::Binary(mic.encode().into())).await.unwrap();
    ws.send(Message::Binary(vec![9u8; 100].into())).await.unwrap(); // junk binary
    ws.send(Message::Text(
        json!({"type":"voice_interrupt","sessionId":123456}).to_string().into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "voice_flush");
    ws.send(Message::Text(
        json!({"type":"voice_stop","sessionId":123456}).to_string().into(),
    ))
    .await
    .unwrap();
    // Session still alive after junk binary.
    ws.send(Message::Text(json!({"type":"ping","id":"p9"}).to_string().into()))
        .await
        .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "pong");

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(*voice.started.lock().unwrap(), vec![123456]);
    assert_eq!(*voice.audio_bytes.lock().unwrap(), 1280);
    assert_eq!(*voice.stopped.lock().unwrap(), vec![123456]);

    // Frame enum sanity (relay bridge uses it).
    let _ = Frame::Binary(vec![]);
    server.stop().await;
}

async fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).await.unwrap();
    out
}

async fn http_post(
    addr: std::net::SocketAddr,
    path: &str,
    body: &str,
    token: Option<&str>,
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let token_header = token
        .map(|t| format!("X-Agent-Token: {t}\r\n"))
        .unwrap_or_default();
    stream
        .write_all(
            format!(
                "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n{token_header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).await.unwrap();
    out
}
