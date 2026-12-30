//! Wire protocol types, byte-compatible with the v1 phone app
//! (inventory §4–§5, §10). All app messages are JSON text over WebSocket.

use serde_json::{json, Map, Value};

pub const AGENT_NAME: &str = "RemotePcAgent";
pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_WS_MESSAGE_BYTES: usize = 1_000_000;
pub const MAX_RELAY_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// One WebSocket frame on a phone session: JSON text, or binary
/// (voice RPA1 audio; relay forwards binary verbatim).
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Text(String),
    Binary(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct CommandRequest {
    pub id: String,
    pub command: Option<String>,
    pub text: Option<String>,
    pub params: Map<String, Value>,
}

impl CommandRequest {
    pub fn new_text(text: impl Into<String>) -> Self {
        Self { id: short_id(), command: None, text: Some(text.into()), params: Map::new() }
    }
    pub fn new_command(command: impl Into<String>, params: Map<String, Value>) -> Self {
        Self { id: short_id(), command: Some(command.into()), text: None, params }
    }

    /// Legacy structured/free-text JSON (HTTP POST /command, untyped WS).
    pub fn from_json(text: &str) -> Result<Self, CmdError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| CmdError::new("bad_json", format!("That message could not be read: {e}")))?;
        let obj = value.as_object().ok_or_else(|| {
            CmdError::new("bad_json", "A request must be a JSON object.")
        })?;
        Ok(Self {
            id: as_text(obj.get("id")).unwrap_or_else(short_id),
            command: as_text(obj.get("command")),
            text: as_text(obj.get("text")),
            params: obj
                .get("params")
                .and_then(|p| p.as_object().cloned())
                .unwrap_or_default(),
        })
    }
}

fn as_text(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string().trim_matches('"').to_string()),
    }
}

/// 32-char random id. Confirm/question ids are bearer handles for
/// pending approvals, so they need real entropy; fail closed rather
/// than emitting a predictable id if OS randomness is unavailable.
pub fn short_id() -> String {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).expect("OS randomness unavailable for session id");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone)]
pub struct CommandResult {
    pub id: String,
    pub ok: bool,
    pub command: Option<String>,
    pub message: String,
    pub data: Option<Value>,
    pub error: Option<String>,
}

impl CommandResult {
    pub fn ok(id: &str, command: &str, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            id: id.to_string(),
            ok: true,
            command: Some(command.to_string()),
            message: message.into(),
            data,
            error: None,
        }
    }
    pub fn err(
        id: &str,
        command: Option<&str>,
        code: &str,
        message: impl Into<String>,
        data: Option<Value>,
    ) -> Self {
        Self {
            id: id.to_string(),
            ok: false,
            command: command.map(|c| c.to_string()),
            message: message.into(),
            data,
            error: Some(code.to_string()),
        }
    }

    /// Full CommandResult JSON (HTTP / legacy WS), v1 field order.
    pub fn to_json(&self) -> String {
        let mut obj = Map::new();
        obj.insert("id".into(), json!(self.id));
        obj.insert("ok".into(), json!(self.ok));
        obj.insert(
            "command".into(),
            self.command.as_ref().map_or(Value::Null, |c| json!(c)),
        );
        obj.insert("message".into(), json!(self.message));
        obj.insert("timestamp".into(), json!(now_iso8601()));
        if let Some(data) = &self.data {
            obj.insert("data".into(), data.clone());
        }
        if let Some(error) = &self.error {
            obj.insert("error".into(), json!(error));
        }
        Value::Object(obj).to_string()
    }

    /// Phone `result` forwarding (inventory §4.2): always
    /// type/id/ok/message; error only if present; suggestions only if a
    /// non-empty array; whitelisted scalar data keys only. All other
    /// handler data is dropped, exactly as v1.
    pub fn to_phone_result(&self) -> String {
        let mut obj = Map::new();
        obj.insert("type".into(), json!("result"));
        obj.insert("id".into(), json!(self.id));
        obj.insert("ok".into(), json!(self.ok));
        obj.insert("message".into(), json!(self.message));
        if let Some(error) = &self.error {
            obj.insert("error".into(), json!(error));
        }
        if let Some(data) = self.data.as_ref().and_then(|d| d.as_object()) {
            if let Some(s) = data.get("suggestions") {
                if s.as_array().is_some_and(|a| !a.is_empty()) {
                    obj.insert("suggestions".into(), s.clone());
                }
            }
            for key in ["needsConfirmation", "x", "y", "confidence",
                        "expiresInSeconds", "masked", "maskReason"] {
                if let Some(v) = data.get(key) {
                    obj.insert(key.into(), v.clone());
                }
            }
        }
        Value::Object(obj).to_string()
    }
}

/// What a command handler returns on success.
#[derive(Debug, Clone)]
pub struct HandlerOutput {
    pub message: String,
    pub data: Option<Value>,
}

