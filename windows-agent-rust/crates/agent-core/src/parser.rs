//! Free-text command parser: Bangla + English + Banglish, ported from
//! v1 `Core/CommandParser.cs` (same normalization, token folding and
//! priority order), extended with v2 housekeeping intents.
//!
//! Deterministic keyword/fuzzy matching. Returns `None` rather than
//! guessing; the dispatcher then tries the provider planner, or replies
//! with suggestions. Built-in matches never call a provider.

use serde_json::{json, Map, Value};

/// Result of parsing free text into a structured command.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCommand {
    pub command: String,
    pub params: Map<String, Value>,
}

fn cmd(command: &str, pairs: &[(&str, Value)]) -> ParsedCommand {
    let mut params = Map::new();
    for (k, v) in pairs {
        params.insert((*k).to_string(), v.clone());
    }
    ParsedCommand { command: command.to_string(), params }
}

pub(crate) fn known_site(name: &str) -> Option<&'static str> {
    Some(match name {
        "youtube" | "ইউটিউব" | "you tube" => "https://www.youtube.com",
        "facebook" | "ফেসবুক" => "https://www.facebook.com",
        "google" | "গুগল" => "https://www.google.com",
        "gmail" | "জিমেইল" => "https://mail.google.com",
        "github" | "গিটহাব" => "https://github.com",
        "chatgpt" | "chat gpt" => "https://chatgpt.com",
        "instagram" | "ইনস্টাগ্রাম" => "https://www.instagram.com",
        "linkedin" | "লিংকডইন" => "https://www.linkedin.com",
        "twitter" | "টুইটার" => "https://x.com",
        "wikipedia" | "উইকিপিডিয়া" => "https://www.wikipedia.org",
        "netflix" | "নেটফ্লিক্স" => "https://www.netflix.com",
        "google maps" | "গুগল ম্যাপ" => "https://maps.google.com",
        "google drive" | "গুগল ড্রাইভ" => "https://drive.google.com",
        "google docs" => "https://docs.google.com",
        "claude ai" => "https://claude.ai",
        _ => return None,
    })
}

const BARE_APP_NAMES: &[&str] = &[
    "chrome", "ক্রোম", "edge", "এজ", "firefox", "ফায়ারফক্স", "brave",
    "notepad", "নোটপ্যাড", "calculator", "ক্যালকুলেটর", "calc", "paint",
    "পেইন্ট", "settings", "সেটিংস", "explorer", "vlc", "spotify",
    "whatsapp", "হোয়াটসঅ্যাপ", "telegram", "টেলিগ্রাম", "zoom", "জুম",
    "word", "ওয়ার্ড", "excel", "এক্সেল", "powerpoint", "vscode", "code",
    "camera", "ক্যামেরা", "browser", "ব্রাউজার",
];

const OPEN_VERBS: &[&str] = &[
    "খুলে দাও", "চালু করো", "চালিয়ে দাও", "ওপেন করো", "খোলো", "চালাও", "ওপেন",
    "open", "start", "launch", "run",
];

const FILLER_WORDS: &[&str] = &[
    "please", "প্লিজ", "একটু", "দয়া করে", "তো", "the", "app", "অ্যাপ", "টা", "টি",
    "আমার", "pc-তে", "পিসিতে", "দাও", "করো", "করে", "my", "a", "an",
];

/// Bangla ড়, ঢ় and য় can each be typed as one letter or as a letter
/// plus a dot, and phones differ. Both look the same on screen, so
/// both must mean the same: fold them, lowercase, and use 0-9.
pub(crate) fn fold_letters(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{09DC}' => out.push_str("\u{09A1}\u{09BC}"),
            '\u{09DD}' => out.push_str("\u{09A2}\u{09BC}"),
            '\u{09DF}' => out.push_str("\u{09AF}\u{09BC}"),
            '\u{200B}'..='\u{200D}' | '\u{FEFF}' => {}
            '০'..='৯' => out.push((b'0' + (c as u32 - '০' as u32) as u8) as char),
            '’' => out.push('\''),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

const PLACE_WORDS: &[&str] = &[
    "youtube", "ইউটিউব", "facebook", "ফেসবুক", "google", "গুগল", "gmail", "জিমেইল", "github",
    "chatgpt", "instagram", "ইনস্টাগ্রাম", "desktop", "ডেস্কটপ", "downloads", "ডাউনলোড", "documents",
    "ডকুমেন্ট", "window", "উইন্ডো", "tab", "ট্যাব", "computer", "কম্পিউটার", "laptop", "ল্যাপটপ", "pc",
    "পিসি", "folder", "ফোল্ডার", "volume", "brightness", "ব্রাইটনেস", "মিউজিক", "ভিডিও",
];

/// "notepad-এ", "নোটপ্যাডে", "ক্রোমটা", "chrome-ta" -> the noun, and
/// whether the ending meant "in / at". Only for words we know, so an
/// ordinary word that happens to end the same way is left alone.
pub(crate) fn noun_with_ending(tok: &str) -> Option<(String, bool)> {
    const AT: &[&str] = &["-এ", "-তে", "-টাতে", "-টায়", "-e", "-te", "ে", "তে", "টাতে", "টায়", "এ", "e", "te"];
    const THE: &[&str] = &["-টা", "-টি", "-টাকে", "-কে", "-ta", "-ti", "টা", "টি", "টাকে", "কে", "ta", "ti", "র", "-র", "ের", "-এর"];
    for noun in BARE_APP_NAMES.iter().chain(PLACE_WORDS) {
        let Some(rest) = tok.strip_prefix(noun) else { continue };
        if rest.is_empty() {
            return None;
        }
        if AT.contains(&rest) {
            return Some((noun.to_string(), true));
        }
        if THE.contains(&rest) {
            return Some((noun.to_string(), false));
        }
    }
    None
}

pub(crate) fn known_folder_word(name: &str) -> bool {
    matches!(
        name,
        "downloads" | "download" | "ডাউনলোড" | "documents" | "ডকুমেন্ট" | "desktop" | "ডেস্কটপ"
            | "pictures" | "videos"
    )
}

/// Spelling variants and Banglish, folded to one canonical token.
pub(crate) fn token_variant(t: &str) -> Option<&'static str> {
    Some(match t {
        "কর" | "করুন" | "কইরো" | "করেন" | "কোরো" | "করবে" | "করবেন" => "করো",
        "খুলো" | "খোল" | "খুলুন" | "খোলেন" | "খুলেন" | "খোলুন" => "খোলো",
        "দে" | "দিন" | "দেন" | "দিও" | "দিয়ো" | "দেবেন" | "দিবেন" | "দেবে" | "দিবা" => "দাও",
        "kor" | "koren" | "korben" | "karo" | "koiren" => "করো",
        "kore" | "koira" | "koray" => "করে",
        "den" | "din" | "dio" | "diyo" | "diben" | "deo" | "daw" | "diyen" => "দাও",
        "khulun" | "kholen" | "khulen" | "kholow" | "kulo" => "খোলো",
        "chalaw" | "chalan" | "চালান" | "calao" => "চালাও",
        "chaliye" | "calie" => "চালিয়ে",
        "calu" | "chaloo" => "চালু",
        "bondo" | "bandho" | "bondh" | "bndho" | "bandh" => "বন্ধ",
        "ক্লোজ" | "kloj" => "close",
        "অফ" => "off",
        "অন" => "on",
        "jao" | "jan" | "যান" | "যাওয়া" | "jaw" => "যাও",
        "dekhao" | "dekhaw" | "dekhan" | "দেখান" => "দেখাও",
        "nin" | "nen" | "নিন" | "নেন" | "naw" => "নাও",
        "barai" | "baray" | "bariye" | "barie" | "baraia" | "barea" => "বাড়িয়ে",
        "komay" | "komai" | "komiye" | "komie" | "komaia" => "কমিয়ে",
        "baran" | "বাড়ান" => "বাড়াও",
        "koman" | "কমান" => "কমাও",
        "thamao" | "thamaw" | "thaman" | "থামান" => "থামাও",
        "thamo" | "thamun" | "স্টপ" => "থামো",
        "ভলিউম" | "ভলুম" | "ভলিয়ম" | "bholium" => "volume",
        "মিউট" | "miut" => "mute",
        "সেভ" | "সেইভ" | "shev" | "sev" => "save",
        "মিনিমাইজ" => "minimize",
        "ম্যাক্সিমাইজ" => "maximize",
        "gaan" | "gan" => "গান",
        "sob" | "shob" | "shobgulo" | "sobgulo" => "সব",
        "eta" | "etake" | "eita" => "এটা",
        "khali" => "খালি",
        "abar" => "আবার",
        "ta" => "টা",
        "nichey" | "nicche" | "nische" => "নিচে",
        "uporey" | "opore" | "upor" => "উপরে",
        "ss" | "screensht" | "sceenshot" => "screenshot",
        "bhalo" => "ভালো",
        "ব্রাইটনেছ" => "ব্রাইটনেস",
        "উইন্ডোটা" => "উইন্ডো",
        "বন্ধকরো" => "বন্ধ করো",
        "খুলেদাও" => "খুলে দাও",
        "চালুকরো" => "চালু করো",
        "পাড়িয়ে" => "পাড়াও",
        "kholo" | "khulo" | "khol" => "খোলো",
        "khule" | "khuila" => "খুলে",
        "bondho" => "বন্ধ",
        "koro" | "korun" | "koiro" => "করো",
        "dao" => "দাও",
        "nao" => "নাও",
        "chalu" => "চালু",
        "chalao" => "চালাও",
        "baraw" | "barao" => "বাড়াও",
        "komaw" | "komao" => "কমাও",
        "khojo" | "khujo" => "খোঁজো",
        "khuje" => "খুঁজে",
        "ghum" => "ঘুম",
        "paraw" => "পাড়াও",
        "shobdo" => "শব্দ",
        "awaj" | "awaz" => "আওয়াজ",
        "chobi" => "ছবি",
        "tolo" | "tulo" => "তোলো",
        "klik" => "click",
        "anlok" => "আনলক",
        "unlok" => "unlock",
        "স্ক্রোল" | "স্ক্রল" | "scrol" | "skrol" => "scroll",
        "scrollkoro" => "scroll করো",
        "upore" => "উপরে",
        "niche" => "নিচে",
        "bame" => "বামে",
        "dane" => "ডানে",
        "dan" => "ডান",
        "bam" => "বাম",
        "olpo" => "অল্প",
        "ektu" => "একটু",
        "onek" => "অনেক",
        "beshi" => "বেশি",
        "aro" => "আরো",
        "duibar" => "দুইবার",
        "chapo" | "chap" => "চাপো",
        "tipo" => "টিপো",
        "ekhane" => "এখানে",
        "hya" => "হ্যাঁ",
        // v2 housekeeping Banglish
        "risart" | "ristart" => "restart",
        "shatdown" | "satdown" => "shutdown",
        "minimaiz" => "minimize",
        "britnes" | "braitnes" => "brightness",
        "wifi" | "ওয়াইফাই" => "wifi",
        "dark" => "dark",
        // timer / tab / window Banglish
        "taimar" => "timer",
        "rimaindar" => "reminder",
        "porer" => "পরের",
        "ager" => "আগের",
        "notun" => "নতুন",
        "maximaiz" | "meximaiz" => "maximize",
        _ => return None,
    })
}

