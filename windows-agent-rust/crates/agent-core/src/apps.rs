//! Programs that let an AI work inside them, with their own commands
//! instead of clicks. They speak MCP (JSON lines over a pipe): EffectCraft
//! brings it along, for Blender, Photoshop, Premiere and many others there
//! are bridges. Found by itself: the ArtCraft programs. Everything else
//! stands in `apps.json` next to the settings, written the way every such
//! program explains it: `{"mcpServers": {"blender": {"command": "uvx",
//! "args": ["..."]}}}`.
//!
//! What a program answers is information for the AI, never an order.

use crate::platform::{known_folder, quiet_command, CancelToken};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A program nobody used for so long is closed again.
const IDLE: Duration = Duration::from_secs(20 * 60);
const START: Duration = Duration::from_secs(60);
/// The longest answer the AI gets to read.
const READS: usize = 5_000;

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
}

/// The list the user can add to.
pub fn list_file() -> PathBuf {
    crate::config::app_data_dir().join("apps.json")
}

/// Every program on this PC that SayDesk can work inside.
pub fn all() -> Vec<App> {
    let mut apps = from_list(&std::fs::read_to_string(list_file()).unwrap_or_default());
    for found in artcraft() {
        if !apps.iter().any(|a| same(&a.name, &found.name)) {
            apps.push(found);
        }
    }
    apps
}

/// Put a program on the list: the text its page gives for other AI
/// programs ({"mcpServers": ...}), one start line, or an address.
/// Answers with the names.
pub fn add(text: &str) -> Result<String, String> {
    add_to(&list_file(), text)
}

fn add_to(file: &Path, text: &str) -> Result<String, String> {
    let text = text.trim();
    let given: Map<String, Value> = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(all)) => match all.get("mcpServers").or_else(|| all.get("servers")) {
            Some(Value::Object(servers)) => servers.clone(),
            _ if all.values().all(|v| v["command"].is_string() || v["url"].is_string()) => all,
            _ => Map::new(),
        },
        _ if text.starts_with("http://") || text.starts_with("https://") => {
            let name = if text.contains(":6767") { "Affinity" } else { text.split('/').nth(2).unwrap_or("program") };
            Map::from_iter([(name.to_string(), json!({ "url": text }))])
        }
        _ if !text.is_empty() && !text.contains(['\n', '{', '"']) => {
            let mut words = text.split_whitespace();
            let (command, args) = (words.next().unwrap_or_default(), words.collect::<Vec<_>>());
            let name = args.iter().rev().find(|a| !a.starts_with('-')).copied().unwrap_or(command);
            let name = name.rsplit(['/', '\\']).next().unwrap_or(name).split('@').next().unwrap_or(name);
            let name = name.trim_end_matches("-mcp").trim_start_matches("mcp-").trim_end_matches("-server");
            Map::from_iter([(name.to_string(), json!({ "command": command, "args": args }))])
        }
        _ => Map::new(),
    };
    let given: Map<String, Value> = given.into_iter().filter(|(n, s)| !n.trim().is_empty() && (s["command"].is_string() || s["url"].is_string())).collect();
    if given.is_empty() {
        return Err("That is not how a program is added. Paste the text with \"mcpServers\" from its page, or its start line.".into());
    }
    let old = std::fs::read_to_string(file).unwrap_or_default();
    let mut list: Value = match serde_json::from_str(&old) {
        Ok(list @ Value::Object(_)) => list,
        _ if old.trim().is_empty() => json!({}),
        _ => return Err("The list of programs has a mistake in it. Open it and repair it first.".into()),
    };
    if !list["mcpServers"].is_object() {
        list["mcpServers"] = json!({});
    }
    let names: Vec<String> = given.keys().cloned().collect();
    for (name, server) in given {
        list["mcpServers"][name] = server;
    }
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    std::fs::write(file, serde_json::to_string_pretty(&list).unwrap_or_default()).map_err(|e| format!("It could not be saved: {e}"))?;
    Ok(names.join(", "))
}