impl HandlerOutput {
    pub fn msg(message: impl Into<String>) -> Self {
        Self { message: message.into(), data: None }
    }
    pub fn with_data(message: impl Into<String>, data: Value) -> Self {
        Self { message: message.into(), data: Some(data) }
    }
}

/// An expected, user-facing failure with a stable error code.
#[derive(Debug, Clone)]
pub struct CmdError {
    pub code: String,
    pub message: String,
    pub data: Option<Value>,
}

impl CmdError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into(), data: None }
    }
    pub fn with_data(code: &str, message: impl Into<String>, data: Value) -> Self {
        Self { code: code.to_string(), message: message.into(), data: Some(data) }
    }
}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for CmdError {}

pub type CmdResult = Result<HandlerOutput, CmdError>;

// ---- typed param accessors (v1 Params semantics) -----------------------

pub fn param_string(params: &Map<String, Value>, name: &str) -> Option<String> {
    params.get(name).and_then(|v| v.as_str()).map(|s| s.to_string())
}

pub fn require_string(params: &Map<String, Value>, name: &str, what: &str) -> Result<String, CmdError> {
    match param_string(params, name) {
        Some(s) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(CmdError::new(
            "missing_param",
            format!("{what} is missing."),
        )),
    }
}

pub fn param_int(params: &Map<String, Value>, name: &str, fallback: i64) -> i64 {
    match params.get(name) {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|d| d.round() as i64))
            .unwrap_or(fallback),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(fallback),
        _ => fallback,
    }
}

pub fn param_bool(params: &Map<String, Value>, name: &str, fallback: bool) -> bool {
    match params.get(name) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.trim().parse().unwrap_or(fallback),
        _ => fallback,
    }
}

// ---- phone message builders ---------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcState {
    Awake,
    Locked,
    Sleeping,
}

impl PcState {
    pub fn as_str(&self) -> &'static str {
        match self {
            PcState::Awake => "awake",
            PcState::Locked => "locked",
            PcState::Sleeping => "sleeping",
        }
    }
}

pub fn hello_ack(pc_name: &str, state: PcState) -> String {
    json!({"type": "hello_ack", "pcName": pc_name, "state": state.as_str()}).to_string()
}

pub fn status_msg(pc_name: &str, state: PcState, id: Option<&str>) -> String {
    let mut obj = Map::new();
    obj.insert("type".into(), json!("status"));
    obj.insert("state".into(), json!(state.as_str()));
    obj.insert("pcName".into(), json!(pc_name));
    if let Some(id) = id {
        obj.insert("id".into(), json!(id));
    }
    Value::Object(obj).to_string()
}

pub fn auth_error(message: &str) -> String {
    json!({"type": "auth_error", "message": message}).to_string()
}

pub fn pong(id: Option<&str>) -> String {
    let mut obj = Map::new();
    obj.insert("type".into(), json!("pong"));
    obj.insert("id".into(), id.map_or(Value::Null, |i| json!(i)));
    Value::Object(obj).to_string()
}

pub fn confirm_ask(id: &str, message: &str) -> String {
    json!({
        "type": "confirm", "id": id, "message": message,
        "yes": crate::dispatcher::yes_for_question(message),
    })
    .to_string()
}

pub fn routine_ask(id: &str, message: &str) -> String {
    json!({"type": "routine_proposal", "id": id, "message": message}).to_string()
}

pub fn notice(message: &str) -> String {
    json!({"type": "notice", "message": message}).to_string()
}

/// Stream frame (carries fps + quality).
pub fn stream_frame(
    width: u32,
    height: u32,
    fps: u32,
    quality: u32,
    masked: bool,
    mask_reason: Option<&str>,
    base64_jpeg: &str,
) -> String {
    json!({
        "type": "frame", "format": "jpeg", "width": width, "height": height,
        "fps": fps, "quality": quality, "masked": masked,
        "maskReason": mask_reason, "data": base64_jpeg,
    })
    .to_string()
}

/// Screenshot follow-up frame (omits fps/quality, as v1).
pub fn screenshot_frame(
    width: u32,
    height: u32,
    masked: bool,
    mask_reason: Option<&str>,
    base64_jpeg: &str,
) -> String {
    json!({
        "type": "frame", "format": "jpeg", "width": width, "height": height,
        "masked": masked, "maskReason": mask_reason, "data": base64_jpeg,
    })
    .to_string()
}

/// Fixed-time UTF-8 comparison for the pairing code.
pub fn fixed_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as u32;
    }
    diff == 0
}

/// Local ISO-8601 with offset, 7 fractional digits (v1 round-trip shape).
pub fn now_iso8601() -> String {
    let now = chrono::Local::now();
    let base = now.format("%Y-%m-%dT%H:%M:%S");
    let frac = now.timestamp_subsec_nanos() / 100; // 7 digits
    let offset = now.format("%:z");
    format!("{base}.{frac:07}{offset}")
}

pub fn machine_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "PC".to_string())
}