/// The one built-in command a sentence asks for. `None` when it asks
/// for several (see `phrases::read`), for something only the AI can
/// do, or when it is not understood.
pub fn parse(raw_text: &str) -> Option<ParsedCommand> {
    match crate::phrases::read(raw_text) {
        crate::phrases::Reading::Run(mut steps) if steps.len() == 1 => steps.pop(),
        _ => None,
    }
}

/// Lock, sleep, restart and shut down only when the sentence is about
/// nothing else: "search sleep music" must never put the PC to sleep.
fn only_about_power(t: &str) -> bool {
    tokens(t).iter().all(|tok| {
        let base = strip_locative_suffix(tok);
        matches!(
            base.as_str(),
            "pc" | "পিসি" | "পিসিটা" | "computer" | "কম্পিউটার" | "laptop" | "ল্যাপটপ" | "system" | "সিস্টেম"
                | "windows" | "উইন্ডোজ" | "machine" | "device" | "screen" | "স্ক্রিন" | "স্ক্রীন" | "my" | "the"
                | "to" | "put" | "go" | "in" | "into" | "mode" | "মোড" | "now" | "এখন" | "ekhon" | "please"
                | "প্লিজ" | "করো" | "করে" | "দাও" | "নাও" | "টা" | "টি" | "একটু" | "আমার" | "amar" | "তো"
                | "lock" | "লক" | "লকটা" | "লকটি" | "lok" | "lokk" | "sleep" | "স্লিপ" | "slep" | "sleepp"
                | "ঘুম" | "ঘুমে" | "পাড়াও" | "পাঠাও" | "restart" | "রিস্টার্ট" | "reboot" | "shutdown" | "shut"
                | "down" | "শাটডাউন" | "বন্ধ" | "off" | "turn" | "power" | "it" | "this" | "এটা" | "আবার" | "again"
                | "up" | "a" | "e" | "ke" | "কে" | "যাও" | "চালু"
        )
    })
}

fn has_any_token(t: &str, set: &[&str]) -> bool {
    tokens(t).iter().any(|tok| set.contains(tok))
}

/// The sentence is about opening or finding something that merely has
/// "status", "sound" or "screenshot" in its name.
const LOOKING_FOR: &[&str] = &[
    "open", "ওপেন", "search", "সার্চ", "খোঁজো", "find", "folder", "ফোল্ডার", "settings", "সেটিংস",
    "page", "পেজ", "website", "google", "youtube", "গুগল", "ইউটিউব",
];

/// The keyword parser: one short command in plain words.
pub(crate) fn parse_keywords(raw_text: &str) -> Option<ParsedCommand> {
    if raw_text.trim().is_empty() {
        return None;
    }
    let original = raw_text.trim();
    let text = normalize(original);
    let t = text.as_str();

    // --- stop / ping / help -------------------------------------------
    if matches!(t, "stop" | "cancel" | "থামো" | "থামাও" | "কাজ থামাও" | "stop it") {
        return Some(cmd("stop", &[]));
    }
    if matches!(t, "ping" | "আছো" | "আছো কি" | "hello" | "হ্যালো" | "হাই") {
        return Some(cmd("ping", &[]));
    }
    if matches!(t, "help" | "সাহায্য" | "command list" | "কী কী পারো" | "কি কি পারো") {
        return Some(cmd("help", &[]));
    }

    // --- vision-click confirmation ------------------------------------
    if matches!(t, "হ্যাঁ" | "হ্যা" | "yes" | "yeah" | "ok" | "ওকে" | "ঠিক আছে") {
        return Some(cmd("vision_click", &[("confirm", json!(true))]));
    }
    if matches!(t, "না" | "no" | "বাতিল" | "থাক") {
        return Some(cmd("vision_click", &[("confirm", json!(false))]));
    }

    // --- unlock (info only), before lock/open --------------------------
    if is_unlock_ask(t) {
        return Some(cmd("unlock_info", &[]));
    }

    // --- multi-step goals ----------------------------------------------
    // "open notepad then write a story then save it" is not one
    // built-in command. Returning None routes it to the brain /
    // provider planner in the dispatcher instead of opening an app
    // named after the whole phrase.
    if is_multi_step(original, t) {
        return None;
    }

    // --- v2 destructive housekeeping, before generic close/open --------
    // "Recycle Bin clear করো" must never fall into close_app/open_app.
    if let Some(c) = try_parse_housekeeping_destructive(t) {
        return Some(c);
    }

    // --- follow-up: "a little more / আরেকটু / আবার / less" -----
    // Whole-phrase only, so "আরো নিচে scroll করো" still parses
    // as a scroll and "আবার load করো" as refresh.
    if let Some(c) = try_parse_follow_up(t) {
        return Some(c);
    }

    // --- demo (sample plan, nothing done, no AI) ----------------
    if matches!(t, "demo" | "try demo" | "demo দেখাও" | "demo চালাও"
            | "show demo" | "show me a demo" | "ডেমো" | "ডেমো দেখাও")
    {
        return Some(cmd("demo", &[]));
    }

    // --- screen record (before timer: "৫ সেকেন্ড record করো"
    //     is a recording, not a timer) ---------------------------
    if let Some(c) = try_parse_screen_record(t) {
        return Some(c);
    }

    // --- timer / reminder (built-in; before close/open so
    //     "timer বন্ধ করো" never becomes close_app) ------------------
    if let Some(c) = try_parse_timer(original, t) {
        return Some(c);
    }

    // --- screenshot to clipboard (before plain screenshot) -------------
    if contains_any(t, &["screenshot", "screen shot", "স্ক্রিনশট", "স্ক্রিন শট"])
        && contains_any(t, &["clipboard", "ক্লিপবোর্ড", "copy", "কপি"])
    {
        return Some(cmd("screenshot_to_clipboard", &[]));
    }

    // --- screenshot ----------------------------------------------------
    if !has_any_token(t, LOOKING_FOR)
        && (contains_any(t, &["screenshot", "screen shot", "স্ক্রিনশট", "স্ক্রিন শট",
            "স্ক্রিনের ছবি", "ছবি তোলো", "ছবি তুলে দাও", "ছবি তুলে"])
            || has_fuzzy_token(t, "screenshot", 2)
            || (has_token(t, "scren") && contains_any(t, &["নাও", "shot", "ছবি"])))
    {
        return Some(cmd("screenshot", &[]));
    }

    // --- volume --------------------------------------------------------
    if let Some(c) = try_parse_volume(t) {
        return Some(c);
    }

    // --- brightness (before lock/sleep: "brightness কমাও" etc.) -------
    if let Some(c) = try_parse_brightness(t) {
        return Some(c);
    }

    // --- lock / start menu / sleep -------------------------------------
    let has_power_context = contains_any(t, &["করো", "pc", "পিসি", "দাও"]);
    let power_only = only_about_power(t);
    if power_only
        && (word_boundary_contains(t, "lock")
            || lok_token(t)
            || (has_power_context && (has_token(t, "lok") || has_token(t, "lokk"))))
    {
        return Some(cmd("lock", &[]));
    }
    if contains_any(t, &["start menu", "স্টার্ট মেনু"]) {
        return Some(cmd("key_press", &[("keys", json!("win"))]));
    }
    if power_only
        && (contains_any(t, &["sleep", "স্লিপ", "ঘুম পাড়াও", "ঘুম দাও", "ঘুমে দাও"])
            || (has_power_context && (has_token(t, "slep") || has_token(t, "sleepp"))))
    {
        return Some(cmd("sleep", &[]));
    }

    // --- v2: restart / shutdown (gated), show desktop, media, wifi,
    //         dark mode, task manager / settings shortcuts --------------
    if let Some(c) = try_parse_housekeeping(t) {
        return Some(c);
    }

    // --- system info (incl. disk space / battery asks) -----------------
    if !has_any_token(t, LOOKING_FOR)
        && (contains_any(t, &["system info", "সিস্টেমের অবস্থা", "সিস্টেম ইনফো",
            "battery", "ব্যাটারি", "disk", "ডিস্ক", "uptime", "কত জায়গা খালি",
            "free space", "pc-র অবস্থা", "পিসির অবস্থা", "অবস্থা কেমন", "status",
            "জায়গা খালি", "storage", "স্টোরেজ", "charge কত", "চার্জ কত"])
            || (contains_any(t, &["pc", "পিসি"]) && contains_any(t, &["কেমন আছে", "কেমন"]))
            || has_fuzzy_token(t, "battery", 1))
    {
        // Disk/battery asks get their own focused commands in v2.
        if contains_any(t, &["disk", "ডিস্ক", "জায়গা খালি", "free space", "storage", "স্টোরেজ"])
            && !contains_any(t, &["battery", "ব্যাটারি"])
        {
            return Some(cmd("disk_space", &[]));
        }
        if contains_any(t, &["battery percent", "battery %", "ব্যাটারি কত পারসেন্ট",
                "ব্যাটারির চার্জ", "charge কত", "চার্জ কত", "battery কত"])
        {
            return Some(cmd("battery_status", &[]));
        }
        return Some(cmd("system_info", &[]));
    }

    // --- clipboard -----------------------------------------------------
    if contains_any(t, &["clipboard", "ক্লিপবোর্ড"]) || has_fuzzy_token(t, "clipboard", 2) {
        if contains_any(t, &["দেখাও", "কী আছে", "কি আছে", "get", "show", "পড়ো"]) {
            return Some(cmd("clipboard_get", &[]));
        }
        let content = extract_payload(original, t, &[
            "clipboard-এ বসাও", "clipboard এ বসাও", "clipboard-এ রাখো", "clipboard এ রাখো",
            "clipboard-এ লেখো", "clipboard এ লেখো", "ক্লিপবোর্ডে বসাও", "ক্লিপবোর্ডে রাখো",
            "clipboard", "ক্লিপবোর্ড", "বসাও", "রাখো", "লেখো", "set", "copy",
        ]);
        if !content.trim().is_empty() {
            return Some(cmd("clipboard_set", &[("text", json!(content))]));
        }
        return None;
    }

    // --- create folder / zip / rename (explicit name/path only) --------
    if let Some(c) = try_parse_file_ops(original, t) {
        return Some(c);
    }

    // --- type text (anchored prefixes, payload keeps original case) ----
    if let Some(payload) = type_payload(original) {
        if !payload.is_empty() {
            return Some(cmd("type_text", &[("text", json!(payload))]));
        }
    }

    // --- keyboard shortcuts / undo / usage (before keys, click,
    //     scroll, search and close: "close tab" is not close_app,
    //     "page-এ খোঁজো" is not a file search) ------------------------
    if let Some(c) = try_parse_shortcuts(original, t) {
        return Some(c);
    }

    // --- keys ----------------------------------------------------------
    if let Some(c) = try_parse_keys(t) {
        return Some(c);
    }

    // --- click ---------------------------------------------------------
    if let Some(c) = try_parse_click(t) {
        return Some(c);
    }

    // --- scroll --------------------------------------------------------
    if let Some(c) = try_parse_scroll(t) {
        return Some(c);
    }

    // --- search file ---------------------------------------------------
    if contains_any(t, &["খোঁজো", "খুঁজো", "খুঁজে দাও", "খুঁজে বের করো",
            "খুঁজে বের করে দাও", "সার্চ", "search", "find"])
        || has_token(t, "serch") || has_token(t, "sarch")
    {
        let query = clean_name(&remove_words(t, &[
            "খোঁজো", "খুঁজো", "খুঁজে দাও", "খুঁজে বের করো", "খুঁজে বের করে দাও",
            "সার্চ করো", "সার্চ", "search for", "search", "serch", "sarch",
            "find", "ফাইলটা", "ফাইলটি", "ফাইল", "file", "নামে", "নামের",
            "চাপো", "press",
        ]));
        if !query.is_empty() {
            return Some(cmd("search_file", &[("query", json!(query))]));
        }
        return None;
    }

    // --- close app (exact বন্ধ/close only, no fuzzy) -------------------
    if has_token(t, "বন্ধ") || has_token(t, "close") {
        if has_any_token(t, &["bluetooth", "ব্লুটুথ", "notification", "file", "ফাইল", "folder",
            "ফোল্ডার", "button", "বাটন", "screen", "স্ক্রিন", "menu", "মেনু", "সব", "all"])
        {
            return None;
        }
        let target = clean_name(&remove_words(t, &["বন্ধ", "close"]));
        if !target.is_empty() {
            return Some(cmd("close_app", &[("name", json!(target))]));
        }
        return None;
    }

    // --- URL -----------------------------------------------------------
    if let Some(url) = find_url(t) {
        return Some(cmd("open_url", &[("url", json!(url))]));
    }

    // --- folder (incl. Recycle Bin / known folders) --------------------
    if let Some(c) = try_parse_folder(t) {
        return Some(c);
    }

    // --- open app / site ----------------------------------------------
    if let Some(target) = extract_open_target(t) {
        if let Some(site) = known_site(&target) {
            return Some(cmd("open_url", &[("url", json!(site))]));
        }
        return Some(cmd("open_app", &[("name", json!(target))]));
    }

    if BARE_APP_NAMES.contains(&t) {
        if let Some(site) = known_site(t) {
            return Some(cmd("open_url", &[("url", json!(site))]));
        }
        return Some(cmd("open_app", &[("name", json!(t))]));
    }

    None
}

