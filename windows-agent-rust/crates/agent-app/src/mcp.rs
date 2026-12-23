//! MCP server mode: `saydesk mcp` — stdio JSON-RPC 2.0 server so
//! another AI assistant (Claude Code, etc.) can drive this PC
//! through SayDesk.
//!
//! Safety boundary, deliberately narrow:
//! - Tools are the safe subset of the built-in catalog only. There is
//!   no shell tool, and the raw-input commands (`key_press`,
//!   `mouse_move`, `mouse_click`) and `clipboard_get` are NOT
//!   exposed: another AI gets named actions and `vision_click`
//!   (find-then-confirm), not arbitrary keystrokes or clipboard
//!   reads.
//! - Every call runs through the same core dispatcher as the phone
//!   and desk: GUI permission toggles hard-block, masking applies to
//!   screenshots, everything is action-logged.
//! - Gated/destructive catalog commands refuse unless the caller
//!   passes `"confirm": true` in the tool arguments. That flag is
//!   the MCP client's explicit statement that the user agreed; the
//!   tool descriptions tell the client to ask the user first.
//!   `vision_click` additionally keeps its own two-step
//!   locate-then-confirm flow.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

/// Catalog commands never exposed over MCP, with the reason.
#[cfg(feature = "core")]
const EXCLUDED: &[&str] = &[
    "key_press",     // raw keystrokes
    "mouse_move",    // raw coordinates
    "mouse_click",   // raw coordinates; vision_click is the safe path
    "clipboard_get", // reads whatever the user last copied
];

/// Parameter schema per catalog command (name, JSON type, required).
/// Mirrors `agent_core::catalog` params strings.
#[cfg(feature = "core")]
fn param_schema(command: &str) -> Vec<(&'static str, &'static str, bool, &'static str)> {
    // (name, type, required, description)
    match command {
        "open_app" | "close_app" => vec![("name", "string", true, "App name, e.g. chrome")],
        "open_folder" => vec![("path", "string", true, "Folder name (downloads, documents) or full path")],
        "search_file" => vec![
            ("query", "string", true, "File name to search for"),
            ("maxResults", "integer", false, "Maximum results"),
        ],
        "screenshot" => vec![
            ("format", "string", false, "jpeg or png (default jpeg)"),
            ("maxWidth", "integer", false, "Downscale to this width"),
            ("monitor", "string", false, "all or primary"),
        ],
        "volume" => vec![
            ("action", "string", true, "up, down, set, mute, unmute or get"),
            ("level", "integer", false, "Level 0-100 for set"),
        ],
        "clipboard_set" => vec![("text", "string", true, "Text to put on the clipboard")],
        "open_url" => vec![("url", "string", true, "URL to open in the browser")],
        "mouse_scroll" => vec![
            ("amount", "integer", true, "Positive scrolls up/right, negative down/left"),
            ("axis", "string", false, "vertical or horizontal"),
        ],
        "vision_click" => vec![
            ("target", "string", false, "What to find and click, e.g. the Save button. Omit with confirm=true to click the located target."),
            ("button", "string", false, "left, right or middle"),
            ("double", "boolean", false, "Double click"),
        ],
        "type_text" => vec![("text", "string", true, "Text to type into the focused field")],
        "routine_disable" | "routine_enable" => {
            vec![("target", "string", false, "Routine/app name")]
        }
        "brightness" => vec![
            ("action", "string", true, "up, down, set or get"),
            ("level", "integer", false, "Level 0-100 for set"),
        ],
        "media_control" => vec![("action", "string", true, "play_pause, next or previous")],
        "create_folder" => vec![
            ("name", "string", true, "Folder name"),
            ("parent", "string", false, "Parent path (default: home)"),
        ],
        "wifi_control" => vec![("action", "string", true, "on or off")],
        "dark_mode" => vec![("action", "string", true, "on, off or toggle")],
        "zip_path" => vec![("path", "string", true, "Explicit file/folder path to zip")],
        "timer_set" => vec![
            ("seconds", "integer", true, "Seconds from now"),
            ("text", "string", false, "Reminder label"),
        ],
        "timer_cancel" => vec![("id", "string", false, "Timer id (omit to cancel all)")],
        "find_in_page" => vec![("query", "string", false, "Text to find")],
        "rename_path" => vec![
            ("path", "string", true, "Explicit file/folder path"),
            ("newName", "string", true, "New name"),
        ],
        _ => vec![],
    }
}

#[cfg(feature = "core")]
fn needs_confirm(command: &str) -> bool {
    agent_core::catalog::is_gated(command) || agent_core::catalog::is_dangerous(command)
}

