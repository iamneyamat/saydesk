//! Sensitive-screen masking (inventory §9.3). Classification is pure
//! logic over (input desktop, foreground process/title/class) so it is
//! fully testable off Windows; the platform layer supplies the facts and
//! applies rects/full-frame before encode. Fail closed: anything
//! unreadable masks.

use serde_json::Value;
use std::path::Path;

pub const MASK_LABEL: &str = "Private content is hidden";
/// Solid fill for masked rects, RGB(17,24,39) as v1.
pub const MASK_RGB: [u8; 3] = [17, 24, 39];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskReason {
    LockScreen,
    CaptureFailed,
    PasswordField,
    SensitiveApp,
    SensitiveWindow,
    CredentialDialog,
    /// A window/app the user listed in Settings as never captured.
    ExcludedApp,
}

impl MaskReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            MaskReason::LockScreen => "lock_screen",
            MaskReason::CaptureFailed => "capture_failed",
            MaskReason::PasswordField => "password_field",
            MaskReason::SensitiveApp => "sensitive_app",
            MaskReason::SensitiveWindow => "sensitive_window",
            MaskReason::CredentialDialog => "credential_dialog",
            MaskReason::ExcludedApp => "excluded_app",
        }
    }
    pub fn reason_text(&self) -> &'static str {
        match self {
            MaskReason::LockScreen => "the PC is locked",
            MaskReason::CaptureFailed => {
                "the screen could not be captured (the PC may be locked)"
            }
            MaskReason::PasswordField => "a password box is covered",
            MaskReason::ExcludedApp => {
                "you chose to hide this app in Settings"
            }
            _ => "banking, payment and password screens are never shown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaskPlan {
    pub full_frame: Option<MaskReason>,
    pub rects: Vec<(Rect, MaskReason)>,
}

impl MaskPlan {
    pub fn masked(&self) -> bool {
        self.full_frame.is_some() || !self.rects.is_empty()
    }
    pub fn reason(&self) -> Option<MaskReason> {
        self.full_frame.or_else(|| self.rects.first().map(|(_, r)| *r))
    }
    pub fn merge(&mut self, other: MaskPlan) {
        if self.full_frame.is_none() {
            self.full_frame = other.full_frame;
        }
        self.rects.extend(other.rects);
    }
}

/// Facts the platform layer gathers about the foreground.
#[derive(Debug, Clone, Default)]
pub struct ForegroundInfo {
    /// Input desktop name; None = inaccessible (fail closed).
    pub input_desktop: Option<String>,
    pub process_name: String,
    pub window_title: String,
    pub window_class: String,
    pub window_rect: Option<Rect>,
    /// Native password-field rects (ES_PASSWORD), platform-detected.
    pub password_rects: Vec<Rect>,
}

const FULL_FRAME_PROCESSES: &[&str] =
    &["logonui", "lockapp", "credentialuibroker", "consent"];
const SENSITIVE_PROCESSES: &[&str] = &[
    "1password", "bitwarden", "keepass", "keepassxc", "lastpass", "dashlane",
    "nordpass", "enpass", "roboform", "protonpass", "msecure", "authy",
    "winauth", "bkash", "nagad",
];
const TITLE_TOKENS: &[&str] = &[
    "bank", "banking", "bkash", "nagad", "dbbl", "payment", "payments",
    "wallet", "password", "passwords", "passphrase", "otp", "authenticator",
    "2fa", "sslcommerz", "payroll", "ব্যাংক", "বিকাশ", "নগদ", "পাসওয়ার্ড",
    "পেমেন্ট", "ওয়ালেট", "pay", "paypal", "payoneer", "paytm", "payeer",
    "googlepay", "applepay", "samsungpay",
];
const TITLE_PHRASES: &[&str] = &[
    "credit card", "debit card", "card number", "verification code",
    "windows security", "credential manager", "enter your credentials",
    "two factor", "dutch bangla", "pin code", "stripe dashboard", "1password",
];
const SQUASHED_BRANDS: &[&str] =
    &["bkash", "bitwarden", "keepass", "lastpass", "1password", "dutchbangla"];

/// Everything that decides whether a frame may be captured:
/// the sensitive-screen masking toggle plus the user's own
/// never-capture list (Settings, `excludeCaptureApps`).
/// Exclusions apply even when masking is off: the user named
/// those apps explicitly, so they are never captured.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturePrivacy {
    pub mask_enabled: bool,
    pub exclude_apps: Vec<String>,
}

impl Default for CapturePrivacy {
    fn default() -> Self {
        Self { mask_enabled: true, exclude_apps: Vec::new() }
    }
}