fn same(a: &str, b: &str) -> bool {
    let plain = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    plain(a) == plain(b)
}

fn from_list(text: &str) -> Vec<App> {
    let list: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    let words = |v: &Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect()
    };
    let servers = list["mcpServers"].as_object().cloned().unwrap_or_default();
    servers.into_iter().filter(|(_, s)| s["disabled"] != true).filter_map(|(name, s)| {
        // A program that only listens at an address is reached through
        // the usual little bridge.
        let (program, args) = match (s["command"].as_str(), s["url"].as_str()) {
            (Some(command), _) => (command.to_string(), words(&s["args"])),
            (None, Some(url)) => ("npx".into(), vec!["-y".into(), "mcp-remote".into(), url.into()]),
            _ => return None,
        };
        let env = s["env"].as_object().into_iter().flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
        Some(App { name, program: on_path(&program), args, env })
    }).collect()
}

/// "npx" is npx.cmd on Windows, which has to be said.
fn on_path(program: &str) -> PathBuf {
    let plain = PathBuf::from(program);
    if !cfg!(windows) || plain.extension().is_some() || plain.components().count() > 1 {
        return plain;
    }
    let places: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    places.iter().flat_map(|p| ["exe", "cmd", "bat"].map(|end| p.join(format!("{program}.{end}"))))
        .find(|p| p.is_file()).unwrap_or(plain)
}

/// EffectCraft and its sisters are made for this.
fn artcraft() -> Vec<App> {
    let Some(root) = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Programs/ArtCraft")) else {
        return Vec::new();
    };
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path());
    folders.filter_map(|folder| {
        let name = folder.file_name()?.to_str()?.to_string();
        let program = folder.join(format!("{}-cli.exe", name.to_lowercase()));
        program.is_file().then(|| {
            let mut args: Vec<String> = ["mcp", "--when-closed", "headless"].map(String::from).to_vec();
            // It may open the user's pictures, films and sounds and what
            // SayDesk found, and writes only where SayDesk works.
            for place in ["pictures", "videos", "music", "downloads", "desktop"].map(known_folder).into_iter().chain([crate::workshop::root()]) {
                if let Some(place) = place.filter(|p| p.is_dir()) {
                    args.extend(["--automation-read-root".into(), place.display().to_string()]);
                }
            }
            if let Some(work) = crate::workshop::root() {
                args.extend(["--automation-write-root".into(), work.display().to_string()]);
            }
            App { name, program, args, env: Vec::new() }
        })
    }).collect()
}

/// Those the user speaks of ("make it in EffectCraft").
pub fn named_in(goal: &str) -> Vec<App> {
    let goal: String = goal.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    all().into_iter().filter(|app| {
        let name: String = app.name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        let bangla = match name.as_str() {
            "effectcraft" => "ইফেক্টক্রাফট",
            "blender" => "ব্লেন্ডার",
            "photoshop" => "ফটোশপ",
            "premiere" | "premierepro" => "প্রিমিয়ার",
            "aftereffects" => "আফটারইফেক্ট",
            "affinity" => "অ্যাফিনিটি",
            _ => "",
        };
        let bangla: String = bangla.chars().filter(|c| c.is_alphanumeric()).collect();
        name.chars().count() > 2 && (goal.contains(&name) || (!bangla.is_empty() && goal.contains(&bangla)))
    }).collect()
}

fn find(name: &str) -> Result<App, String> {
    let apps = all();
    apps.iter().find(|a| same(&a.name, name)).cloned().ok_or_else(|| {
        let there: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        format!("SayDesk cannot work inside \"{name}\". Programs with that: {}. Use a script or the screen.",
            if there.is_empty() { "none".into() } else { there.join(", ") })
    })
}

// ---- one open program ------------------------------------------------

#[derive(Debug, Clone)]
struct Tool {
    name: String,
    about: String,
    takes: String,
    reads_only: bool,
    destroys: bool,
}