#[cfg(feature = "core")]
fn tool_list() -> Value {
    let tools: Vec<Value> = agent_core::catalog::CATALOG
        .iter()
        .filter(|c| !EXCLUDED.contains(&c.name))
        .map(|c| {
            let mut properties = serde_json::Map::new();
            let mut required: Vec<Value> = Vec::new();
            for (name, ty, req, desc) in param_schema(c.name) {
                properties.insert(
                    name.to_string(),
                    json!({ "type": ty, "description": desc }),
                );
                if req {
                    required.push(json!(name));
                }
            }
            let mut description = format!("{}. Example: {}", c.description, c.example);
            if c.params != "—" {
                description.push_str(&format!(" Params: {}.", c.params));
            }
            if needs_confirm(c.name) {
                properties.insert(
                    "confirm".to_string(),
                    json!({
                        "type": "boolean",
                        "description": "Must be true, and only after the user agreed to this exact action. Without it SayDesk refuses."
                    }),
                );
                description.push_str(
                    " SAFETY-GATED: ask the user first, then pass confirm=true. Without confirm=true this refuses and does nothing.",
                );
            }
            if c.name == "screenshot" {
                description.push_str(
                    " The image is privacy-masked by SayDesk before it is returned (password/banking screens are hidden).",
                );
            }
            if c.name == "vision_click" {
                description.push_str(
                    " Two steps: first call with target (moves the cursor, does not click), show the user where, then call again with confirm=true and no target to click.",
                );
            }
            json!({
                "name": c.name,
                "description": description,
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": required,
                }
            })
        })
        .collect();
    json!({ "tools": tools })
}

#[cfg(not(feature = "core"))]
fn tool_list() -> Value {
    json!({ "tools": [] })
}

fn rpc_result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn tool_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true
    })
}

/// Handle one JSON-RPC message. Returns None for notifications.
/// Pure apart from the injected executor, so protocol behavior is
/// unit-testable without a PC.
pub fn handle_message(
    msg: &Value,
    execute: &dyn Fn(&str, &serde_json::Map<String, Value>) -> Value,
) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg["method"].as_str().unwrap_or("");
    // Notifications (no id) never get a reply.
    let id = id?;
    match method {
        "initialize" => {
            let client_version = msg["params"]["protocolVersion"]
                .as_str()
                .unwrap_or("2024-11-05");
            Some(rpc_result(
                &id,
                json!({
                    "protocolVersion": client_version,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "saydesk",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "SayDesk controls the user's Windows PC through named catalog actions only. There is no shell and no raw keystroke tool. Safety-gated tools refuse unless you pass confirm=true after the user agreed to that exact action. Screenshots are privacy-masked. GUI permission toggles on the PC can block actions; report refusals to the user instead of retrying around them."
                }),
            ))
        }
        "ping" => Some(rpc_result(&id, json!({}))),
        "tools/list" => Some(rpc_result(&id, tool_list())),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or("");
            if name.is_empty() {
                return Some(rpc_error(&id, -32602, "tools/call needs params.name"));
            }
            let args = msg["params"]["arguments"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            Some(rpc_result(&id, execute(name, &args)))
        }
        _ => Some(rpc_error(&id, -32601, &format!("Method not found: {method}"))),
    }
}

/// Execute one tool call through the core dispatcher with the MCP
/// safety gates. Returns the MCP tool-result object.
#[cfg(feature = "core")]
fn execute_tool(
    headless: &crate::cli::HeadlessAgent,
    name: &str,
    args: &serde_json::Map<String, Value>,
) -> Value {
    if EXCLUDED.contains(&name) {
        return tool_error(&format!(
            "'{name}' is not available over MCP. SayDesk exposes named catalog actions only, no shell and no raw keystrokes. Use vision_click to click something you can describe."
        ));
    }
    if agent_core::catalog::entry(name).is_none() {
        return tool_error(&format!(
            "Unknown SayDesk action '{name}'. Call tools/list for the available actions."
        ));
    }
    let confirm = args
        .get("confirm")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut params = args.clone();
    params.remove("confirm");

    // vision_click two-step: a confirm with no target clicks the
    // previously located spot; a target only locates.
    if name == "vision_click" {
        let has_target = params
            .get("target")
            .and_then(|v| v.as_str())
            .is_some_and(|t| !t.trim().is_empty());
        if confirm && !has_target {
            params.insert("confirm".into(), json!(true));
        } else if !has_target {
            return tool_error(
                "vision_click needs a target to find first. Call with target, then call again with confirm=true (no target) to click.",
            );
        }
        // Locate step: no confirm needed, nothing is clicked yet. For
        // another AI every click is asked about, not only risky ones.
        params.insert("ask".into(), json!(true));
        return run_dispatcher(headless, name, params, "mcp");
    }

    if needs_confirm(name) && !confirm {
        return tool_error(&format!(
            "Refused: '{name}' is safety-gated in SayDesk. Ask the user about this exact action first; if they agree, call again with \"confirm\": true. Nothing was done."
        ));
    }
    // With confirm=true the MCP client states the user agreed; run
    // as brain-confirmed (same as the desk GUI after a yes). GUI
    // permission toggles still hard-block inside the dispatcher.
    let source = if needs_confirm(name) { "brain-confirmed" } else { "mcp" };
    run_dispatcher(headless, name, params, source)
}