// ---------------- v2 housekeeping -------------------------------------

/// Destructive housekeeping that must win over close/open parsing.
/// All of these are permission-gated in the dispatcher.
fn try_parse_housekeeping_destructive(t: &str) -> Option<ParsedCommand> {
    let recycle = contains_any(t, &["recycle bin", "recyclebin", "রিসাইকেল বিন", "রিসাইকেল"]);
    if recycle
        && contains_any(t, &["clear", "empty", "খালি", "মুছে", "মুছো", "ফাঁকা", "clean", "পরিষ্কার"])
    {
        return Some(cmd("empty_recycle_bin", &[]));
    }
    // Empty temp files: only the user's own temp folder, gated.
    if contains_any(t, &["temp file", "temp files", "টেম্প ফাইল", "temp ফাইল", "অস্থায়ী ফাইল"])
        && contains_any(t, &["clear", "empty", "খালি", "মুছে", "মুছো", "clean", "পরিষ্কার", "delete"])
    {
        return Some(cmd("empty_temp_files", &[]));
    }
    None
}

fn try_parse_housekeeping(t: &str) -> Option<ParsedCommand> {
    // Restart / shutdown (gated). Clear signal only.
    let power_only = only_about_power(t);
    if power_only && contains_any(t, &["restart", "রিস্টার্ট", "reboot"]) {
        return Some(cmd("restart_pc", &[]));
    }
    if power_only
        && (contains_any(t, &["shutdown", "shut down", "শাটডাউন", "বন্ধ করে দাও pc", "pc বন্ধ"])
            || (contains_any(t, &["pc", "পিসি", "computer", "কম্পিউটার", "laptop", "ল্যাপটপ"])
                && contains_any(t, &["বন্ধ", "off"])))
    {
        return Some(cmd("shutdown_pc", &[]));
    }
    // Show desktop / minimize all.
    if contains_any(t, &["show desktop", "ডেস্কটপ দেখাও", "desktop দেখাও",
            "minimize all", "সব minimize", "সব মিনিমাইজ", "সব window নামাও",
            "সব উইন্ডো নামাও"])
    {
        return Some(cmd("show_desktop", &[]));
    }
    // Task Manager / Settings shortcuts (also reachable via open_app,
    // but explicit commands are clearer for the planner catalog).
    if contains_any(t, &["task manager", "টাস্ক ম্যানেজার", "taskmgr"]) {
        return Some(cmd("open_task_manager", &[]));
    }
    if contains_any(t, &["windows settings", "উইন্ডোজ সেটিংস"])
        || (has_token(t, "settings") && contains_any(t, &["খোলো", "open", "চালু"]))
        || (has_token(t, "সেটিংস") && contains_any(t, &["খোলো", "চালু"]))
    {
        return Some(cmd("open_settings", &[]));
    }
    // Media keys.
    if contains_any(t, &["play pause", "play/pause", "গান চালাও", "গান থামাও",
            "music play", "music pause", "pause করো", "play করো"])
    {
        return Some(cmd("media_control", &[("action", json!("play_pause"))]));
    }
    if contains_any(t, &["next song", "next track", "পরের গান", "পরেরটা চালাও", "next করো"]) {
        return Some(cmd("media_control", &[("action", json!("next"))]));
    }
    if contains_any(t, &["previous song", "previous track", "আগের গান", "আগেরটা চালাও", "prev song"]) {
        return Some(cmd("media_control", &[("action", json!("previous"))]));
    }
    // Wi-Fi status (toggle handled only with explicit on/off + wifi).
    if contains_any(t, &["wifi", "wi-fi", "ওয়াইফাই"]) {
        if contains_any(t, &["বন্ধ", "turn off"]) || has_token(t, "off") {
            return Some(cmd("wifi_control", &[("action", json!("off"))]));
        }
        if contains_any(t, &["চালু", "turn on"]) || has_token(t, "on") {
            return Some(cmd("wifi_control", &[("action", json!("on"))]));
        }
        return Some(cmd("wifi_status", &[]));
    }
    // Dark mode toggle.
    if contains_any(t, &["dark mode", "ডার্ক মোড", "darkmode"]) {
        let action = if contains_any(t, &["বন্ধ", "off", "light"]) { "off" } else { "on" };
        // "dark mode toggle/বদলাও" flips; explicit on/off wins above.
        let action = if contains_any(t, &["toggle", "বদলাও", "বদলে"]) { "toggle" } else { action };
        return Some(cmd("dark_mode", &[("action", json!(action))]));
    }
    None
}

fn try_parse_brightness(t: &str) -> Option<ParsedCommand> {
    if !contains_any(t, &["brightness", "ব্রাইটনেস", "আলো বাড়াও", "আলো কমাও"]) {
        return None;
    }
    if let Some(n) = first_number(t) {
        if !contains_any(t, &["বাড়াও", "কমাও", "up", "down", "increase", "decrease"]) {
            return Some(cmd("brightness", &[
                ("action", json!("set")), ("level", json!(n.clamp(0, 100))),
            ]));
        }
    }
    if contains_any(t, &["বাড়াও", "বাড়িয়ে", "up", "increase", "জোরে", "বেশি"]) {
        return Some(cmd("brightness", &[("action", json!("up"))]));
    }
    if contains_any(t, &["কমাও", "কমিয়ে", "down", "decrease", "আস্তে", "কম"]) {
        return Some(cmd("brightness", &[("action", json!("down"))]));
    }
    if contains_any(t, &["কত", "how much", "দেখাও"]) {
        return Some(cmd("brightness", &[("action", json!("get"))]));
    }
    None
}