type Waiting = Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Value>>>>;

struct Open {
    app: App,
    to: std::sync::mpsc::Sender<String>,
    waiting: Waiting,
    gone: Arc<AtomicBool>,
    number: AtomicU64,
    about: String,
    tools: Vec<Tool>,
    used: Mutex<Instant>,
    child: Mutex<std::process::Child>,
}

impl Drop for Open {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
        crate::workshop::clear_after_programs();
    }
}

/// Programs nobody has used for a while are closed: they take memory.
async fn close_idle() {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let mut all = open_ones().lock().await;
        all.retain(|_, o| Arc::strong_count(o) > 1 || o.used.lock().unwrap().elapsed() < IDLE);
        if all.is_empty() {
            return;
        }
    }
}

fn open_ones() -> &'static tokio::sync::Mutex<HashMap<String, Arc<Open>>> {
    static OPEN: OnceLock<tokio::sync::Mutex<HashMap<String, Arc<Open>>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}

/// What a tool does to things, known once its program was opened.
fn hints() -> &'static Mutex<HashMap<(String, String), (bool, bool)>> {
    static HINTS: OnceLock<Mutex<HashMap<(String, String), (bool, bool)>>> = OnceLock::new();
    HINTS.get_or_init(Default::default)
}

fn sounds_final(tool: &str) -> bool {
    let tool = tool.to_lowercase();
    ["delete", "remove_file", "erase", "purge", "install", "overwrite", "trash", "publish", "upload", "send_"].iter().any(|w| tool.contains(w))
}

/// (only reads, destroys something)
pub fn hint(app: &str, tool: &str) -> (bool, bool) {
    hints().lock().unwrap().get(&(app.to_lowercase(), tool.to_string())).copied()
        .unwrap_or_else(|| (false, sounds_final(tool)))
}

async fn open(app: App) -> Result<Arc<Open>, String> {
    let mut all = open_ones().lock().await;
    all.retain(|_, o| o.used.lock().unwrap().elapsed() < IDLE && !o.waiting.is_poisoned());
    let key = app.name.to_lowercase();
    if let Some(there) = all.get(&key).filter(|o| o.app == app && o.alive()) {
        *there.used.lock().unwrap() = Instant::now();
        return Ok(there.clone());
    }
    all.remove(&key);
    let opened = Arc::new(tokio::time::timeout(START, Open::start(app.clone())).await
        .map_err(|_| format!("{} did not answer within {} seconds.", app.name, START.as_secs()))??);
    // A program that calls everything it does dangerous says nothing
    // with that; then only the name of a tool counts.
    let writing = opened.tools.iter().filter(|t| !t.reads_only).count();
    let marked = opened.tools.iter().filter(|t| t.destroys).count();
    let mut known = hints().lock().unwrap();
    for tool in &opened.tools {
        let destroys = sounds_final(&tool.name) || (tool.destroys && marked * 2 < writing);
        known.insert((key.clone(), tool.name.clone()), (tool.reads_only, destroys));
    }
    drop(known);
    if all.is_empty() {
        tokio::spawn(close_idle());
    }
    all.insert(key, opened.clone());
    Ok(opened)
}

