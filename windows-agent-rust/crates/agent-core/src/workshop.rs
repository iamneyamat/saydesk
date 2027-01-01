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
    ("starts other programs", &["subprocess", "os.system", "child_process"]),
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
        // The name of the SVG language looks like an address, and what
        // Blender deletes are things in its own scene.
        let text = plain(line).replace("http://www.w3.org/", "").replace("bpy.ops.object.delete(", "")
            // Parts of Windows itself, for pictures and zips.
            .replace("add-type -assemblyname system.", "");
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

/// The folder all work of SayDesk is in.
pub fn root() -> Option<PathBuf> {
    known_folder("documents").filter(|p| p.is_dir()).map(|p| p.join("SayDesk"))
}

/// Files that are new or were changed since then, in the places where
/// work is put and in every folder the script names.
fn files_since(since: std::time::SystemTime, folder: &Path, script: &str) -> Vec<(PathBuf, u64)> {
    let mut places: Vec<(PathBuf, usize)> = vec![(folder.to_path_buf(), 3)];
    places.extend(root().map(|r| (r, 0)));
    places.extend(["desktop", "documents", "downloads", "pictures", "videos", "music"].iter().filter_map(|n| known_folder(n)).map(|p| (p, 0)));
    for named in script.split(['"', '\'', '\n']).map(str::trim).filter(|p| p.len() > 3 && p.len() < 300 && p.contains([':', '/'])) {
        let path = PathBuf::from(named);
        if path.is_absolute() {
            places.extend([path.parent().map(Path::to_path_buf), Some(path.clone())].into_iter().flatten().filter(|p| p.is_dir()).map(|p| (p, 0)));
        }
    }
    let mut made: Vec<(PathBuf, u64)> = Vec::new();
    let mut looked = 0;
    while let Some((place, deeper)) = places.pop() {
        for entry in std::fs::read_dir(&place).into_iter().flatten().flatten() {
            looked += 1;
            if looked > 20_000 {
                break;
            }
            let Ok(about) = entry.metadata() else { continue };
            let path = entry.path();
            if about.is_dir() {
                if deeper > 0 {
                    places.push((path, deeper - 1));
                }
            } else if about.modified().is_ok_and(|t| t >= since) && !made.iter().any(|(p, _)| *p == path)
                && path.extension().is_none_or(|e| e != "ps1" && e != "tmp") {
                made.push((path, about.len()));
            }
        }
    }
    made.sort();
    made
}

/// The AI is told, so that it neither looks for its own work nor tells
/// of files that are not there.
fn made_since(since: std::time::SystemTime, folder: &Path, script: &str) -> String {
    told_of(&files_since(since, folder, script))
}

fn told_of(made: &[(PathBuf, u64)]) -> String {
    if made.is_empty() {
        return "No file was made or changed.".into();
    }
    let more = made.len().saturating_sub(12);
    let list: Vec<String> = made.iter().take(12).map(|(p, size)| format!("- {} ({} KB)", p.display(), size.div_ceil(1024))).collect();
    let more = if more > 0 { format!("\n- and {more} more") } else { String::new() };
    format!("Files made or changed:\n{}{more}", list.join("\n"))
}

/// What another program has made while its tool ran: the files, and of a
/// film its length with nine moments of it in one picture, so that the
/// finished film is seen by the AI without a script of its own.
pub fn proof(since: std::time::SystemTime, folder: &Path, args: &str) -> Option<(String, Option<PathBuf>)> {
    let temp = folder.join("temp");
    let made: Vec<_> = files_since(since, folder, args).into_iter().filter(|(p, _)| !p.starts_with(&temp)).collect();
    if made.is_empty() {
        return None;
    }
    let mut told = told_of(&made);
    let film = made.iter().map(|(p, _)| p).find(|p| {
        p.extension().is_some_and(|e| ["mp4", "mov", "webm", "mkv", "avi"].iter().any(|k| e.eq_ignore_ascii_case(k)))
    });
    let seen = film.and_then(|film| film_sheet(film, &temp)).map(|(about, sheet)| {
        told.push_str(&format!(
            "\nThe film is {about}. It is finished and measured, no script is needed for that. The next picture shows it at nine moments. \
            Judge it like a strict designer: does a text lie across the edge of a shape, is something black or hardly seen on its ground, too small, or does nothing move for seconds? \
            Then repair it and make the film again. If not: done."
        ));
        sheet
    });
    Some((told, seen))
}