impl CapturePrivacy {
    /// Read from a parsed config object. Fail closed on masking;
    /// a malformed exclusion list reads as empty (the masking
    /// layers still protect sensitive screens).
    pub fn from_config_object(obj: Option<&serde_json::Map<String, Value>>) -> Self {
        let Some(obj) = obj else { return Self::default() };
        Self {
            mask_enabled: mask_enabled_from_config_value(obj.get("maskSensitive")),
            exclude_apps: parse_exclude_apps(obj.get("excludeCaptureApps")),
        }
    }
    /// True when capture must run the privacy check at all.
    pub fn active(&self) -> bool {
        self.mask_enabled || !self.exclude_apps.is_empty()
    }
}

/// Clean a stored exclusion list: strings only, trimmed, capped,
/// de-duplicated (case-insensitive), at most 50 entries.
pub fn clean_exclude_apps(entries: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in entries {
        let entry: String = entry.trim().chars().take(80).collect();
        if entry.is_empty()
            || out.iter().any(|e: &String| e.eq_ignore_ascii_case(&entry))
        {
            continue;
        }
        out.push(entry);
        if out.len() >= 50 {
            break;
        }
    }
    out
}

/// Parse `excludeCaptureApps` from config JSON: an array of
/// strings, or one string with one app per line/comma.
pub fn parse_exclude_apps(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(items)) => clean_exclude_apps(
            items.iter().filter_map(|i| i.as_str().map(|s| s.to_string())),
        ),
        Some(Value::String(s)) => {
            clean_exclude_apps(s.split(['\n', ',']).map(|s| s.to_string()))
        }
        _ => Vec::new(),
    }
}

/// Does this foreground window match the user's never-capture
/// list? An entry matches the process name exactly (with or
/// without `.exe`), or — for entries of 3+ characters, so a
/// stray "a" cannot blank every window — appears in the
/// window title. Case-insensitive.
pub fn is_excluded(info: &ForegroundInfo, exclude_apps: &[String]) -> bool {
    let process = info.process_name.to_lowercase();
    let process = process.trim_end_matches(".exe");
    let title = info.window_title.to_lowercase();
    exclude_apps.iter().any(|entry| {
        let entry = entry.trim().to_lowercase();
        let entry_process = entry.trim_end_matches(".exe");
        if entry.is_empty() {
            return false;
        }
        (!process.is_empty() && process == entry_process)
            || (entry.chars().count() >= 3 && title.contains(&entry))
    })
}

pub fn classify(info: &ForegroundInfo) -> MaskPlan {
    classify_privacy(info, &CapturePrivacy::default())
}

/// Full privacy classification for one capture. Excluded apps
/// are checked first after the lock/credential desktops (those
/// frames must never leave the PC either way) and apply even
/// when sensitive-screen masking is turned off.
pub fn classify_privacy(info: &ForegroundInfo, privacy: &CapturePrivacy) -> MaskPlan {
    let mut plan = MaskPlan::default();

    // Layer 1: input desktop.
    match &info.input_desktop {
        Some(name) if name == "Default" => {}
        _ => {
            if privacy.mask_enabled {
                plan.full_frame = Some(MaskReason::LockScreen);
            }
            return plan;
        }
    }

    let process = info.process_name.to_lowercase();
    let process = process.trim_end_matches(".exe");
    if privacy.mask_enabled && FULL_FRAME_PROCESSES.contains(&process) {
        plan.full_frame = Some(MaskReason::CredentialDialog);
        return plan;
    }

    // The user's own never-capture list.
    if is_excluded(info, &privacy.exclude_apps) {
        match info.window_rect {
            Some(rect) if rect.width > 0 && rect.height > 0 => {
                plan.rects.push((rect, MaskReason::ExcludedApp));
            }
            _ => plan.full_frame = Some(MaskReason::ExcludedApp),
        }
        return plan;
    }
    if !privacy.mask_enabled {
        return plan;
    }

    let class_lower = info.window_class.to_lowercase();
    let sensitive_reason = if SENSITIVE_PROCESSES.contains(&process) {
        Some(MaskReason::SensitiveApp)
    } else if class_lower.contains("credential") {
        Some(MaskReason::CredentialDialog)
    } else if title_is_sensitive(&info.window_title) {
        Some(MaskReason::SensitiveWindow)
    } else {
        None
    };

    if let Some(reason) = sensitive_reason {
        match info.window_rect {
            Some(rect) if rect.width > 0 && rect.height > 0 => {
                plan.rects.push((rect, reason));
            }
            _ => plan.full_frame = Some(reason),
        }
        return plan;
    }

    // Layer 3: native password fields, only if foreground not masked.
    for rect in &info.password_rects {
        if rect.width > 0 && rect.height > 0 {
            plan.rects.push((
                Rect {
                    x: rect.x - 4,
                    y: rect.y - 4,
                    width: rect.width + 8,
                    height: rect.height + 8,
                },
                MaskReason::PasswordField,
            ));
        }
    }
    plan
}

