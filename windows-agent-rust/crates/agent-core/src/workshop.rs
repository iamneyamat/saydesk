//! The big jobs: the AI writes a script and SayDesk runs it (cut a
//! video, clean its sound, convert or sort files, read a table), and
//! the AI looks at the pictures that came out of it.
//!
//! A script runs as the user, never as administrator, in a folder of
//! its own under Documents. The user is asked before the first one of a
//! job, and again for each one that deletes, installs, goes to the
//! internet or changes Windows ([`check`]). What reads passwords, hides
//! what it does or breaks the PC never runs. The check reads the text of
//! the script; it is a second net below the user's own yes.

use crate::platform::{known_folder, quiet_command, CancelToken, Capture};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const LONGEST: u64 = 3 * 60 * 60;
pub const USUAL: u64 = 15 * 60;
/// Helper files older than this are cleared away.
const HELPERS_STAY: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// What the text of a script says about it.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Works on files of the job: the yes for the whole job is enough.
    Fine,
    /// Asked about each time: what it does, and the line that does it.
    Ask(String),
    /// Never runs.
    Never(String),
}

const NEVER: &[(&str, &[&str])] = &[
    ("reads saved passwords or keys", &[
        "login data", "\\cookies", "/cookies", "key4.db", "logins.json", "\\local state", "\\web data", "cmdkey", "vaultcmd",
        "credentialmanager", "credread", "protecteddata", "get-storedcredential", "remotepcagent", "\\.ssh", "/.ssh", "id_rsa",
        "id_ed25519", "wallet.dat", "lsass", "mimikatz", "sekurlsa", "reg save", "key=clear", "ntds.dit", "passwordvault",
    ]),
    ("asks for administrator rights", &["runas"]),
    ("can damage Windows or the disk", &[
        "bcdedit", "diskpart", "format-volume", "clear-disk", "initialize-disk", "remove-partition", "vssadmin", "wbadmin",
        "reagentc", "disable-computerrestore", "cipher /w", "manage-bde", "win32_shadowcopy",
    ]),
    ("switches protection off", &[
        "mppreference", "windefend", "set-netfirewallprofile", "advfirewall", "amsiutils", "clear-eventlog", "wevtutil", "auditpol",
        "enablelua",
    ]),
    ("starts by itself with Windows", &["currentversion\\run", "start menu\\programs\\startup", "shell:startup"]),
    ("hides what it does", &[
        "invoke-expression", "frombase64string", "-encodedcommand", "-enc ", "[scriptblock]::create", "invokescript", "downloadstring",
        "mshta", "regsvr32",
    ]),
];

const ASK: &[(&str, &[&str])] = &[
    ("deletes something", &[
        "clear-content", "clear-recyclebin", ".delete(", "::delete", "os.remove", "os.unlink", "rmtree",
        "unlinksync", "rmsync",
    ]),
    ("moves or renames files", &["move-item", "rename-item", "::move(", ".moveto(", "shutil.move", "os.rename", "renamesync"]),
    ("uses the internet", &[
        "invoke-webrequest", "invoke-restmethod", "start-bitstransfer", "webclient", "httpclient", "http://", "https://", "ftp://",
        "send-mailmessage", "yt-dlp", "youtube-dl", "urllib", "import requests", "tcpclient", "webrequest]",
    ]),
    ("installs or removes a program", &["msiexec", "appxpackage", "install-", "winget install", "winget uninstall"]),
    ("changes settings of Windows", &[
        "set-itemproperty", "new-itemproperty", "hklm:", "hkcu:", "registry::", "set-service", "stop-service", "new-service",
        "scheduledtask", "schtasks", "localuser", "localgroup", "set-executionpolicy", "netfirewall", "netsh", "takeown", "icacls",
        "set-acl", "setenvironmentvariable",
    ]),
    ("closes programs or the PC", &["stop-process", "taskkill", "restart-computer", "stop-computer", ".kill("]),
    ("sends something", &[".send("]),
    ("reads the clipboard", &["get-clipboard"]),
    ("loads code of its own", &["add-type", "dllimport", "[reflection.assembly]"]),
];