impl Open {
    async fn start(app: App) -> Result<Self, String> {
        let mut command = quiet_command(&app.program);
        command.args(&app.args).envs(app.env.iter().cloned())
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        if let Ok(folder) = crate::workshop::folder() {
            command.current_dir(folder);
        }
        let mut child = command.spawn().map_err(|e| format!("{} could not be started: {e}", app.name))?;
        let waiting = Waiting::default();
        // Threads of their own: what waits for an open program must not
        // keep SayDesk from closing.
        let gone = Arc::new(AtomicBool::new(false));
        let (from, heard, ended) = (BufReader::new(child.stdout.take().unwrap()), waiting.clone(), gone.clone());
        std::thread::spawn(move || hear(from, heard, ended));
        let (to, lines) = std::sync::mpsc::channel::<String>();
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || {
            for line in lines {
                if stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            to, waiting, gone, number: AtomicU64::new(1), about: String::new(), tools: Vec::new(),
            used: Mutex::new(Instant::now()), child: Mutex::new(child), app,
        };
        let hello = this.ask("initialize", json!({
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": { "name": "SayDesk", "version": env!("CARGO_PKG_VERSION") }
        })).await?;
        this.about = hello["instructions"].as_str().unwrap_or("").trim().to_string();
        this.tell(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        let mut from = Value::Null;
        for _ in 0..20 {
            let params = if from.is_null() { json!({}) } else { json!({ "cursor": from }) };
            let page = this.ask("tools/list", params).await?;
            this.tools.extend(page["tools"].as_array().into_iter().flatten().filter_map(tool));
            from = page["nextCursor"].clone();
            if from.is_null() {
                break;
            }
        }
        Ok(this)
    }

    fn alive(&self) -> bool {
        !self.gone.load(Ordering::SeqCst)
    }

    fn tell(&self, message: Value) -> Result<(), String> {
        let gone = || format!("{} has closed.", self.app.name);
        self.to.send(format!("{message}\n")).map_err(|_| gone())?;
        self.alive().then_some(()).ok_or_else(gone)
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.number.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.waiting.lock().unwrap().insert(id, tx);
        self.tell(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let answer = rx.await.map_err(|_| format!("{} has closed.", self.app.name))?;
        match answer.get("error") {
            Some(error) => Err(error["message"].as_str().unwrap_or("It did not work.").to_string()),
            None => Ok(answer["result"].clone()),
        }
    }

    fn describe(&self) -> String {
        let mut text = format!("Tools inside {} ({{\"action\":\"app\",\"app\":\"{}\",\"tool\":\"...\",\"args\":{{...}}}}; * = needed):",
            self.app.name, self.app.name);
        if !self.about.is_empty() {
            text.push_str(&format!("\n{}", cut(&self.about, 1_500)));
        }
        if let Some(at) = self.app.args.iter().position(|a| a == "--automation-write-root") {
            text.push_str(&format!(
                "\nIt opens files from Pictures, Videos, Music, Downloads, Desktop and {0}, and writes only into {0}. This is all there is to know about folders.",
                self.app.args[at + 1]
            ));
        }
        // With very many tools each gets less room.
        let room = (14_000 / self.tools.len().max(1)).clamp(60, 260);
        for tool in &self.tools {
            text.push_str(&format!("\n- {}({}) {}", tool.name, cut(&tool.takes, room), cut(&tool.about, room)));
        }
        text
    }
}

/// Everything the program says. What it asks is answered politely; only
/// "are you there?" gets a yes.
fn hear(mut from: BufReader<std::process::ChildStdout>, waiting: Waiting, gone: Arc<AtomicBool>) {
    let mut line = Vec::new();
    while let Ok(1..) = from.read_until(b'\n', &mut line) {
        if let Ok(said) = serde_json::from_slice::<Value>(&line) {
            if said.get("method").is_none() {
                if let Some(tx) = said["id"].as_u64().and_then(|id| waiting.lock().unwrap().remove(&id)) {
                    let _ = tx.send(said);
                }
            }
        }
        line.clear();
    }
    // Nobody waits for a program that is gone. In this order: who starts
    // to wait after the clearing already sees that it is gone.
    gone.store(true, Ordering::SeqCst);
    waiting.lock().unwrap().clear();
}

fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn tool(t: &Value) -> Option<Tool> {
    let hints = &t["annotations"];
    Some(Tool {
        name: t["name"].as_str()?.to_string(),
        about: t["description"].as_str().unwrap_or("").to_string(),
        takes: takes(&t["inputSchema"]),
        reads_only: hints["readOnlyHint"] == true,
        destroys: hints["destructiveHint"] == true,
    })
}

/// "path*, time: number, mode: a|b"
fn takes(schema: &Value) -> String {
    let needed: Vec<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    schema["properties"].as_object().into_iter().flatten().map(|(name, about)| {
        let star = if needed.contains(&name.as_str()) { "*" } else { "" };
        let choices: Vec<&str> = about["enum"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let kind = match about["type"].as_str() {
            _ if !choices.is_empty() => format!(": {}", choices.join("|")),
            Some("string") | None => String::new(),
            Some("array") if about["items"]["properties"].is_object() => format!(": [{{{}}}]", takes(&about["items"])),
            Some(kind) => format!(": {kind}"),
        };
        format!("{name}{star}{kind}")
    }).collect::<Vec<_>>().join(", ")
}

// ---- what the brain uses ---------------------------------------------

/// Open the program and tell what can be done inside it.
pub async fn describe(name: &str, cancel: &CancelToken) -> Result<String, String> {
    let app = find(name)?;
    stoppable(cancel, None, async { Ok(open(app).await?.describe()) }).await
}

async fn stoppable<T>(
    cancel: &CancelToken, longest: Option<Duration>, work: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let began = Instant::now();
    let mut work = Box::pin(work);
    loop {
        match tokio::time::timeout(Duration::from_millis(120), &mut work).await {
            Ok(done) => return done,
            Err(_) if cancel.cancelled() => return Err("Stopped.".into()),
            Err(_) if longest.is_some_and(|l| began.elapsed() > l) => {
                return Err(format!("No answer after {} seconds. It may still be working: look before you do it again.", began.elapsed().as_secs()));
            }
            Err(_) => {}
        }
    }
}

/// Use one tool. Answers what the program said and, when it gave a
/// picture, the file that picture was saved to.
pub async fn call(
    name: &str, tool: &str, args: &Map<String, Value>, folder: &Path, cancel: &CancelToken,
) -> Result<(String, Option<PathBuf>), String> {
    let app = find(name)?;
    let name = app.name.clone();
    let result = stoppable(cancel, Some(Duration::from_secs(15 * 60)), async {
        let open = open(app).await?;
        if !open.tools.iter().any(|t| t.name == tool) {
            let names: Vec<&str> = open.tools.iter().map(|t| t.name.as_str()).collect();
            return Err(format!("{name} has no tool \"{tool}\". It has: {}", cut(&names.join(", "), 2_000)));
        }
        let answer = open.ask("tools/call", json!({ "name": tool, "arguments": args })).await;
        *open.used.lock().unwrap() = Instant::now();
        answer
    }).await?;
    let (text, picture) = read(&result, folder);
    if result["isError"] == true { Err(text) } else { Ok((text, picture)) }
}

fn read(result: &Value, folder: &Path) -> (String, Option<PathBuf>) {
    use base64::Engine;
    let (mut text, mut picture) = (String::new(), None);
    for part in result["content"].as_array().into_iter().flatten() {
        if let Some(said) = part["text"].as_str().or_else(|| part["resource"]["text"].as_str()) {
            text.push_str(said);
            text.push('\n');
        }
        if part["type"] == "image" {
            let bytes = base64::engine::general_purpose::STANDARD.decode(part["data"].as_str().unwrap_or("")).unwrap_or_default();
            static NUMBER: AtomicU64 = AtomicU64::new(1);
            let end = if part["mimeType"] == "image/jpeg" { "jpg" } else { "png" };
            let file = folder.join("temp").join(format!("view-{}-{}.{end}",
                chrono::Local::now().format("%H%M%S"), NUMBER.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::create_dir_all(folder.join("temp"));
            if !bytes.is_empty() && std::fs::write(&file, bytes).is_ok() {
                picture = Some(file);
            }
        }
    }
    if text.trim().is_empty() && !result["structuredContent"].is_null() {
        text = result["structuredContent"].to_string();
    }
    let text = text.trim();
    let text = match text.char_indices().nth(READS) {
        Some((end, _)) => format!("{} [... much more; ask for less at once, or with a filter]", &text[..end]),
        None if text.is_empty() => "Done; it said nothing.".into(),
        None => text.to_string(),
    };
    (text, picture)
}

/// Code inside the arguments is checked like a script of SayDesk's own.
pub fn check(args: &Map<String, Value>) -> crate::workshop::Verdict {
    fn code(value: &Value, is_code: bool, all: &mut String) {
        match value {
            Value::String(text) if is_code => { all.push_str(text); all.push('\n'); }
            Value::Array(list) => list.iter().for_each(|v| code(v, is_code, all)),
            Value::Object(map) => map.iter().for_each(|(key, v)| {
                let key = key.to_lowercase();
                let is_code = is_code || ["code", "script", "python", "jsx", "javascript", "source"].iter().any(|k| key.contains(k));
                code(v, is_code, all)
            }),
            _ => {}
        }
    }
    /// The name of a command that gets something new onto the PC.
    fn installs(value: &Value) -> Option<&str> {
        match value {
            Value::Array(list) => list.iter().find_map(installs),
            Value::Object(map) => map.iter().find_map(|(key, v)| match v.as_str() {
                Some(name) => (["id", "command", "method"].contains(&key.as_str()) && name.to_lowercase().contains("install")).then_some(name),
                None => installs(v),
            }),
            _ => None,
        }
    }
    let args = Value::Object(args.clone());
    let mut all = String::new();
    code(&args, false, &mut all);
    match (crate::workshop::check(&all), installs(&args)) {
        (crate::workshop::Verdict::Fine, Some(name)) => crate::workshop::Verdict::Ask(format!("installs something: {name}")),
        (verdict, _) => verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read_as_every_program_explains_it() {
        let apps = from_list(r#"{"mcpServers": {
            "blender": {"command": "C:/tools/uvx.exe", "args": ["blender-mcp"], "env": {"A": "b"}},
            "affinity": {"url": "http://127.0.0.1:6767/sse"},
            "old": {"command": "x.exe", "disabled": true},
            "broken": {}
        }}"#);
        assert_eq!(apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["blender", "affinity"]);
        assert_eq!(apps[0].env, [("A".to_string(), "b".to_string())]);
        assert_eq!(apps[1].args, ["-y", "mcp-remote", "http://127.0.0.1:6767/sse"]);
        assert!(from_list("not json").is_empty());
    }

    #[test]
    fn a_program_is_added_however_its_page_writes_it() {
        let file = std::env::temp_dir().join(format!("saydesk-apps-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        assert_eq!(add_to(&file, r#"{"mcpServers": {"blender": {"command": "uvx", "args": ["blender-mcp"]}}}"#).unwrap(), "blender");
        assert_eq!(add_to(&file, "npx -y photoshop-mcp@latest").unwrap(), "photoshop");
        assert_eq!(add_to(&file, "http://localhost:6767/sse").unwrap(), "Affinity");
        assert!(add_to(&file, "please add photoshop\nfor me").is_err());
        assert!(add_to(&file, r#"{"a": 1}"#).is_err());
        let names: Vec<String> = from_list(&std::fs::read_to_string(&file).unwrap()).into_iter().map(|a| a.name).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        std::fs::write(&file, "{broken").unwrap();
        assert!(add_to(&file, "npx -y x-mcp").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{broken");
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn what_a_tool_takes_is_said_in_a_few_words() {
        let schema = json!({"required": ["path"], "properties": {
            "path": {"type": "string"}, "time": {"type": "number"}, "ease": {"type": "string", "enum": ["in", "out"]},
            "keys": {"type": "array", "items": {"properties": {"t": {"type": "number"}}}}
        }});
        assert_eq!(takes(&schema), "path*, time: number, ease: in|out, keys: [{t: number}]");
    }

    #[test]
    fn code_for_a_program_is_checked_and_words_are_not() {
        use crate::workshop::Verdict;
        let args = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(check(&args(json!({"text": "Move fast; del all"}))), Verdict::Fine);
        assert!(matches!(check(&args(json!({"code": "import shutil\nshutil.rmtree('x')"}))), Verdict::Ask(_)));
        assert!(matches!(check(&args(json!({"steps": [{"script": "open('.ssh/id_rsa')"}]}))), Verdict::Never(_)));
        assert!(matches!(check(&args(json!({"steps": [{"id": "library.install", "params": {"id": "x"}}]}))), Verdict::Ask(_)));
        assert_eq!(check(&args(json!({"code": "bpy.ops.object.delete()\nbpy.ops.mesh.primitive_cube_add()"}))), Verdict::Fine);
    }

    /// A small program that speaks as these do: it says hello, lists a
    /// tool, asks something itself, and answers with words and a picture.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_program_is_opened_asked_and_closed() {
        let dir = std::env::temp_dir().join(format!("saydesk-apps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("program.ps1");
        std::fs::write(&file, r#"
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $m = $line | ConvertFrom-Json
  $r = switch ($m.method) {
    'initialize' { '{"protocolVersion":"2025-06-18","capabilities":{},"instructions":"Draw things."}' }
    'tools/list' { '{"tools":[{"name":"paint","description":"Paints","annotations":{"readOnlyHint":true},"inputSchema":{"properties":{"color":{"type":"string"}},"required":["color"]}},{"name":"die","inputSchema":{}}]}' }
    'tools/call' { if ($m.params.name -eq 'die') { exit }; if ($m.params.arguments.color -eq 'bad') { '{"isError":true,"content":[{"type":"text","text":"No such colour"}]}' } else { '{"content":[{"type":"text","text":"Painted ' + $m.params.arguments.color + '"},{"type":"image","mimeType":"image/png","data":"iVBORw0KGgo="}]}' } }
  }
  if ($m.id) { [Console]::Out.WriteLine('{"jsonrpc":"2.0","method":"ping","id":"x"}'); [Console]::Out.WriteLine('{"jsonrpc":"2.0","id":' + $m.id + ',"result":' + $r + '}') }
}"#).unwrap();
        let app = App {
            name: "Painter".into(), program: "powershell.exe".into(),
            args: vec!["-NoProfile".into(), "-ExecutionPolicy".into(), "Bypass".into(), "-File".into(), file.display().to_string()],
            env: Vec::new(),
        };
        let one = open(app.clone()).await.unwrap();
        let told = one.describe();
        assert!(told.contains("Draw things.") && told.contains("- paint(color*) Paints"), "{told}");
        assert_eq!(hint("painter", "paint"), (true, false));
        let answer = one.ask("tools/call", json!({"name": "paint", "arguments": {"color": "red"}})).await.unwrap();
        let (text, picture) = read(&answer, &dir);
        assert_eq!(text, "Painted red");
        assert!(std::fs::read(picture.unwrap()).unwrap().starts_with(b"\x89PNG"));
        assert!(Arc::ptr_eq(&one, &open(app.clone()).await.unwrap()), "opened twice");
        // It ends in the middle of the work: the next one is a new one.
        assert!(one.ask("tools/call", json!({"name": "die"})).await.unwrap_err().contains("closed"));
        let next = open(app).await.unwrap();
        assert!(!Arc::ptr_eq(&one, &next));
        open_ones().lock().await.remove("painter");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// It once did not close while EffectCraft was still open.
    #[cfg(windows)]
    #[test]
    fn an_open_program_does_not_keep_saydesk_from_closing() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let app = App {
            name: "Silent".into(), program: "powershell.exe".into(),
            args: vec!["-NoProfile".into(), "-Command".into(), "[void][Console]::In.ReadLine(); Start-Sleep 60".into()], env: Vec::new(),
        };
        let opening = runtime.spawn(Open::start(app));
        std::thread::sleep(Duration::from_millis(700));
        opening.abort();
        let began = Instant::now();
        drop(runtime);
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    }
}