fn film_sheet(film: &Path, temp: &Path) -> Option<(String, PathBuf)> {
    let about = quiet_command("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type,width,height", "-of", "json"]).arg(film).output().ok()?;
    let about: serde_json::Value = serde_json::from_slice(&about.stdout).ok()?;
    let length: f64 = about["format"]["duration"].as_str()?.parse().ok()?;
    let streams = about["streams"].as_array()?;
    let picture = streams.iter().find(|s| s["codec_type"] == "video")?;
    let sound = streams.iter().any(|s| s["codec_type"] == "audio");
    let sheet = temp.join("film-seen.jpg");
    let _ = std::fs::remove_file(&sheet);
    let done = quiet_command("ffmpeg").args(["-v", "error", "-y", "-i"]).arg(film)
        .args(["-an", "-vf", &format!("fps=9/{length:.3},scale=520:-2,tile=3x3:padding=6:color=magenta"), "-frames:v", "1"]).arg(&sheet)
        .stdin(std::process::Stdio::null()).output().ok()?;
    (done.status.success() && sheet.is_file()).then(|| (
        format!("{length:.1} s long, {}x{}, {}", picture["width"], picture["height"], if sound { "with sound" } else { "without sound" }), sheet,
    ))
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

/// EffectCraft leaves an empty folder behind with every film. Only empty
/// ones can go this way.
fn clear_empty(places: &[&Path]) {
    for entry in places.iter().filter_map(|p| std::fs::read_dir(p).ok()).flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(".effectcraft-cleanup-") {
            let _ = std::fs::remove_dir(entry.path());
        }
    }
}

pub fn clear_after_programs() {
    if let (Some(root), Ok(today)) = (root(), folder()) {
        clear_empty(&[&root, &today]);
    }
}

/// Only the `temp` folders of earlier days, which SayDesk made itself
/// and whose name says so. Everything else belongs to the user.
fn clear_helpers(root: &Path, today: &Path) {
    clear_empty(&[root, today]);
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
                    "whisper (speech to text with times: & '{}' -m '{}\\NAME.bin' -l auto -t 4 -osrt -f 16khz-mono.wav; NAME: {}; base is quick and good enough for cuts, bengali only when Bangla is spoken and the words themselves are needed: it takes many times the length of the film)",
                    program.display(), speech.display(), models.join(", ")
                ));
            }
        }
        found.extend(big_programs());
        if found.is_empty() { "none".into() } else { found.join(", ") }
    })
}

/// Programs for pictures, films and 3D, with the place they are in: none
/// of them can be started by its name alone.
fn big_programs() -> Vec<String> {
    const WHERE: &[(&str, &str)] = &[
        ("Blender", "Blender Foundation/*/blender.exe"),
        ("Photoshop", "Adobe/Adobe Photoshop*/Photoshop.exe"),
        ("Illustrator", "Adobe/Adobe Illustrator*/Support Files/Contents/Windows/Illustrator.exe"),
        ("After Effects", "Adobe/Adobe After Effects*/Support Files/AfterFX.exe"),
        ("Premiere Pro", "Adobe/Adobe Premiere Pro*/Adobe Premiere Pro.exe"),
        ("DaVinci Resolve", "Blackmagic Design/DaVinci Resolve/Resolve.exe"),
        ("Inkscape", "Inkscape/bin/inkscape.exe"),
        ("GIMP", "GIMP*/bin/gimp-console*.exe"),
    ];
    let Some(root) = std::env::var_os("ProgramFiles").map(PathBuf::from) else { return Vec::new() };
    WHERE.iter().filter_map(|(name, place)| {
        let mut at = vec![root.clone()];
        for part in place.split('/') {
            at = match part.split_once('*') {
                None => at.into_iter().map(|p| p.join(part)).filter(|p| p.exists()).collect(),
                Some((start, end)) => at.iter().flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten())
                    .map(|e| e.path())
                    .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(start) && n.ends_with(end)))
                    .collect(),
            };
        }
        // Several versions: the newest.
        at.into_iter().max().map(|p| format!("{name} ({})", p.display()))
    }).collect()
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

