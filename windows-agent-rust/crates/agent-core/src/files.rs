//! Files between the phone and the PC, over the same (encrypted)
//! connection as everything else.
//!
//! The side that receives asks for the pieces, so a slow phone is never
//! flooded and a dropped connection goes on where it stopped:
//!
//! phone to PC: `file_put {id, key, name, size}`, PC answers
//! `file_next {id, offset}` (everything before `offset` is safe), the
//! phone sends pieces a little ahead of that, at last `file_saved`.
//!
//! PC to phone: `file_offer {id, name, size}`, the phone asks with
//! `file_get {id, offset}` for each piece and says `file_got {id}`.
//!
//! A piece is a binary frame: `SDF1`, id (u32), offset (u64), bytes.

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use crate::platform::home_dir;
use crate::protocol::{short_id, CmdError};

pub const MAGIC: &[u8; 4] = b"SDF1";
/// One piece. Small enough that voice and taps are not held up.
pub const PIECE: usize = 256 * 1024;
pub const LARGEST: u64 = 4 * 1024 * 1024 * 1024;
/// A file the phone stopped sending is thrown away after this.
const FORGOTTEN: Duration = Duration::from_secs(15 * 60);
/// A file waits this long for the phone to come.
const OFFERED: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// So many are kept in the list of what went to and fro.
const REMEMBERED: usize = 200;
const MOST_AT_ONCE: usize = 8;

pub fn piece(id: u32, offset: u64, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + data.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(data);
    out
}

pub fn read_piece(frame: &[u8]) -> Option<(u32, u64, &[u8])> {
    let rest = frame.strip_prefix(MAGIC.as_slice())?;
    let id = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?);
    let offset = u64::from_le_bytes(rest.get(4..12)?.try_into().ok()?);
    let data = rest.get(12..)?;
    (data.len() <= PIECE).then_some((id, offset, data))
}

struct Coming {
    /// The phone's own name for this transfer, the same after a new
    /// connection.
    key: String,
    file: File,
    part: PathBuf,
    name: String,
    size: u64,
    got: u64,
    last: Instant,
}

struct Offer {
    path: PathBuf,
    size: u64,
    at: Instant,
    /// A phone has it. Another one may still be busy with it.
    taken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoveState {
    /// For the phone, which is not here or has not begun.
    Waiting,
    Moving,
    Done,
    Failed,
}

/// One file that went, or goes, to or from the phone.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub id: u32,
    pub name: String,
    /// Where it is on this PC; empty until a file of the phone is whole.
    #[serde(default)]
    pub path: PathBuf,
    pub size: u64,
    #[serde(default)]
    pub done: u64,
    pub to_phone: bool,
    pub state: MoveState,
    /// Seconds since 1970.
    pub when: i64,
    /// Why it did not work.
    #[serde(default)]
    pub why: String,
}

/// All files on their way.
pub struct FileDesk {
    coming: Mutex<HashMap<u32, Coming>>,
    offers: Mutex<HashMap<u32, Offer>>,
    folder: Mutex<PathBuf>,
    /// Newest first.
    moved: Mutex<Vec<Moved>>,
    /// Where that list is kept. Names of files, so only on this PC.
    list: Mutex<Option<PathBuf>>,
    /// Goes up with every change, for who shows the list.
    change: std::sync::atomic::AtomicU64,
}

impl Default for FileDesk {
    fn default() -> Self {
        Self::into_folder(home_dir().join("Downloads"))
    }
}

impl FileDesk {
    pub fn into_folder(folder: PathBuf) -> Self {
        Self {
            coming: Mutex::default(),
            offers: Mutex::default(),
            folder: Mutex::new(folder),
            moved: Mutex::default(),
            list: Mutex::default(),
            change: Default::default(),
        }
    }