/// create folder / zip / rename — only with an explicit name or path.
/// Zip and rename are permission-gated in the dispatcher.
fn try_parse_file_ops(original: &str, t: &str) -> Option<ParsedCommand> {
    // "copy all pictures into a new folder" is more than a new folder.
    let other_work = ["copy", "কপি", "move", "মুভ", "সরাও", "সরিয়ে", "রাখো", "রেখে", "delete", "ডিলিট", "মুছো", "মুছে", "খুঁজে", "খোঁজো", "find"];
    if contains_any(t, &["folder", "ফোল্ডার", "file", "ফাইল"]) && contains_any(t, &["new", "নতুন", "create", "বানাও", "তৈরি"])
        && payload_after_colon(original).is_none()
        && tokens(t).iter().any(|word| other_work.contains(word))
    {
        return None;
    }
    // "folder বানাও: Reports" / "create folder Reports" / "নতুন folder বানাও Reports"
    if contains_any(t, &["folder বানাও", "folder তৈরি", "create folder", "new folder",
            "ফোল্ডার বানাও", "ফোল্ডার তৈরি", "নতুন ফোল্ডার"])
    {
        let name = payload_after_colon(original)
            .or_else(|| {
                // Preserve the name's original case: drop the command
                // words from the original text, keep the rest.
                let kept: Vec<&str> = original
                    .split_whitespace()
                    .filter(|tok| {
                        !matches!(
                            tok.to_lowercase().as_str(),
                            "folder" | "ফোল্ডার" | "বানাও" | "তৈরি" | "করো" | "নামে"
                                | "create" | "new" | "নতুন"
                        )
                    })
                    .collect();
                let joined = kept.join(" ").trim_end_matches(['।', '.', ',', '!', '?']).to_string();
                if joined.is_empty() { None } else { Some(joined) }
            })
            .unwrap_or_default();
        if !name.trim().is_empty() {
            return Some(cmd("create_folder", &[("name", json!(name.trim()))]));
        }
        return None;
    }
    // "file বানাও: notes.txt" / "create file notes.txt" / "notes.txt নামে একটা ফাইল বানাও"
    if contains_any(t, &["file বানাও", "file তৈরি", "create file", "create a file", "new file",
            "ফাইল বানাও", "ফাইল তৈরি", "নতুন ফাইল"])
    {
        let name = payload_after_colon(original)
            .or_else(|| {
                let kept: Vec<&str> = original
                    .split_whitespace()
                    .filter(|word| {
                        !matches!(
                            word.to_lowercase().as_str(),
                            "file" | "ফাইল" | "বানাও" | "তৈরি" | "করো" | "নামে" | "একটা" | "একটি"
                                | "create" | "make" | "a" | "new" | "named" | "called" | "নতুন"
                        )
                    })
                    .collect();
                Some(kept.join(" "))
            })
            .unwrap_or_default();
        let name = name.trim();
        // Only a name with its ending is sure. "create file in Work
        // and write ..." is for the AI.
        let sure = name.split_whitespace().count() <= 4
            && std::path::Path::new(name).extension().is_some_and(|end| {
                (1..=5).contains(&end.len()) && end.to_string_lossy().chars().all(|c| c.is_ascii_alphanumeric())
            });
        return sure.then(|| cmd("create_file", &[("name", json!(name))]));
    }
    // Zip: needs an explicit path token (drive path, ~/ or a name with
    // an extension / slash) so we never guess what to archive.
    if contains_any(t, &["zip করো", "zip করে", "compress করো", "জিপ করো"])
        || (has_token(t, "zip") && contains_any(t, &["করো", "করে দাও"]))
    {
        if let Some(path) = explicit_path_token(t) {
            return Some(cmd("zip_path", &[("path", json!(path))]));
        }
        return None;
    }
    // Rename: "rename <path> to <new name>" / "<path> rename করে <name> রাখো"
    if contains_any(t, &["rename", "নাম বদলাও", "নাম বদলে"]) {
        if let Some(path) = explicit_path_token(t) {
            let rest = remove_words(t, &["rename", "নাম বদলাও", "নাম বদলে", "করো", "করে",
                "to", "রাখো", "দাও", path.as_str()]);
            let new_name = clean_name(&rest);
            if !new_name.is_empty() {
                return Some(cmd("rename_path", &[
                    ("path", json!(path)), ("newName", json!(new_name)),
                ]));
            }
        }
        return None;
    }
    None
}

fn payload_after_colon(original: &str) -> Option<String> {
    let idx = original.find([':', '：'])?;
    let rest = original[idx + 1..].trim();
    if rest.is_empty() { None } else { Some(strip_quotes(rest).to_string()) }
}

/// A token that looks like an explicit path: drive path, ~/..., a path
/// with a slash, or a filename with an extension.
fn explicit_path_token(t: &str) -> Option<String> {
    for tok in tokens(t) {
        let tok = tok.trim_end_matches(['.', ',']);
        if is_windows_path(tok) || tok.starts_with("~/") || tok.contains('/')
            || tok.contains('\\')
            || (tok.contains('.') && tok.rsplit('.').next().is_some_and(|e| {
                (2..=5).contains(&e.chars().count())
                    && e.chars().all(|c| c.is_ascii_alphanumeric())
            }))
        {
            return Some(tok.to_string());
        }
    }
    None
}

fn is_windows_path(tok: &str) -> bool {
    let b = tok.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn first_number(t: &str) -> Option<i64> {
    let mut cur = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
            if cur.len() == 3 { break; }
        } else if !cur.is_empty() {
            break;
        }
    }
    if cur.is_empty() { None } else { cur.parse().ok() }
}

fn all_numbers(t: &str) -> Vec<i64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            if let Ok(n) = cur.parse() { out.push(n); }
            cur.clear();
        }
    }
    if !cur.is_empty() {
        if let Ok(n) = cur.parse() { out.push(n); }
    }
    out
}

// ---------------- follow-up / screen record -----------------------------

/// "a little more / আরেকটু / আবার" repeats the last scroll,
/// volume or zoom; "less / একটু কম" does it the other way.
/// Whole-phrase matches only.
fn try_parse_follow_up(t: &str) -> Option<ParsedCommand> {
    let more = matches!(
        t,
        "আরেকটু" | "আরেকটু করো" | "আরো" | "আরও" | "আবার" | "আবার করো"
            | "আরেকবার" | "a little more" | "little more" | "more" | "again"
            | "do it again" | "one more" | "আরেকটু বাড়াও" | "আরো বাড়াও"
    );
    if more {
        return Some(cmd("repeat_last", &[("direction", json!("more"))]));
    }
    let less = matches!(
        t,
        "less" | "a little less" | "little less" | "একটু কম" | "আরেকটু কম"
            | "কম" | "কমাও" | "উল্টো" | "উল্টোটা" | "the other way"
    );
    if less {
        return Some(cmd("repeat_last", &[("direction", json!("less"))]));
    }
    None
}

/// Screen recording: "record 5", "৫ সেকেন্ড record করো",
/// "screen record 10 seconds", "record করো" (5 seconds),
/// "stop recording / record বন্ধ করো" ends it early.
/// Requires the record word plus a length or a screen/video
/// word or করো, so talking *about* a record never starts one.
fn try_parse_screen_record(t: &str) -> Option<ParsedCommand> {
    let record_word = has_token(t, "record")
        || has_token(t, "recording")
        || contains_any(t, &["রেকর্ড", "ভিডিও রেকর্ড"]);
    if !record_word {
        return None;
    }
    if contains_any(t, &["stop", "বন্ধ", "থামাও", "থামো", "cancel", "বাতিল"]) {
        return Some(cmd("screen_record", &[("action", json!("stop"))]));
    }
    let seconds = duration_seconds(t).or_else(|| {
        // Bare number: "record 5" / "5 record".
        first_number(t).filter(|n| *n > 0).map(|n| n as u64)
    });
    let signal = seconds.is_some()
        || matches!(t, "record" | "রেকর্ড" | "start recording")
        || contains_any(t, &["screen", "স্ক্রিন", "video", "ভিডিও", "করো", "নাও"]);
    if !signal {
        return None;
    }
    let seconds = seconds.unwrap_or(5).clamp(1, 60);
    Some(cmd(
        "screen_record",
        &[("action", json!("start")), ("seconds", json!(seconds))],
    ))
}

// ---------------- timer / reminder --------------------------------------

fn timer_context(t: &str) -> bool {
    contains_any(t, &[
        "timer", "টাইমার", "reminder", "রিমাইন্ডার", "remind",
        "মনে করিয়ে", "মনে করিয়ে দাও", "mone koriye", "mone korio",
    ])
}

fn unit_seconds(tok: &str) -> Option<u64> {
    // Prefix match so "মিনিটের" / "minuter" / "minutes" all count.
    // "minimize" must not read as minutes.
    if tok.starts_with("minimize") || tok.starts_with("minimum") {
        return None;
    }
    if tok.starts_with("second") || tok.starts_with("সেকেন্ড") || tok.starts_with("sekend")
        || tok == "sec" || tok == "secs" || tok == "s"
    {
        Some(1)
    } else if tok.starts_with("minute") || tok.starts_with("মিনিট") || tok.starts_with("minit")
        || tok == "min" || tok == "mins" || tok == "m"
    {
        Some(60)
    } else if tok.starts_with("hour") || tok.starts_with("ঘণ্টা") || tok.starts_with("ghonta")
        || tok == "hr" || tok == "hrs" || tok == "h"
    {
        Some(3600)
    } else {
        None
    }
}

fn number_word(tok: &str) -> Option<u64> {
    Some(match tok {
        "এক" | "one" | "ek" => 1,
        "দুই" | "two" | "dui" => 2,
        "তিন" | "three" | "tin" => 3,
        "চার" | "four" | "char" => 4,
        "পাঁচ" | "five" | "pach" | "panch" => 5,
        "ছয়" | "six" | "choy" => 6,
        "সাত" | "seven" | "shat" | "sat" => 7,
        "আট" | "eight" | "at" => 8,
        "নয়" | "nine" | "noy" => 9,
        "দশ" | "ten" | "dosh" | "dos" => 10,
        "পনেরো" | "fifteen" | "ponero" => 15,
        "বিশ" | "twenty" | "bish" => 20,
        "ত্রিশ" | "thirty" | "trish" => 30,
        "চল্লিশ" | "forty" => 40,
        "পঞ্চাশ" | "fifty" => 50,
        "ষাট" | "sixty" => 60,
        _ => return None,
    })
}

