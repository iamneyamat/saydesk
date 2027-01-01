//! Claude Code as a brain: the user's own installed and signed-in
//! `claude` program, asked one question at a time, with the picture of
//! the screen.
//!
//! It runs with no tools, none of the user's plugins, hooks or project
//! notes, and saves no session: SayDesk only wants the answer. Starting
//! the program takes about a second, so the next one is started ahead
//! and waits; every question still gets a clean program of its own.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::planner::Screenshot;

/// Sees the screen well and answers in two or three seconds.
pub const DEFAULT_MODEL: &str = "sonnet";
/// For design, films, 3D and jobs that got stuck.
pub const STRONG_MODEL: &str = "opus";
/// How long a waiting program is kept after the last question.
const KEEP_WAITING: Duration = Duration::from_secs(120);

pub fn model() -> String {
    let picked = super::model_choice("claude_code").unwrap_or_else(|| DEFAULT_MODEL.to_string());
    match super::is_hard() && picked == DEFAULT_MODEL {
        true => super::model_choice("claude_code_strong").unwrap_or_else(|| STRONG_MODEL.to_string()),
        false => picked,
    }
}

/// One started program that has not been asked anything yet.
struct Waiting {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    key: String,
    since: Instant,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static SPARE: Mutex<Option<Waiting>> = Mutex::new(None);

fn arguments(model: &str, system_file: &Path) -> Vec<String> {
    let (model, effort) = model.split_once(' ').unwrap_or((model, "low"));
    let mut args: Vec<String> = [
        "-p",
        "--tools", "",
        "--no-session-persistence",
        "--input-format", "stream-json",
        "--output-format", "stream-json",
        "--include-partial-messages",
        "--verbose",
        "--setting-sources", "",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--effort", effort,
        "--model",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    args.push(model.to_string());
    args.push("--system-prompt-file".into());
    args.push(system_file.to_string_lossy().into_owned());
    args
}

/// The standing instructions in a file: they are too long and have too
/// many lines for a command line, above all through a `.cmd` shim.
fn system_file(system: &str) -> Result<PathBuf, String> {
    use sha2::Digest;
    let dir = crate::live::app_data_dir().join("claude-code");
    std::fs::create_dir_all(&dir).map_err(|_| "Could not make a folder for Claude Code.".to_string())?;
    let hash = sha2::Sha256::digest(system.as_bytes());
    let name: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let path = dir.join(format!("instructions-{name}.txt"));
    if !path.is_file() {
        // Older wording is of no use any more.
        for old in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let _ = std::fs::remove_file(old.path());
        }
        std::fs::write(&path, system).map_err(|_| "Could not prepare Claude Code.".to_string())?;
    }
    Ok(path)
}

fn start(program: &Path, model: &str, system: &str) -> Result<Waiting, String> {
    let file = system_file(system)?;
    let mut child = super::quiet_command(program)
        .args(arguments(model, &file))
        // A folder of ours, so no project notes are picked up.
        .current_dir(file.parent().unwrap_or(Path::new(".")))
        // The user connected their Claude plan. A key left in the
        // environment would quietly bill somewhere else.
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Claude Code could not start.".to_string())?;
    let stdin = child.stdin.take().ok_or("Claude Code could not start.")?;
    let stdout = child.stdout.take().ok_or("Claude Code could not start.")?;
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    Ok(Waiting { child, stdin, lines, key: key_of(model, system), since: Instant::now() })
}

fn key_of(model: &str, system: &str) -> String {
    format!("{model}\n{system}")
}

/// Start the next one in the background and stop it when nobody asks.
fn start_spare(program: PathBuf, model: String, system: String) {
    std::thread::spawn(move || {
        if let Ok(next) = start(&program, &model, &system) {
            *SPARE.lock().unwrap() = Some(next);
        }
        std::thread::sleep(KEEP_WAITING + Duration::from_secs(1));
        let mut spare = SPARE.lock().unwrap();
        if spare.as_ref().is_some_and(|w| w.since.elapsed() > KEEP_WAITING) {
            *spare = None;
        }
    });
}

/// Disconnected: nothing of it keeps running.
pub fn let_go() {
    *SPARE.lock().unwrap() = None;
}

/// Have a program ready before the first question.
pub fn warm_up(system: &str) {
    if let Some(program) = super::find_binary("claude") {
        let model = model();
        let ready = SPARE.lock().unwrap().as_ref().is_some_and(|w| w.key == key_of(&model, system));
        if !ready {
            start_spare(program, model, system.to_string());
        }
    }
}

fn question(user: &str, shot: Option<&Screenshot>) -> String {
    use base64::Engine;
    let mut content = Vec::new();
    if let Some(shot) = shot {
        content.push(serde_json::json!({ "type": "image", "source": {
            "type": "base64",
            "media_type": format!("image/{}", shot.format),
            "data": base64::engine::general_purpose::STANDARD.encode(&shot.bytes),
        } }));
    }
    content.push(serde_json::json!({ "type": "text", "text": user }));
    serde_json::json!({
        "type": "user",
        "message": { "role": "user", "content": content }
    })
    .to_string()
}

/// The final answer in one line of the program's output, if it is there.
fn answer_in(line: &str) -> Option<Result<String, String>> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v["type"].as_str() != Some("result") {
        return None;
    }
    let text = v["result"].as_str().unwrap_or("").trim().to_string();
    if v["is_error"].as_bool() == Some(true) || v["subtype"].as_str() != Some("success") {
        return Some(Err(explain(&text)));
    }
    Some(if text.is_empty() {
        Err("Claude Code gave no answer. Try again.".into())
    } else {
        Ok(text)
    })
}