    /// Keep the list in this file, and go on with what stands in it: a
    /// file that waited for the phone still waits.
    pub fn remember_in(&self, file: PathBuf) {
        let mut old: Vec<Moved> =
            std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        for one in &mut old {
            if one.to_phone && matches!(one.state, MoveState::Waiting | MoveState::Moving) {
                match may_leave(&one.path) {
                    Ok(meta) => {
                        (one.state, one.done, one.size) = (MoveState::Waiting, 0, meta.len());
                        let offer = Offer { path: one.path.clone(), size: meta.len(), at: Instant::now(), taken: false };
                        self.offers.lock().unwrap().insert(one.id, offer);
                    }
                    Err(why) => (one.state, one.why) = (MoveState::Failed, why.message),
                }
            } else if one.state == MoveState::Moving {
                (one.state, one.why) = (MoveState::Failed, "SayDesk was closed in between.".into());
            }
        }
        *self.moved.lock().unwrap() = old;
        *self.list.lock().unwrap() = Some(file);
        self.changed(true);
    }

    /// What went to and fro, newest first.
    pub fn moved(&self) -> Vec<Moved> {
        self.moved.lock().unwrap().clone()
    }

    pub fn change(&self) -> u64 {
        self.change.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Take the finished ones off the list. The files stay.
    pub fn forget_moved(&self) {
        self.moved.lock().unwrap().retain(|m| matches!(m.state, MoveState::Waiting | MoveState::Moving));
        self.changed(true);
    }

    pub fn folder(&self) -> PathBuf {
        self.folder.lock().unwrap().clone()
    }

    fn changed(&self, keep: bool) {
        self.change.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !keep {
            return;
        }
        if let Some(file) = &*self.list.lock().unwrap() {
            if let Ok(text) = serde_json::to_string(&*self.moved.lock().unwrap()) {
                let _ = std::fs::write(file, text);
            }
        }
    }

    fn note(&self, one: Moved) {
        let mut moved = self.moved.lock().unwrap();
        moved.insert(0, one);
        moved.truncate(REMEMBERED);
        drop(moved);
        self.changed(true);
    }

    /// Change the newest one with this id.
    fn on(&self, id: u32, to_phone: bool, keep: bool, change: impl FnOnce(&mut Moved)) {
        if let Some(one) = self.moved.lock().unwrap().iter_mut().find(|m| m.id == id && m.to_phone == to_phone) {
            change(one);
        }
        self.changed(keep);
    }

    /// Where files of the phone go.
    pub fn keep_in(&self, folder: PathBuf) {
        *self.folder.lock().unwrap() = folder;
    }

    /// The phone wants to send a file. The answer says where to go on.
    pub fn put(&self, msg: &Map<String, Value>) -> Value {
        let id = number(msg, "id") as u32;
        match self.begin(id, msg) {
            Ok(offset) => json!({"type": "file_next", "id": id, "offset": offset}),
            Err(why) => {
                self.on(id, false, true, |m| (m.state, m.why) = (MoveState::Failed, why.clone()));
                failed(id, why)
            }
        }
    }

    fn begin(&self, id: u32, msg: &Map<String, Value>) -> Result<u64, String> {
        let word = |key: &str| msg.get(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let (key, size) = (word("key"), number(msg, "size"));
        if id == 0 || key.is_empty() || key.len() > 80 {
            return Err("This file could not be sent.".into());
        }
        if size > LARGEST {
            return Err("Files up to 4 GB can be sent.".into());
        }
        let mut coming = self.coming.lock().unwrap();
        coming.retain(|_, c| {
            let keep = c.last.elapsed() < FORGOTTEN;
            if !keep {
                let _ = std::fs::remove_file(&c.part);
            }
            keep
        });
        // The connection dropped: go on with what is here.
        let before = coming.iter().find(|(_, c)| c.key == key).map(|(old, _)| *old);
        if let Some(mut known) = before.and_then(|old| coming.remove(&old)) {
            if known.size == size {
                known.last = Instant::now();
                let got = known.got;
                coming.insert(id, known);
                if let Some(old) = before {
                    self.on(old, false, false, |m| m.id = id);
                }
                return Ok(got);
            }
            let _ = std::fs::remove_file(&known.part);
        }
        if coming.len() >= MOST_AT_ONCE {
            return Err("Too many files at once. Wait until one is through.".into());
        }
        let folder = self.folder.lock().unwrap().clone();
        std::fs::create_dir_all(&folder).map_err(|_| no_room())?;
        let part = folder.join(format!("saydesk-{}.part", short_id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
            .map_err(|_| no_room())?;
        // The place is taken now: a full disk shows at once, not at the end.
        if file.set_len(size).is_err() {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err(no_room());
        }
        let name = safe_name(&word("name"));
        self.note(Moved {
            id, name: name.clone(), path: PathBuf::new(), size, done: 0, to_phone: false, state: MoveState::Moving, when: now(), why: String::new(),
        });
        coming.insert(id, Coming { key, file, part, name, size, got: 0, last: Instant::now() });
        Ok(0)
    }

    /// One piece arrived. `file_next` = go on from here, `file_saved` =
    /// that was the last one.
    pub fn take(&self, id: u32, offset: u64, data: &[u8]) -> Option<Value> {
        let mut coming = self.coming.lock().unwrap();
        let one = coming.get_mut(&id)?;
        one.last = Instant::now();
        if offset == one.got && one.got + data.len() as u64 <= one.size {
            if one.file.seek(SeekFrom::Start(offset)).and_then(|_| one.file.write_all(data)).is_err() {
                let gone = coming.remove(&id)?;
                drop(gone.file);
                let _ = std::fs::remove_file(&gone.part);
                self.on(id, false, true, |m| (m.state, m.why) = (MoveState::Failed, no_room()));
                return Some(failed(id, no_room()));
            }
            one.got += data.len() as u64;
        }
        let got = one.got;
        if got < one.size {
            self.on(id, false, false, |m| m.done = got);
            return Some(json!({"type": "file_next", "id": id, "offset": got}));
        }
        Some(self.save(id, coming.remove(&id)?))
    }

    /// An empty file has no pieces.
    pub fn finish_if_empty(&self, id: u32) -> Option<Value> {
        let mut coming = self.coming.lock().unwrap();
        coming.get(&id).filter(|c| c.size == 0)?;
        let one = coming.remove(&id)?;
        drop(coming);
        Some(self.save(id, one))
    }

    fn save(&self, id: u32, one: Coming) -> Value {
        let written = one.file.sync_all();
        drop(one.file);
        // The folder it began in, so the last step is only a new name.
        let folder = one.part.parent().unwrap_or(Path::new(".")).to_path_buf();
        let place = free_name(&folder, &one.name);
        if written.is_err() || std::fs::rename(&one.part, &place).is_err() {
            let _ = std::fs::remove_file(&one.part);
            self.on(id, false, true, |m| (m.state, m.why) = (MoveState::Failed, no_room()));
            return failed(id, no_room());
        }
        mark_as_from_outside(&place);
        self.on(id, false, true, |m| {
            (m.state, m.done, m.path, m.when) = (MoveState::Done, m.size, place.clone(), now());
            m.name = place.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        });
        let name = place.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let folder = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        json!({"type": "file_saved", "id": id, "name": name, "folder": folder,
               "path": place.display().to_string()})
    }

    /// The phone changed its mind.
    pub fn cancel(&self, id: u32) {
        if let Some(one) = self.coming.lock().unwrap().remove(&id) {
            drop(one.file);
            let _ = std::fs::remove_file(&one.part);
            self.on(id, false, true, |m| (m.state, m.why) = (MoveState::Failed, "Cancelled.".into()));
        }
        if self.offers.lock().unwrap().remove(&id).is_some_and(|o| !o.taken) {
            self.on(id, true, true, |m| (m.state, m.why) = (MoveState::Failed, "Cancelled.".into()));
        }
    }

    /// The offers a phone has not taken yet, for one that just came.
    pub fn open_offers(&self) -> Vec<Value> {
        let mut offers = self.offers.lock().unwrap();
        offers.retain(|_, o| o.at.elapsed() < OFFERED);
        let name = |o: &Offer| o.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        offers.iter().filter(|(_, o)| !o.taken)
            .map(|(id, o)| json!({"type": "file_offer", "id": id, "name": name(o), "size": o.size})).collect()
    }

    /// Offer a file to the phones.
    pub fn offer(&self, path: &Path) -> Result<Value, CmdError> {
        let meta = may_leave(path)?;
        let mut offers = self.offers.lock().unwrap();
        offers.retain(|_, o| o.at.elapsed() < OFFERED);
        let id = loop {
            let id = u32::from_str_radix(&short_id().replace('-', "").chars().take(7).collect::<String>(), 16)
                .unwrap_or_else(|_| rand_id());
            if id != 0 && !offers.contains_key(&id) {
                break id;
            }
        };
        offers.insert(id, Offer { path: path.to_path_buf(), size: meta.len(), at: Instant::now(), taken: false });
        drop(offers);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.note(Moved {
            id, name: name.clone(), path: path.to_path_buf(), size: meta.len(), done: 0, to_phone: true, state: MoveState::Waiting, when: now(), why: String::new(),
        });
        Ok(json!({"type": "file_offer", "id": id, "name": name, "size": meta.len()}))
    }

    /// One piece of an offered file.
    pub fn get(&self, id: u32, offset: u64) -> Result<Vec<u8>, Value> {
        let (path, size) = match self.offers.lock().unwrap().get_mut(&id) {
            Some(offer) => {
                offer.at = Instant::now();
                (offer.path.clone(), offer.size)
            }
            None => return Err(failed(id, "This file is no longer offered. Ask for it again.".into())),
        };
        let read = || -> std::io::Result<Vec<u8>> {
            let mut file = File::open(&path)?;
            file.seek(SeekFrom::Start(offset))?;
            let left = size.saturating_sub(offset).min(PIECE as u64) as usize;
            let mut data = vec![0; left];
            file.read_exact(&mut data)?;
            Ok(data)
        };
        match read() {
            Ok(data) => {
                // The phone asks a little ahead; what it asks for after
                // that, it has.
                self.on(id, true, false, |m| if m.state != MoveState::Done {
                    (m.state, m.done) = (MoveState::Moving, m.done.max(offset));
                });
                Ok(piece(id, offset, &data))
            }
            Err(_) => {
                let why = "The file changed or is gone.";
                self.on(id, true, true, |m| (m.state, m.why) = (MoveState::Failed, why.into()));
                Err(failed(id, why.into()))
            }
        }
    }

    pub fn got(&self, id: u32) {
        if let Some(offer) = self.offers.lock().unwrap().get_mut(&id) {
            offer.taken = true;
        }
        self.on(id, true, true, |m| (m.state, m.done, m.when) = (MoveState::Done, m.size, now()));
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

fn rand_id() -> u32 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    (now.as_nanos() as u32) | 1
}

fn number(msg: &Map<String, Value>, key: &str) -> u64 {
    msg.get(key).and_then(|v| v.as_u64()).unwrap_or(0)
}

fn failed(id: u32, message: String) -> Value {
    json!({"type": "file_failed", "id": id, "message": message})
}

fn no_room() -> String {
    "The PC could not save the file. Is the disk full?".into()
}

/// A name from the phone, without anything that means a place.
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"|?*"#.contains(*c))
        .collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let (stem, ending) = match clean.rsplit_once('.') {
        Some((stem, ending)) if ending.chars().count() <= 10 => (stem, format!(".{ending}")),
        _ => (clean, String::new()),
    };
    let stem: String = stem.chars().take(120).collect();
    // Names Windows keeps for itself.
    let first = stem.split('.').next().unwrap_or("").trim().to_lowercase();
    let kept = matches!(first.as_str(), "con" | "prn" | "aux" | "nul")
        || (first.len() == 4 && (first.starts_with("com") || first.starts_with("lpt")));
    match stem.trim() {
        "" => format!("From phone{ending}"),
        stem if kept => format!("_{stem}{ending}"),
        stem => format!("{stem}{ending}"),
    }
}

/// Never over a file that is there: "photo (2).jpg".
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let place = folder.join(name);
    if !place.exists() {
        return place;
    }
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) => (stem.to_string(), format!(".{ending}")),
        None => (name.to_string(), String::new()),
    };
    (2..).map(|n| folder.join(format!("{stem} ({n}){ending}"))).find(|p| !p.exists()).unwrap_or(place)
}

/// Windows asks before it runs a program that came from outside.
fn mark_as_from_outside(path: &Path) {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// May this file go to the phone? Not what apps and Windows keep for
/// themselves: browser cookies, keys, system files.
fn may_leave(path: &Path) -> Result<std::fs::Metadata, CmdError> {
    let refuse = |why: &str| Err(CmdError::new("not_allowed", why));
    let Ok(real) = path.canonicalize() else {
        return Err(CmdError::new("not_found", "That file is not there."));
    };
    let meta = real.metadata().map_err(|_| CmdError::new("not_found", "That file cannot be read."))?;
    if meta.is_dir() {
        return refuse("That is a folder. Zip it first, then send the zip file.");
    }
    if meta.len() > LARGEST {
        return refuse("That file is larger than 4 GB.");
    }
    let text = real.to_string_lossy().to_lowercase().replace('/', "\\");
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    let part = |name: &str| text.contains(&format!("\\{name}\\"));
    let hidden = real.components().any(|c| {
        let c = c.as_os_str().to_string_lossy();
        c.starts_with('.') && c.len() > 1
    });
    if part("appdata") || part("programdata") || part("system volume information")
        || text.trim_start_matches("\\\\?\\").starts_with(&windows) || hidden
    {
        return refuse("That is a file of Windows or of an app. SayDesk does not send those.");
    }
    Ok(meta)
}

/// Words that say what kind of file is meant.
const KINDS: &[(&[&str], &[&str])] = &[
    (&["pdf", "পিডিএফ"], &["pdf"]),
    (&["photo", "picture", "image", "pic", "ছবি", "ফটো", "chobi", "screenshot", "স্ক্রিনশট"],
        &["jpg", "jpeg", "png", "webp", "heic", "gif", "bmp"]),
    (&["video", "ভিডিও", "movie"], &["mp4", "mkv", "mov", "webm", "avi"]),
    (&["song", "music", "audio", "গান", "অডিও"], &["mp3", "m4a", "wav", "flac", "ogg"]),
    (&["excel", "sheet", "spreadsheet", "এক্সেল"], &["xlsx", "xls", "csv"]),
    (&["word", "document", "doc", "ডকুমেন্ট", "ওয়ার্ড"], &["docx", "doc", "odt", "rtf", "txt", "pdf"]),
    (&["presentation", "slides", "powerpoint", "স্লাইড"], &["pptx", "ppt"]),
    (&["zip", "জিপ"], &["zip", "rar", "7z"]),
    (&["apk"], &["apk"]),
];

/// Words that only make the sentence.
const SMALL_WORDS: &[&str] = &[
    "the", "a", "an", "my", "file", "files", "from", "in", "of", "that", "this", "i", "just", "me", "it", "one",
    "latest", "last", "newest", "new", "recent", "today", "todays", "today's", "downloaded", "download", "downloads",
    "saved", "ফাইল", "ফাইলটা", "আমার", "আজকের", "আজকে", "আজ", "শেষ", "সবশেষ", "নতুন", "ডাউনলোড", "করা", "যে", "টা",
    "ajker", "shesh", "notun", "ta", "kora",
];

/// The newest file that fits these words, from the folders a person
/// keeps files in.
pub fn find(words: &str) -> Option<PathBuf> {
    let home = home_dir();
    let folders: Vec<PathBuf> = ["Downloads", "Desktop", "Documents", "Pictures", "Videos", "Music"]
        .iter()
        .flat_map(|f| [home.join(f), home.join("OneDrive").join(f)])
        .collect();
    find_in(&folders, words)
}

fn find_in(folders: &[PathBuf], words: &str) -> Option<PathBuf> {
    let lower = words.to_lowercase();
    let mut list: Vec<String> = lower
        .split(|c: char| c.is_whitespace() || ",\"'“”।?!".contains(c))
        .map(|w| w.trim_end_matches(['.']).to_string())
        .filter(|w| !w.is_empty())
        .collect();
    let today = list.iter().any(|w| matches!(w.as_str(), "today" | "todays" | "আজকের" | "আজকে" | "আজ" | "ajker"));
    // "ছবিটা", "pdf-টা"
    for word in &mut list {
        for ending in ["-টা", "-টি", "টা", "টি", "-ta"] {
            if let Some(stem) = word.strip_suffix(ending).filter(|s| s.chars().count() > 1) {
                *word = stem.to_string();
                break;
            }
        }
    }
    let mut endings: Vec<&str> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for word in list {
        match KINDS.iter().find(|(said, _)| said.contains(&word.as_str())) {
            Some((_, kinds)) => {
                endings.extend(kinds.iter());
                if matches!(word.as_str(), "screenshot" | "স্ক্রিনশট") {
                    names.push("screenshot".into());
                }
            }
            None if SMALL_WORDS.contains(&word.as_str()) => {}
            None => names.push(word),
        }
    }
    let day = Duration::from_secs(24 * 3600);
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let mut left = 20_000usize;
    for folder in folders {
        look_in(folder, 0, &mut left, &mut |path, meta| {
            let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            let ending = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            let when = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let fits = (endings.is_empty() || endings.contains(&ending))
                && names.iter().all(|w| name.contains(w.as_str()))
                && !matches!(ending, "part" | "crdownload" | "tmp" | "ini" | "lnk")
                && (!today || when.elapsed().is_ok_and(|ago| ago < day));
            if fits && best.as_ref().is_none_or(|(newest, _)| when > *newest) {
                best = Some((when, path.to_path_buf()));
            }
        });
    }
    best.map(|(_, path)| path)
}

fn look_in(folder: &Path, deep: usize, left: &mut usize, visit: &mut impl FnMut(&Path, &std::fs::Metadata)) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') || meta.file_type().is_symlink() {
            continue;
        }
        if !meta.is_dir() {
            visit(&entry.path(), &meta);
        } else if deep < 4 && name != "node_modules" {
            look_in(&entry.path(), deep + 1, left, visit);
        }
    }
}