/// Total duration in seconds from every number+unit pair in the text
/// ("1 hour 30 minutes", "১০ মিনিট", "10minuter", "আধা ঘণ্টা").
pub(crate) fn duration_seconds(t: &str) -> Option<u64> {
    let mut total: u64 = 0;
    if contains_any(t, &["আধা ঘণ্টা", "half an hour", "half hour"]) {
        total += 1800;
    }
    let toks = tokens(t);
    let mut i = 0;
    while i < toks.len() {
        let tok = toks[i];
        // Attached form: "10মিনিটের", "10minute", "5min".
        let digit_len = tok.chars().take_while(|c| c.is_ascii_digit()).map(|c| c.len_utf8()).sum::<usize>();
        if digit_len > 0 && digit_len < tok.len() {
            if let (Ok(n), Some(unit)) = (tok[..digit_len].parse::<u64>(), unit_seconds(&tok[digit_len..])) {
                total += n * unit;
                i += 1;
                continue;
            }
        }
        let value = if digit_len == tok.len() && digit_len > 0 {
            tok.parse::<u64>().ok()
        } else {
            number_word(tok)
        };
        if let Some(n) = value {
            // Next token is the unit, skipping "a/an" ("in 5 minutes",
            // "for a minute" has the number word missing; handled by
            // the unit-only check below).
            if let Some(unit) = toks.get(i + 1).and_then(|next| unit_seconds(next)) {
                total += n * unit;
                i += 2;
                continue;
            }
        }
        // "a minute" / "an hour" / "এক মিনিট" is covered above; bare
        // "a minute" has no number word.
        if matches!(tok, "a" | "an") {
            if let Some(unit) = toks.get(i + 1).and_then(|next| unit_seconds(next)) {
                total += unit;
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    if total == 0 { None } else { Some(total) }
}

fn reminder_label(original: &str, t: &str) -> Option<String> {
    if let Some(payload) = payload_after_colon(original) {
        if payload.chars().any(|c| c.is_alphabetic()) {
            return Some(payload);
        }
    }
    // Bangla: "৫ মিনিট পর মনে করিয়ে দাও ওষুধ খেতে" /
    // "ওষুধ খাওয়ার কথা মনে করিয়ে দাও ৫ মিনিট পর" (label before).
    if let Some(idx) = t.find("মনে করিয়ে") {
        let after = t[idx + "মনে করিয়ে".len()..].trim();
        let after = remove_words(after, &["দাও", "দিও", "দিবে", "যে"]);
        let after = strip_duration_words(&after);
        if !after.is_empty() {
            return Some(after);
        }
        let before = strip_duration_words(t[..idx].trim());
        let before = remove_words(&before, &["পর", "পরে", "কথা"]);
        if !before.is_empty() {
            return Some(before);
        }
    }
    // English: "... to call Rahim" after a remind/timer phrase.
    if contains_any(t, &["remind", "timer", "reminder"]) {
        if let Some(idx) = t.rfind(" to ") {
            let label = t[idx + 4..].trim();
            if !label.is_empty() && duration_seconds(label).is_none() {
                return Some(label.to_string());
            }
        }
    }
    None
}

fn strip_duration_words(s: &str) -> String {
    tokens(s)
        .iter()
        .filter(|tok| {
            !tok.chars().all(|c| c.is_ascii_digit())
                && unit_seconds(tok).is_none()
                && number_word(tok).is_none()
                && !matches!(**tok, "পর" | "পরে" | "in" | "for" | "after")
        })
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn try_parse_timer(original: &str, t: &str) -> Option<ParsedCommand> {
    if !timer_context(t) {
        return None;
    }
    let seconds = duration_seconds(t);
    // List: "timer list", "কী কী timer আছে", "reminders দেখাও".
    if seconds.is_none()
        && contains_any(t, &["list", "দেখাও", "কী কী", "কি কি", "গুলো", "show", "আছে", "কয়টা"])
    {
        return Some(cmd("timer_list", &[]));
    }
    // Cancel: "cancel timer", "timer বন্ধ করো", "cancel timer 2".
    if contains_any(t, &["cancel", "বন্ধ", "বাতিল", "থামাও", "stop", "বাদ দাও", "off করো", "মুছে"])
        && seconds.is_none()
    {
        return Some(match first_number(t) {
            Some(id) if id > 0 => cmd("timer_cancel", &[("id", json!(id))]),
            _ => cmd("timer_cancel", &[]),
        });
    }
    let seconds = seconds?;
    if seconds > 7 * 24 * 3600 {
        return None; // absurd duration: let the planner/brain clarify
    }
    let mut pairs = vec![("seconds", json!(seconds))];
    if let Some(label) = reminder_label(original, t) {
        pairs.push(("text", json!(label)));
    }
    Some(cmd("timer_set", &pairs))
}

// ---------------- keyboard shortcuts / undo / usage ---------------------

fn short_phrase(t: &str, words: &[&str]) -> bool {
    let toks = tokens(t);
    toks.iter().any(|x| words.contains(x))
        && toks.iter().all(|x| {
            words.contains(x)
                || matches!(*x, "করো" | "করে" | "দাও" | "please" | "একটু" | "লেখাটা"
                    | "selection" | "সিলেকশন" | "টা" | "it" | "this" | "the" | "make"
                    | "here" | "এখানে")
        })
}

fn try_parse_shortcuts(original: &str, t: &str) -> Option<ParsedCommand> {
    // Undo last SayDesk file action (falls back to Ctrl+Z in the
    // dispatcher when nothing reversible is recorded).
    if matches!(t, "undo" | "undo করো" | "undo করে দাও" | "আগের কাজ ফেরত নাও"
            | "আগের কাজটা ফেরত নাও" | "আগেরটা ফেরত নাও" | "ফেরত নাও"
            | "আগের কাজ undo করো" | "আগের কাজটা undo করো")
        || (has_token(t, "undo") && tokens(t).len() <= 3)
    {
        return Some(cmd("undo_last", &[]));
    }
    if short_phrase(t, &["redo", "রিডু"]) {
        return Some(cmd("redo", &[]));
    }
    // Usage counters.
    if matches!(t, "usage" | "usage status" | "usage দেখাও")
        || contains_any(t, &["আজ কতবার ব্যবহার", "কতগুলো command আজ", "commands today",
            "live session কত", "আজকের usage"])
    {
        return Some(cmd("usage_status", &[]));
    }
    // Tabs.
    if contains_any(t, &["previous tab", "prev tab", "আগের tab", "আগের ট্যাব", "tab আগের"]) {
        return Some(cmd("previous_tab", &[]));
    }
    if contains_any(t, &["next tab", "পরের tab", "পরের ট্যাব", "tab পরের"]) {
        return Some(cmd("next_tab", &[]));
    }
    if contains_any(t, &["close tab", "close the tab", "tab বন্ধ", "tabটা বন্ধ", "ট্যাব বন্ধ", "ট্যাবটা বন্ধ", "tab close"]) {
        return Some(cmd("close_tab", &[]));
    }
    if contains_any(t, &["new tab", "নতুন tab", "নতুন ট্যাব"]) {
        return Some(cmd("new_tab", &[]));
    }
    // Zoom.
    if contains_any(t, &["zoom reset", "zoom আগের", "100% zoom", "zoom 100"]) {
        return Some(cmd("zoom_reset", &[]));
    }
    if contains_any(t, &["zoom in", "zoom বাড়াও", "zoom বাড়িয়ে", "zoom baraw", "জুম বাড়াও"]) {
        return Some(cmd("zoom_in", &[]));
    }
    if contains_any(t, &["zoom out", "zoom কমাও", "zoom কমিয়ে", "জুম কমাও"]) {
        return Some(cmd("zoom_out", &[]));
    }
    // Formatting the selection.
    if short_phrase(t, &["bold", "বোল্ড"]) {
        return Some(cmd("bold_selection", &[]));
    }
    if short_phrase(t, &["italic", "ইটালিক"]) {
        return Some(cmd("italic_selection", &[]));
    }
    if short_phrase(t, &["underline", "আন্ডারলাইন"]) {
        return Some(cmd("underline_selection", &[]));
    }
    if matches!(t, "select all" | "সব select করো" | "সব সিলেক্ট করো" | "সবটা select করো") {
        return Some(cmd("select_all", &[]));
    }
    if short_phrase(t, &["copy", "কপি"]) {
        return Some(cmd("copy", &[]));
    }
    if short_phrase(t, &["paste", "পেস্ট"]) {
        return Some(cmd("paste", &[]));
    }
    if short_phrase(t, &["cut", "কাট"]) {
        return Some(cmd("cut", &[]));
    }
    // Find in page (before file search / browser back).
    if contains_any(t, &["find in page", "find in the page", "page-এ খোঁজো", "পেজে খোঁজো",
            "page এ খোঁজো", "এই page-এ খুঁজো"])
        || (t.starts_with("find ") && t.ends_with(" in page"))
    {
        // "find hello in page" / quoted query.
        let query = quoted(original).or_else(|| {
            let start = t.find("find ")? + 5;
            let end = t.rfind(" in page")?;
            if end > start {
                let q = t[start..end].trim();
                if !q.is_empty() { return Some(q.to_string()); }
            }
            None
        });
        return Some(match query {
            Some(q) => cmd("find_in_page", &[("query", json!(q))]),
            None => cmd("find_in_page", &[]),
        });
    }
    // Refresh / back / forward.
    if has_token(t, "refresh") || has_token(t, "reload") || contains_any(t, &["রিফ্রেশ করো", "আবার load করো"]) {
        return Some(cmd("refresh_page", &[]));
    }
    if contains_any(t, &["go back", "back যাও", "আগের page", "পেছনে যাও", "back করো", "পিছনে যাও"]) {
        return Some(cmd("browser_back", &[]));
    }
    if contains_any(t, &["go forward", "forward যাও", "পরের page", "সামনে যাও", "forward করো"]) {
        return Some(cmd("browser_forward", &[]));
    }
    // Window control. "সব minimize" (show desktop) is handled earlier
    // in housekeeping; a plain minimize is the current window.
    if contains_any(t, &["task view", "সব window দেখাও", "সব উইন্ডো দেখাও"]) {
        return Some(cmd("task_view", &[]));
    }
    if has_token(t, "maximize") || contains_any(t, &["ম্যাক্সিমাইজ", "window বড় করো", "উইন্ডো বড় করো"]) {
        return Some(cmd("maximize_window", &[]));
    }
    if has_token(t, "minimize") || contains_any(t, &["মিনিমাইজ করো", "window ছোট করো", "উইন্ডো ছোট করো"]) {
        return Some(cmd("minimize_window", &[]));
    }
    None
}

// ---------------- volume ------------------------------------------------

fn try_parse_volume(t: &str) -> Option<ParsedCommand> {
    if has_any_token(t, LOOKING_FOR) {
        return None;
    }
    let mentions = contains_any(t, &["volume", "শব্দ", "আওয়াজ", "সাউন্ড", "sound", "mute", "নীরব"])
        || has_fuzzy_token(t, "volume", 2);
    if !mentions {
        return None;
    }
    if contains_any(t, &["unmute", "শব্দ চালু", "আওয়াজ চালু", "mute খোলো", "mute তুলে"]) {
        return Some(cmd("volume", &[("action", json!("unmute"))]));
    }
    if contains_any(t, &["mute", "শব্দ বন্ধ", "আওয়াজ বন্ধ", "নীরব"]) {
        return Some(cmd("volume", &[("action", json!("mute"))]));
    }
    let number = first_number(t);
    let has_up = contains_any(t, &["up", "increase", "বাড়াও", "বাড়িয়ে", "বাড়া", "জোরে", "বেশি"]);
    let has_down = contains_any(t, &["down", "decrease", "কমাও", "কমিয়ে", "কমা", "আস্তে", "কম"]);
    if let Some(n) = number {
        if !has_up && !has_down {
            return Some(cmd("volume", &[
                ("action", json!("set")), ("level", json!(n.clamp(0, 100))),
            ]));
        }
    }
    if has_up {
        return Some(cmd("volume", &[("action", json!("up"))]));
    }
    if has_down {
        return Some(cmd("volume", &[("action", json!("down"))]));
    }
    if contains_any(t, &["কত", "how much", "দেখাও"]) {
        return Some(cmd("volume", &[("action", json!("get"))]));
    }
    None
}

// ---------------- keys / click / scroll ---------------------------------

fn key_name(tok: &str) -> Option<&'static str> {
    Some(match tok {
        "ctrl" | "control" | "কন্ট্রোল" => "ctrl",
        "alt" | "অল্ট" => "alt",
        "shift" | "শিফট" => "shift",
        "win" | "windows" | "উইন্ডোজ" => "win",
        "enter" | "return" | "এন্টার" => "enter",
        "esc" | "escape" | "এসকেপ" => "esc",
        "tab" | "ট্যাব" => "tab",
        "space" | "স্পেস" => "space",
        "backspace" | "ব্যাকস্পেস" => "backspace",
        "delete" | "del" | "ডিলিট" => "delete",
        "insert" | "ins" => "insert",
        "home" => "home",
        "end" => "end",
        "pageup" | "pgup" => "pageup",
        "pagedown" | "pgdn" => "pagedown",
        "capslock" | "caps" => "capslock",
        "printscreen" | "prtsc" => "printscreen",
        "menu" => "menu",
        "up" | "উপরে" | "ওপরে" => "up",
        "down" | "নিচে" | "নীচে" => "down",
        "left" | "বামে" | "বাম" | "বাঁয়ে" => "left",
        "right" | "ডানে" | "ডান" => "right",
        _ => return None,
    })
}

const MODIFIERS: &[&str] = &["ctrl", "alt", "shift", "win"];
const DIRECTIONS: &[&str] = &["up", "down", "left", "right"];
const BARE_KEYS: &[&str] = &[
    "enter", "esc", "tab", "backspace", "delete", "insert", "home",
    "end", "pageup", "pagedown", "capslock", "printscreen",
];

fn is_f_key(tok: &str) -> bool {
    if !tok.starts_with('f') || tok.len() < 2 {
        return false;
    }
    tok[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n))
        && tok[1..].chars().all(|c| c.is_ascii_digit())
}

fn try_parse_keys(t: &str) -> Option<ParsedCommand> {
    if contains_any(t, &["click", "ক্লিক", "scroll"]) {
        return None;
    }
    let toks = tokens(t);
    // copy/paste/cut/redo are catalog commands now (try_parse_shortcuts
    // runs first); keep the mapping here as a fallback with the same
    // command names. Plain "undo" is undo_last, handled there too.
    let shortcuts: &[(&[&str], &str)] = &[
        (&["copy", "কপি"], "copy"),
        (&["paste", "পেস্ট"], "paste"),
        (&["cut", "কাট"], "cut"),
        (&["redo"], "redo"),
    ];
    for (words, command) in shortcuts {
        if toks.iter().any(|x| words.contains(x))
            && toks.iter().all(|x| words.contains(x)
                || matches!(*x, "করো" | "করে" | "দাও" | "please" | "একটু"))
        {
            return Some(cmd(command, &[]));
        }
    }
    if matches!(t, "select all" | "সব select করো" | "সব সিলেক্ট করো") {
        return Some(cmd("select_all", &[]));
    }

    let press_verb = contains_any(t, &["চাপো", "চাপুন", "চাপ দাও", "টিপো", "টিপ দাও", "press"]);
    let arrow_context = contains_any(t, &["arrow", "অ্যারো", "তীর"]);
    let key_word = has_token(t, "key");

    let cleaned = t.replace("page up", "pageup").replace("page down", "pagedown");
    const FILLER: &[&str] = &[
        "চাপো", "চাপুন", "চাপ", "দাও", "টিপো", "টিপ", "press", "করো",
        "করে", "please", "প্লিজ", "একটু", "তো", "টা", "টি", "key",
        "arrow", "অ্যারো", "তীর", "button", "বাটন", "the", "আবার",
    ];
    let raw_tokens: Vec<String> = tokens(&cleaned)
        .iter()
        .flat_map(|tok| tok.split('+').filter(|s| !s.is_empty()))
        .map(strip_locative_suffix)
        .filter(|tok| !FILLER.contains(&tok.as_str()))
        .collect();
    if raw_tokens.is_empty() {
        return None;
    }

    let has_modifier_token = raw_tokens.iter().any(|tok| {
        key_name(tok).is_some_and(|m| MODIFIERS.contains(&m))
    });
    let mut keys: Vec<String> = Vec::new();
    for token in &raw_tokens {
        if let Some(canonical) = key_name(token) {
            if DIRECTIONS.contains(&canonical)
                && !press_verb && !arrow_context && !has_modifier_token
            {
                return None;
            }
            if canonical == "space" && !press_verb && !key_word && !has_modifier_token {
                return None;
            }
            if canonical == "win" && !press_verb && !key_word && raw_tokens.len() == 1 {
                return None;
            }
            keys.push(canonical.to_string());
        } else if is_f_key(token) {
            keys.push(token.clone());
        } else if token.chars().count() == 1
            && token.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && (press_verb
                || keys.iter().any(|k| MODIFIERS.contains(&k.as_str()))
                || has_modifier_token)
        {
            keys.push(token.clone());
        } else {
            return None;
        }
    }

    let has_modifier = keys.iter().any(|k| MODIFIERS.contains(&k.as_str()));
    let only_modifiers = keys.iter().all(|k| MODIFIERS.contains(&k.as_str()));
    let signal = press_verb || arrow_context || key_word
        || (has_modifier && !only_modifiers)
        || (keys.len() == 1 && (BARE_KEYS.contains(&keys[0].as_str()) || is_f_key(&keys[0])));
    if !signal {
        return None;
    }
    Some(cmd("key_press", &[("keys", json!(keys.join("+")))]))
}

fn adjacent_pair(t: &str, first: &str, seconds: &[&str]) -> bool {
    let toks = tokens(t);
    toks.windows(2).any(|w| w[0] == first && seconds.contains(&w[1]))
}

fn try_parse_click(t: &str) -> Option<ParsedCommand> {
    if !contains_any(t, &["click", "ক্লিক"]) {
        return None;
    }
    let explicit_right = contains_any(t, &["right click", "right-click"])
        || adjacent_pair(t, "ডান", &["click", "ক্লিক"]);
    let explicit_left = contains_any(t, &["left click", "left-click"])
        || adjacent_pair(t, "বাম", &["click", "ক্লিক"]);
    let explicit_middle = contains_any(t, &["middle click", "middle-click"])
        || adjacent_pair(t, "মাঝের", &["click", "ক্লিক"]);
    let is_double = contains_any(t, &["double", "ডাবল", "দুইবার", "দুবার", "দুই বার"]);

    let numbers = all_numbers(t);
    if numbers.len() >= 2 {
        let mut pairs = vec![
            ("button", json!(if explicit_right { "right" }
                else if explicit_middle { "middle" } else { "left" })),
            ("x", json!(numbers[0])),
            ("y", json!(numbers[1])),
        ];
        if is_double { pairs.push(("double", json!(true))); }
        return Some(cmd("mouse_click", &pairs));
    }

    const CORE_REMOVE: &[&str] = &[
        "click", "ক্লিক", "ক্লিকটা", "করো", "করে", "কর", "দাও",
        "please", "প্লিজ", "একটু", "তো", "এখানে", "here", "there",
        "ওখানে", "সেখানে", "on", "the", "at", "in", "এ", "তে", "e", "te", "টা",
        "টি", "টাতে", "টায়", "টাকে", "আবার", "আরেকবার", "একবার",
        "বার", "দুই", "now", "এখন", "double", "ডাবল", "দুইবার", "দুবার",
    ];
    let mut leftover: Vec<String> = tokens(t)
        .iter()
        .map(|tok| strip_locative_suffix(tok))
        .filter(|tok| !CORE_REMOVE.contains(&tok.as_str()))
        .collect();

    const SIDE_WORDS: &[&str] = &[
        "right", "left", "middle", "ডান", "ডানে", "বাম", "বামে",
        "মাঝের", "দিকে", "দিকের", "থাকা",
    ];
    if leftover.iter().all(|tok| SIDE_WORDS.contains(&tok.as_str())) {
        let button = if explicit_right
            || leftover.iter().any(|tok| matches!(tok.as_str(), "right" | "ডান" | "ডানে"))
        {
            "right"
        } else if explicit_middle
            || leftover.iter().any(|tok| matches!(tok.as_str(), "middle" | "মাঝের"))
        {
            "middle"
        } else {
            "left"
        };
        let mut pairs = vec![("button", json!(button))];
        if is_double { pairs.push(("double", json!(true))); }
        return Some(cmd("mouse_click", &pairs));
    }

    if explicit_right {
        leftover.retain(|tok| !matches!(tok.as_str(), "right" | "ডান"));
    }
    if explicit_left {
        leftover.retain(|tok| !matches!(tok.as_str(), "left" | "বাম"));
    }
    if explicit_middle {
        leftover.retain(|tok| !matches!(tok.as_str(), "middle" | "মাঝের"));
    }
    let target = leftover.join(" ").trim().to_string();
    if target.is_empty() {
        return None;
    }
    let mut pairs = vec![
        ("target", json!(target)),
        ("button", json!(if explicit_right { "right" }
            else if explicit_middle { "middle" } else { "left" })),
    ];
    if is_double { pairs.push(("double", json!(true))); }
    Some(cmd("vision_click", &pairs))
}

fn try_parse_scroll(t: &str) -> Option<ParsedCommand> {
    if contains_any(t, &["শব্দ", "আওয়াজ", "volume", "সাউন্ড", "sound"]) {
        return None;
    }
    let has_scroll_word = t.contains("scroll");
    if !has_scroll_word
        && contains_any(t, &["খোলো", "খুলে", "চালু", "বন্ধ", "open", "close"])
    {
        return None;
    }

    let directions: &[(&str, &str, i64)] = &[
        ("উপরের দিকে", "vertical", 1), ("উপরে", "vertical", 1),
        ("ওপরে", "vertical", 1),
        ("নিচের দিকে", "vertical", -1), ("নিচে", "vertical", -1),
        ("নীচে", "vertical", -1),
        ("বাম দিকে", "horizontal", -1), ("বামে", "horizontal", -1),
        ("বাঁয়ে", "horizontal", -1),
        ("ডান দিকে", "horizontal", 1), ("ডানে", "horizontal", 1),
    ];
    let mut axis: Option<&str> = None;
    let mut sign: i64 = -1;
    let mut best_index = usize::MAX;
    for (marker, marker_axis, marker_sign) in directions {
        if let Some(index) = t.find(marker) {
            if index < best_index {
                best_index = index;
                axis = Some(marker_axis);
                sign = *marker_sign;
            }
        }
    }
    for (word, word_axis, word_sign) in [
        ("up", "vertical", 1i64), ("down", "vertical", -1),
        ("left", "horizontal", -1), ("right", "horizontal", 1),
    ] {
        if !has_token(t, word) {
            continue;
        }
        if let Some(index) = t.find(word) {
            if index < best_index {
                best_index = index;
                axis = Some(word_axis);
                sign = word_sign;
            }
        }
    }

    let small = contains_any(t, &["অল্প", "একটু", "সামান্য", "হালকা"]);
    let large = contains_any(t, &["অনেক", "বেশি", "জোরে"]);
    let magnitude: i64 = if small { 2 } else if large { 12 } else { 5 };

    let has_direction = axis.is_some();
    let signal = has_scroll_word
        || (has_direction
            && (contains_any(t, &["যাও", "নামো", "ওঠো", "আরো", "আরও"])
                || small || large
                || tokens(t).len() <= 3));
    if !signal {
        return None;
    }

    let mut pairs = vec![("amount", json!(sign * magnitude))];
    if axis == Some("horizontal") {
        pairs.push(("axis", json!("horizontal")));
    }
    if contains_any(t, &["মাঝখানে", "মাঝে", "center"]) {
        pairs.push(("at", json!("center")));
    }
    Some(cmd("mouse_scroll", &pairs))
}

fn strip_locative_suffix(token: &str) -> String {
    for suffix in ["-টাতে", "-টায়", "-টাকে", "-টা", "-টি", "-এ", "-তে", "-কে"] {
        if token.chars().count() > suffix.chars().count() && token.ends_with(suffix) {
            return token[..token.len() - suffix.len()].to_string();
        }
    }
    token.to_string()
}

fn try_parse_folder(t: &str) -> Option<ParsedCommand> {
    // Recycle Bin open (clear/empty handled earlier, gated).
    if contains_any(t, &["recycle bin", "recyclebin", "রিসাইকেল বিন", "রিসাইকেল"]) {
        return Some(cmd("open_folder", &[("path", json!("recycle bin"))]));
    }
    const KNOWN_FOLDERS: &[&str] = &[
        "downloads", "ডাউনলোড", "documents", "ডকুমেন্ট", "desktop", "ডেস্কটপ",
        "pictures", "music", "videos", "home", "হোম",
    ];
    let mentions_folder = contains_any(t, &["folder", "ফোল্ডার"]);
    let has_open_verb = OPEN_VERBS.iter().any(|v| t.contains(v));
    let known = KNOWN_FOLDERS.iter().find(|f| t.contains(**f));

    if is_windows_path(t) || t.starts_with("~/") {
        return Some(cmd("open_folder", &[("path", json!(t))]));
    }
    if mentions_folder {
        let mut words: Vec<&str> = vec!["folder", "ফোল্ডার"];
        words.extend_from_slice(OPEN_VERBS);
        let name = clean_name(&remove_words(t, &words));
        // More words than a name has are an instruction.
        if !name.is_empty() && tokens(&name).len() <= 4 {
            return Some(cmd("open_folder", &[("path", json!(name))]));
        }
        return None;
    }
    if let Some(known) = known {
        if has_open_verb {
            return Some(cmd("open_folder", &[("path", json!(*known))]));
        }
    }
    None
}

fn extract_open_target(t: &str) -> Option<String> {
    for verb in OPEN_VERBS {
        // Whole words only: "restart chrome" does not say "start".
        let said = if verb.contains(' ') { t.contains(verb) } else { has_token(t, verb) };
        if !said {
            continue;
        }
        let name = clean_name(&remove_words(t, &[verb]));
        // A target over 3 words is a whole instruction, not an app
        // name ("visual studio code" still fits). Fall through to
        // the planner instead of opening a phrase-named app.
        if !name.is_empty() && tokens(&name).len() <= 3 {
            return Some(name);
        }
        if tokens(&name).len() > 3 {
            return None;
        }
    }
    let toks = tokens(t);
    if toks.len() >= 2 {
        let typo = toks.iter().find(|tok| {
            matches!(**tok, "opem" | "opn" | "opeen" | "openn")
                || (tok.chars().count() >= 4 && edit_distance(tok, "open") <= 1)
        });
        if let Some(typo) = typo {
            let name = clean_name(&remove_words(t, &[typo]));
            if !name.is_empty() && tokens(&name).len() <= 3 {
                return Some(name);
            }
        }
    }
    None
}

// ---------------- multi-step detection ----------------------------------

fn is_sequence_token(tok: &str) -> bool {
    matches!(tok, "then" | "tarpor" | "erpor")
        || tok.starts_with("তারপর")
        || tok.starts_with("এরপর")
}

fn is_write_token(tok: &str) -> bool {
    matches!(tok, "write" | "writing" | "type" | "টাইপ" | "lekho" | "likho" | "likhe")
        || tok.starts_with("লিখ")
        || tok.starts_with("লেখ")
}

fn is_save_token(tok: &str) -> bool {
    tok == "save" || tok.starts_with("সেভ")
}

fn is_story_token(tok: &str) -> bool {
    matches!(tok, "story" | "golpo") || tok.starts_with("গল্প")
}

fn is_action_token(tok: &str) -> bool {
    is_sequence_token(tok) || is_write_token(tok) || is_save_token(tok)
        || is_story_token(tok) || tok == "খুলে"
}

/// Index of a known app name in the tokens: exact anywhere, or a
/// one-typo variant ("nodepad") near the start, where the app is
/// being named rather than mentioned in passing.
fn app_token_index(toks: &[&str]) -> Option<usize> {
    const PLACES: &[&str] = &[
        "desktop", "ডেস্কটপ", "downloads", "documents", "youtube", "ইউটিউব",
        "facebook", "ফেসবুক", "gmail", "github", "chatgpt",
    ];
    toks.iter().position(|tok| {
        let base = strip_locative_suffix(tok);
        BARE_APP_NAMES.contains(&base.as_str()) || PLACES.contains(&base.as_str())
    })
    .or_else(|| {
        toks.iter().take(3).position(|tok| {
            tok.chars().count() >= 5
                && BARE_APP_NAMES.iter().any(|app| {
                    app.chars().count() >= 5 && edit_distance(tok, app) <= 1
                })
        })
    })
}

fn has_open_verb(t: &str, toks: &[&str]) -> bool {
    toks.iter().any(|tok| {
        matches!(*tok, "open" | "start" | "launch" | "run" | "খোলো" | "ওপেন" | "চালাও")
    }) || contains_any(t, &["খুলে দাও", "চালু করো", "ওপেন করো", "চালিয়ে দাও"])
}

/// True when the text chains more than one step, so no single
/// built-in command can honestly run it. Anchored payload commands
/// stay built-in: their text after লেখো:/type: (or in a reminder
/// label / clipboard payload) is literal, not extra steps.
fn is_multi_step(original: &str, t: &str) -> bool {
    if type_payload(original).is_some()
        || timer_context(t)
        || contains_any(t, &["clipboard", "ক্লিপবোর্ড"])
    {
        return false;
    }
    let toks = tokens(t);
    if toks.len() < 3 {
        return false;
    }
    let sequence_at = toks.iter().position(|tok| is_sequence_token(tok));
    let has_write = toks.iter().any(|tok| is_write_token(tok));
    let has_save = toks.iter().any(|tok| is_save_token(tok));
    let has_story = toks.iter().any(|tok| is_story_token(tok));
    let app_at = app_token_index(&toks);
    let open_verb = has_open_verb(t, &toks);
    let context = app_at.is_some() || open_verb;

    // A plain file search keeps its query even if the query happens
    // to contain a story/write word, unless an app/open step is
    // chained in front of it.
    if !context
        && sequence_at.is_none()
        && contains_any(t, &["খোঁজো", "খুঁজো", "সার্চ", "search", "find"])
    {
        return false;
    }

    // "open notepad then write ...", "chrome খোলো তারপর screenshot নাও":
    // a sequence marker with real content on both sides, or chained
    // onto an open/app step.
    if let Some(i) = sequence_at {
        if (i > 0 && i + 1 < toks.len() && toks.len() >= 4) || context {
            return true;
        }
    }
    // "notepad write assalamu alaikum", "in notepad write a short
    // story", "write a story", "Notepad খুলে ... লিখে ... save করো".
    if has_write && (context || has_story || has_save) {
        return true;
    }
    // Save chained onto an app/place/open/write/story step. A lone
    // "Save button-এ click করো" has none of those and stays a click.
    if has_save && (context || has_write || has_story) {
        return true;
    }
    if has_story && (open_verb || has_write || has_save) {
        return true;
    }
    // App name followed by extra action words: "notepad story time".
    if let Some(i) = app_at {
        if toks[i + 1..].iter().any(|tok| is_action_token(tok)) {
            return true;
        }
    }
    // খুলে as "having opened, ...": "chrome খুলে youtube দেখাও".
    // "chrome খুলে দাও" is a single open and stays built-in.
    if let Some(i) = toks.iter().position(|tok| *tok == "খুলে") {
        let single_open = toks.get(i + 1).is_some_and(|next| *next == "দাও");
        if !single_open && (context || has_write || has_save || has_story || toks.len() >= 4) {
            return true;
        }
    }
    false
}

/// An AI plan step whose app "name" is really a whole instruction
/// ("notepad write assalamu alaikum"). The dispatcher rejects these
/// so the brain/planner splits the goal into real steps instead of
/// trying to open a phrase-named app.
pub fn app_name_looks_like_instruction(name: &str) -> bool {
    let normalized = normalize(name);
    let toks = tokens(&normalized);
    toks.len() >= 3
        && toks.iter().any(|tok| {
            is_sequence_token(tok) || is_write_token(tok) || is_save_token(tok)
                || is_story_token(tok)
        })
}

fn is_unlock_ask(t: &str) -> bool {
    if contains_any(t, &["unlock", "আনলক"])
        || tokens(t).iter().any(|tok| {
            !matches!(*tok, "lock" | "clock") && edit_distance(tok, "unlock") <= 1
        })
    {
        return true;
    }
    if (has_token(t, "লক") || has_token(t, "লকটা") || has_token(t, "lock"))
        && contains_any(t, &["খোলো", "খুলে দাও"])
    {
        return true;
    }
    matches!(t, "খুলে দাও" | "খোলো")
}

/// Closest example commands for an unrecognized text. Always 2-3.
pub fn suggest(raw_text: &str) -> Vec<String> {
    let text = normalize(raw_text);
    let toks = tokens(&text);
    let candidates: &[(&[&str], &str)] = &[
        (&["খোলো", "চালু", "open", "chrome", "notepad"], "chrome খোলো"),
        (&["বন্ধ", "close"], "chrome বন্ধ করো"),
        (&["স্ক্রিনশট", "screenshot", "ছবি"], "স্ক্রিনশট নাও"),
        (&["শব্দ", "আওয়াজ", "volume", "mute"], "শব্দ বাড়াও"),
        (&["খোঁজো", "খুঁজে", "search", "ফাইল"], "report.pdf খোঁজো"),
        (&["ব্যাটারি", "battery", "অবস্থা", "status"], "ব্যাটারি কত"),
        (&["lock", "লক", "unlock", "আনলক"], "PC lock করো"),
        (&["sleep", "ঘুম"], "sleep দাও"),
        (&["clipboard", "ক্লিপবোর্ড"], "clipboard দেখাও"),
        (&["ফোল্ডার", "folder", "downloads"], "downloads ফোল্ডার খোলো"),
        (&["scroll", "নিচে", "উপরে"], "নিচে scroll করো"),
        (&["click", "ক্লিক", "button"], "Save button-এ click করো"),
        (&["enter", "চাপো", "key"], "Enter চাপো"),
        (&["লেখো", "type", "টাইপ"], "লেখো: Hello"),
        (&["recycle", "রিসাইকেল"], "Recycle Bin খোলো"),
        (&["brightness", "ব্রাইটনেস"], "brightness বাড়াও"),
        (&["wifi", "ওয়াইফাই"], "wifi status"),
        (&["dark", "ডার্ক"], "dark mode চালু করো"),
        (&["restart", "রিস্টার্ট"], "PC restart করো"),
        (&["disk", "ডিস্ক", "জায়গা"], "disk-এ কত জায়গা খালি"),
        (&["timer", "টাইমার", "reminder", "মনে"], "১০ মিনিটের timer দাও"),
        (&["tab", "ট্যাব"], "next tab"),
        (&["zoom", "জুম"], "zoom in"),
        (&["undo", "ফেরত"], "undo"),
    ];
    let keyword_score = |keyword: &str| -> i32 {
        if toks.iter().any(|tok| *tok == keyword || tok.starts_with(keyword)) {
            return 2;
        }
        if keyword.chars().count() >= 5
            && toks.iter().any(|tok| edit_distance(tok, keyword) <= 2)
        {
            return 1;
        }
        0
    };
    let mut scored: Vec<(&str, i32)> = candidates
        .iter()
        .map(|(kws, ex)| (*ex, kws.iter().map(|k| keyword_score(k)).sum::<i32>()))
        .filter(|(_, s)| *s > 0)
        .collect();
    // Stable sort by score desc, preserving candidate order (LINQ
    // OrderByDescending is stable).
    scored.sort_by(|a, b| b.1.cmp(&a.1));
    let mut out: Vec<String> = scored.iter().take(3).map(|(ex, _)| ex.to_string()).collect();
    for fallback in ["chrome খোলো", "স্ক্রিনশট নাও", "শব্দ বাড়াও"] {
        if out.len() >= 3 {
            break;
        }
        if !out.iter().any(|x| x == fallback) {
            out.push(fallback.to_string());
        }
    }
    out
}

fn extract_payload(original: &str, normalized: &str, keywords: &[&str]) -> String {
    if let Some(idx) = original.find([':', '：']) {
        let colon_len = original[idx..].chars().next().map_or(1, |c| c.len_utf8());
        if idx + colon_len < original.len() {
            return strip_quotes(original[idx + colon_len..].trim()).to_string();
        }
    }
    if let Some(q) = quoted(original) {
        return q;
    }
    let kept: Vec<&str> = normalized
        .split(' ')
        .filter(|tok| !tok.is_empty())
        .filter(|tok| {
            !keywords.contains(tok)
                && !matches!(*tok, "এ" | "-এ" | "তে")
                && !tok.starts_with("clipboard")
                && !tok.starts_with("ক্লিপবোর্ড")
        })
        .collect();
    kept.join(" ").trim().to_string()
}

fn quoted(s: &str) -> Option<String> {
    // C# regex: ["“](.+)["”] greedy, singleline.
    let start = s.find(['"', '“'])?;
    let start_len = s[start..].chars().next()?.len_utf8();
    let rest = &s[start + start_len..];
    let end = rest.rfind(['"', '”'])?;
    if end == 0 {
        return None;
    }
    Some(rest[..end].to_string())
}

/// Anchored type prefixes; payload keeps original case, quotes stripped.
/// Mirrors the C# regex alternation order.
fn type_payload(original: &str) -> Option<String> {
    // (prefix words as lowercase pattern, needs word boundary after)
    const PREFIXES: &[&[&str]] = &[
        &["type", "করো"], &["type", "করে", "দাও"], &["type"],
        &["টাইপ", "করো"], &["টাইপ", "কর"], &["টাইপ", "করে", "দাও"],
        &["লেখো"], &["লিখো"], &["লিখে", "দাও"], &["লিখে", "ফেলো"],
        &["lekho"], &["likho"], &["likhe", "dao"],
    ];
    let lower = original.to_lowercase();
    for prefix in PREFIXES {
        // Build the span the prefix occupies in `original`: words joined
        // by whitespace. ASCII case-insensitive; Bangla has no case.
        let mut pos = 0usize; // byte pos in lower (same layout for our inputs)
        let mut ok = true;
        for (i, word) in prefix.iter().enumerate() {
            if i > 0 {
                let ws: usize = lower[pos..].chars().take_while(|c| c.is_whitespace())
                    .map(|c| c.len_utf8()).sum();
                if ws == 0 { ok = false; break; }
                pos += ws;
            }
            if lower[pos..].starts_with(word) {
                pos += word.len();
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        // \s*[:：]?\s*(.+)$
        let mut rest = &original[pos.min(original.len())..];
        rest = rest.trim_start();
        if let Some(stripped) = rest.strip_prefix([':', '：']) {
            rest = stripped.trim_start();
        }
        if rest.is_empty() {
            return None;
        }
        return Some(strip_quotes(rest.trim()).to_string());
    }
    None
}

pub fn normalize(s: &str) -> String {
    let lowered = fold_letters(s);
    let no_punct: String = lowered
        .chars()
        .map(|c| if ",!?।;\"“”‘’()[]{}".contains(c) { ' ' } else { c })
        .collect();
    let collapsed = no_punct.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_end_matches(['.', '!', '?', '।', ',']);
    trimmed
        .split(' ')
        .filter(|t| !t.is_empty())
        .map(|t| {
            let t = token_variant(t).unwrap_or(t);
            noun_with_ending(t).map_or_else(|| t.to_string(), |(noun, _)| noun)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn tokens(text: &str) -> Vec<&str> {
    text.split(' ').filter(|t| !t.is_empty()).collect()
}

fn has_token(text: &str, token: &str) -> bool {
    tokens(text).contains(&token)
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| text.contains(n))
}

fn has_fuzzy_token(text: &str, keyword: &str, max_distance: usize) -> bool {
    tokens(text).iter().any(|t| {
        t.chars().count() + max_distance >= keyword.chars().count()
            && edit_distance(t, keyword) <= max_distance
    })
}

/// Levenshtein with the v1 cap: length difference > 2 returns 3.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > 2 {
        return 3;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut curr = vec![0usize; b.len() + 1];
        curr[0] = i;
        for j in 1..=b.len() {
            curr[j] = (prev[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev[j - 1] + if a[i - 1] == b[j - 1] { 0 } else { 1 });
        }
        prev = curr;
    }
    prev[b.len()]
}

fn remove_words(text: &str, words: &[&str]) -> String {
    let mut sorted: Vec<&str> = words.to_vec();
    sorted.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    let mut result = text.to_string();
    for word in sorted {
        if word.contains(' ') {
            result = result.replace(word, " ");
        } else {
            result = result
                .split(' ')
                .filter(|tok| !tok.is_empty() && *tok != word)
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_name(s: &str) -> String {
    remove_words(s, FILLER_WORDS)
        .trim_matches([' ', '-', ':', '।'])
        .to_string()
}

pub(crate) fn strip_quotes(s: &str) -> &str {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() >= 2
        && ((chars[0] == '"' && chars[chars.len() - 1] == '"')
            || (chars[0] == '“' && chars[chars.len() - 1] == '”'))
    {
        let start = chars[0].len_utf8();
        let end = s.len() - chars[chars.len() - 1].len_utf8();
        &s[start..end]
    } else {
        s
    }
}

/// `\block\b`: "lock" with non-word neighbours (so "clock"/"unlock"
/// never lock). Word char = alphanumeric or underscore (Unicode).
fn word_boundary_contains(text: &str, word: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = text[start..].find(word) {
        let idx = start + idx;
        let before_ok = text[..idx].chars().next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after_ok = text[idx + word.len()..].chars().next()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        if before_ok && after_ok {
            return true;
        }
        start = idx + word.len();
    }
    false
}

/// `(^|\s)লক(\s|$|টা|টি)` so "ব্লক" does not match.
fn lok_token(text: &str) -> bool {
    for tok in tokens(text) {
        if tok == "লক" || tok == "লকটা" || tok == "লকটি" {
            return true;
        }
    }
    false
}

pub(crate) fn find_url(t: &str) -> Option<String> {
    const TLDS: &[&str] = &["com", "net", "org", "io", "me", "dev", "app", "bd", "co.bd"];
    for tok in tokens(t) {
        // Match may start mid-token in C# regex; find earliest pattern.
        let mut best: Option<usize> = None;
        for pat in ["https://", "http://", "www."] {
            if let Some(i) = tok.find(pat) {
                best = Some(best.map_or(i, |b| b.min(i)));
            }
        }
        if let Some(i) = best {
            let url = tok[i..].trim_end_matches(['.', ',']);
            if !url.is_empty() {
                return Some(url.to_string());
            }
        }
        // domain.tld
        if let Some(dot) = tok.find('.') {
            let host = &tok[..dot];
            let rest = &tok[dot + 1..];
            if !host.is_empty()
                && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && TLDS.iter().any(|tld| {
                    rest == *tld
                        || rest.starts_with(&format!("{tld}/"))
                        || rest.starts_with(&format!("{tld}."))
                        || rest.starts_with(&format!("{tld}:"))
                })
            {
                return Some(tok.trim_end_matches(['.', ',']).to_string());
            }
        }
    }
    None
}
