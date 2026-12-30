//! Connection reliability over real sockets: a relay that goes silent,
//! a phone that is not there, commands that outlive a dropped
//! connection, and Wi-Fi packets that arrive in pieces.

use agent_core::action_log::ActionLog;
use agent_core::dispatcher::{ConfirmHub, Dispatcher};
use agent_core::masking::{CapturePrivacy, MaskReason, MaskToggle};
use agent_core::platform::{BoxFuture, CancelToken, Capture, Platform, StubPlatform};
use agent_core::relay::{start_relay_with, RelayState, RelayTiming};
use agent_core::protocol::{CmdError, CmdResult, Frame, PcState};
use agent_core::routines::RoutineStore;
use agent_core::secure::{self, Opener, Sealer};
use agent_core::server::{start_server, ServerConfig};
use agent_core::video::{ScreenVideo, VideoEvent, VideoWanted};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const CODE: &str = "TESTCODE1234567890AB";
const LIMIT: Duration = Duration::from_secs(10);

fn dispatcher() -> (Arc<Dispatcher>, Arc<ConfirmHub>) {
    dispatcher_for(Arc::new(StubPlatform))
}

fn dispatcher_for(platform: Arc<dyn Platform>) -> (Arc<Dispatcher>, Arc<ConfirmHub>) {
    let dir = std::env::temp_dir().join(format!("rpca-conn-{}", agent_core::protocol::short_id()));
    let hub = ConfirmHub::new();
    let dispatcher = Dispatcher::new(
        platform,
        Arc::new(RoutineStore::new(dir.join("history.json"))),
        Arc::new(ActionLog::new(dir.join("logs"))),
        Some(hub.clone()),
        Arc::new(MaskToggle::new(dir.join("config.json"))),
    );
    (dispatcher, hub)
}

/// A stand-in relay: answers /register and signs the PC in.
struct FakeRelay {
    listener: TcpListener,
}

type Ws = WebSocketStream<TcpStream>;

impl FakeRelay {
    async fn start() -> Self {
        Self { listener: TcpListener::bind("127.0.0.1:0").await.unwrap() }
    }
    fn url(&self) -> String {
        format!("http://{}", self.listener.local_addr().unwrap())
    }
    /// The next signed-in PC connection.
    async fn next_pc(&self, phone_online: bool) -> Ws {
        loop {
            let (mut stream, _) =
                timeout(LIMIT, self.listener.accept()).await.expect("PC did not connect").unwrap();
            let mut head = [0u8; 16];
            while stream.peek(&mut head).await.unwrap() < 14 {}
            if head.starts_with(b"POST /register") {
                let mut buf = vec![0u8; 8192];
                let mut got = 0;
                while !String::from_utf8_lossy(&buf[..got]).contains("\"proof\"") {
                    got += stream.read(&mut buf[got..]).await.unwrap();
                }
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                    .await
                    .unwrap();
                continue;
            }
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            say(&mut ws, json!({"__relay": "challenge", "nonce": "00", "role": "pc"})).await;
            assert_eq!(hear(&mut ws).await["type"], "auth");
            say(&mut ws, json!({"__relay": "authed", "role": "pc"})).await;
            say(&mut ws, json!({"__relay": "peer_status", "online": phone_online})).await;
            return ws;
        }
    }
}

async fn say<S>(ws: &mut WebSocketStream<S>, value: Value)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    ws.send(Message::Text(value.to_string().into())).await.unwrap();
}

/// Next app or control message, without the relay pings.
async fn hear<S>(ws: &mut WebSocketStream<S>) -> Value
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    loop {
        let message = timeout(LIMIT, ws.next()).await.expect("no message").expect("closed").unwrap();
        if let Message::Text(text) = message {
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["__relay"] != "ping" {
                return value;
            }
        }
    }
}

async fn hear_type<S>(ws: &mut WebSocketStream<S>, kind: &str) -> Value
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    loop {
        let value = hear(ws).await;
        if value["type"] == kind {
            return value;
        }
    }
}