pub fn size_in_words(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} bytes"),
        1_000..=999_999 => format!("{} KB", bytes / 1_000),
        1_000_000..=999_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        // Beside the test program: the usual temp folder is in AppData,
        // and files from there never leave.
        let exe = std::env::current_exe().unwrap();
        let folder = exe.parent().unwrap().join(format!("saydesk-files-{name}-{}", short_id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn put(desk: &FileDesk, id: u32, key: &str, name: &str, size: u64) -> Value {
        desk.put(json!({"id": id, "key": key, "name": name, "size": size}).as_object().unwrap())
    }

    #[test]
    fn a_file_arrives_whole_and_never_over_another_one() {
        let here = folder("put");
        let desk = FileDesk::into_folder(here.clone());
        std::fs::write(here.join("photo.jpg"), b"old").unwrap();
        assert_eq!(put(&desk, 1, "k", "../../photo.jpg", 6)["offset"], 0);
        assert_eq!(desk.take(1, 0, b"abc").unwrap()["offset"], 3);
        // A piece that comes twice is not written twice.
        assert_eq!(desk.take(1, 0, b"abc").unwrap()["offset"], 3);
        // Longer than it said.
        assert_eq!(desk.take(1, 3, b"defgh").unwrap()["offset"], 3);
        let done = desk.take(1, 3, b"def").unwrap();
        assert_eq!((done["type"].as_str(), done["name"].as_str()), (Some("file_saved"), Some("photo (2).jpg")));
        assert_eq!(std::fs::read(here.join("photo (2).jpg")).unwrap(), b"abcdef");
        assert_eq!(std::fs::read(here.join("photo.jpg")).unwrap(), b"old");
        assert!(desk.take(1, 6, b"x").is_none(), "over is over");
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn after_a_dropped_connection_it_goes_on() {
        let here = folder("again");
        let desk = FileDesk::into_folder(here.clone());
        put(&desk, 1, "k", "a.bin", 4);
        desk.take(1, 0, b"ab");
        assert_eq!(put(&desk, 9, "k", "a.bin", 4)["offset"], 2, "a new connection, a new id");
        assert!(desk.take(1, 2, b"cd").is_none(), "the old one is over");
        assert_eq!(desk.take(9, 2, b"cd").unwrap()["type"], "file_saved");
        // Cancelled: nothing stays behind.
        put(&desk, 2, "z", "b.bin", 4);
        desk.cancel(2);
        assert_eq!(std::fs::read_dir(&here).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn an_empty_or_too_large_file() {
        let here = folder("empty");
        let desk = FileDesk::into_folder(here.clone());
        put(&desk, 1, "k", "empty.txt", 0);
        assert_eq!(desk.finish_if_empty(1).unwrap()["type"], "file_saved");
        assert_eq!(put(&desk, 2, "l", "big.iso", LARGEST + 1)["type"], "file_failed");
        assert_eq!(put(&desk, 0, "m", "a", 1)["type"], "file_failed");
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn names_from_the_phone_are_only_names() {
        assert_eq!(safe_name("..\\..\\Windows\\evil.exe"), "evil.exe");
        assert_eq!(safe_name("a<b>:c?.png"), "abc.png");
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name("  "), "From phone");
        assert_eq!(safe_name(".pdf"), "pdf");
        assert_eq!(safe_name("ছবি ১.jpg"), "ছবি ১.jpg");
        assert!(safe_name(&"x".repeat(400)).len() <= 120);
    }

    #[test]
    fn an_offered_file_is_read_in_pieces() {
        let here = folder("offer");
        let desk = FileDesk::into_folder(here.clone());
        let file = here.join("report.pdf");
        std::fs::write(&file, vec![7u8; PIECE + 10]).unwrap();
        let offer = desk.offer(&file).unwrap();
        let id = offer["id"].as_u64().unwrap() as u32;
        assert_eq!(offer["name"], "report.pdf");
        let first = desk.get(id, 0).unwrap();
        assert_eq!(read_piece(&first).unwrap().2.len(), PIECE);
        let second = desk.get(id, PIECE as u64).unwrap();
        assert_eq!(read_piece(&second), Some((id, PIECE as u64, [7u8; 10].as_slice())));
        assert_eq!(desk.open_offers().len(), 1);
        // One phone has it. It is offered to no other one, but one that
        // is in the middle of it may finish.
        desk.got(id);
        assert!(desk.open_offers().is_empty() && desk.get(id, 0).is_ok());
        assert_eq!(desk.moved()[0].state, MoveState::Done);
        let again = desk.offer(&file).unwrap()["id"].as_u64().unwrap() as u32;
        desk.cancel(again);
        assert_eq!(desk.get(again, 0).unwrap_err()["type"], "file_failed");
        assert_eq!((desk.moved()[0].state, desk.moved()[1].state), (MoveState::Failed, MoveState::Done));
        assert_eq!(desk.offer(&here).unwrap_err().code, "not_allowed", "a folder");
        assert_eq!(desk.offer(&here.join("no.txt")).unwrap_err().code, "not_found");
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn files_of_windows_and_of_apps_do_not_leave() {
        let here = folder("secret");
        let kept = here.join(".ssh");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("id_rsa"), "key").unwrap();
        assert_eq!(may_leave(&kept.join("id_rsa")).unwrap_err().code, "not_allowed");
        #[cfg(windows)]
        {
            assert_eq!(may_leave(Path::new("C:\\Windows\\win.ini")).unwrap_err().code, "not_allowed");
        }
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn the_file_a_person_means_is_found() {
        let here = folder("find");
        let old = SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
        for (name, when) in [
            ("invoice march.pdf", old),
            ("notes.pdf", SystemTime::now()),
            ("Screenshot 12.png", old),
            ("holiday.jpg", SystemTime::now()),
            ("half.pdf.part", SystemTime::now()),
        ] {
            let file = File::create(here.join(name)).unwrap();
            file.set_modified(when).unwrap();
        }
        let find = |words: &str| {
            find_in(std::slice::from_ref(&here), words)
                .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        };
        assert_eq!(find("আজকের download করা PDF-টা").as_deref(), Some("notes.pdf"));
        assert_eq!(find("latest pdf").as_deref(), Some("notes.pdf"));
        assert_eq!(find("the invoice").as_deref(), Some("invoice march.pdf"));
        assert_eq!(find("last screenshot").as_deref(), Some("Screenshot 12.png"));
        assert_eq!(find("ছবিটা").as_deref(), Some("holiday.jpg"));
        assert_eq!(find("today's invoice"), None);
        assert_eq!(find("tax 2020"), None);
        let _ = std::fs::remove_dir_all(here);
    }
}