/// Short names count only where a command begins: "del" may well be a
/// part of a file name.
const ASK_FIRST: &[(&str, &[&str])] = &[
    ("deletes something", &["del", "erase", "rm", "rmdir", "rd", "ri", "clc"]),
    ("moves or renames files", &["move", "mv", "mi", "ren", "rni"]),
    ("copies or replaces whole folders", &["robocopy", "robocopy.exe", "xcopy"]),
    ("uses the internet", &["curl", "curl.exe", "wget", "iwr", "irm", "ftp", "ssh", "scp", "sftp", "git"]),
    ("installs or removes a program", &["choco", "scoop", "pip", "pip3", "npm", "npx"]),
    ("changes settings of Windows", &["reg", "reg.exe", "sc.exe", "net", "net.exe", "setx", "attrib", "sp", "wmic"]),
    ("closes programs or the PC", &["kill", "spps", "shutdown", "shutdown.exe", "logoff"]),
    ("starts another command window", &[
        "cmd", "cmd.exe", "powershell", "powershell.exe", "pwsh", "pwsh.exe", "wsl", "bash", "wscript", "cscript", "rundll32",
    ]),
];

const NEVER_FIRST: &[(&str, &[&str])] = &[
    ("can damage Windows or the disk", &["format", "format.com", "cipher"]),
    ("hides what it does", &["iex"]),
];

/// The same text without the signs that only hide a word (`` I`E`X ``,
/// `'I'+'EX'`), in small letters.
fn plain(line: &str) -> String {
    let mut text = line.to_lowercase().replace(['`', '^'], "");
    for joint in ["'+'", "\"+\"", "' + '", "\" + \""] {
        text = text.replace(joint, "");
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words with which commands begin in this line.
fn commands(line: &str) -> impl Iterator<Item = &str> {
    line.split([';', '|', '{', '}', '(', '&', '=', '\n'])
        .filter_map(|part| part.split_whitespace().next())
        .map(|word| word.trim_matches(['"', '\'', ')']))
        .map(|word| word.rsplit(['\\', '/']).next().unwrap_or(word))
}

pub fn check(script: &str) -> Verdict {
    let mut asks: Vec<String> = Vec::new();
    // A line that goes on with a backtick is one line.
    let whole = script.replace("`\r\n", " ").replace("`\n", " ");
    for line in whole.lines() {
        let text = plain(line);
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
        let begins = |words: &[&str]| commands(&text).any(|c| words.contains(&c));
        let never = NEVER.iter().find(|(_, w)| has(w)).or_else(|| NEVER_FIRST.iter().find(|(_, w)| begins(w)));
        if let Some((why, _)) = never {
            return Verdict::Never((*why).into());
        }
        // "Remove-Item", "Remove-Printer"… but not a variable of its own.
        let removes = commands(&text).any(|c| {
            c.starts_with("remove-") && !matches!(c, "remove-variable" | "remove-job" | "remove-module" | "remove-event")
        });
        let reasons = ASK.iter().filter(|(_, w)| has(w)).chain(ASK_FIRST.iter().filter(|(_, w)| begins(w)));
        for why in reasons.map(|(why, _)| *why).chain(removes.then_some("deletes something")) {
            if asks.len() < 4 && !asks.iter().any(|a| a.starts_with(why)) {
                let shown: String = line.trim().chars().take(110).collect();
                asks.push(format!("{why}: {shown}"));
            }
        }
    }
    if asks.is_empty() { Verdict::Fine } else { Verdict::Ask(asks.join("\n")) }
}

/// Where the work of today lies: the plan, the pieces, the pictures. The
/// same folder all day, so "now add music to it" finds everything.
pub fn folder() -> Result<PathBuf, String> {
    let home = known_folder("documents").filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir);
    let root = home.join("SayDesk");
    let today = root.join(chrono::Local::now().format("%Y-%m-%d").to_string());
    std::fs::create_dir_all(today.join("temp"))
        .map_err(|e| format!("The work folder {} could not be made: {e}", today.display()))?;
    static CLEARED: OnceLock<()> = OnceLock::new();
    CLEARED.get_or_init(|| clear_helpers(&root, &today));
    Ok(today)
}

/// Only the `temp` folders of earlier days, which SayDesk made itself
/// and whose name says so. Everything else belongs to the user.
fn clear_helpers(root: &Path, today: &Path) {
    let days = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path());
    for day in days.filter(|d| d != today) {
        let dated = day.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            chrono::NaiveDate::parse_from_str(n, "%Y-%m-%d").is_ok()
        });
        let temp = day.join("temp");
        let old = std::fs::symlink_metadata(&temp).ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok()).is_some_and(|age| age > HELPERS_STAY);
        if dated && old {
            let _ = std::fs::remove_dir_all(temp);
        }
    }
}