fn title_is_sensitive(title: &str) -> bool {
    if title.is_empty() {
        return false;
    }
    let lower = title.to_lowercase();
    if TITLE_PHRASES.iter().any(|p| lower.contains(p)) {
        return true;
    }
    // Uppercase raw PIN/OTP in the original title.
    if title.split(|c: char| !c.is_alphanumeric()).any(|t| t == "PIN" || t == "OTP") {
        return true;
    }
    let squashed: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    if SQUASHED_BRANDS.iter().any(|b| squashed.contains(b)) {
        return true;
    }
    let tokens = tokenize_title(title);
    if tokens.iter().any(|t| TITLE_TOKENS.contains(&t.as_str())) {
        return true;
    }
    // rocket/রকেট only with banking/payment/mobile context.
    if tokens.iter().any(|t| t == "rocket" || t == "রকেট")
        && tokens.iter().any(|t| {
            matches!(t.as_str(), "bank" | "banking" | "payment" | "mobile" | "ব্যাংক" | "পেমেন্ট")
        })
    {
        return true;
    }
    false
}

/// Split on non-alphanumeric, camelCase boundaries; Bangla combining
/// marks stay attached to their base (they are not alphanumeric in
/// Unicode terms for some marks, so treat the Bengali block as word).
fn tokenize_title(title: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in title.chars() {
        let is_word = c.is_alphanumeric() || ('\u{0980}'..='\u{09FF}').contains(&c);
        if !is_word {
            if !cur.is_empty() {
                tokens.push(cur.to_lowercase());
                cur = String::new();
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            tokens.push(cur.to_lowercase());
            cur = String::new();
        }
        prev_lower = c.is_lowercase();
        cur.push(c);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_lowercase());
    }
    tokens
}

/// Tolerant `maskSensitive` parse: only explicit false/"false"/"0"/0
/// turns it off; missing/broken/wrong-type/null/unreadable -> on.
pub fn mask_enabled_from_config_value(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0"),
        Some(Value::Number(n)) => n.as_f64().map_or(true, |d| d != 0.0),
        _ => true,
    }
}

/// Re-read at most every 2 s (GUI toggle applies without restart).
pub struct MaskToggle {
    config_path: std::path::PathBuf,
    cached: std::sync::Mutex<(std::time::Instant, CapturePrivacy)>,
}

impl MaskToggle {
    pub fn new(config_path: std::path::PathBuf) -> Self {
        Self {
            config_path,
            cached: std::sync::Mutex::new((
                std::time::Instant::now() - std::time::Duration::from_secs(10),
                CapturePrivacy::default(),
            )),
        }
    }
    pub fn enabled(&self) -> bool {
        self.privacy().mask_enabled
    }
    /// Masking toggle + never-capture list, re-read at most
    /// every 2 s so Settings changes apply without a restart.
    pub fn privacy(&self) -> CapturePrivacy {
        let mut guard = self.cached.lock().unwrap();
        if guard.0.elapsed() >= std::time::Duration::from_secs(2) {
            guard.1 = read_capture_privacy(&self.config_path);
            guard.0 = std::time::Instant::now();
        }
        guard.1.clone()
    }
}

pub fn read_mask_enabled(config_path: &Path) -> bool {
    read_capture_privacy(config_path).mask_enabled
}