/// SayDesk's own commands for films, pictures and 3D ("Film-Edit"),
/// loaded when a script uses them, and the ready parts for Blender.
const FILM: &str = include_str!("film.ps1");
const KIT: &str = include_str!("saydesk_kit.py");

fn film_commands(script: &str) -> String {
    if !["Film-", "Picture-Png", "Blender-Run"].iter().any(|c| script.contains(c)) {
        return String::new();
    }
    let folder = crate::config::app_data_dir().join("commands");
    let _ = std::fs::create_dir_all(&folder);
    let file = folder.join("film.ps1");
    for (file, whole) in [(&file, format!("\u{feff}{FILM}")), (&folder.join("saydesk_kit.py"), KIT.to_string())] {
        if std::fs::read_to_string(file).ok().as_deref() != Some(whole.as_str()) && std::fs::write(file, whole).is_err() {
            return String::new();
        }
    }
    format!(". '{}'\r\n", file.display().to_string().replace('\'', "''"))
}

/// What a script calls $HOME.
pub fn home_of_scripts() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Ok(home) = std::env::var("SAYDESK_TEST_HOME") {
        return home.replace('/', "\\").into();
    }
    crate::platform::home_dir()
}

/// Places a script writes to: what stands in quotes and looks like a
/// whole path.
fn places_in(script: &str, home: &Path) -> Vec<PathBuf> {
    let mut places = Vec::new();
    for quote in ['"', '\''] {
        for text in script.split(quote).skip(1).step_by(2) {
            let text = text.trim().replace('/', "\\");
            let low = text.to_lowercase();
            let of_home = ["$env:userprofile\\", "$home\\", "~\\"].iter().find(|start| low.starts_with(**start));
            let place = match of_home {
                Some(start) => home.join(&text[start.len()..]),
                None if low.len() > 3 && low.as_bytes()[1..3] == *b":\\" && low.as_bytes()[0].is_ascii_alphabetic() => PathBuf::from(&text),
                None => continue,
            };
            if !text.contains(['\n', '|', '<', '>', '*']) && !places.contains(&place) {
                places.push(place);
            }
        }
    }
    places
}

/// The user said "the Projects folder" and the AI does not know where it
/// is. It then made "C:\\Projects", and once four of them in four places.
/// Some = not run, and this is what the AI is told. `find` looks for a
/// folder by its name.
pub fn guessed_place(script: &str, home: &Path, find: &dyn Fn(&str) -> Option<PathBuf>) -> Option<String> {
    const WRITES: &[&str] = &["new-item", "writeall", "set-content", "add-content", "out-file", "mkdir", "createdirectory", "copy-item", "move-item"];
    let low = script.to_lowercase();
    if !WRITES.iter().any(|w| low.contains(w)) {
        return None;
    }
    let places = places_in(script, home);
    let end_of = |place: &Path| place.file_name().map(|n| n.to_string_lossy().to_lowercase());
    for place in &places {
        let same = places.iter().filter(|other| end_of(other) == end_of(place) && other.parent() != place.parent()).count();
        if same >= 2 && !low.contains("test-path") {
            return Some(format!(
                "Not run: this writes \"{}\" in {} different places. Write it once, in the right one. \
{{\"action\":\"catalog\",\"command\":\"create_folder\"}} and \"create_file\" take the name of the parent folder and find it by themselves.",
                place.file_name().unwrap_or_default().to_string_lossy(), same + 1
            ));
        }
    }
    let common = |folder: &Path| {
        folder.parent().is_none() || folder == home || ["Desktop", "Documents", "Downloads"].iter().any(|f| folder == home.join(f))
    };
    for place in &places {
        let mut way: Vec<&Path> = place.ancestors().collect();
        way.reverse();
        // The first folder on the way that is not there yet.
        let Some(missing) = way.iter().find(|folder| !folder.exists()) else { continue };
        if !missing.parent().is_some_and(common) || missing.extension().is_some() {
            continue;
        }
        let name = missing.file_name()?.to_string_lossy().to_string();
        if let Some(there) = find(&name).filter(|there| there != *missing) {
            return Some(format!(
                "Not run: there is no \"{}\", it would be made new. The folder \"{name}\" of this PC is {}. Use that one. \
Only if the user wants a second folder of that name in this place, send the same script again.",
                missing.display(), there.display()
            ));
        }
    }
    None
}