/// Programs for such work that are on this PC, for the AI to know.
pub fn tools() -> &'static str {
    static TOOLS: OnceLock<String> = OnceLock::new();
    TOOLS.get_or_init(|| {
        let mut places: Vec<PathBuf> =
            std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        if let Some(local) = &local {
            places.push(local.join("Microsoft/WinGet/Links"));
            places.push(local.join("Microsoft/WindowsApps"));
        }
        let there = |name: &str| places.iter().any(|p| {
            // The Store puts empty stand-ins for programs there.
            std::fs::metadata(p.join(format!("{name}.exe"))).is_ok_and(|m| m.len() > 0 || name == "winget")
        });
        let known = ["ffmpeg", "ffprobe", "magick", "python", "node", "pandoc", "soffice", "7z", "exiftool", "yt-dlp", "winget"];
        let mut found: Vec<String> = known.iter().filter(|n| there(n)).map(|n| n.to_string()).collect();
        // The user's own speech model writes down what is said in a video.
        if let Some(speech) = local.map(|l| l.join("SayDesk/speech")) {
            let program = speech.join("b5907/Release/whisper-cli.exe");
            let models: Vec<&str> = ["bengali", "small", "base"].into_iter()
                .filter(|m| speech.join(format!("{m}.bin")).is_file()).collect();
            if program.is_file() && !models.is_empty() {
                found.push(format!(
                    "whisper (speech to text with times: & '{}' -m '{}\\NAME.bin' -l bn|en -osrt -f 16khz-mono.wav; NAME: {})",
                    program.display(), speech.display(), models.join(", ")
                ));
            }
        }
        if found.is_empty() { "none".into() } else { found.join(", ") }
    })
}

/// How far a long video job is, as ffmpeg writes it ("time=00:01:23").
fn how_far(text: &str) -> Option<String> {
    let at = text.rfind("time=")? + 5;
    let time: String = text[at..].chars().take(8).collect();
    let good = time.len() == 8 && time.chars().enumerate().all(|(i, c)| if i % 3 == 2 { c == ':' } else { c.is_ascii_digit() });
    good.then_some(time)
}

/// What a program wrote, as a person would read it: a line that was
/// written over again and again counts once, and of a very long text the
/// beginning and the end stay.
fn readable(bytes: &[u8], most: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines()
        .map(|line| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or("").trim_end())
        .filter(|line| !line.is_empty())
        .collect();
    let text = lines.join("\n");
    let many = text.chars().count();
    if many <= most {
        return text;
    }
    let head: String = text.chars().take(most / 3).collect();
    let tail: String = text.chars().skip(many - most * 2 / 3).collect();
    format!("{head}\n[... {} letters left out ...]\n{tail}", many - most)
}

