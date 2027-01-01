//! The speech model on this PC, kept open between sentences. Loading it
//! for every sentence cost a second each time.
//!
//! It is whisper.cpp's own small server. It listens on this PC only, on
//! a free port and under a secret path, so no page in a browser and no
//! other program can ask it anything. It ends with SayDesk, and by itself
//! when nobody has talked for a while.

use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// The big model holds half a gigabyte of memory.
const REST_AFTER: Duration = Duration::from_secs(300);
/// Loading takes under a second; a busy PC may need longer.
const START_WAIT: Duration = Duration::from_secs(20);

struct Server {
    child: Child,
    #[cfg(windows)]
    _dies_with_us: Option<job::Job>,
    address: String,
    web: ureq::Agent,
    used: Instant,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

type Slot = Arc<Mutex<Option<Server>>>;
static OPEN: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

fn slot(id: &str) -> Slot {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_string()).or_default().clone()
}

/// The real cores: a second thread on the same core makes it slower.
fn threads() -> String {
    let all = std::thread::available_parallelism().map_or(4, |n| n.get());
    (all / 2).clamp(2, 8).to_string()
}

fn start(dir: &Path, id: &str) -> Result<Server, String> {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map_err(|_| "No free port for the speech model.")?
        .port();
    let mut secret = [0u8; 16];
    getrandom::fill(&mut secret).map_err(|_| "No secret for the speech model.")?;
    let path: String = std::iter::once("/".to_string()).chain(secret.iter().map(|b| format!("{b:02x}"))).collect();
    let mut command = super::providers::quiet_command(dir.join("b5907/Release/whisper-server.exe"));
    // Names with other letters never reach its narrow argument parser.
    command.current_dir(dir).arg("-m").arg(format!("{id}.bin"));
    if id == "bengali" {
        command.args(["-bs", "1", "-bo", "1"]);
    }
    let child = command
        .args(["--host", "127.0.0.1", "--port", &port.to_string(), "--request-path", &path])
        .args(["-t", &threads(), "-ng", "-nt", "-sns"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start the speech model.")?;
    let mut server = Server {
        #[cfg(windows)]
        _dies_with_us: job::Job::around(&child),
        child,
        address: format!("http://127.0.0.1:{port}{path}/inference"),
        web: ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(2)).build(),
        used: Instant::now(),
    };
    let began = Instant::now();
    // It opens its port only when the model is loaded.
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        if began.elapsed() > START_WAIT || !matches!(server.child.try_wait(), Ok(None)) {
            return Err("The speech model did not start.".into());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    server.used = Instant::now();
    Ok(server)
}

fn open<'a>(dir: &Path, id: &str, held: &'a mut Option<Server>) -> Result<&'a mut Server, String> {
    let alive = held.as_mut().is_some_and(|s| matches!(s.child.try_wait(), Ok(None)));
    if !alive {
        *held = None;
        *held = Some(start(dir, id)?);
        let id = id.to_string();
        std::thread::spawn(move || close_when_unused(&id));
    }
    held.as_mut().ok_or_else(|| "The speech model did not start.".into())
}

fn close_when_unused(id: &str) {
    let slot = slot(id);
    loop {
        std::thread::sleep(Duration::from_secs(20));
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        match held.as_ref() {
            Some(server) if server.used.elapsed() < REST_AFTER => {}
            _ => {
                *held = None;
                return;
            }
        }
    }
}

/// Load it now, while the user begins to talk.
pub fn warm_up(dir: &Path, id: &str) {
    let (dir, id) = (dir.to_path_buf(), id.to_string());
    std::thread::spawn(move || {
        let slot = slot(&id);
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(server) = open(&dir, &id, &mut held) {
            server.used = Instant::now();
        }
    });
}

/// The words in this recording (a WAV file in memory). `window` is how
/// much of its 30 seconds the model looks at, `hint` what it may hear.
pub fn read(dir: &Path, id: &str, language: &str, wav: &[u8], window: usize, hint: &str) -> Result<String, String> {
    const EDGE: &str = "saydesk-5b1f0c7d9a";
    let slot = slot(id);
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    let server = open(dir, id, &mut held)?;
    let mut body = Vec::with_capacity(wav.len() + 1024);
    let window = window.to_string();
    for (name, value) in [
        ("response_format", "json"),
        ("language", language),
        ("temperature", "0"),
        ("temperature_inc", "0"),
        ("audio_ctx", &window),
        ("prompt", hint),
    ] {
        body.extend(format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    body.extend(format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
    body.extend_from_slice(wav);
    body.extend(format!("\r\n--{EDGE}--\r\n").bytes());
    let answer = server
        .web
        .post(&server.address)
        .set("Content-Type", &format!("multipart/form-data; boundary={EDGE}"))
        .timeout(Duration::from_secs(120))
        .send_bytes(&body);
    server.used = Instant::now();
    let answer = match answer {
        Ok(answer) => answer,
        Err(_) => {
            // Whatever is wrong with it, the next one starts afresh.
            *held = None;
            return Err("The speech model did not answer.".into());
        }
    };
    let said: serde_json::Value = answer.into_json().map_err(|_| "The speech model answered unclearly.")?;
    said["text"].as_str().map(|t| t.trim().to_string()).ok_or_else(|| "The speech model answered unclearly.".into())
}

/// Windows ends the server when SayDesk ends, even when SayDesk is
/// stopped from the Task Manager.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::*;

    pub struct Job(HANDLE);
    // A handle may be closed from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn around(child: &std::process::Child) -> Option<Self> {
            unsafe {
                let job = Self(CreateJobObjectW(None, None).ok()?);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const _,
                    std::mem::size_of_val(&limits) as u32,
                )
                .ok()?;
                AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
                Some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}