/// New words of the answer, while it is being written.
fn piece_in(line: &str) -> Option<String> {
    if !line.contains("text_delta") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    Some(v["event"]["delta"]["text"].as_str()?.to_string())
}

fn explain(said: &str) -> String {
    let low = said.to_ascii_lowercase();
    if low.contains("login") || low.contains("401") || low.contains("authenticat") {
        return "Claude Code is signed out. Run claude auth login in a terminal, then press Connect.".into();
    }
    if low.contains("limit") {
        return format!(
            "Your Claude plan limit is reached. {}",
            super::sanitize_provider_text(said, "")
        );
    }
    match super::sanitize_provider_text(said, "").as_str() {
        "" => "Claude Code could not answer. Try again.".into(),
        said => format!("Claude Code could not answer: {said}"),
    }
}

pub fn ask(system: &str, user: &str, shot: Option<&Screenshot>) -> Result<String, String> {
    let program = super::find_binary("claude")
        .ok_or("Claude Code was not found on this PC. Install it, then press Connect.")?;
    let mut model = model();
    if super::is_hard() {
        model.push_str(" medium");
    }
    let quick = if super::is_hard() { 60 } else { 25 };
    let key = key_of(&model, system);
    let line = question(user, shot);
    let mut spare = SPARE.lock().unwrap().take().filter(|w| w.key == key);
    let mut last = String::new();
    // A waiting program may have died or gone silent: then a new one,
    // once, with more patience.
    for patience in [quick, 120] {
        let mut asked = match spare.take() {
            Some(ready) => ready,
            None => start(&program, &model, system)?,
        };
        if writeln!(asked.stdin, "{line}").and_then(|_| asked.stdin.flush()).is_err() {
            last = "Claude Code stopped early. Try again.".into();
            continue;
        }
        let answer = wait_for(&asked.lines, Duration::from_secs(patience));
        drop(asked);
        match answer {
            Some(Ok(text)) => {
                start_spare(program, model, system.to_string());
                return Ok(text);
            }
            Some(Err(e)) if patience == quick && e.contains("took too long") => last = e,
            Some(Err(e)) => {
                super::log_provider_error(&e);
                return Err(e);
            }
            None => last = "Claude Code stopped early. Try again.".into(),
        }
    }
    super::log_provider_error(&last);
    Err(last)
}

/// The answer, or None when the program ended without one.
fn wait_for(lines: &Receiver<String>, limit: Duration) -> Option<Result<String, String>> {
    // While it writes, it is not late: a whole scene or film takes longer
    // than a click. Only silence counts, and five minutes in all.
    let (began, mut until) = (Instant::now(), Instant::now() + limit);
    let mut so_far = String::new();
    loop {
        match lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(line) => {
                if line.contains("_delta") {
                    until = (Instant::now() + limit).min(began + Duration::from_secs(300));
                }
                if let Some(answer) = answer_in(&line) {
                    return Some(answer);
                }
                if let Some(piece) = piece_in(&line) {
                    so_far.push_str(&piece);
                    super::listen::heard(&so_far);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                return Some(Err("Claude Code took too long. Try again.".into()))
            }
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result_line_only() {
        assert!(answer_in(r#"{"type":"assistant","message":{}}"#).is_none());
        assert!(answer_in("not json").is_none());
        let piece = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}}"#;
        assert_eq!((piece_in(piece), answer_in(piece)), (Some("Hel".into()), None));
        let ok = answer_in(r#"{"type":"result","subtype":"success","is_error":false,"result":" OK "}"#);
        assert_eq!(ok, Some(Ok("OK".into())));
        let out = answer_in(r#"{"type":"result","subtype":"success","is_error":true,"result":"Please run /login"}"#);
        assert!(out.unwrap().unwrap_err().contains("signed out"));
        let full = answer_in(r#"{"type":"result","subtype":"error","is_error":true,"result":"Usage limit reached"}"#);
        assert!(full.unwrap().unwrap_err().contains("limit"));
    }

    #[test]
    fn the_question_carries_the_picture() {
        let shot = Screenshot { bytes: vec![1, 2, 3], format: "jpeg".into() };
        let v: serde_json::Value = serde_json::from_str(&question("hi", Some(&shot))).unwrap();
        let content = &v["message"]["content"];
        assert_eq!(content[0]["source"]["media_type"], "image/jpeg");
        assert_eq!(content[1]["text"], "hi");
        assert!(!question("a\nb", None).contains('\n'), "one question is one line");
    }

    #[test]
    #[ignore = "uses the Claude Code signed in on this PC"]
    fn real_claude_code_answers() {
        for _ in 0..3 {
            let began = Instant::now();
            let said = ask("Reply with one word.", "Reply with only: OK", None);
            println!("{:?} {said:?}", began.elapsed());
            assert!(said.unwrap().contains("OK"));
            std::thread::sleep(Duration::from_millis(1500));
        }
    }
}