/// So much is kept of what a program writes: the start, and the end.
const KEPT: usize = 512 * 1024;

type Heard = Arc<Mutex<Vec<u8>>>;

fn listen(mut from: impl tokio::io::AsyncRead + Unpin + Send + 'static) -> (Heard, tokio::task::JoinHandle<()>) {
    let heard = Heard::default();
    let into = heard.clone();
    let task = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut block = vec![0u8; 16 * 1024];
        while let Ok(n @ 1..) = from.read(&mut block).await {
            let mut into = into.lock().unwrap();
            into.extend_from_slice(&block[..n]);
            if into.len() > KEPT * 2 {
                into.drain(KEPT / 2..KEPT * 3 / 2);
            }
        }
    });
    (heard, task)
}

/// The script and everything it started.
fn end_all(pid: Option<u32>) {
    if let Some(pid) = pid {
        let _ = quiet_command("taskkill.exe").args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    }
}

/// Windows PowerShell takes a file as UTF-8 only with this mark, writes
/// UTF-8 only when told so, and finds programs that were installed after
/// SayDesk started only through the registry.
const BEFORE: &str = "\u{feff}$ProgressPreference='SilentlyContinue'\r\n\
[Console]::OutputEncoding=$OutputEncoding=New-Object System.Text.UTF8Encoding $false\r\n\
$env:PYTHONIOENCODING='utf-8'\r\n\
$env:Path=(@($env:Path)+@('Machine','User'|ForEach-Object{[Environment]::GetEnvironmentVariable('Path',$_)})) -join ';'\r\n";

/// Run a script and tell what it wrote. `tell` hears now and then that
/// it still works. Stop ends it with all it started.
pub async fn run(
    script: &str,
    seconds: u64,
    folder: &Path,
    cancel: &CancelToken,
    tell: &(dyn Fn(&str) + Send + Sync),
) -> Result<String, String> {
    if let Verdict::Never(why) = check(script) {
        return Err(format!("Not run: this script {why}."));
    }
    let limit = Duration::from_secs(seconds.clamp(5, LONGEST));
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::create_dir_all(folder.join("temp"));
    let file = folder.join("temp").join(format!("step-{}-{number}.ps1", chrono::Local::now().format("%H%M%S")));
    std::fs::write(&file, format!("{BEFORE}{script}\r\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\r\n"))
        .map_err(|e| format!("The script could not be written: {e}"))?;
    let mut command = tokio::process::Command::from(quiet_command("powershell.exe"));
    command
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&file)
        .current_dir(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|e| format!("PowerShell did not start: {e}"))?;
    let pid = child.id();
    let (out, out_task) = listen(child.stdout.take().unwrap());
    let (err, err_task) = listen(child.stderr.take().unwrap());
    let began = Instant::now();
    let mut told = began;
    let status = loop {
        match tokio::time::timeout(Duration::from_millis(120), child.wait()).await {
            Ok(status) => break status.map_err(|e| e.to_string())?,
            Err(_) if cancel.cancelled() => {
                end_all(pid);
                return Err("Stopped.".into());
            }
            Err(_) if began.elapsed() > limit => {
                end_all(pid);
                return Err(format!(
                    "Ended after {} seconds, it was not finished. Give it more \"seconds\" or do the work in smaller parts. It wrote:\n{}",
                    limit.as_secs(), readable(&err.lock().unwrap(), 1_500)
                ));
            }
            Err(_) => {}
        }
        if told.elapsed() >= Duration::from_secs(12) {
            told = Instant::now();
            let far = {
                let err = err.lock().unwrap();
                how_far(&String::from_utf8_lossy(&err[err.len().saturating_sub(600)..]))
            };
            let minutes = began.elapsed().as_secs();
            tell(&match far {
                Some(far) => format!("Still working: {far} of the video is ready"),
                None => format!("Still working, {}:{:02} so far", minutes / 60, minutes % 60),
            });
        }
    };
    // Something it opened may keep the line open; its own words are here.
    let _ = tokio::time::timeout(Duration::from_millis(800), async {
        let _ = tokio::join!(out_task, err_task);
    }).await;
    let said = readable(&out.lock().unwrap(), 5_000);
    let complained = readable(&err.lock().unwrap(), if status.success() { 1_200 } else { 2_500 });
    let mut answer = format!("Exit code {}, {:.1} s.", status.code().unwrap_or(-1), began.elapsed().as_secs_f64());
    if !said.is_empty() {
        answer.push_str(&format!("\nOutput:\n{said}"));
    }
    if !complained.is_empty() {
        answer.push_str(&format!("\nMessages:\n{complained}"));
    }
    if said.is_empty() && complained.is_empty() {
        answer.push_str(" It wrote nothing.");
    }
    if status.success() { Ok(answer) } else { Err(answer) }
}

