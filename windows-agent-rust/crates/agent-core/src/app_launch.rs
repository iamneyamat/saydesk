//! Pure app-name resolution for `open_app`.
//!
//! Speech recognition mangles app names ("nodepad" for Notepad,
//! "crom" for Chrome) and the planner sometimes hands over a whole
//! phrase ("notepad write assalamu alaikum"). Exact matching turned
//! both into `app_not_found`. This module holds everything about
//! *deciding what the user meant* — normalization, aliases, fuzzy
//! matching, shortcut/Start-apps ranking, and parsing of `reg query`
//! / `where` output — with no OS calls, so it compiles and is unit
//! tested on every platform. The actual launching (direct spawn,
//! `cmd start`, App Paths registry, `where`, Start Menu shortcuts,
//! `shell:AppsFolder` UWP) lives in `platform_windows`.

/// How a name was matched to a known app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    /// The canonical name itself ("notepad", "Task Manager").
    Exact,
    /// A registered alias or exe stem ("calc", "msedge", "ক্রোম").
    Alias,
    /// Levenshtein-close to a known name ("nodepad", "crom").
    Fuzzy,
    /// Leading words of a longer phrase matched exactly
    /// ("notepad write assalamu alaikum" -> Notepad + suffix).
    PhrasePrefix,
    /// Leading words of a longer phrase matched fuzzily
    /// ("nodepad write hello" -> Notepad + suffix).
    FuzzyPhrasePrefix,
}

impl MatchKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MatchKind::Exact => "exact",
            MatchKind::Alias => "alias",
            MatchKind::Fuzzy => "fuzzy",
            MatchKind::PhrasePrefix => "phrase-prefix",
            MatchKind::FuzzyPhrasePrefix => "fuzzy-phrase-prefix",
        }
    }

    /// Phrase matches leave a suffix the caller may still owe the
    /// user (the "write ..." part), and a longer real app name
    /// ("Chrome Remote Desktop") must win over the prefix, so the
    /// Windows launcher tries full-name shortcuts first for these.
    pub fn is_phrase(&self) -> bool {
        matches!(self, MatchKind::PhrasePrefix | MatchKind::FuzzyPhrasePrefix)
    }
}

/// One known app and every way Windows can be asked to launch it.
/// At least one of `exe` / `protocol` is always set; `uwp_aumid`
/// is the `shell:AppsFolder` fallback for Store-packaged apps
/// (Notepad/Calculator/Paint on Windows 11, where the exe is only
/// an app-execution alias that can be disabled).
#[derive(Debug, Clone, Copy)]
pub struct KnownApp {
    /// Display name, also a match candidate ("Microsoft Edge").
    pub canonical: &'static str,
    pub aliases: &'static [&'static str],
    /// Exe file name including extension ("notepad.exe", "calc.exe").
    pub exe: Option<&'static str>,
    /// Protocol URI ("ms-settings:", "whatsapp:").
    pub protocol: Option<&'static str>,
    /// AppUserModelID for `shell:AppsFolder\<aumid>`.
    pub uwp_aumid: Option<&'static str>,
    /// Console apps need `cmd start` for a visible window; a direct
    /// spawn inherits the agent's (invisible) console.
    pub console: bool,
}

