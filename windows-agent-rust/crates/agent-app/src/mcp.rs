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
//! - A command that closes, deletes, clicks, restarts or types into a
//!   command window waits for a person: SayDesk shows its own window on
//!   this PC (ask.rs) with the exact action. Nothing in the tool
//!   arguments can stand in for that answer, because the caller writes
//!   them. A web page that talked the other AI into something gets no
//!   further than that window.
//! - While such a question is open, every other call is refused, from
//!   any MCP server of this PC, so no AI can press the button itself.

use std::io::{BufRead, Write};

use serde_json::{json, Map, Value};

#[cfg(feature = "core")]
use crate::ask::{self, Answer, Question};

/// Catalog commands never exposed over MCP, with the reason.
#[cfg(feature = "core")]
const EXCLUDED: &[&str] = &[
    "key_press",     // raw keystrokes
    "mouse_move",    // raw coordinates
    "mouse_click",   // raw coordinates; vision_click is the safe path
    "clipboard_get", // reads whatever the user last copied
    "click_path",    // many clicks for one yes; vision_click asks for each
];

/// Parameter schema per catalog command (name, JSON type, required).
/// Mirrors `agent_core::catalog` params strings.
#[cfg(feature = "core")]
fn param_schema(command: &str) -> Vec<(&'static str, &'static str, bool, &'static str)> {
    // (name, type, required, description)
    match command {
        "open_app" | "close_app" => vec![("name", "string", true, "App name, e.g. chrome")],
        "open_folder" => vec![("path", "string", true, "Folder name (downloads, documents) or full path")],
        "send_file" => vec![
            ("query", "string", false, "Name, kind or \"latest\", e.g. latest pdf"),
            ("path", "string", false, "Full path, if known"),
        ],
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
            ("target", "string", true, "What to find and click, e.g. the Save button"),
            ("button", "string", false, "left, right or middle"),
            ("double", "boolean", false, "Double click"),
        ],
        "list_screen" => vec![("about", "string", false, "Words to look for")],
        "draw_picture" => vec![
            ("what", "string", true, "What to draw, e.g. cat"),
            ("where", "string", false, "screen, paint or app"),
            ("svg", "string", false, "Own drawing, only lines, on a 0-1000 grid"),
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
            ("parent", "string", false, "Folder it goes in: a path or a folder's name (default: home)"),
        ],
        "create_file" => vec![
            ("name", "string", true, "File name, for example notes.txt"),
            ("parent", "string", false, "Folder it goes in: a path or a folder's name (default: Documents)"),
            ("text", "string", false, "What stands in the file; leave out for an empty file"),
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
                description.push_str(
                    " SayDesk asks the person at this PC in a window of its own first, and answers when they have chosen. This can take a minute.",
                );
            }
            if c.name == "screenshot" {
                description.push_str(
                    " The image is privacy-masked by SayDesk before it is returned (password/banking screens are hidden).",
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
    execute: &dyn Fn(&str, &Map<String, Value>) -> Value,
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
                    "instructions": "SayDesk controls the user's Windows PC through named catalog actions only. There is no shell and no raw keystroke tool. For actions that close, delete, click or restart, SayDesk itself asks the person at the PC; you cannot answer for them. When they say no, or nobody answers, tell the user and do not try the same thing in another way. Screenshots are privacy-masked. Permission switches on the PC can block actions too."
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

/// Only the parameters the tool list names. Anything else a caller adds
/// (screen coordinates, "risky": false, "confirm": true) is dropped.
#[cfg(feature = "core")]
fn known_params(name: &str, args: &Map<String, Value>) -> Map<String, Value> {
    param_schema(name)
        .into_iter()
        .filter_map(|(key, ..)| args.get(key).map(|v| (key.to_string(), v.clone())))
        .collect()
}

/// Text that would run as a command: into a command window, or with a
/// line break, which presses Enter in whatever is in front.
#[cfg(feature = "core")]
fn typing_needs_a_person(text: &str, front_program: Option<&str>) -> bool {
    text.chars().any(char::is_control)
        || front_program.is_none_or(agent_core::elements::is_console)
}

#[cfg(feature = "core")]
fn not_done(answer: Answer) -> Value {
    tool_error(match answer {
        Answer::NotAsked => "SayDesk could not show its question on this PC, so nothing was done.",
        _ => "The person at the PC said no or did not answer, so nothing was done. Do not try it another way.",
    })
}

/// Execute one tool call through the core dispatcher. Returns the MCP
/// tool-result object. `ask` shows the question to the person.
#[cfg(feature = "core")]
fn execute_tool(
    headless: &crate::cli::HeadlessAgent,
    who: &str,
    name: &str,
    args: &Map<String, Value>,
    ask: &dyn Fn(&Question) -> Answer,
) -> Value {
    use agent_core::dispatcher::{gate_ask_message, gate_message, validate_plan, yes_label, PlanStep, MCP_CONFIRMED};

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
    if crate::instance::held(crate::instance::QUESTION) {
        return tool_error("SayDesk is waiting for the person at the PC to answer a question. Try again after that.");
    }
    let params = known_params(name, args);
    let dispatcher = headless.agent.dispatcher();
    // The same limits as for a plan made by SayDesk's own AI: no shell
    // by name, no odd paths or addresses.
    if matches!(
        name,
        "open_app" | "close_app" | "open_folder" | "open_url" | "create_folder" | "create_file" | "zip_path" | "rename_path"
    ) {
        let step = PlanStep { command: name.to_string(), params: params.clone() };
        if let Err(why) = validate_plan(std::slice::from_ref(&step)) {
            return tool_error(&why);
        }
    }
    // Switched off, or only a rehearsal: no question about something
    // that will not happen.
    if let Some(why) = dispatcher.gui_permission_block(name) {
        return tool_error(&why);
    }
    if dispatcher.dry_run() {
        return run_dispatcher(headless, name, params, "mcp");
    }
    if name == "vision_click" {
        return click(headless, who, params, ask);
    }

    let text = params.get("text").and_then(Value::as_str).unwrap_or_default();
    let typing = name == "type_text"
        && typing_needs_a_person(
            text,
            dispatcher.platform().foreground_info().map(|f| f.process_name).as_deref(),
        );
    let question = if typing {
        Some(format!("Type this into the window in front? \"{}\"", ask::plain(text, 200)))
    } else if needs_confirm(name) {
        Some(gate_message(name, &params))
    } else {
        gate_ask_message(name, &params, dispatcher.autonomy_level(), "mcp")
    };
    let Some(question) = question else {
        return run_dispatcher(headless, name, params, "mcp");
    };
    let answer = ask(&Question {
        who: who.to_string(),
        question: ask::plain(&question, 400),
        yes: yes_label(name, &params).to_string(),
    });
    if answer != Answer::Yes {
        return not_done(answer);
    }
    run_dispatcher(headless, name, params, MCP_CONFIRMED)
}

/// Find it, show the person what was found, then click it.
#[cfg(feature = "core")]
fn click(
    headless: &crate::cli::HeadlessAgent,
    who: &str,
    mut params: Map<String, Value>,
    ask: &dyn Fn(&Question) -> Answer,
) -> Value {
    use agent_core::dispatcher::MCP_CONFIRMED;
    if !params.get("target").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty()) {
        return tool_error("vision_click needs a target: what to click, in words.");
    }
    // For another AI every click is asked about, not only risky ones.
    params.insert("ask".into(), json!(true));
    let found = dispatch(headless, "vision_click", params, MCP_CONFIRMED);
    let waits = found
        .data
        .as_ref()
        .is_some_and(|d| d["needsConfirmation"].as_bool() == Some(true));
    if !found.ok || !waits {
        return result_to_tool(&found);
    }
    let label = found.data.as_ref().and_then(|d| d["description"].as_str()).unwrap_or("this");
    let answer = ask(&Question {
        who: who.to_string(),
        question: format!("Click \"{}\"? The mouse is on it.", ask::plain(label, 120)),
        yes: "Click it".into(),
    });
    let mut confirm = Map::new();
    confirm.insert("confirm".into(), json!(answer == Answer::Yes));
    let done = dispatch(headless, "vision_click", confirm, MCP_CONFIRMED);
    if answer == Answer::Yes { result_to_tool(&done) } else { not_done(answer) }
}

#[cfg(feature = "core")]
fn run_dispatcher(
    headless: &crate::cli::HeadlessAgent,
    name: &str,
    params: Map<String, Value>,
    source: &str,
) -> Value {
    result_to_tool(&dispatch(headless, name, params, source))
}

#[cfg(feature = "core")]
fn dispatch(
    headless: &crate::cli::HeadlessAgent,
    name: &str,
    params: Map<String, Value>,
    source: &str,
) -> agent_core::CommandResult {
    let dispatcher = headless.agent.dispatcher().clone();
    let name_owned = name.to_string();
    let source_owned = source.to_string();
    headless.runtime.block_on(async move {
        dispatcher
            .execute_structured(&name_owned, params, &source_owned)
            .await
    })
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

/// The name in the first message. Anyone can write any name there, so it
/// is shown as "calls itself", and never decides anything.
#[cfg(feature = "core")]
fn client_name(msg: &Value) -> Option<String> {
    if msg["method"] != "initialize" {
        return None;
    }
    let info = &msg["params"]["clientInfo"];
    let name = info["title"].as_str().or(info["name"].as_str())?;
    let name = ask::plain(name, 40);
    (!name.is_empty()).then(|| format!("An app that calls itself \"{name}\""))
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
        "SayDesk MCP server ready on stdio ({} tools). SayDesk asks at this PC before anything risky.",
        tool_list()["tools"].as_array().map(|t| t.len()).unwrap_or(0)
    );
    // How the other app calls itself, for the question window.
    #[cfg(feature = "core")]
    let mut who = String::from("An AI app");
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
                if let Some(name) = client_name(&msg) {
                    who = name;
                }
                #[cfg(feature = "core")]
                let execute = |name: &str, args: &Map<String, Value>| {
                    execute_tool(&headless, &who, name, args, &ask::person)
                };
                #[cfg(not(feature = "core"))]
                let execute = |_name: &str, _args: &Map<String, Value>| {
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

    fn echo_execute(name: &str, _args: &Map<String, Value>) -> Value {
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
        assert!(shutdown["description"].as_str().unwrap().contains("asks the person"));
        // The caller has no way to say that the person agreed.
        assert!(tools.iter().all(|t| t["inputSchema"]["properties"]["confirm"].is_null()));
        let ping = tools.iter().find(|t| t["name"] == "ping").unwrap();
        assert!(!ping["description"].as_str().unwrap().contains("asks the person"));
    }

    #[cfg(feature = "core")]
    #[test]
    fn a_caller_cannot_slip_in_its_own_yes() {
        let args = json!({
            "target": "Delete", "confirm": true, "risky": false, "ask": false,
            "x": 500, "y": 500, "mode": "show", "item": 3
        });
        let kept = known_params("vision_click", args.as_object().unwrap());
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["target"]);
        let args = json!({ "text": "dir", "enter": true, "confirm": true });
        let kept = known_params("type_text", args.as_object().unwrap());
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["text"]);
    }

    #[cfg(feature = "core")]
    #[test]
    fn typing_a_command_waits_for_a_person() {
        assert!(typing_needs_a_person("del x", Some("WindowsTerminal.exe")));
        assert!(typing_needs_a_person("del x", Some("cmd")));
        assert!(typing_needs_a_person("hello\n", Some("notepad")));
        assert!(typing_needs_a_person("hello", None));
        assert!(!typing_needs_a_person("hello", Some("notepad")));
    }

    #[cfg(feature = "core")]
    #[test]
    fn a_no_stops_the_action_and_a_yes_is_asked_for_once() {
        let headless = crate::cli::HeadlessAgent {
            agent: agent_core::AgentHandle::with_paths(
                std::env::temp_dir().join(format!("saydesk-mcp-{}.json", std::process::id())),
                std::env::temp_dir().join(format!("saydesk-mcp-{}.hist", std::process::id())),
            ),
            runtime: tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap(),
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let no = |q: &Question| {
            asked.borrow_mut().push((q.question.clone(), q.yes.clone()));
            Answer::No
        };
        let call = |name: &str, args: Value| {
            execute_tool(&headless, "Test", name, args.as_object().unwrap(), &no)
        };
        for (name, args, yes) in [
            ("shutdown_pc", json!({ "confirm": true }), "Shut down"),
            ("empty_recycle_bin", json!({}), "Empty it"),
            ("close_app", json!({ "name": "saydesk no such app" }), "Close it"),
        ] {
            let reply = call(name, args);
            assert_eq!(reply["isError"], true, "{name} must not run");
            let (question, label) = asked.borrow_mut().pop().unwrap_or_else(|| panic!("{name}: nobody was asked: {reply}"));
            assert_eq!(label, yes, "{question}");
            assert!(asked.borrow().is_empty(), "{name} is asked once");
        }
        // Harmless things run without a question.
        assert_eq!(call("ping", json!({}))["isError"], false);
        // A shell never opens, whatever anyone answers.
        assert_eq!(call("open_app", json!({ "name": "powershell" }))["isError"], true);
        assert!(asked.borrow().is_empty());
    }

    #[cfg(feature = "core")]
    #[test]
    fn the_client_name_is_shown_as_a_claim() {
        let msg = json!({"method":"initialize","params":{"clientInfo":{"name":"claude-code\n\nYes"}}});
        assert_eq!(client_name(&msg).unwrap(), "An app that calls itself \"claude-code Yes\"");
        assert!(client_name(&json!({"method":"tools/list"})).is_none());
    }
}