async fn until(what: &str, check: impl Fn() -> bool) {
    timeout(LIMIT, async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never happened: {what}"));
}

fn quick() -> RelayTiming {
    RelayTiming {
        ping_every: Duration::from_millis(100),
        silence_limit: Duration::from_millis(500),
        watch_every: Duration::from_millis(50),
    }
}

fn patient() -> RelayTiming {
    RelayTiming { silence_limit: Duration::from_secs(60), ..quick() }
}

#[tokio::test]
async fn a_silent_relay_is_not_connected_and_is_replaced() {
    let relay = FakeRelay::start().await;
    let (dispatcher, _hub) = dispatcher();
    let handle = start_relay_with(dispatcher.clone(), relay.url(), CODE.into(), "PC".into(), quick());
    // Signed in, then never answers again: what a socket looks like
    // after the PC slept or changed network.
    let _dead = relay.next_pc(false).await;
    until("connected", || handle.is_connected()).await;
    let _fresh = relay.next_pc(false).await;
    until("connected again", || handle.is_connected()).await;
    let log = dispatcher.recent_connection().join("\n");
    assert!(log.contains("did not answer"), "the log says why: {log}");
    assert!(!log.contains("room="), "no room id in the log");
    handle.stop().await;
}

#[tokio::test]
async fn an_unreachable_relay_says_so_in_plain_words() {
    let (dispatcher, _hub) = dispatcher();
    // A port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let handle = start_relay_with(
        dispatcher, format!("http://127.0.0.1:{port}"), CODE.into(), "PC".into(), quick(),
    );
    until("a reason", || !handle.problem.borrow().is_empty()).await;
    assert_eq!(*handle.problem.borrow(), "Could not reach the relay. Check this PC's internet.");
    assert!(!handle.is_connected());
    handle.stop().await;
}

#[tokio::test]
async fn joining_the_relay_is_not_a_phone() {
    let relay = FakeRelay::start().await;
    let (dispatcher, hub) = dispatcher();
    let handle = start_relay_with(dispatcher, relay.url(), CODE.into(), "PC".into(), patient());
    let mut ws = relay.next_pc(false).await;
    until("connected", || *handle.state.borrow() == RelayState::Connected).await;
    assert_eq!(hub.session_count(), 0, "no phone yet");
    say(&mut ws, json!({"__relay": "peer_online", "role": "phone"})).await;
    until("phone counted", || hub.session_count() == 1).await;
    say(&mut ws, json!({"__relay": "peer_offline", "role": "phone"})).await;
    until("phone gone", || hub.session_count() == 0).await;
    assert!(handle.is_connected(), "the relay itself is still up");
    handle.stop().await;
}

#[tokio::test]
async fn a_command_survives_a_dropped_connection_and_runs_once() {
    let relay = FakeRelay::start().await;
    let (dispatcher, _hub) = dispatcher();
    let handle =
        start_relay_with(dispatcher.clone(), relay.url(), CODE.into(), "PC".into(), patient());
    let command = json!({"type": "command", "id": "phone-7f-1", "needAck": true,
                         "text": "Recycle Bin clear করো"});

    let mut ws = relay.next_pc(true).await;
    say(&mut ws, command.clone()).await;
    let ack = hear_type(&mut ws, "ack").await;
    assert_eq!((&ack["id"], &ack["state"]), (&json!("phone-7f-1"), &json!("received")));
    let question = hear_type(&mut ws, "confirm").await;
    // The phone walks out of range while the PC waits for the answer.
    drop(ws);

    let mut ws = relay.next_pc(true).await;
    // The open question comes back by itself, not "You said no".
    let again = hear_type(&mut ws, "confirm").await;
    assert_eq!(again["id"], question["id"]);
    // The phone never got a result, so it sends the same id again.
    say(&mut ws, command.clone()).await;
    assert_eq!(hear_type(&mut ws, "ack").await["state"], "running");
    say(&mut ws, json!({"type": "confirm_result", "id": question["id"], "approved": false})).await;
    let result = hear_type(&mut ws, "result").await;
    assert_eq!(result["id"], "phone-7f-1");
    assert_eq!(result["error"], "permission_denied");

    // Asked once more after it finished: answered from memory.
    say(&mut ws, command).await;
    assert_eq!(hear_type(&mut ws, "ack").await["state"], "finished");
    assert_eq!(hear_type(&mut ws, "result").await, result);
    assert_eq!(dispatcher.usage_today().commands_today, 1, "it ran once");
    handle.stop().await;
}