/// The long tests give the AI a made-up home. A script that asks Windows
/// for "Documents" would write into the real one of whoever runs them.
#[cfg(debug_assertions)]
fn in_the_test_home(script: &str) -> String {
    let Ok(home) = std::env::var("SAYDESK_TEST_HOME") else { return script.to_string() };
    let mut script = script.to_string();
    for (asked, folder) in [
        ("MyDocuments", "Documents"), ("Personal", "Documents"), ("DesktopDirectory", "Desktop"), ("Desktop", "Desktop"),
        ("UserProfile", ""), ("MyPictures", "Pictures"),
    ] {
        for system in ["[Environment]", "[System.Environment]"] {
            for quote in ["'", "\""] {
                script = script.replace(&format!("{system}::GetFolderPath({quote}{asked}{quote})"), &format!("'{home}/{folder}'"));
            }
        }
    }
    format!("$env:USERPROFILE='{home}'; Set-Variable HOME '{home}' -Force; Set-Location '{home}'\r\n{script}")
}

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
    #[cfg(debug_assertions)]
    let script = &in_the_test_home(script);
    let limit = Duration::from_secs(seconds.clamp(5, LONGEST));
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::create_dir_all(folder.join("temp"));
    let file = folder.join("temp").join(format!("step-{}-{number}.ps1", chrono::Local::now().format("%H%M%S")));
    std::fs::write(&file, format!("{BEFORE}{}{script}\r\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\r\n", film_commands(script)))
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
    // Some disks keep the time of a file only to two seconds.
    let since = std::time::SystemTime::now() - Duration::from_millis(if cfg!(windows) { 50 } else { 2_000 });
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
    answer.push('\n');
    answer.push_str(&made_since(since, folder, script));
    if status.success() { Ok(answer) } else { Err(answer) }
}

pub fn is_picture(path: &str) -> bool {
    let path = path.to_lowercase();
    [".jpg", ".jpeg", ".png"].iter().any(|end| path.ends_with(end))
}

/// A drawing made of text. Edge, which every Windows has, shows it.
pub fn is_page(path: &str) -> bool {
    let path = path.to_lowercase();
    [".svg", ".html", ".htm"].iter().any(|end| path.ends_with(end))
}

/// How large an SVG or a page wants to be.
fn page_size(text: &str) -> (u32, u32) {
    let head: String = text.chars().take(4_000).collect();
    let tag = head.find("<svg").map(|at| &head[at..]).and_then(|t| t.split('>').next()).unwrap_or("");
    let value = |name: &str| {
        let rest = tag.split(&format!(" {name}=")).nth(1)?;
        let quote = rest.chars().next()?;
        rest[1..].split(quote).next().map(str::to_string)
    };
    let number = |t: String| t.trim_end_matches("px").trim().parse::<f64>().ok().filter(|n| *n >= 1.0);
    let boxed: Vec<f64> = value("viewBox").unwrap_or_default().split([' ', ',']).filter_map(|n| n.parse().ok()).collect();
    let size = match (value("width").and_then(number), value("height").and_then(number), boxed.as_slice()) {
        (Some(w), Some(h), _) => (w, h),
        (_, _, [_, _, w, h]) if *w >= 1.0 && *h >= 1.0 => (*w, *h),
        // A page says its size in its style, or is looked at like a screen.
        _ => {
            let of = |name: &str| {
                let rest = head.split(&format!("{name}:")).nth(1)?.trim_start();
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                rest[digits.len()..].starts_with("px").then(|| digits.parse::<f64>().ok()).flatten().filter(|n| *n >= 200.0)
            };
            (of("width").unwrap_or(1280.0), of("height").unwrap_or(720.0))
        }
    };
    // Small ones large enough to be judged, large ones not larger than
    // can be sent.
    let scale = (512.0 / f64::max(size.0, size.1)).max(1.0).min(4000.0 / f64::max(size.0, size.1));
    ((size.0 * scale).round() as u32, (size.1 * scale).round() as u32)
}