pub fn read_capture_privacy(config_path: &Path) -> CapturePrivacy {
    let parsed: Option<Value> = std::fs::read_to_string(config_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    match &parsed {
        Some(Value::Object(obj)) => CapturePrivacy::from_config_object(Some(obj)),
        _ => CapturePrivacy::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info(process: &str, title: &str) -> ForegroundInfo {
        ForegroundInfo {
            input_desktop: Some("Default".into()),
            process_name: process.into(),
            window_title: title.into(),
            window_class: String::new(),
            window_rect: Some(Rect { x: 0, y: 0, width: 800, height: 600 }),
            password_rects: vec![],
        }
    }

    #[test]
    fn classify_layers() {
        // Lock screen desktop.
        let mut i = info("chrome", "YouTube");
        i.input_desktop = Some("Winlogon".into());
        assert_eq!(classify(&i).full_frame, Some(MaskReason::LockScreen));
        i.input_desktop = None;
        assert_eq!(classify(&i).full_frame, Some(MaskReason::LockScreen));
        // Credential processes full-frame.
        assert_eq!(classify(&info("consent.exe", "")).full_frame,
                   Some(MaskReason::CredentialDialog));
        // Sensitive app -> rect.
        let plan = classify(&info("1Password.exe", "Vault"));
        assert_eq!(plan.reason(), Some(MaskReason::SensitiveApp));
        assert_eq!(plan.rects.len(), 1);
        // Sensitive title.
        assert_eq!(classify(&info("chrome", "bKash - Payment")).reason(),
                   Some(MaskReason::SensitiveWindow));
        assert_eq!(classify(&info("chrome", "Enter your PIN")).reason(),
                   Some(MaskReason::SensitiveWindow));
        // Ordinary window unmasked; "pin" lowercase alone is fine,
        // generic sign-in unmasked (known v1 limit).
        assert!(!classify(&info("chrome", "Pinterest - ideas")).masked());
        assert!(!classify(&info("chrome", "Sign in - Google Accounts")).masked());
        // Rocket needs context.
        assert!(!classify(&info("chrome", "Rocket League")).masked());
        assert!(classify(&info("chrome", "Rocket mobile banking")).masked());
        // Password field rect padded.
        let mut i = info("notepad", "notes");
        i.password_rects = vec![Rect { x: 100, y: 100, width: 200, height: 30 }];
        let plan = classify(&i);
        assert_eq!(plan.reason(), Some(MaskReason::PasswordField));
        assert_eq!(plan.rects[0].0.x, 96);
        // Sensitive window without rect -> full frame.
        let mut i = info("chrome", "Online Banking");
        i.window_rect = None;
        assert_eq!(classify(&i).full_frame, Some(MaskReason::SensitiveWindow));
    }

    #[test]
    fn excluded_apps_are_never_captured() {
        let privacy = CapturePrivacy {
            mask_enabled: true,
            exclude_apps: vec!["notepad".into(), "My Diary".into()],
        };
        // Process match (with or without .exe in the entry).
        let plan = classify_privacy(&info("notepad.exe", "notes.txt"), &privacy);
        assert_eq!(plan.reason(), Some(MaskReason::ExcludedApp));
        assert_eq!(plan.rects.len(), 1);
        // Title match, case-insensitive.
        assert_eq!(
            classify_privacy(&info("chrome", "my diary - page 3"), &privacy).reason(),
            Some(MaskReason::ExcludedApp)
        );
        // No rect -> full frame, still blocked.
        let mut i = info("notepad", "notes");
        i.window_rect = None;
        assert_eq!(
            classify_privacy(&i, &privacy).full_frame,
            Some(MaskReason::ExcludedApp)
        );
        // Exclusions apply even with masking off; other windows
        // then pass unmasked (banking title included: the user
        // turned that layer off themselves).
        let off = CapturePrivacy { mask_enabled: false, ..privacy.clone() };
        assert_eq!(
            classify_privacy(&info("notepad", "notes"), &off).reason(),
            Some(MaskReason::ExcludedApp)
        );
        assert!(!classify_privacy(&info("chrome", "Online Banking"), &off).masked());
        // A 1-2 char entry cannot blank windows by title, but an
        // exact process match still counts.
        let tiny = CapturePrivacy {
            mask_enabled: true,
            exclude_apps: vec!["a".into()],
        };
        assert!(!classify_privacy(&info("chrome", "A page"), &tiny).masked());
        assert!(classify_privacy(&info("a.exe", ""), &tiny).masked());
        // Parsing: array, newline string, junk.
        assert_eq!(
            parse_exclude_apps(Some(&json!([" Notepad ", "notepad", "", 3]))),
            vec!["Notepad".to_string()]
        );
        assert_eq!(
            parse_exclude_apps(Some(&json!("notepad\nMy Diary, calc"))),
            vec!["notepad".to_string(), "My Diary".to_string(), "calc".to_string()]
        );
        assert!(parse_exclude_apps(Some(&json!(42))).is_empty());
        assert!(parse_exclude_apps(None).is_empty());
    }

    #[test]
    fn toggle_parse_fail_closed() {
        assert!(!mask_enabled_from_config_value(Some(&json!(false))));
        assert!(!mask_enabled_from_config_value(Some(&json!("false"))));
        assert!(!mask_enabled_from_config_value(Some(&json!("0"))));
        assert!(!mask_enabled_from_config_value(Some(&json!(0))));
        assert!(mask_enabled_from_config_value(Some(&json!(true))));
        assert!(mask_enabled_from_config_value(None));
        assert!(mask_enabled_from_config_value(Some(&Value::Null)));
        assert!(mask_enabled_from_config_value(Some(&json!("yes"))));
    }
}