/// What the phone app does: one secure_hello, then only sealed frames.
struct Phone {
    seal: Sealer,
    open: Opener,
}

impl Phone {
    async fn join<S>(ws: &mut WebSocketStream<S>, code: &str) -> Self
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let mine = secure::Offer::fresh().unwrap();
        ws.send(Message::Text(mine.message("secure_hello").into())).await.unwrap();
        let ready = hear_type(ws, "secure_ready").await;
        let (seal, open) = secure::connect(code, &mine, &ready).unwrap();
        Phone { seal, open }
    }
    async fn say<S>(&mut self, ws: &mut WebSocketStream<S>, value: Value)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let Frame::Binary(data) = self.seal.seal(&Frame::Text(value.to_string())) else { panic!() };
        ws.send(Message::Binary(data.into())).await.unwrap();
    }
    async fn hear_type<S>(&mut self, ws: &mut WebSocketStream<S>, kind: &str) -> Value
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        loop {
            match timeout(LIMIT, ws.next()).await.expect("no message").expect("closed").unwrap() {
                Message::Binary(data) => {
                    let Some(Frame::Text(text)) = self.open.open(&data) else { panic!("not for us") };
                    let value: Value = serde_json::from_str(&text).unwrap();
                    if value["type"] == kind {
                        return value;
                    }
                }
                Message::Text(text) => {
                    assert!(text.contains("__relay"), "readable on the wire: {text}");
                }
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn the_relay_only_sees_encrypted_frames() {
    let relay = FakeRelay::start().await;
    let (dispatcher, _hub) = dispatcher();
    dispatcher.set_relay_url(Some("https://relay.example".into()));
    let handle =
        start_relay_with(dispatcher.clone(), relay.url(), CODE.into(), "PC".into(), patient());
    let mut ws = relay.next_pc(true).await;
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    let hello = phone.hear_type(&mut ws, "hello_ack").await;
    assert_eq!((&hello["secure"], &hello["relayUrl"]), (&json!(1), &json!("https://relay.example")));
    assert_eq!(hello["kx"], 1, "lets the phone notice a removed key");
    phone
        .say(&mut ws, json!({"type": "command", "id": "s-1", "needAck": true, "text": "help"}))
        .await;
    assert_eq!(phone.hear_type(&mut ws, "ack").await["state"], "received");
    assert_eq!(phone.hear_type(&mut ws, "result").await["ok"], true);

    // From now on a plain command (say, from the relay itself) is refused.
    until("pinned", || dispatcher.secure_only()).await;
    say(&mut ws, json!({"type": "command", "id": "x-1", "text": "lock"})).await;
    let refusal = loop {
        if let Message::Text(text) =
            timeout(LIMIT, ws.next()).await.unwrap().unwrap().unwrap()
        {
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["type"] == "auth_error" {
                break value;
            }
        }
    };
    assert_eq!(refusal["secure"], 1);
    assert_eq!(dispatcher.usage_today().commands_today, 0, "help is not counted and lock never ran");
    handle.stop().await;
}

#[tokio::test]
async fn old_keys_are_renewed_after_the_pc_reconnects() {
    let relay = FakeRelay::start().await;
    let (dispatcher, _hub) = dispatcher();
    let handle =
        start_relay_with(dispatcher.clone(), relay.url(), CODE.into(), "PC".into(), patient());
    let mut ws = relay.next_pc(true).await;
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    phone.hear_type(&mut ws, "hello_ack").await;
    drop(ws);
    // The relay kept the phone's socket; only the PC side is new.
    let mut ws = relay.next_pc(true).await;
    phone.say(&mut ws, json!({"type": "ping", "id": "1"})).await;
    hear_type(&mut ws, "secure_restart").await;
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "ping", "id": "2"})).await;
    assert_eq!(phone.hear_type(&mut ws, "pong").await["id"], "2");
    handle.stop().await;
}