#[cfg(feature = "core")]
fn run_dispatcher(
    headless: &crate::cli::HeadlessAgent,
    name: &str,
    params: serde_json::Map<String, Value>,
    source: &str,
) -> Value {
    let dispatcher = headless.agent.dispatcher().clone();
    let name_owned = name.to_string();
    let source_owned = source.to_string();
    let result = headless.runtime.block_on(async move {
        dispatcher
            .execute_structured(&name_owned, params, &source_owned)
            .await
    });
    result_to_tool(&result)
}

#[cfg(feature = "core")]
fn result_to_tool(result: &agent_core::CommandResult) -> Value {
    let mut content: Vec<Value> = Vec::new();
    let mut text = result.message.clone();
    if let Some(data) = &result.data {
        if let Some(b64) = data["imageBase64"].as_str() {
            // Screenshot: MCP image content, base64 kept out of text.
            let mime = if data["format"].as_str() == Some("png") {
                "image/png"
            } else {
                "image/jpeg"
            };
            content.push(json!({
                "type": "image",
                "data": b64,
                "mimeType": mime
            }));
            if data["masked"].as_bool().unwrap_or(false) {
                text.push_str(" (masked as sensitive by SayDesk)");
            }
        } else if !data.is_null() {
            let compact = data.to_string();
            if compact.len() <= 2000 {
                text = format!("{text}\n{compact}");
            }
        }
    }
    if !result.ok {
        if let Some(code) = &result.error {
            text = format!("{text} (error: {code})");
        }
    }
    content.insert(0, json!({ "type": "text", "text": text }));
    json!({ "content": content, "isError": !result.ok })
}

/// `saydesk mcp`: read newline-delimited JSON-RPC from stdin, write
/// replies to stdout. Logs go to stderr only.
pub fn run_stdio() -> i32 {
    #[cfg(feature = "core")]
    let headless = {
        let secrets = crate::providers::default_store();
        match crate::cli::build_headless_agent(&secrets) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("saydesk mcp: {e}");
                return 1;
            }
        }
    };
    eprintln!(
        "SayDesk MCP server ready on stdio ({} tools). Safety gates are on.",
        tool_list()["tools"].as_array().map(|t| t.len()).unwrap_or(0)
    );
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(msg) => {
                #[cfg(feature = "core")]
                let execute = |name: &str, args: &serde_json::Map<String, Value>| {
                    execute_tool(&headless, name, args)
                };
                #[cfg(not(feature = "core"))]
                let execute = |_name: &str, _args: &serde_json::Map<String, Value>| {
                    tool_error(
                        "This SayDesk build has no real core (mock-only), so MCP actions cannot run. Build the normal app.",
                    )
                };
                handle_message(&msg, &execute)
            }
            Err(_) => Some(rpc_error(&Value::Null, -32700, "Parse error: not valid JSON")),
        };
        if let Some(reply) = reply {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo_execute(name: &str, _args: &serde_json::Map<String, Value>) -> Value {
        json!({ "content": [{ "type": "text", "text": format!("ran {name}") }], "isError": false })
    }

    #[test]
    fn initialize_ping_and_unknown_method() {
        let msg = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}});
        let reply = handle_message(&msg, &echo_execute).unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(reply["result"]["serverInfo"]["name"], "saydesk");

        let msg = json!({"jsonrpc":"2.0","id":2,"method":"ping"});
        assert!(handle_message(&msg, &echo_execute).unwrap()["result"].is_object());

        let msg = json!({"jsonrpc":"2.0","id":3,"method":"resources/list"});
        let reply = handle_message(&msg, &echo_execute).unwrap();
        assert_eq!(reply["error"]["code"], -32601);

        // Notification: no reply.
        let msg = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        assert!(handle_message(&msg, &echo_execute).is_none());
    }

    #[cfg(feature = "core")]
    #[test]
    fn tool_list_excludes_raw_input_and_marks_gates() {
        let list = tool_list();
        let tools = list["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        for banned in ["key_press", "mouse_click", "mouse_move", "clipboard_get"] {
            assert!(!names.contains(&banned), "{banned} must not be exposed");
        }
        assert!(names.contains(&"open_app") && names.contains(&"vision_click"));
        let shutdown = tools.iter().find(|t| t["name"] == "shutdown_pc").unwrap();
        assert!(shutdown["inputSchema"]["properties"]["confirm"].is_object());
        assert!(shutdown["description"].as_str().unwrap().contains("SAFETY-GATED"));
        let ping = tools.iter().find(|t| t["name"] == "ping").unwrap();
        assert!(ping["inputSchema"]["properties"]["confirm"].is_null());
    }
}