/// Several pictures in rows of four as one picture with nothing behind
/// them: shown by Edge, which reads every kind.
pub fn sheet_of(files: &[PathBuf], cell: u32, folder: &Path) -> Result<image::RgbaImage, String> {
    let temp = folder.join("temp");
    std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let rows = files.len().div_ceil(4).max(1) as u32;
    let mut page = String::from("<body style='margin:0'>");
    for (at, file) in files.iter().enumerate() {
        page.push_str(&format!(
            "<img src='{}' style='position:absolute;object-fit:contain;left:{}px;top:{}px;width:{cell}px;height:{cell}px'>",
            address_of(file), at as u32 % 4 * cell, at as u32 / 4 * cell
        ));
    }
    let (shown, out) = (temp.join("found.html"), temp.join("found.png"));
    std::fs::write(&shown, page).map_err(|e| e.to_string())?;
    shoot(&shown, (4 * cell, rows * cell), &out)?;
    Ok(image::open(&out).map_err(|e| e.to_string())?.to_rgba8())
}

/// On white, small enough for the AI.
pub fn on_white(picture: &image::RgbaImage) -> Result<Capture, String> {
    let mut white = image::RgbaImage::from_pixel(picture.width(), picture.height(), image::Rgba([255, 255, 255, 255]));
    image::imageops::overlay(&mut white, picture, 0, 0);
    small(image::DynamicImage::ImageRgba8(white))
}

fn address_of(p: &Path) -> String {
    format!("file:///{}", p.display().to_string().replace('\\', "/").replace('%', "%25").replace('#', "%23").replace(' ', "%20").replace('\'', "%27"))
}

/// The picture of an SVG or a page, saved as PNG.
fn picture_of(path: &Path, folder: &Path) -> Result<PathBuf, String> {
    let text = std::fs::read_to_string(path).map_err(|_| format!("There is no file {}.", path.display()))?;
    let (width, height) = page_size(&text);
    let temp = folder.join("temp");
    std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let out = temp.join(format!("{stem}-seen.png"));
    // An SVG as an image in a page: nothing inside it runs or loads.
    let shown = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let page = temp.join(format!("{stem}-seen.html"));
        std::fs::write(&page, format!(
            "<body style='margin:0;background:#fff'><img src='{}' style='display:block;width:{width}px;height:{height}px'>",
            address_of(path)
        )).map_err(|e| e.to_string())?;
        page
    } else {
        path.to_path_buf()
    };
    shoot(&shown, (width, height), &out)?;
    Ok(out)
}