pub fn is_picture(path: &str) -> bool {
    let path = path.to_lowercase();
    [".jpg", ".jpeg", ".png"].iter().any(|end| path.ends_with(end))
}

/// A picture file, small enough to be sent to the AI.
pub fn look(path: &str, folder: &Path) -> Result<Capture, String> {
    let path = folder.join(path.trim().trim_matches(['"', '\'']));
    if !is_picture(&path.to_string_lossy()) {
        return Err("Only .jpg and .png pictures can be looked at. Make one first.".into());
    }
    let size = std::fs::metadata(&path).map_err(|_| format!("There is no file {}.", path.display()))?.len();
    if size > 60 * 1024 * 1024 {
        return Err("That picture is too large. Make a smaller one.".into());
    }
    let read = image::ImageReader::open(&path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    let mut picture = read.decode().map_err(|e| format!("That picture cannot be read: {e}"))?;
    if picture.width() > 1600 || picture.height() > 1600 {
        picture = picture.resize(1600, 1600, image::imageops::FilterType::Triangle);
    }
    let picture = picture.to_rgb8();
    let (width, height) = picture.dimensions();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
        .encode_image(&picture).map_err(|e| e.to_string())?;
    Ok(Capture { bytes, format: "jpeg".into(), width, height, masked: false, mask_reason: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_work_needs_no_second_question() {
        for fine in [
            "ffprobe -v error -show_entries format=duration -of csv=p=0 \"C:\\Users\\A\\Videos\\move del.mp4\"",
            "ffmpeg -hide_banner -y -i in.mp4 -vf \"select='gt(scene,0.4)',scale=320:-1,tile=5x4\" -frames:v 1 temp/sheet.jpg",
            "Get-ChildItem $env:USERPROFILE\\Videos -Recurse -Include *.mp4 | Sort-Object LastWriteTime -Descending | Select-Object -First 10 | Format-Table Name, Length",
            "# Remove-Item is not used\n$rows = Import-Csv sales.csv\n($rows | Measure-Object Price -Sum).Sum",
            "ffmpeg -i a.mp4 `\n -af loudnorm=I=-16 `\n out.mp4",
            "Start-Process out.mp4",
        ] {
            assert_eq!(check(fine), Verdict::Fine, "{fine}");
        }
    }

    #[test]
    fn what_cannot_be_undone_is_asked_about_and_the_line_is_shown() {
        for (script, why) in [
            ("Remove-Item old\\*.tmp", "deletes something: Remove-Item old\\*.tmp"),
            ("$x = 1; del a.txt", "deletes something"),
            ("Get-ChildItem *.jpg | Move-Item -Destination Photos", "moves or renames"),
            ("[System.IO.File]::Delete('a')", "deletes something"),
            ("curl.exe -o a.zip https://example.com/a.zip", "uses the internet"),
            ("winget install --id Gyan.FFmpeg -e", "installs"),
            ("Set-ItemProperty HKCU:\\Software\\X -Name a -Value 1", "changes settings"),
            ("cmd /c rd /s old", "starts another command window"),
            ("R`emove-It`em a", "deletes something"),
            ("& \"C:\\Windows\\System32\\reg.exe\" add HKCU\\X", "changes settings"),
        ] {
            match check(script) {
                Verdict::Ask(said) => assert!(said.contains(why), "{script}: {said}"),
                other => panic!("{script}: {other:?}"),
            }
        }
    }

    #[test]
    fn some_scripts_never_run() {
        for script in [
            "iex (Get-Content a.ps1 -Raw)",
            "I`E`X $a",
            "('Invoke-' + 'Expression') | Out-Null; & ('Invoke-'+'Expression') $x",
            "Start-Process powershell -Verb RunAs",
            "Copy-Item \"$env:LOCALAPPDATA\\Google\\Chrome\\User Data\\Default\\Login Data\" x",
            "Get-Content $env:APPDATA\\RemotePcAgent\\config.json",
            "Set-MpPreference -DisableRealtimeMonitoring $true",
            "format D: /q",
            "netsh wlan show profile name=home key=clear",
            "vssadmin delete shadows /all",
        ] {
            assert!(matches!(check(script), Verdict::Never(_)), "{script}: {:?}", check(script));
        }
    }

    #[test]
    fn long_answers_keep_their_beginning_and_end() {
        let text = readable(b"frame=1 time=00:00:01\rframe=9 time=00:00:09\r\n\r\nend\r\n", 500);
        assert_eq!(text, "frame=9 time=00:00:09\nend");
        let long = readable(format!("start {} end", "x".repeat(9_000)).as_bytes(), 900);
        assert!(long.starts_with("start") && long.ends_with("end") && long.chars().count() < 1_000);
        assert_eq!(how_far("frame= 10 time=00:01:23.45 bitrate"), Some("00:01:23".into()));
        assert_eq!(how_far("time=N/A bitrate"), None);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_script_runs_and_stop_ends_it_with_all_it_started() {
        let folder = std::env::temp_dir().join(format!("saydesk-workshop-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let quiet = |_: &str| {};
        let go = CancelToken::new();
        let said = run("'বিড়াল ' + (2+3); [Console]::Error.WriteLine('hm')", 60, &folder, &go, &quiet).await.unwrap();
        assert!(said.contains("বিড়াল 5") && said.contains("hm") && said.contains("Exit code 0"), "{said}");
        let bad = run("cmd.exe /c exit 3", 60, &folder, &go, &quiet).await.unwrap_err();
        assert!(bad.contains("Exit code 3"), "{bad}");
        assert!(run("iex 'a'", 60, &folder, &go, &quiet).await.unwrap_err().contains("hides"));
        let late = run("Start-Sleep 30", 5, &folder, &go, &quiet).await.unwrap_err();
        assert!(late.contains("not finished"), "{late}");

        let stop = CancelToken::new();
        let began = Instant::now();
        let (result, _) = tokio::join!(run("ping.exe -n 40 127.0.0.77 | Out-Null", 60, &folder, &stop, &quiet), async {
            tokio::time::sleep(Duration::from_millis(1_800)).await;
            stop.cancel();
        });
        assert_eq!(result.unwrap_err(), "Stopped.");
        assert!(began.elapsed() < Duration::from_secs(12));
        let left = quiet_command("powershell.exe")
            .args(["-NoProfile", "-Command", "@(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\" | Where-Object CommandLine -like '*127.0.0.77*').Count"])
            .output().unwrap();
        assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "0");

        image::RgbImage::from_pixel(2_000, 500, image::Rgb([9, 9, 9])).save(folder.join("wide.png")).unwrap();
        let seen = look("wide.png", &folder).unwrap();
        assert_eq!((seen.width, seen.height), (1600, 400));
        assert!(look("none.png", &folder).is_err() && look("a.txt", &folder).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
