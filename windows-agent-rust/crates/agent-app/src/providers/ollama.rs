//! Local model one-click path, built on Ollama (never a bundled
//! multi-GB download inside the exe): detect Ollama, start it when it
//! is installed but not running, list models, and pull one
//! recommended small vision model with live progress.
//!
//! Honest limits, said in the messages themselves: the recommended
//! model is a few GB once, speed depends on the PC, and a small local
//! model is a weaker brain than the cloud options — Bangla included.

use std::io::BufRead;
use std::path::PathBuf;
use std::time::Duration;

pub const OLLAMA_BASE: &str = "http://127.0.0.1:11434";
/// Small vision model: can plan from text and look at screenshots.
/// About 3 GB one-time download through Ollama.
pub const RECOMMENDED_MODEL: &str = "qwen2.5vl:3b";
pub const RECOMMENDED_NOTE: &str =
    "Qwen2.5-VL 3B: a small model that can also see the screen. About 3 GB to download once, then it works offline and free. It is weaker than ChatGPT/Claude/Gemini, and Bangla may be shaky.";

#[derive(Clone, Debug)]
pub struct OllamaModel {
    pub name: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct OllamaStatus {
    /// The `ollama` program on this PC, if installed.
    pub binary: Option<PathBuf>,
    pub running: bool,
    pub version: Option<String>,
    pub models: Vec<OllamaModel>,
}

impl OllamaStatus {
    pub fn model_names(&self) -> Vec<String> {
        self.models.iter().map(|m| m.name.clone()).collect()
    }
    /// One plain-English line for the UI / doctor.
    pub fn line(&self) -> String {
        if self.running {
            if self.models.is_empty() {
                "Ollama is running, but no model is downloaded yet. Press Download recommended model."
                    .to_string()
            } else {
                let names: Vec<String> = self
                    .models
                    .iter()
                    .map(|m| {
                        if m.size_bytes > 0 {
                            format!("{} ({:.1} GB)", m.name, m.size_bytes as f64 / 1e9)
                        } else {
                            m.name.clone()
                        }
                    })
                    .collect();
                format!("Ollama is ready. Models: {}", names.join(", "))
            }
        } else if self.binary.is_some() {
            "Ollama is installed but not running. Press Check again and SayDesk will start it."
                .to_string()
        } else {
            guidance()
        }
    }
}

pub fn guidance() -> String {
    format!(
        "Ollama was not found on this PC. Install it free from {} , then come back and press Check. SayDesk does not bundle a multi-GB model inside the app; Ollama downloads {} (about 3 GB) once, only when you press the button.",
        super::OLLAMA_URL,
        RECOMMENDED_MODEL
    )
}

fn get_json(path: &str, timeout: Duration) -> Option<serde_json::Value> {
    ureq::get(&format!("{OLLAMA_BASE}{path}"))
        .timeout(timeout)
        .call()
        .ok()?
        .into_json()
        .ok()
}

/// Detect without side effects (never starts anything): safe for
/// brain routing and doctor.
pub fn detect(timeout: Duration) -> OllamaStatus {
    let binary = super::find_binary("ollama");
    let tags = get_json("/api/tags", timeout);
    let (running, models) = match tags {
        Some(v) => {
            let models = v["models"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| {
                            Some(OllamaModel {
                                name: m["name"].as_str()?.to_string(),
                                size_bytes: m["size"].as_u64().unwrap_or(0),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            (true, models)
        }
        None => (false, Vec::new()),
    };
    let version = if running {
        get_json("/api/version", timeout)
            .and_then(|v| v["version"].as_str().map(|s| s.to_string()))
    } else {
        None
    };
    OllamaStatus { binary, running, version, models }
}

/// Model names when Ollama is running with at least one model.
/// Used by brain routing: a ready Ollama is the last-resort brain, so
/// it must be discoverable without the user pressing Check first.
pub fn models() -> Option<Vec<String>> {
    let status = detect(Duration::from_millis(800));
    if status.running && !status.models.is_empty() {
        Some(status.model_names())
    } else {
        None
    }
}

/// Does this model name look vision-capable? Only these get
/// screenshots; sending an image to a text-only model errors.
pub fn is_vision_model(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    ["vl", "vision", "llava", "moondream", "minicpm-v", "bakllava", "gemma3", "qwen2.5vl", "qwen3-vl"]
        .iter()
        .any(|marker| l.contains(marker))
}

/// Best local brain from what is downloaded: vision-capable first
/// (the loop verifies from screenshots), embedding models never.
pub fn best_model(names: &[String]) -> Option<String> {
    let usable: Vec<&String> = names
        .iter()
        .filter(|n| !n.to_ascii_lowercase().contains("embed"))
        .collect();
    usable
        .iter()
        .find(|n| is_vision_model(n))
        .or_else(|| usable.first())
        .map(|n| (*n).clone())
}

/// Start `ollama serve` when installed but not running, then wait
/// for it to answer. No-op when already running; honest guidance
/// when Ollama is not installed at all.
pub fn ensure_running(on_status: &dyn Fn(&str)) -> Result<OllamaStatus, String> {
    let status = detect(Duration::from_secs(2));
    if status.running {
        return Ok(status);
    }
    let Some(binary) = status.binary.clone() else {
        return Err(guidance());
    };
    on_status("Starting Ollama on this PC...");
    let mut cmd = std::process::Command::new(&binary);
    cmd.arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window pops up over the app.
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn()
        .map_err(|_| "Ollama is installed but could not be started. Open Ollama yourself, then press Check again.".to_string())?;
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(500));
        let status = detect(Duration::from_millis(800));
        if status.running {
            return Ok(status);
        }
    }
    Err("Ollama was started but did not answer within 15 seconds. Open Ollama yourself, wait a moment, then press Check again.".into())
}

/// Check button behavior: start Ollama if needed, then report.
pub fn check() -> Result<String, String> {
    let status = ensure_running(&|_| {})?;
    Ok(status.line())
}

/// Pull a model with progress lines ("Downloading ... 42% (1.3 of
/// 3.1 GB)"). Blocking: call from a worker thread. Verifies the
/// model is really in the list afterwards.
pub fn pull_model(model: &str, on_progress: &dyn Fn(&str)) -> Result<String, String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("Pick a model to download first.".into());
    }
    let status = ensure_running(on_progress)?;
    if status.models.iter().any(|m| m.name == model) {
        return Ok(format!("Model {model} is already downloaded. {}", status.line()));
    }
    on_progress(&format!("Downloading {model} through Ollama. This is a one-time download; keep SayDesk open."));
    // No overall timeout: a few GB on a slow connection takes a
    // while. Connect is capped; progress lines keep it honest.
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .build();
    let resp = agent
        .post(&format!("{OLLAMA_BASE}/api/pull"))
        .send_json(serde_json::json!({ "model": model, "stream": true }))
        .map_err(|e| match e {
            ureq::Error::Status(code, resp) => {
                let body = resp.into_string().unwrap_or_default();
                super::format_provider_error("Ollama", code, &body, "")
            }
            other => format!("Could not reach Ollama to download {model}. ({other})"),
        })?;
    let reader = std::io::BufReader::new(resp.into_reader());
    let mut last_percent: i64 = -1;
    let mut last_status = String::new();
    for line in reader.lines() {
        let line = line.map_err(|_| {
            format!("The {model} download stopped partway (connection lost). Press download again; Ollama keeps what it already got.")
        })?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(err) = v["error"].as_str() {
            return Err(format!(
                "Ollama could not download {model}: {}",
                super::sanitize_provider_text(err, "")
            ));
        }
        let status_text = v["status"].as_str().unwrap_or("").to_string();
        let completed = v["completed"].as_u64().unwrap_or(0);
        let total = v["total"].as_u64().unwrap_or(0);
        if total > 0 {
            let percent = (completed as f64 / total as f64 * 100.0) as i64;
            if percent != last_percent {
                last_percent = percent;
                on_progress(&format!(
                    "Downloading {model}: {percent}% ({:.1} of {:.1} GB)",
                    completed as f64 / 1e9,
                    total as f64 / 1e9
                ));
            }
        } else if !status_text.is_empty() && status_text != last_status {
            last_status = status_text.clone();
            on_progress(&format!("{model}: {status_text}"));
        }
    }
    let status = detect(Duration::from_secs(3));
    if status.models.iter().any(|m| m.name == model) {
        Ok(format!(
            "Model {model} is downloaded and ready. It runs on this PC, free and offline. {}",
            status.line()
        ))
    } else {
        Err(format!(
            "The download finished but {model} is not in Ollama's model list. Press Check to see what Ollama has, then try again."
        ))
    }
}

/// One click: make sure Ollama runs, pull the recommended vision
/// model with progress. The only download is Ollama's own, started
/// by this explicit call.
pub fn install_recommended(on_progress: &dyn Fn(&str)) -> Result<String, String> {
    pull_model(RECOMMENDED_MODEL, on_progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vision_names_and_best_pick() {
        assert!(is_vision_model("qwen2.5vl:3b"));
        assert!(is_vision_model("llava:7b"));
        assert!(!is_vision_model("llama3.1:8b"));
        let names = vec![
            "nomic-embed-text".to_string(),
            "llama3.1:8b".to_string(),
            "qwen2.5vl:3b".to_string(),
        ];
        assert_eq!(best_model(&names).as_deref(), Some("qwen2.5vl:3b"));
        assert_eq!(best_model(&["nomic-embed-text".to_string()]), None);
    }

    #[test]
    fn status_lines_are_honest() {
        let absent = OllamaStatus { binary: None, running: false, version: None, models: vec![] };
        assert!(absent.line().contains("ollama.com/download"));
        assert!(absent.line().contains("only when you press"));
        let empty = OllamaStatus {
            binary: Some(PathBuf::from("ollama")),
            running: true,
            version: Some("0.0".into()),
            models: vec![],
        };
        assert!(empty.line().contains("no model is downloaded yet"));
    }
}