#[tokio::test]
async fn a_command_the_pc_forgot_is_not_run_again() {
    let relay = FakeRelay::start().await;
    let (dispatcher, _hub) = dispatcher();
    let handle =
        start_relay_with(dispatcher.clone(), relay.url(), CODE.into(), "PC".into(), patient());
    let mut ws = relay.next_pc(true).await;
    say(&mut ws, json!({"type": "command", "id": "r-1", "needAck": true, "seen": true,
                        "text": "restart the pc"}))
        .await;
    assert_eq!(hear_type(&mut ws, "ack").await["state"], "finished");
    assert_eq!(hear_type(&mut ws, "result").await["error"], "pc_restarted");
    assert_eq!(dispatcher.usage_today().commands_today, 0);
    handle.stop().await;
}

#[tokio::test]
async fn wifi_takes_the_encrypted_link_and_refuses_a_wrong_code() {
    let (dispatcher, _hub) = dispatcher();
    let server = start_server(
        dispatcher.clone(),
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some(CODE.into()),
            pc_name: "PC".into(),
        },
    )
    .await
    .unwrap();
    let url = format!("ws://{}/", server.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    assert_eq!(phone.hear_type(&mut ws, "hello_ack").await["pcName"], "PC");

    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut stranger = Phone::join(&mut ws, "WRONGCODE1234567890A").await;
    stranger.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    assert_eq!(hear_type(&mut ws, "auth_error").await["message"], "Pairing code is wrong.");
    server.stop().await;
}

#[tokio::test]
async fn guessing_the_code_on_wifi_is_stopped() {
    let (dispatcher, _hub) = dispatcher();
    let server = start_server(
        dispatcher.clone(),
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some(CODE.into()),
            pc_name: "PC".into(),
        },
    )
    .await
    .unwrap();
    let url = format!("ws://{}/", server.addr);
    // The code in the address is not accepted any more.
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("{url}?token={CODE}")).await.unwrap();
    say(&mut ws, json!({"type": "ping"})).await;
    assert_eq!(hear_type(&mut ws, "auth_error").await["type"], "auth_error");

    let guesses = (0..10).map(|n| {
        let url = url.clone();
        async move {
            let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
            say(&mut ws, json!({"type": "hello", "role": "phone", "pairingCode": format!("GUESS{n}")})).await;
            hear_type(&mut ws, "auth_error").await;
            while let Some(Ok(_)) = futures_util::StreamExt::next(&mut ws).await {}
        }
    });
    futures_util::future::join_all(guesses).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(tokio_tungstenite::connect_async(&url).await.is_err(), "the eleventh try has to wait");
    server.stop().await;
}

async fn wifi_server() -> agent_core::server::ServerHandle {
    let (dispatcher, _hub) = dispatcher();
    let config = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        token: Some(CODE.into()),
        pc_name: "PC".into(),
    };
    start_server(dispatcher, config).await.unwrap()
}