// ---- pairing payload (QR) ------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct PairingPayload {
    pub host: String,
    pub port: u16,
    pub code: String,
    pub pc_name: String,
    pub relay_url: Option<String>,
}

impl PairingPayload {
    /// Exact v1 QR JSON shape/field order; relay fields only when set.
    pub fn to_qr_json(&self) -> String {
        let mut obj = Map::new();
        obj.insert("app".into(), json!("remote-pc-agent"));
        obj.insert("host".into(), json!(self.host));
        obj.insert("port".into(), json!(self.port));
        obj.insert("code".into(), json!(self.code));
        obj.insert("pcName".into(), json!(self.pc_name));
        if let Some(relay) = &self.relay_url {
            if !relay.trim().is_empty() {
                obj.insert("mode".into(), json!("relay"));
                obj.insert("relayUrl".into(), json!(relay));
            }
        }
        // This PC speaks the encrypted link (see secure.rs).
        obj.insert("secure".into(), json!(1));
        Value::Object(obj).to_string()
    }
}

/// Best LAN IPv4 for the QR payload (v1 ranking approximated with the
/// UDP-route trick; full interface enumeration needs a platform call).
/// Returns None when no route exists.
pub fn lan_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        return None;
    }
    Some(ip.to_string())
}

/// The hardware address of the network card this PC is on the home
/// network with ("AA:BB:CC:DD:EE:FF"). A phone on the same Wi-Fi can
/// wake the sleeping PC with it.
#[cfg(windows)]
pub fn lan_mac() -> Option<String> {
    use windows::Win32::NetworkManagement::IpHelper::{GetAdaptersInfo, IP_ADAPTER_INFO};
    let ip = lan_ipv4()?;
    let mut size = 0u32;
    // SAFETY: the first call only asks for the size; the second gets a
    // buffer of that size, aligned for the struct. The list inside it is
    // read while the buffer lives.
    unsafe {
        GetAdaptersInfo(None, &mut size);
        let room = (size as usize).div_ceil(std::mem::size_of::<IP_ADAPTER_INFO>()).max(1);
        let mut buffer = vec![IP_ADAPTER_INFO::default(); room];
        if GetAdaptersInfo(Some(buffer.as_mut_ptr()), &mut size) != 0 {
            return None;
        }
        let mut next: *const IP_ADAPTER_INFO = buffer.as_ptr();
        while let Some(card) = next.as_ref() {
            let mut address: *const _ = &card.IpAddressList;
            while let Some(one) = address.as_ref() {
                let text: String = one
                    .IpAddress
                    .String
                    .iter()
                    .take_while(|c| **c != 0)
                    .map(|c| *c as u8 as char)
                    .collect();
                if text == ip && card.AddressLength == 6 {
                    let parts: Vec<String> = card.Address[..6].iter().map(|b| format!("{b:02X}")).collect();
                    return Some(parts.join(":"));
                }
                address = one.Next;
            }
            next = card.Next;
        }
    }
    None
}
#[cfg(not(windows))]
pub fn lan_mac() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_result_whitelist() {
        let r = CommandResult::ok(
            "p1",
            "clipboard_get",
            "Here is the copied text.",
            Some(json!({"text": "secret", "length": 6, "masked": false, "maskReason": null})),
        );
        let v: Value = serde_json::from_str(&r.to_phone_result()).unwrap();
        assert_eq!(v["type"], "result");
        assert!(v.get("text").is_none(), "clipboard text must not reach phone");
        assert!(v.get("length").is_none());
        assert_eq!(v["masked"], false);
        assert!(v.get("error").is_none());
    }

    #[test]
    fn full_result_shape() {
        let r = CommandResult::err("1", Some("open_app"), "app_not_found", "পাইনি", None);
        let v: Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(v["error"], "app_not_found");
        assert!(v.get("data").is_none());
        assert!(v["timestamp"].as_str().unwrap().contains('T'));
    }

    #[test]
    fn pairing_payload_shapes() {
        let direct = PairingPayload {
            host: "192.168.0.130".into(), port: 8765,
            code: "ABCD".into(), pc_name: "DESKTOP-X".into(), relay_url: None,
        };
        assert_eq!(
            direct.to_qr_json(),
            r#"{"app":"remote-pc-agent","host":"192.168.0.130","port":8765,"code":"ABCD","pcName":"DESKTOP-X","secure":1}"#
        );
        let relay = PairingPayload { relay_url: Some("https://x.workers.dev".into()), ..direct };
        assert!(relay.to_qr_json().contains(r#""mode":"relay","relayUrl":"https://x.workers.dev""#));
    }

    #[test]
    fn request_from_json_coercion() {
        let r = CommandRequest::from_json(r#"{"id":42,"command":"open_app","params":{"name":"chrome"}}"#).unwrap();
        assert_eq!(r.id, "42");
        assert_eq!(r.command.as_deref(), Some("open_app"));
        assert!(CommandRequest::from_json("[1]").is_err());
        assert!(CommandRequest::from_json("nope").is_err());
    }
}