const fn exe_app(canonical: &'static str, aliases: &'static [&'static str], exe: &'static str) -> KnownApp {
    KnownApp { canonical, aliases, exe: Some(exe), protocol: None, uwp_aumid: None, console: false }
}

const fn protocol_app(canonical: &'static str, aliases: &'static [&'static str], protocol: &'static str) -> KnownApp {
    KnownApp { canonical, aliases, exe: None, protocol: Some(protocol), uwp_aumid: None, console: false }
}

impl KnownApp {
    const fn uwp(mut self, aumid: &'static str) -> Self {
        self.uwp_aumid = Some(aumid);
        self
    }
    const fn console(mut self) -> Self {
        self.console = true;
        self
    }
}

pub static KNOWN_APPS: &[KnownApp] = &[
    exe_app("Chrome", &["google chrome", "ক্রোম"], "chrome.exe"),
    exe_app("Microsoft Edge", &["edge", "msedge", "এজ"], "msedge.exe"),
    exe_app("Firefox", &["mozilla firefox", "ফায়ারফক্স"], "firefox.exe"),
    exe_app("Brave", &["brave browser"], "brave.exe"),
    exe_app("Opera", &["opera browser", "opera gx"], "opera.exe"),
    exe_app("Notepad", &["নোটপ্যাড"], "notepad.exe")
        .uwp("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"),
    exe_app("Calculator", &["calc", "windows calculator", "ক্যালকুলেটর"], "calc.exe")
        .uwp("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
    exe_app("Paint", &["ms paint", "mspaint", "microsoft paint", "পেইন্ট"], "mspaint.exe")
        .uwp("Microsoft.Paint_8wekyb3d8bbwe!App"),
    exe_app(
        "File Explorer",
        &["explorer", "windows explorer", "files", "ফাইল এক্সপ্লোরার", "এক্সপ্লোরার", "this pc",
            "my computer", "computer", "কম্পিউটার", "মাই কম্পিউটার"],
        "explorer.exe",
    ),
    protocol_app("Settings", &["windows settings", "setting", "সেটিংস"], "ms-settings:")
        .uwp("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"),
    exe_app("Task Manager", &["taskmgr", "টাস্ক ম্যানেজার"], "taskmgr.exe"),
    exe_app("Control Panel", &["control", "কন্ট্রোল প্যানেল"], "control.exe"),
    exe_app("Command Prompt", &["cmd", "কমান্ড প্রম্পট"], "cmd.exe").console(),
    exe_app("PowerShell", &["windows powershell"], "powershell.exe").console(),
    exe_app("PowerShell 7", &["pwsh"], "pwsh.exe").console(),
    exe_app("Windows Terminal", &["terminal", "wt", "টার্মিনাল"], "wt.exe")
        .uwp("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
    exe_app("VS Code", &["vscode", "code", "visual studio code"], "Code.exe"),
    exe_app("Word", &["microsoft word", "ms word", "winword", "ওয়ার্ড"], "winword.exe"),
    exe_app("Excel", &["microsoft excel", "ms excel", "এক্সেল"], "excel.exe"),
    exe_app(
        "PowerPoint",
        &["microsoft powerpoint", "ms powerpoint", "powerpnt", "পাওয়ারপয়েন্ট"],
        "powerpnt.exe",
    ),
    exe_app("Outlook", &["microsoft outlook", "ms outlook"], "outlook.exe"),
    exe_app("OneNote", &["microsoft onenote"], "onenote.exe"),
    exe_app("Access", &["microsoft access", "msaccess"], "msaccess.exe"),
    protocol_app("Microsoft Teams", &["teams"], "ms-teams:"),
    exe_app("Spotify", &["স্পটিফাই"], "spotify.exe"),
    exe_app("VLC", &["vlc media player", "ভিএলসি"], "vlc.exe"),
    protocol_app("WhatsApp", &["whats app", "হোয়াটসঅ্যাপ"], "whatsapp:"),
    exe_app("Telegram", &["টেলিগ্রাম"], "telegram.exe"),
    exe_app("Zoom", &["zoom meetings", "জুম"], "zoom.exe"),
    exe_app("Discord", &[], "discord.exe"),
    exe_app("Slack", &[], "slack.exe"),
    exe_app("Notion", &[], "notion.exe"),
    exe_app("Figma", &[], "figma.exe"),
    exe_app("CapCut", &[], "capcut.exe"),
    exe_app("OBS Studio", &["obs"], "obs64.exe"),
    exe_app("Android Studio", &["studio64"], "studio64.exe"),
    exe_app("Steam", &[], "steam.exe"),
    protocol_app("Camera", &["windows camera", "ক্যামেরা"], "microsoft.windows.camera:")
        .uwp("Microsoft.WindowsCamera_8wekyb3d8bbwe!App"),
    protocol_app("Photos", &["windows photos", "microsoft photos", "photo", "ছবি"], "ms-photos:")
        .uwp("Microsoft.Windows.Photos_8wekyb3d8bbwe!App"),
    protocol_app(
        "Microsoft Store",
        &["store", "windows store", "app store"],
        "ms-windows-store:",
    )
    .uwp("Microsoft.WindowsStore_8wekyb3d8bbwe!App"),
    exe_app("Snipping Tool", &["snippingtool", "snipping", "snip", "screen sketch"], "SnippingTool.exe")
        .uwp("Microsoft.ScreenSketch_8wekyb3d8bbwe!App"),
    protocol_app("Clock", &["windows clock", "alarms", "alarm", "ঘড়ি"], "ms-clock:")
        .uwp("Microsoft.WindowsAlarms_8wekyb3d8bbwe!App"),
    exe_app("Media Player", &["windows media player", "wmplayer"], "wmplayer.exe"),
];

/// A known app the user's words resolved to.
#[derive(Debug, Clone)]
pub struct ResolvedApp {
    pub app: &'static KnownApp,
    /// The alias/canonical/exe-stem that matched.
    pub matched: String,
    pub kind: MatchKind,
    /// Levenshtein distance for fuzzy matches.
    pub distance: Option<usize>,
    /// Words after the app name in a phrase ("write assalamu
    /// alaikum"). Opening the app does not do this part; it is
    /// reported back so the planner can follow through.
    pub suffix: Option<String>,
}

const LEADING_VERBS: &[&str] = &[
    "open", "launch", "start", "run", "please", "the",
    "খোলো", "খুলুন", "খুলে", "চালু",
];
const TRAILING_WORDS: &[&str] = &["open", "launch", "please", "খোলো", "খুলুন", "প্লিজ"];
/// "Chrome app" / "Calculator application": wrapper nouns that are
/// only stripped when what remains actually resolves — blindly
/// stripping "app" would turn "whats app" into "whats" and the
/// unknown app "My App" into "my".
const TRAILING_WRAPPER_NOUNS: &[&str] = &["app", "application", "program", "অ্যাপ"];

/// Normalize a spoken/typed app name for matching: trim, unquote,
/// lowercase, drop a trailing `.exe`/`.lnk`, turn `-`/`_` into
/// spaces, collapse whitespace, strip sentence punctuation, and
/// drop wrapper verbs ("open Chrome" -> "chrome",
/// "ক্রোম খোলো" -> "ক্রোম"). Never returns empty when the input
/// had any word in it.
pub fn normalize_app_name(raw: &str) -> String {
    let mut s = raw.trim().trim_matches(['"', '\'', '`']).trim().to_lowercase();
    for ext in [".exe", ".lnk", ".bat", ".cmd", ".com"] {
        if let Some(stripped) = s.strip_suffix(ext) {
            s = stripped.trim_end().to_string();
            break;
        }
    }
    let mut words: Vec<String> = s
        .replace(['-', '_'], " ")
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| ".,!?;:।".contains(c)).to_string())
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return String::new();
    }
    // "খুলে দাও" / "চালু করো" are two-word wrappers.
    while words.len() > 1 {
        if words.len() > 2
            && ((words[0] == "খুলে" && words[1] == "দাও")
                || (words[0] == "চালু" && words[1] == "করো")
                || (words[0] == "open" && words[1] == "up"))
        {
            words.drain(..2);
        } else if LEADING_VERBS.contains(&words[0].as_str()) {
            words.remove(0);
        } else {
            break;
        }
    }
    while words.len() > 1 && TRAILING_WORDS.contains(&words[words.len() - 1].as_str()) {
        words.pop();
    }
    words.join(" ")
}

/// Space/punctuation-free form used for comparisons, so "note pad",
/// "note-pad" and "notepad" are the same key, and "VS Code" keys
/// as "vscode".
pub fn compact_key(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Classic Levenshtein distance over Unicode scalar values (so a
/// Bangla name is measured in characters, not bytes).
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Is `distance` small enough to trust as a speech/typing slip?
/// Distance <= 2, the known name at least 5 chars, the spoken name
/// at least 4 ("crom" -> "chrome" is distance 2), and the first
/// letter must agree — that last rule is what keeps "steam" from
/// ever resolving to "teams" and "wordpad" from resolving to
/// "notepad".
fn fuzzy_accept(input_compact: &str, candidate_compact: &str, distance: usize) -> bool {
    let input_len = input_compact.chars().count();
    let candidate_len = candidate_compact.chars().count();
    distance > 0
        && distance <= 2
        && input_len >= 4
        && candidate_len >= 5
        && input_compact.chars().next() == candidate_compact.chars().next()
}

/// Every string that may refer to an app: canonical name, aliases,
/// and the exe stem ("msedge", "winword", "obs64").
fn match_candidates(app: &'static KnownApp) -> Vec<String> {
    let mut out = vec![app.canonical.to_lowercase()];
    out.extend(app.aliases.iter().map(|a| a.to_string()));
    if let Some(exe) = app.exe {
        let stem = exe.trim_end_matches(".exe").trim_end_matches(".EXE").to_lowercase();
        if !out.iter().any(|c| compact_key(c) == compact_key(&stem)) {
            out.push(stem);
        }
    }
    out
}

fn exact_match(normalized: &str) -> Option<ResolvedApp> {
    let compact = compact_key(normalized);
    if compact.is_empty() {
        return None;
    }
    for app in KNOWN_APPS {
        for candidate in match_candidates(app) {
            if candidate == normalized || compact_key(&candidate) == compact {
                let kind = if candidate == app.canonical.to_lowercase() {
                    MatchKind::Exact
                } else {
                    MatchKind::Alias
                };
                return Some(ResolvedApp {
                    app,
                    matched: candidate,
                    kind,
                    distance: None,
                    suffix: None,
                });
            }
        }
    }
    None
}

fn fuzzy_match(normalized: &str) -> Option<ResolvedApp> {
    let compact = compact_key(normalized);
    if compact.chars().count() < 4 {
        return None;
    }
    let mut best: Option<(usize, ResolvedApp)> = None;
    let mut ambiguous = false;
    for app in KNOWN_APPS {
        // Best candidate for this app only; aliases of the same app
        // tying each other is not ambiguity.
        let mut app_best: Option<(usize, String)> = None;
        for candidate in match_candidates(app) {
            let cand_compact = compact_key(&candidate);
            let distance = levenshtein(&compact, &cand_compact);
            if fuzzy_accept(&compact, &cand_compact, distance)
                && app_best.as_ref().map_or(true, |(d, _)| distance < *d)
            {
                app_best = Some((distance, candidate));
            }
        }
        if let Some((distance, matched)) = app_best {
            match &best {
                None => {
                    best = Some((
                        distance,
                        ResolvedApp {
                            app,
                            matched,
                            kind: MatchKind::Fuzzy,
                            distance: Some(distance),
                            suffix: None,
                        },
                    ));
                    ambiguous = false;
                }
                Some((best_distance, _)) if distance < *best_distance => {
                    best = Some((
                        distance,
                        ResolvedApp {
                            app,
                            matched,
                            kind: MatchKind::Fuzzy,
                            distance: Some(distance),
                            suffix: None,
                        },
                    ));
                    ambiguous = false;
                }
                Some((best_distance, _)) if distance == *best_distance => {
                    // Two different apps equally close: guessing
                    // would open the wrong app half the time. The
                    // caller lists both as close matches instead.
                    ambiguous = true;
                }
                _ => {}
            }
        }
    }
    if ambiguous {
        None
    } else {
        best.map(|(_, resolved)| resolved)
    }
}

/// Resolve spoken/typed words to a known app. Order: exact/alias
/// on the whole name, exact on a leading phrase prefix, fuzzy on
/// the whole name, fuzzy on a leading phrase prefix. `None` means
/// "not a known app" — the caller then tries shortcuts, the
/// registry, PATH and Store apps by the raw name.
pub fn resolve_known_app(raw: &str) -> Option<ResolvedApp> {
    let normalized = normalize_app_name(raw);
    if normalized.is_empty() {
        return None;
    }
    if let Some(resolved) = exact_match(&normalized) {
        return Some(resolved);
    }
    let words: Vec<&str> = normalized.split_whitespace().collect();
    if words.len() > 1 && TRAILING_WRAPPER_NOUNS.contains(&words[words.len() - 1]) {
        let rest = words[..words.len() - 1].join(" ");
        if let Some(resolved) = exact_match(&rest).or_else(|| fuzzy_match(&rest)) {
            return Some(resolved);
        }
    }
    if words.len() > 1 {
        // Longest leading prefix first: "microsoft word write ..."
        // is Word, "notepad write ..." is Notepad.
        for take in (1..words.len().min(4)).rev() {
            let prefix = words[..take].join(" ");
            if let Some(mut resolved) = exact_match(&prefix) {
                resolved.kind = MatchKind::PhrasePrefix;
                resolved.suffix = Some(words[take..].join(" "));
                return Some(resolved);
            }
        }
    }
    if let Some(resolved) = fuzzy_match(&normalized) {
        return Some(resolved);
    }
    // "নোটপ্যাকটা": the ending first, then the slip.
    let bare = ["টাকে", "টা", "টি", "ta", "ti"].iter().find_map(|end| normalized.strip_suffix(end)).map(str::trim_end);
    if let Some(resolved) = bare.and_then(|name| exact_match(name).or_else(|| fuzzy_match(name))) {
        return Some(resolved);
    }
    if words.len() > 1 {
        for take in (1..words.len().min(3)).rev() {
            let prefix = words[..take].join(" ");
            if let Some(mut resolved) = fuzzy_match(&prefix) {
                resolved.kind = MatchKind::FuzzyPhrasePrefix;
                resolved.suffix = Some(words[take..].join(" "));
                return Some(resolved);
            }
        }
    }
    None
}

/// Canonical names of known apps close to what was said, for the
/// "did you mean" part of the not-found error. Wider than the
/// fuzzy-accept rule (distance <= 3, or a >= 4-char prefix of a
/// known name) because here a human picks, nothing auto-opens.
pub fn close_known_matches(raw: &str, limit: usize) -> Vec<&'static str> {
    let normalized = normalize_app_name(raw);
    let compact = compact_key(&normalized);
    if compact.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, &'static str)> = Vec::new();
    for app in KNOWN_APPS {
        let mut best: Option<usize> = None;
        for candidate in match_candidates(app) {
            let cand_compact = compact_key(&candidate);
            let distance = levenshtein(&compact, &cand_compact);
            let prefix_of = compact.chars().count() >= 4 && cand_compact.starts_with(&compact);
            if distance <= 3 || prefix_of {
                let score = if prefix_of { distance.min(3) } else { distance };
                if best.map_or(true, |d| score < d) {
                    best = Some(score);
                }
            }
        }
        if let Some(score) = best {
            scored.push((score, app.canonical));
        }
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored.into_iter().take(limit).map(|(_, name)| name).collect()
}

/// Exe file names worth probing in App Paths / `where` / PATH for
/// an unknown name: the compact name + ".exe" ("my app" ->
/// "myapp.exe"). Deliberately not the last word alone — probing
/// "editor.exe" for "acme editor" could launch a different app.
pub fn exe_candidate_names(raw: &str) -> Vec<String> {
    let normalized = normalize_app_name(raw);
    let compact = compact_key(&normalized);
    if compact.is_empty() {
        return Vec::new();
    }
    vec![format!("{compact}.exe")]
}

/// Registry keys Windows itself consults for `start <name>.exe`
/// (App Paths), in probe order: machine, user, 32-bit view.
pub fn app_paths_registry_keys(exe: &str) -> Vec<String> {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or(exe).trim();
    let file = if file.to_lowercase().ends_with(".exe") {
        file.to_string()
    } else {
        format!("{file}.exe")
    };
    [
        "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths",
        "HKCU\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths",
        "HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\App Paths",
    ]
    .iter()
    .map(|base| format!("{base}\\{file}"))
    .collect()
}

/// Parse `reg query <App Paths key> /ve` output:
///
/// ```text
/// HKEY_LOCAL_MACHINE\...\App Paths\chrome.exe
///     (Default)    REG_SZ    C:\Program Files\...\chrome.exe
/// ```
///
/// Returns the default value (the exe path), unquoted.
pub fn parse_app_paths_reg_output(text: &str) -> Option<String> {
    for line in text.lines() {
        for ty in ["REG_EXPAND_SZ", "REG_SZ"] {
            if let Some(idx) = line.find(ty) {
                let value = line[idx + ty.len()..].trim().trim_matches('"').trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

/// Expand `%VAR%` references (App Paths values are often
/// REG_EXPAND_SZ). Unknown variables are left as-is so the caller
/// can see the path does not exist rather than probing a mangled
/// one.
pub fn expand_env_vars(value: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(replacement) => out.push_str(&replacement),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse `where <name>` output: prefer the first `.exe` line
/// (PATHEXT can also surface .bat/.cmd shims), else the first
/// non-empty line.
pub fn parse_where_output(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    lines
        .iter()
        .find(|l| l.to_lowercase().ends_with(".exe"))
        .or_else(|| lines.first())
        .map(|l| l.to_string())
}

/// Score a Start Menu shortcut stem (or a `Get-StartApps` name)
/// against the query. Lower is better; `None` = no plausible
/// match. Uninstall/help shortcuts are heavily penalized so
/// "chrome" never opens "Uninstall Google Chrome".
pub fn shortcut_match_score(query: &str, stem: &str) -> Option<i64> {
    let q = normalize_app_name(query);
    let s = normalize_app_name(stem);
    if q.is_empty() || s.is_empty() {
        return None;
    }
    let qc = compact_key(&q);
    let sc = compact_key(&s);
    if qc.is_empty() || sc.is_empty() {
        return None;
    }
    let len_diff = (sc.chars().count() as i64 - qc.chars().count() as i64).abs().min(20);
    let q_padded = format!(" {q} ");
    let s_padded = format!(" {s} ");
    let base = if qc == sc {
        0
    } else if s_padded.starts_with(&format!(" {q} ")) || s.starts_with(&format!("{q} ")) {
        10 + len_diff
    } else if sc.starts_with(&qc) {
        15 + len_diff
    } else if s_padded.contains(&q_padded) {
        30 + len_diff
    } else if qc.chars().count() >= 5 && sc.contains(&qc) {
        35 + len_diff
    } else if q_padded.contains(&s_padded) {
        // Phrase query naming the app first: "notepad write ...".
        40 + len_diff
    } else {
        let distance = levenshtein(&qc, &sc);
        if fuzzy_accept(&qc, &sc, distance) || (distance <= 2 && qc.chars().count() >= 5 && sc.chars().count() >= 5) {
            50 + distance as i64 * 10 + len_diff
        } else if token_fuzzy_match(&q, &s) {
            70 + len_diff
        } else {
            return None;
        }
    };
    let mut score = base;
    if s.contains("uninstall") && !q.contains("uninstall") {
        score += 1000;
    }
    if (s.contains("help") || s.contains("readme") || s.contains("documentation"))
        && !q.contains("help")
    {
        score += 200;
    }
    Some(score)
}

/// Every query word matches some stem word exactly, as a prefix,
/// or within a small edit distance ("visul studio" ~ "visual
/// studio code").
fn token_fuzzy_match(query: &str, stem: &str) -> bool {
    let stem_words: Vec<&str> = stem.split_whitespace().collect();
    query.split_whitespace().all(|qw| {
        stem_words.iter().any(|sw| {
            qw == *sw
                || (qw.chars().count() >= 4 && sw.starts_with(qw))
                || (qw.chars().count() >= 5
                    && sw.chars().count() >= 5
                    && qw.chars().next() == sw.chars().next()
                    && levenshtein(qw, sw) <= 2)
        })
    })
}

/// Index of the best-scoring stem for `query`, if any plausibly
/// matches (penalized uninstall/help entries only win when nothing
/// else matches at all and the query really named them — their
/// penalty puts them past the acceptance ceiling).
pub fn best_shortcut_index(query: &str, stems: &[&str]) -> Option<usize> {
    let mut best: Option<(i64, usize)> = None;
    for (index, stem) in stems.iter().enumerate() {
        if let Some(score) = shortcut_match_score(query, stem) {
            if score < 200 && best.map_or(true, |(best_score, _)| score < best_score) {
                best = Some((score, index));
            }
        }
    }
    best.map(|(_, index)| index)
}

/// Shortcut/Start-apps names close to the query, best first, for
/// the not-found error's suggestions.
pub fn close_shortcut_names(query: &str, stems: &[&str], limit: usize) -> Vec<String> {
    let mut scored: Vec<(i64, String)> = stems
        .iter()
        .filter_map(|stem| shortcut_match_score(query, stem).map(|score| (score, stem.to_string())))
        .filter(|(score, _)| *score < 200)
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut out: Vec<String> = Vec::new();
    for (_, name) in scored {
        if !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// One `Get-StartApps` entry: display name + AppID (an AUMID for
/// Store apps, sometimes a path or auto-generated ID for desktop
/// apps). This is how UWP apps with no Start Menu .lnk and no exe
/// alias are found at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartApp {
    pub name: String,
    pub app_id: String,
}

/// Parse `Get-StartApps | ConvertTo-Json -Compress` output, which
/// is an array normally but a bare object when one app matches the
/// pipeline shape.
pub fn parse_start_apps_json(text: &str) -> Vec<StartApp> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
        return Vec::new();
    };
    let items: Vec<&serde_json::Value> = match &value {
        serde_json::Value::Array(items) => items.iter().collect(),
        serde_json::Value::Object(_) => vec![&value],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter_map(|item| {
            let name = item.get("Name")?.as_str()?.trim().to_string();
            let app_id = item.get("AppID")?.as_str()?.trim().to_string();
            if name.is_empty() || app_id.is_empty() {
                None
            } else {
                Some(StartApp { name, app_id })
            }
        })
        .collect()
}

/// Best `Get-StartApps` entry for the query, by the same scoring
/// as shortcuts.
pub fn best_start_app<'a>(query: &str, apps: &'a [StartApp]) -> Option<&'a StartApp> {
    let stems: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    best_shortcut_index(query, &stems).map(|index| &apps[index])
}

/// `shell:AppsFolder\<aumid>` — the Explorer target that launches
/// a Store/UWP app by AppUserModelID.
pub fn apps_folder_target(app_id: &str) -> String {
    format!("shell:AppsFolder\\{app_id}")
}

/// How a `Get-StartApps` AppID should be launched: a real file
/// path spawns directly, everything else (AUMID, auto-generated
/// ID) goes through `shell:AppsFolder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartAppLaunch {
    Path(String),
    AppsFolder(String),
}

pub fn classify_start_app_id(app_id: &str) -> StartAppLaunch {
    let id = app_id.trim();
    let lower = id.to_lowercase();
    let is_drive_path = id.len() > 2
        && id.as_bytes()[1] == b':'
        && (id.as_bytes()[2] == b'\\' || id.as_bytes()[2] == b'/');
    if is_drive_path && (lower.ends_with(".exe") || lower.ends_with(".lnk")) {
        StartAppLaunch::Path(id.to_string())
    } else {
        StartAppLaunch::AppsFolder(apps_folder_target(id))
    }
}

/// May this raw name be handed to `cmd /C start` as a single
/// argument? Shell metacharacters are refused outright — a spoken
/// app name never legitimately contains `&`, `|`, quotes or
/// redirection, and `cmd` argument quoting is not a boundary to
/// lean on.
pub fn is_safe_shell_target(target: &str) -> bool {
    !target.is_empty()
        && target.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(c, ' ' | '.' | '-' | '_' | '+' | ':' | '\\' | '/' | '(' | ')' | '[' | ']' | '!' | '@')
        })
}

/// Did `cmd /C start` actually fail? `start` is a weak signal —
/// it can report success for a missing target in some cases — so
/// its stderr text is checked too.
pub fn shell_start_looks_failed(status_success: bool, output: &str) -> bool {
    if !status_success {
        return true;
    }
    let lower = output.to_lowercase();
    lower.contains("cannot find")
        || lower.contains("is not recognized")
        || lower.contains("the system cannot")
        || lower.contains("no application is associated")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_misheard_name_with_a_bangla_ending_is_found() {
        for said in ["নোটপ্যাকটা", "নোটপ্যাডটা", "নোটপ্যাক", "ক্যালকুলেটারটা"] {
            assert!(resolve_known_app(said).is_some(), "{said}");
        }
        assert_eq!(resolve_known_app("নোটপ্যাকটা").unwrap().app.canonical, "Notepad");
        assert!(resolve_known_app("ঘরটা").is_none());
    }

    fn resolved(raw: &str) -> ResolvedApp {
        resolve_known_app(raw).unwrap_or_else(|| panic!("'{raw}' should resolve to a known app"))
    }

    #[test]
    fn normalization_trims_case_exe_and_wrapper_verbs() {
        assert_eq!(normalize_app_name("  Notepad.EXE "), "notepad");
        assert_eq!(normalize_app_name("\"Chrome\""), "chrome");
        assert_eq!(normalize_app_name("open Chrome"), "chrome");
        assert_eq!(resolved("open Chrome app").app.canonical, "Chrome");
        assert_eq!(resolved("nodepad app").app.canonical, "Notepad");
        assert_eq!(normalize_app_name("ক্রোম খোলো"), "ক্রোম");
        assert_eq!(normalize_app_name("খুলে দাও নোটপ্যাড"), "নোটপ্যাড");
        assert_eq!(normalize_app_name("NOTE-PAD"), "note pad");
        assert_eq!(normalize_app_name("app"), "app");
        assert_eq!(compact_key("note pad"), compact_key("notepad"));
        assert_eq!(compact_key("VS Code"), "vscode");
    }

    #[test]
    fn exact_and_alias_matches() {
        assert_eq!(resolved("notepad").app.canonical, "Notepad");
        assert_eq!(resolved("Notepad.exe").kind, MatchKind::Exact);
        assert_eq!(resolved("note pad").app.canonical, "Notepad");
        assert_eq!(resolved("নোটপ্যাড").app.canonical, "Notepad");
        assert_eq!(resolved("calc").app.canonical, "Calculator");
        assert_eq!(resolved("msedge").app.canonical, "Microsoft Edge");
        assert_eq!(resolved("google chrome").app.canonical, "Chrome");
        assert_eq!(resolved("ক্রোম").app.canonical, "Chrome");
        assert_eq!(resolved("vs code").app.canonical, "VS Code");
        assert_eq!(resolved("visual studio code").app.canonical, "VS Code");
        assert_eq!(resolved("task manager").app.canonical, "Task Manager");
        assert_eq!(resolved("microsoft word").app.canonical, "Word");
        assert_eq!(resolved("winword").app.canonical, "Word");
        assert_eq!(resolved("file explorer").app.canonical, "File Explorer");
        assert_eq!(resolved("whats app").app.canonical, "WhatsApp");
    }

    #[test]
    fn known_targets_are_exe_names_with_uwp_fallbacks() {
        // The screenshot bug: these must launch as exe names, not
        // bare words handed to `cmd start` alone.
        assert_eq!(resolved("notepad").app.exe, Some("notepad.exe"));
        assert_eq!(resolved("calculator").app.exe, Some("calc.exe"));
        assert_eq!(resolved("paint").app.exe, Some("mspaint.exe"));
        assert_eq!(resolved("chrome").app.exe, Some("chrome.exe"));
        for name in ["notepad", "calculator", "paint"] {
            let aumid = resolved(name).app.uwp_aumid.expect("Win11 Store app needs AUMID");
            assert!(apps_folder_target(aumid).starts_with("shell:AppsFolder\\Microsoft."));
        }
        assert!(resolved("cmd").app.console);
        assert!(!resolved("chrome").app.console);
    }

    #[test]
    fn fuzzy_matches_speech_typos() {
        // The exact failures from the user's screenshot.
        let nodepad = resolved("nodepad");
        assert_eq!(nodepad.app.canonical, "Notepad");
        assert_eq!(nodepad.kind, MatchKind::Fuzzy);
        assert_eq!(nodepad.distance, Some(1));
        let crom = resolved("crom");
        assert_eq!(crom.app.canonical, "Chrome");
        assert_eq!(crom.distance, Some(2));
        assert_eq!(resolved("chrone").app.canonical, "Chrome");
        assert_eq!(resolved("notepda").app.canonical, "Notepad"); // transposition = 2
        assert_eq!(resolved("calculater").app.canonical, "Calculator");
        assert_eq!(resolved("exel").app.canonical, "Excel");
        assert_eq!(resolved("powerpoin").app.canonical, "PowerPoint");
        assert_eq!(resolved("firefoxx").app.canonical, "Firefox");
        assert_eq!(resolved("spotfy").app.canonical, "Spotify");
        assert_eq!(resolved("google crom").app.canonical, "Chrome");
    }

    #[test]
    fn fuzzy_rejects_unrelated_and_short_names() {
        assert!(resolve_known_app("xyzqq").is_none());
        assert!(resolve_known_app("wordpad").is_none());
        assert!(resolve_known_app("teamspeak").is_none());
        assert!(resolve_known_app("vlx").is_none()); // too short to guess
        assert!(resolve_known_app("edg").is_none());
        assert!(resolve_known_app("canva").is_none()); // close to Camera, not auto-opened
        assert!(resolve_known_app("").is_none());
        // Exact names still win over their fuzzy neighbours.
        assert_eq!(resolved("steam").app.canonical, "Steam");
        assert_eq!(resolved("teams").app.canonical, "Microsoft Teams");
    }

    #[test]
    fn phrase_prefix_keeps_the_suffix() {
        let r = resolved("notepad write assalamu alaikum");
        assert_eq!(r.app.canonical, "Notepad");
        assert_eq!(r.kind, MatchKind::PhrasePrefix);
        assert_eq!(r.suffix.as_deref(), Some("write assalamu alaikum"));
        let r = resolved("nodepad write hello");
        assert_eq!(r.app.canonical, "Notepad");
        assert_eq!(r.kind, MatchKind::FuzzyPhrasePrefix);
        assert_eq!(r.suffix.as_deref(), Some("write hello"));
        let r = resolved("microsoft word write a report");
        assert_eq!(r.app.canonical, "Word");
        assert_eq!(r.suffix.as_deref(), Some("write a report"));
        let r = resolved("chrome remote desktop");
        assert_eq!(r.app.canonical, "Chrome");
        assert!(r.kind.is_phrase()); // launcher tries the full-name shortcut first
    }

    #[test]
    fn close_matches_suggest_without_opening() {
        assert!(close_known_matches("notep", 5).contains(&"Notepad"));
        assert!(close_known_matches("cromm", 5).contains(&"Chrome"));
        assert!(close_known_matches("canva", 5).contains(&"Camera"));
        assert!(close_known_matches("xyzqq", 5).is_empty());
    }

    #[test]
    fn levenshtein_basics() {
        assert_eq!(levenshtein("", ""), 0);
        assert_eq!(levenshtein("abc", ""), 3);
        assert_eq!(levenshtein("nodepad", "notepad"), 1);
        assert_eq!(levenshtein("crom", "chrome"), 2);
        assert_eq!(levenshtein("ক্রোম", "ক্রোম"), 0);
    }

    #[test]
    fn app_paths_keys_and_reg_output_parsing() {
        let keys = app_paths_registry_keys("chrome");
        assert_eq!(keys.len(), 3);
        assert!(keys[0].starts_with("HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\chrome.exe"));
        assert!(keys[1].starts_with("HKCU\\"));
        assert!(keys[2].contains("WOW6432Node"));
        assert!(app_paths_registry_keys("Code.exe")[0].ends_with("\\Code.exe"));

        let sample = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\chrome.exe\r\n    (Default)    REG_SZ    C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe\r\n    Path    REG_SZ    C:\\Program Files\\Google\\Chrome\\Application\r\n";
        assert_eq!(
            parse_app_paths_reg_output(sample).as_deref(),
            Some("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe")
        );
        let expand = "    (Default)    REG_EXPAND_SZ    %ProgramFiles%\\App\\app.exe\r\n";
        assert_eq!(parse_app_paths_reg_output(expand).as_deref(), Some("%ProgramFiles%\\App\\app.exe"));
        assert_eq!(
            expand_env_vars("%ProgramFiles%\\App\\app.exe", |k| {
                (k == "ProgramFiles").then(|| "C:\\Program Files".to_string())
            }),
            "C:\\Program Files\\App\\app.exe"
        );
        // Unknown variables survive untouched instead of mangling the path.
        assert_eq!(expand_env_vars("%Nope%\\app.exe", |_| None), "%Nope%\\app.exe");
        assert!(parse_app_paths_reg_output("ERROR: The system was unable to find the specified registry key").is_none());
    }

    #[test]
    fn where_output_parsing_prefers_exe() {
        let sample = "C:\\Users\\x\\AppData\\Local\\Microsoft\\WindowsApps\\notepad.exe\r\n";
        assert_eq!(
            parse_where_output(sample).as_deref(),
            Some("C:\\Users\\x\\AppData\\Local\\Microsoft\\WindowsApps\\notepad.exe")
        );
        let shim_first = "C:\\tools\\code.cmd\r\nC:\\Program Files\\Microsoft VS Code\\Code.exe\r\n";
        assert_eq!(
            parse_where_output(shim_first).as_deref(),
            Some("C:\\Program Files\\Microsoft VS Code\\Code.exe")
        );
        assert!(parse_where_output("INFO: Could not find files for the given pattern(s).").is_some());
        assert!(parse_where_output("").is_none());
        assert_eq!(exe_candidate_names("My App"), vec!["myapp.exe".to_string()]);
        assert_eq!(exe_candidate_names("notepad.exe"), vec!["notepad.exe".to_string()]);
        assert!(exe_candidate_names("  ").is_empty());
    }

    #[test]
    fn shortcut_ranking_fuzzy_and_uninstall_penalty() {
        let stems = [
            "Google Chrome",
            "Chrome",
            "Uninstall Google Chrome",
            "Notepad",
            "Visual Studio Code",
            "Password Manager",
        ];
        assert_eq!(best_shortcut_index("chrome", &stems), Some(1));
        assert_eq!(best_shortcut_index("nodepad", &stems), Some(3));
        assert_eq!(best_shortcut_index("visual studio", &stems), Some(4));
        assert_eq!(best_shortcut_index("visul studio code", &stems), Some(4));
        // "word" inside "Password" is not a match.
        assert_eq!(best_shortcut_index("word", &stems), None);
        assert_eq!(best_shortcut_index("xyzqq", &stems), None);
        // Uninstall never beats the real shortcut, and never wins alone.
        assert_eq!(
            best_shortcut_index("chrome", &["Uninstall Google Chrome", "Google Chrome"]),
            Some(1)
        );
        assert_eq!(best_shortcut_index("chrome", &["Uninstall Google Chrome"]), None);
        assert_eq!(
            close_shortcut_names("nodepad", &stems, 3),
            vec!["Notepad".to_string()]
        );
    }

    #[test]
    fn start_apps_json_and_uwp_launch_classification() {
        let json = r#"[{"Name":"Notepad","AppID":"Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"},{"Name":"Calculator","AppID":"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"},{"Name":"Google Chrome","AppID":"{6D809377-6AF0-444B-8957-A3773F02200E}\\Google\\Chrome\\Application\\chrome.exe"}]"#;
        let apps = parse_start_apps_json(json);
        assert_eq!(apps.len(), 3);
        assert_eq!(best_start_app("nodepad", &apps).map(|a| a.name.as_str()), Some("Notepad"));
        assert_eq!(best_start_app("calculator", &apps).map(|a| a.name.as_str()), Some("Calculator"));
        assert!(best_start_app("xyzqq", &apps).is_none());
        // Single-object shape and garbage both handled.
        assert_eq!(
            parse_start_apps_json(r#"{"Name":"Paint","AppID":"Microsoft.Paint_8wekyb3d8bbwe!App"}"#).len(),
            1
        );
        assert!(parse_start_apps_json("not json").is_empty());

        assert_eq!(
            classify_start_app_id("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"),
            StartAppLaunch::AppsFolder(
                "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".to_string()
            )
        );
        assert_eq!(
            classify_start_app_id("C:\\Program Files\\App\\app.exe"),
            StartAppLaunch::Path("C:\\Program Files\\App\\app.exe".to_string())
        );
    }

    #[test]
    fn shell_target_safety_and_start_failure_detection() {
        assert!(is_safe_shell_target("my app-1.0"));
        assert!(is_safe_shell_target("shell:AppsFolder\\Microsoft.Paint_8wekyb3d8bbwe!App"));
        assert!(!is_safe_shell_target("chrome & calc"));
        assert!(!is_safe_shell_target("a|b"));
        assert!(!is_safe_shell_target("a\"b"));
        assert!(!is_safe_shell_target(""));
        assert!(shell_start_looks_failed(false, ""));
        assert!(shell_start_looks_failed(true, "Windows cannot find 'nodepad'."));
        assert!(!shell_start_looks_failed(true, ""));
    }
}