/// Two phones; one is lost. The other keeps working by itself.
#[tokio::test]
async fn removing_a_phone_keeps_the_others() {
    let dir = std::env::temp_dir().join(format!("rpca-phones-{}", agent_core::protocol::short_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(dir.join("config.json"), json!({ "port": port }).to_string()).unwrap();
    let agent = agent_core::AgentHandle::with_platform(
        dir.join("config.json"),
        dir.join("history.json"),
        Arc::new(StubPlatform),
    );
    let addr = agent.start().await.unwrap();
    let url = format!("ws://127.0.0.1:{}/", addr.port());
    let old = agent.pairing_code();
    let mut open = Vec::new();
    for (id, name) in [("aaaaaaaa", "Mine"), ("bbbbbbbb", "Lost")] {
        let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        let mut phone = Phone::join(&mut ws, &old).await;
        phone
            .say(&mut ws, json!({"type": "hello", "role": "phone", "device": id, "deviceName": name}))
            .await;
        phone.hear_type(&mut ws, "hello_ack").await;
        open.push((ws, phone));
    }
    assert!(agent.dispatcher().phones().list().iter().all(|p| p.connected));
    agent.remove_phone("bbbbbbbb").await.unwrap();

    let (ws, phone) = &mut open[0];
    let told = phone.hear_type(ws, "new_code").await;
    assert_eq!(told["code"], json!(agent.pairing_code()));
    assert_ne!(agent.pairing_code(), old);
    let list = agent.dispatcher().phones().list();
    assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Mine"]);

    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut lost = Phone::join(&mut ws, &old).await;
    lost.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    hear_type(&mut ws, "auth_error").await;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut mine = Phone::join(&mut ws, &agent.pairing_code()).await;
    mine.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    mine.hear_type(&mut ws, "hello_ack").await;
    agent.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_stranger_cannot_fill_the_memory() {
    let server = wifi_server().await;
    let url = format!("ws://{}/", server.addr);
    let big = "x".repeat(200_000);
    // Before pairing a message is a few hundred characters.
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    say(&mut ws, json!({"type": "hello", "pad": big})).await;
    let closed = timeout(LIMIT, async {
        while let Some(Ok(message)) = ws.next().await {
            assert!(!message.is_text(), "answered instead of closing");
        }
    });
    assert!(closed.await.is_ok());
    // The paired phone may send more, a whole typed page for example.
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    phone.hear_type(&mut ws, "hello_ack").await;
    phone.say(&mut ws, json!({"type": "ping", "id": "7", "pad": big})).await;
    assert_eq!(phone.hear_type(&mut ws, "pong").await["id"], "7");
    server.stop().await;
}

#[tokio::test]
async fn one_device_cannot_take_every_place() {
    let server = wifi_server().await;
    let url = format!("ws://{}/", server.addr);
    let mut open = Vec::new();
    for _ in 0..12 {
        open.push(tokio_tungstenite::connect_async(&url).await.unwrap());
    }
    assert!(tokio_tungstenite::connect_async(&url).await.is_err());
    open.clear();
    timeout(LIMIT, async {
        while tokio_tungstenite::connect_async(&url).await.is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a closed connection gives its place back");
    server.stop().await;
}

/// A web page can open a WebSocket to a PC on the same Wi-Fi; browsers
/// always say which page it was.
#[tokio::test]
async fn a_web_page_cannot_connect() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let server = wifi_server().await;
    let mut request = format!("ws://{}/", server.addr).into_client_request().unwrap();
    request.headers_mut().insert("Origin", "https://example.com".parse().unwrap());
    let refused = tokio_tungstenite::connect_async(request).await.unwrap_err();
    assert!(refused.to_string().contains("403"), "{refused}");
    server.stop().await;
}

#[tokio::test]
async fn an_upgrade_split_over_two_packets_still_connects() {
    let (dispatcher, _hub) = dispatcher();
    let server = start_server(
        dispatcher,
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some(CODE.into()),
            pc_name: "PC".into(),
        },
    )
    .await
    .unwrap();
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream.set_nodelay(true).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\nHost: pc\r\n").await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    stream
        .write_all(
            b"Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
              Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        )
        .await
        .unwrap();
    let mut buf = [0u8; 64];
    let n = timeout(LIMIT, stream.read(&mut buf)).await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 101"));
    server.stop().await;
}

/// A fresh PC: the code on the QR must still be the code tomorrow, even
/// when nothing else was ever saved.
#[tokio::test]
async fn a_new_pairing_code_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("rpca-code-{}", agent_core::protocol::short_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(&path, json!({ "port": port }).to_string()).unwrap();
    let start = || {
        agent_core::AgentHandle::with_platform(
            path.clone(),
            dir.join("history.json"),
            Arc::new(StubPlatform),
        )
    };
    let agent = start();
    let code = agent.pairing_code();
    agent.start().await.unwrap();
    agent.stop().await;
    assert_eq!(start().pairing_code(), code);
    if cfg!(windows) {
        assert!(!std::fs::read_to_string(&path).unwrap().contains(&code));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_pc_tells_the_phone_its_current_address() {
    let (dispatcher, _hub) = dispatcher();
    dispatcher.set_lan_port(8765);
    let server = start_server(
        dispatcher,
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some(CODE.into()),
            pc_name: "PC".into(),
        },
    )
    .await
    .unwrap();
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://{}/", server.addr)).await.unwrap();
    say(&mut ws, json!({"type": "hello", "pairingCode": CODE})).await;
    let hello = hear_type(&mut ws, "hello_ack").await;
    assert_eq!(hello["acks"], true);
    if let Some(host) = agent_core::protocol::lan_ipv4() {
        assert_eq!(hello["lanHost"], json!(host));
        assert_eq!(hello["lanPort"], 8765);
    }
    server.stop().await;
}

/// The PC half of a check over the relay that is really running. The
/// phone half is `phone-app/test/real_relay_test.dart`; both get the
/// same throwaway code in SAYDESK_RELAY_TEST_CODE.
#[tokio::test]
#[ignore = "talks to the real relay"]
async fn real_relay_pc_side() {
    let code = std::env::var("SAYDESK_RELAY_TEST_CODE").expect("a throwaway code");
    let (dispatcher, _hub) = dispatcher();
    let relay = start_relay_with(
        dispatcher,
        agent_core::config::DEFAULT_RELAY_URL.into(),
        code,
        "Test PC".into(),
        RelayTiming::default(),
    );
    let mut state = relay.state.clone();
    timeout(Duration::from_secs(20), async {
        while *state.borrow() != RelayState::Connected {
            state.changed().await.unwrap();
        }
    })
    .await
    .expect("the PC reaches the relay");
    println!("PC_ONLINE");
    tokio::time::sleep(Duration::from_secs(35)).await;
}

/// A PC whose screen plays a short story: two pictures, nothing for a
/// while, a private window, and the screen again.
struct FilmedPc;

struct Story(usize);

impl ScreenVideo for Story {
    fn size(&self) -> (u32, u32) {
        (640, 352)
    }
    fn next(&mut self, _: &CapturePrivacy, fresh: bool) -> Result<VideoEvent, CmdError> {
        self.0 += 1;
        let frame = |data: &[u8]| Ok(VideoEvent::Frame { key: fresh, data: data.to_vec() });
        match self.0 {
            1 => frame(b"one"),
            2 => frame(b"two"),
            3..=70 => Ok(VideoEvent::Still),
            71..=73 => Ok(VideoEvent::Hidden(MaskReason::PasswordField)),
            74 => frame(b"three"),
            _ => Ok(VideoEvent::Still),
        }
    }
    fn set_rate(&mut self, _: u32) {}
}

impl Platform for FilmedPc {
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a serde_json::Map<String, Value>,
        cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult> {
        StubPlatform.execute(command, params, cancel)
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn capture<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: u8,
        _: u32,
        _: &'a CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { panic!("the video is enough") })
    }
    fn open_video(&self, wanted: VideoWanted) -> Result<Box<dyn ScreenVideo>, CmdError> {
        assert_eq!(wanted, VideoWanted { max_width: 640, fps: 30 });
        Ok(Box::new(Story(0)))
    }
}

#[tokio::test]
async fn the_screen_comes_as_video() {
    let server = start_server(
        dispatcher_for(Arc::new(FilmedPc)).0,
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some(CODE.into()),
            pc_name: "PC".into(),
        },
    )
    .await
    .unwrap();
    let url = format!("ws://{}/", server.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    phone.hear_type(&mut ws, "hello_ack").await;
    phone
        .say(&mut ws, json!({"type": "stream", "enabled": true, "fps": 30, "width": 640, "video": "h264"}))
        .await;

    let mut story = Vec::new();
    while story.last().map(String::as_str) != Some("key three") {
        let message = timeout(LIMIT, ws.next()).await.expect("no message").unwrap().unwrap();
        let Message::Binary(data) = message else { continue };
        match phone.open.open(&data).expect("not for us") {
            Frame::Binary(frame) => {
                assert_eq!(&frame[..4], b"SDV1");
                let kind = if frame[4] & 1 == 1 { "key" } else { "next" };
                story.push(format!("{kind} {}", String::from_utf8_lossy(&frame[16..])));
            }
            Frame::Text(text) => {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["type"] == "video" {
                    assert_eq!((&value["width"], &value["height"]), (&json!(640), &json!(352)));
                    story.push("video".into());
                } else if value["type"] == "frame" {
                    assert_eq!((&value["masked"], &value["data"]), (&json!(true), &json!("")));
                    story.push("hidden".into());
                }
            }
        }
    }
    // "next " without words: nothing moved, the picture is still true.
    assert_eq!(story, ["video", "key one", "next two", "next ", "hidden", "video", "key three"]);
    server.stop().await;
}

/// A phone that is let in over Wi-Fi.
async fn phone_at_home(
    dispatcher: Arc<Dispatcher>,
) -> (agent_core::server::ServerHandle, WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>, Phone) {
    let server = start_server(
        dispatcher,
        ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            token: Some(CODE.into()),
            pc_name: "PC".into(),
        },
    )
    .await
    .unwrap();
    let url = format!("ws://{}/", server.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let mut phone = Phone::join(&mut ws, CODE).await;
    phone.say(&mut ws, json!({"type": "hello", "role": "phone"})).await;
    phone.hear_type(&mut ws, "hello_ack").await;
    (server, ws, phone)
}

#[tokio::test]
async fn files_go_both_ways() {
    use agent_core::files::{piece, read_piece, PIECE};
    let here = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("saydesk-both-{}", agent_core::protocol::short_id()));
    std::fs::create_dir_all(&here).unwrap();
    let (dispatcher, _) = dispatcher();
    dispatcher.files().keep_in(here.clone());
    let news = Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = news.clone();
    dispatcher.set_notice_sink(Some(Arc::new(move |line| heard.lock().unwrap().push(line))));
    let (server, mut ws, mut phone) = phone_at_home(dispatcher.clone()).await;

    // From the phone, in two pieces.
    let photo: Vec<u8> = (0..PIECE + 1000).map(|n| (n % 251) as u8).collect();
    phone
        .say(&mut ws, json!({"type": "file_put", "id": 7, "key": "k1", "name": "photo.jpg", "size": photo.len()}))
        .await;
    loop {
        let next = phone.hear_type(&mut ws, "file_next").await;
        let from = next["offset"].as_u64().unwrap() as usize;
        let upto = (from + PIECE).min(photo.len());
        let Frame::Binary(sealed) = phone.seal.seal(&Frame::Binary(piece(7, from as u64, &photo[from..upto])))
        else {
            panic!()
        };
        ws.send(Message::Binary(sealed.into())).await.unwrap();
        if upto == photo.len() {
            break;
        }
    }
    let saved = phone.hear_type(&mut ws, "file_saved").await;
    assert_eq!(saved["name"], "photo.jpg");
    assert_eq!(std::fs::read(here.join("photo.jpg")).unwrap(), photo);
    assert!(news.lock().unwrap()[0].starts_with("photo.jpg from your phone is in"));

    // And back again.
    let command = json!({"path": here.join("photo.jpg").display().to_string()});
    let sent = dispatcher
        .execute_structured("send_file", command.as_object().unwrap().clone(), "phone")
        .await;
    assert!(sent.ok, "{}", sent.message);
    let offer = phone.hear_type(&mut ws, "file_offer").await;
    assert_eq!((&offer["name"], offer["size"].as_u64()), (&json!("photo.jpg"), Some(photo.len() as u64)));
    let mut got = Vec::new();
    while got.len() < photo.len() {
        phone.say(&mut ws, json!({"type": "file_get", "id": offer["id"], "offset": got.len()})).await;
        loop {
            let message = timeout(LIMIT, ws.next()).await.expect("no message").unwrap().unwrap();
            let Message::Binary(data) = message else { continue };
            if let Some(Frame::Binary(frame)) = phone.open.open(&data) {
                let (_, offset, bytes) = read_piece(&frame).unwrap();
                assert_eq!(offset as usize, got.len());
                got.extend_from_slice(bytes);
                break;
            }
        }
    }
    assert_eq!(got, photo);
    server.stop().await;
    let _ = std::fs::remove_dir_all(here);
}

/// A PC where something is copied.
#[derive(Default)]
struct CopyingPc {
    copied: std::sync::Mutex<(u32, Option<String>)>,
    got: std::sync::Mutex<Vec<String>>,
}

impl Platform for CopyingPc {
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a serde_json::Map<String, Value>,
        _cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult> {
        if command == "clipboard_set" {
            self.got.lock().unwrap().push(params["text"].as_str().unwrap().to_string());
        }
        Box::pin(async { Ok(agent_core::protocol::HandlerOutput::msg("done")) })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn capture<'a>(
        &'a self,
        _monitor: &'a str,
        _format: &'a str,
        _quality: u8,
        _max_width: u32,
        _privacy: &'a CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { Err(CmdError::new("no_capture", "fake")) })
    }
    fn copied(&self, seen: Option<u32>) -> Option<(u32, Option<String>)> {
        let now = self.copied.lock().unwrap().clone();
        (seen != Some(now.0)).then_some(now)
    }
}

#[tokio::test]
async fn the_pc_answers_in_the_language_of_the_phone() {
    let (dispatcher, hub) = dispatcher();
    let (server, mut ws, mut phone) = phone_at_home(dispatcher).await;
    let stop = |id: &str| json!({"type": "action", "action": "no_such_thing", "id": id});

    phone.say(&mut ws, stop("a")).await;
    let english = phone.hear_type(&mut ws, "result").await["message"].as_str().unwrap().to_string();
    assert!(english.is_ascii(), "{english}");

    phone.say(&mut ws, json!({"type": "language", "lang": "bn"})).await;
    phone.say(&mut ws, stop("b")).await;
    let bangla = phone.hear_type(&mut ws, "result").await;
    assert_eq!(bangla["ok"], false);
    assert!(!bangla["message"].as_str().unwrap().is_ascii(), "{bangla}");

    // A question too, with the name of its yes button.
    let asking = tokio::spawn(async move { hub.ask("confirm", "Turn Wi-Fi on?", Duration::from_secs(5)).await });
    let question = phone.hear_type(&mut ws, "confirm").await;
    assert_eq!(question["message"], "Wi-Fi চালু করব?");
    assert_eq!(question["yes"], "চালু করুন");
    phone.say(&mut ws, json!({"type": "confirm_result", "id": question["id"], "approved": true})).await;
    let _ = asking.await;
    server.stop().await;
}

#[tokio::test]
async fn copied_text_goes_over_only_when_the_user_wants_it() {
    let pc = Arc::new(CopyingPc::default());
    let copy = |text: Option<&str>| {
        let mut now = pc.copied.lock().unwrap();
        *now = (now.0 + 1, text.map(str::to_string));
    };
    let (dispatcher, _) = dispatcher_for(pc.clone());
    agent_core::clipboard::watch(&dispatcher);
    let (server, mut ws, mut phone) = phone_at_home(dispatcher.clone()).await;

    // Off: the phone's text is not taken.
    phone.say(&mut ws, json!({"type": "clipboard", "text": "no"})).await;
    copy(Some("copied while it was off"));
    let on = json!({"type": "settings_update", "settings": {"clipboardSync": true}});
    phone.say(&mut ws, on).await;
    assert_eq!(phone.hear_type(&mut ws, "settings").await["settings"]["clipboardSync"], true);
    tokio::time::sleep(Duration::from_millis(1_000)).await;

    copy(None); // A password manager.
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    copy(Some("from the PC"));
    assert_eq!(phone.hear_type(&mut ws, "clipboard").await["text"], "from the PC");
    phone.say(&mut ws, json!({"type": "clipboard", "text": "from the phone"})).await;
    until("the PC has it", || pc.got.lock().unwrap().contains(&"from the phone".to_string())).await;
    assert_eq!(*pc.got.lock().unwrap(), ["from the phone"]);
    server.stop().await;
}