/// Edge, unseen, makes a picture of a page.
fn shoot(page: &Path, (width, height): (u32, u32), out: &Path) -> Result<(), String> {
    let edge = ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(std::env::var_os)
        .map(|p| PathBuf::from(p).join("Microsoft/Edge/Application/msedge.exe")).find(|p| p.is_file())
        .ok_or("There is no Edge on this PC to show it. Make a .png of it with a script.")?;
    let _ = std::fs::remove_file(out);
    let profile = std::env::temp_dir().join("saydesk-show");
    let mut child = quiet_command(edge)
        .args(["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--disable-extensions", "--force-device-scale-factor=1", "--default-background-color=00000000"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--window-size={width},{height}"))
        .arg(format!("--screenshot={}", out.display()))
        .arg(address_of(page))
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .spawn().map_err(|e| e.to_string())?;
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(25) {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    if child.try_wait().ok().flatten().is_none() {
        end_all(Some(child.id()));
    }
    out.is_file().then_some(()).ok_or_else(|| "It could not be shown. Is the file whole?".into())
}

/// Two pictures next to each other, equally high: the model on the left,
/// the work on the right.
pub fn look_beside(path: &str, beside: &str, folder: &Path) -> Result<Capture, String> {
    let open = |c: Capture| image::load_from_memory(&c.bytes).map(|i| i.to_rgb8()).map_err(|e| e.to_string());
    let (left, right) = (open(look(beside, folder)?)?, open(look(path, folder)?)?);
    let fit = |i: &image::RgbImage| {
        let high = 900u32;
        let wide = (i.width() as f64 * high as f64 / i.height() as f64).round().clamp(1.0, 1_600.0) as u32;
        image::imageops::resize(i, wide, high, image::imageops::FilterType::Triangle)
    };
    let (left, right) = (fit(&left), fit(&right));
    let mut both = image::RgbImage::from_pixel(left.width() + 24 + right.width(), 900, image::Rgb([255, 0, 255]));
    image::imageops::replace(&mut both, &left, 0, 0);
    image::imageops::replace(&mut both, &right, left.width() as i64 + 24, 0);
    small(image::DynamicImage::ImageRgb8(both))
}

/// A picture file, small enough to be sent to the AI.
pub fn look(path: &str, folder: &Path) -> Result<Capture, String> {
    let mut path = folder.join(path.trim().trim_matches(['"', '\'']));
    if is_page(&path.to_string_lossy()) {
        path = picture_of(&path, folder)?;
    }
    if !is_picture(&path.to_string_lossy()) {
        return Err("Only .jpg, .png, .svg and .html can be looked at. Make one first.".into());
    }
    let size = std::fs::metadata(&path).map_err(|_| format!("There is no file {}.", path.display()))?.len();
    if size > 60 * 1024 * 1024 {
        return Err("That picture is too large. Make a smaller one.".into());
    }
    let read = image::ImageReader::open(&path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    small(read.decode().map_err(|e| format!("That picture cannot be read: {e}"))?)
}

fn small(mut picture: image::DynamicImage) -> Result<Capture, String> {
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

    #[cfg(windows)]
    #[test]
    fn a_folder_is_not_guessed() {
        let home = std::env::temp_dir().join(format!("saydesk-guess-{}", std::process::id()));
        let real = home.join("Documents").join("Office").join("Projects");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(home.join("Desktop")).unwrap();
        let find = |name: &str| (name == "Projects").then(|| real.clone());
        let guess = |script: &str| guessed_place(script, &home, &find);
        // What Gemini really wrote.
        let many = "$paths = @(\"$env:USERPROFILE\\Projects\\Bazar\", \"C:\\Projects\\Bazar\", \"$env:USERPROFILE\\Desktop\\Projects\\Bazar\"); \
                    foreach ($p in $paths) { New-Item -ItemType Directory $p }";
        assert!(guess(many).is_some_and(|no| no.contains("3 different places")), "{:?}", guess(many));
        let one = guess("New-Item -ItemType Directory -Force '$HOME\\Projects\\Bazar'").unwrap();
        assert!(one.contains(&real.display().to_string()), "{one}");
        // The right place, a new folder, and only looking.
        assert_eq!(guess(&format!("Set-Content '{}\\Bazar\\list.txt' 'x'", real.display())), None);
        assert_eq!(guess("New-Item -ItemType Directory '$HOME\\Desktop\\Trip'"), None);
        assert_eq!(guess("Get-ChildItem '$HOME\\Projects'"), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A noisy talk of 9 s with two long pauses: cut, cleaned, coloured,
    /// and the check knows a bad result when it sees one.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_film_is_edited_and_measured() {
        if quiet_command("ffmpeg").arg("-version").stdout(std::process::Stdio::null()).status().is_err() {
            println!("no ffmpeg here, nothing was tested");
            return;
        }
        let folder = std::env::temp_dir().join(format!("saydesk-film-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (go, quiet) = (CancelToken::new(), |_: &str| {});
        run("ffmpeg -v error -y -f lavfi -i testsrc2=s=320x180:r=25:d=9 -f lavfi -i \"aevalsrc=exprs='if(between(t,2,4)+between(t,6.5,8),0.25*sin(2*PI*400*t)*(0.6+0.4*sin(2*PI*4*t)),0)+0.02*(random(0)-0.5)':d=9\" -pix_fmt yuv420p talk.mp4", 60, &folder, &go, &quiet).await.unwrap();
        let said = run("Film-Info talk.mp4; Film-Edit -File talk.mp4 -Out new.mp4 -CutSilence -Voice -Look cinematic -Fade", 90, &folder, &go, &quiet).await.unwrap();
        assert!(said.contains("SPEECH") && said.contains("CHECKED: good") && said.contains("new.mp4"), "{said}");
        let length: f32 = said.split("RESULT:").nth(1).and_then(|t| t.split(", ").nth(1)).and_then(|t| t.split(' ').next()).unwrap().parse().unwrap();
        assert!((3.5..5.2).contains(&length), "{length} s: {said}");
        let bad = run("ffmpeg -v error -y -i talk.mp4 -af volume=0.3 -t 5 bad.mp4; Film-Check bad.mp4 -From talk.mp4 -Length 4 -Voice", 60, &folder, &go, &quiet).await.unwrap();
        assert!(bad.contains("NOT GOOD YET") && bad.contains("4 s long") && bad.contains("loudness"), "{bad}");
        let own = run("Film-Edit -File talk.mp4 -Out talk.mp4 -Voice", 60, &folder, &go, &quiet).await;
        assert!(format!("{own:?}").contains("another name"), "{own:?}");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A scene out of the ready parts: it is rendered, saved, and the
    /// check finds the cup that floats.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_scene_is_built_in_blender_and_checked() {
        let blender = std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("Blender Foundation"));
        if !blender.is_some_and(|b| b.is_dir()) {
            println!("no Blender here, nothing was tested");
            return;
        }
        let folder = std::env::temp_dir().join(format!("saydesk-blend-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("s.py"), "from saydesk_kit import *\nstart(); room(); table(); z = .74\nmug((0, 0, z)); book((.25, 0, z))\ncamera((0, -1.3, 1.2), (.1, 0, .8), 50)\nlight('key', (0, 0, .8))\nassert not check()\nmug((-.2, 0, z + .05))\nrender('a.png', (240, 160), quick=True, save='a.blend')\n").unwrap();
        let (go, quiet) = (CancelToken::new(), |_: &str| {});
        let said = run("Blender-Run s.py", 100, &folder, &go, &quiet).await.unwrap();
        assert!(said.contains("everything stands and is seen") && said.contains("floats 50 mm over table group"), "{said}");
        assert!(said.contains("RENDER:") && folder.join("a.png").is_file() && folder.join("a.blend").is_file(), "{said}");
        std::fs::write(folder.join("bad.py"), "from saydesk_kit import *\nnot_there()\n").unwrap();
        assert!(run("Blender-Run bad.py", 60, &folder, &go, &quiet).await.unwrap_err().contains("not_there"));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn ordinary_work_needs_no_second_question() {
        for fine in [
            "Film-Info 'C:\\v\\a.mp4'; Film-Edit -File 'C:\\v\\a.mp4' -Out 'C:\\v\\b.mp4' -CutSilence -Voice -Look cinematic -Fade",
            "ffprobe -v error -show_entries format=duration -of csv=p=0 \"C:\\Users\\A\\Videos\\move del.mp4\"",
            "ffmpeg -hide_banner -y -i in.mp4 -vf \"select='gt(scene,0.4)',scale=320:-1,tile=5x4\" -frames:v 1 temp/sheet.jpg",
            "Get-ChildItem $env:USERPROFILE\\Videos -Recurse -Include *.mp4 | Sort-Object LastWriteTime -Descending | Select-Object -First 10 | Format-Table Name, Length",
            "# Remove-Item is not used\n$rows = Import-Csv sales.csv\n($rows | Measure-Object Price -Sum).Sum",
            "ffmpeg -i a.mp4 `\n -af loudnorm=I=-16 `\n out.mp4",
            "Start-Process out.mp4",
            "Add-Type -AssemblyName System.Drawing; $i=[System.Drawing.Image]::FromFile('a.png'); $i.Width; $i.Dispose()",
            "$svg = '<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\"></svg>'",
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
    fn a_drawing_says_how_large_it_is() {
        assert_eq!(page_size("<svg width=\"800\" height=\"1000px\" viewBox=\"0 0 8 10\">"), (800, 1000));
        assert_eq!(page_size("<svg viewBox='0 0 24 24' stroke-width='2'>"), (512, 512));
        assert_eq!(page_size("<body style='width:900px;height:600px'>"), (900, 600));
        assert_eq!(page_size("<p>text</p>"), (1280, 720));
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
        let made = run("Set-Content made.txt hello", 60, &folder, &go, &quiet).await.unwrap();
        assert!(made.contains("Files made or changed:") && made.contains("made.txt (1 KB)"), "{made}");
        assert!(said.contains("No file was made or changed."), "{said}");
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
        std::fs::write(folder.join("a b.svg"), "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 50'><rect width='100' height='50' fill='#f00'/></svg>").unwrap();
        let drawn = look("a b.svg", &folder).unwrap();
        assert_eq!((drawn.width, drawn.height), (512, 256));
        let middle = *image::load_from_memory(&drawn.bytes).unwrap().to_rgb8().get_pixel(250, 120);
        assert!(middle[0] > 240 && middle[1] < 20, "{middle:?}");
        let both = look_beside("a b.svg", "wide.png", &folder).unwrap();
        assert!(both.width == 1600 && both.height < 900);
        assert!(look("none.png", &folder).is_err() && look("a.txt", &folder).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
