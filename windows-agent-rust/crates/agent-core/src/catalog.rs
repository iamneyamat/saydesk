//! Structured command catalog: the 25 v1 commands (same names/params)
//! plus v2 housekeeping, keyboard-shortcut, timer, undo, usage,
//! screen-record, follow-up, demo and file commands (80 in all).
//! Served by `help` and `GET /commands`.
//! Descriptions are English (v2 UI); examples keep the spoken forms.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy)]
pub struct CatalogEntry {
    pub name: &'static str,
    pub description: &'static str,
    pub example: &'static str,
    pub params: &'static str,
    /// Needs phone confirmation before running (permission gate).
    pub gated: bool,
    /// Planner danger flag: a plan containing it needs one confirmation
    /// for the whole plan (in addition to any gate on the command).
    pub dangerous: bool,
}

const fn e(
    name: &'static str,
    description: &'static str,
    example: &'static str,
    params: &'static str,
) -> CatalogEntry {
    CatalogEntry { name, description, example, params, gated: false, dangerous: false }
}
const fn gated(
    name: &'static str,
    description: &'static str,
    example: &'static str,
    params: &'static str,
) -> CatalogEntry {
    CatalogEntry { name, description, example, params, gated: true, dangerous: true }
}
const fn dangerous(
    name: &'static str,
    description: &'static str,
    example: &'static str,
    params: &'static str,
) -> CatalogEntry {
    CatalogEntry { name, description, example, params, gated: false, dangerous: true }
}

pub const CATALOG: &[CatalogEntry] = &[
    // ---- v1 (25) ----
    e("open_app", "Open an app by name", "chrome খোলো / open notepad", "name"),
    e("open_folder", "Open a folder", "downloads ফোল্ডার খোলো", "path (name or full path)"),
    e("search_file", "Search files by name", "report.pdf খোঁজো", "query, maxResults?"),
    e("screenshot", "Take a picture of the screen", "স্ক্রিনশট নাও", "format? jpeg|png, quality?, maxWidth?, monitor? all|primary"),
    e("volume", "Volume up/down/mute", "শব্দ বাড়াও / volume 50", "action up|down|set|mute|unmute|get, level?, amount?"),
    gated("sleep", "Put the PC to sleep", "sleep দাও", "—"),
    gated("lock", "Lock the screen", "PC lock করো", "—"),
    e("unlock_info", "Explain why unlock needs the PC", "PC unlock করো", "—"),
    dangerous("close_app", "Close an app by name", "chrome বন্ধ করো", "name"),
    e("clipboard_set", "Set clipboard text", "clipboard-এ বসাও: Hello", "text"),
    e("clipboard_get", "Read clipboard text", "clipboard দেখাও", "—"),
    e("open_url", "Open a URL in the browser", "youtube খোলো", "url"),
    e("system_info", "Battery, disk, uptime, memory", "ব্যাটারি কত", "—"),
    e("mouse_move", "Move the mouse", "—", "x, y"),
    dangerous("mouse_click", "Click the mouse", "click 500 300", "button? left|right|middle, x?, y?, double?, toX? toY? (drag there)"),
    e("mouse_scroll", "Scroll", "scroll down / বামে scroll করো / মাঝখানে scroll করো", "amount (positive = up/right), axis? vertical|horizontal, at? center"),
    dangerous("vision_click", "Find something on screen by its name or look and click it (asks yes/no first when it deletes, sends or pays)", "Save button-এ click করো", "target, button? left|right|middle, double?"),
    e("click_path", "Go through menus or nested options one after the other and press the last one", "File > Save as > PNG picture", "path (names in order), button? left|right for the last one"),
    e("list_screen", "List what can be pressed or written in now, with numbers and exact names", "স্ক্রিনে কী কী আছে বলো", "about? (words to look for)"),
    e("draw_picture", "Draw a picture made of lines, in Paint, in the open drawing app, or over the screen", "একটা বিড়াল আঁকো / draw a cat in Paint", "what, where? screen|paint|app, svg? (only lines, on a 0-1000 grid)"),
    e("saydesk_off", "Switch SayDesk itself off: it stops everything, closes its windows and waits only to be called", "SayDesk বন্ধ হও / SayDesk stop", "—"),
    e("saydesk_on", "Switch SayDesk on again", "SayDesk চালু হও / open SayDesk", "—"),
    e("type_text", "Type text (Bangla included)", "লেখো: আসসালামু আলাইকুম", "text, into? (the box to click first), enter? true"),
    e("key_press", "Press a key or combo", "—", "keys like ctrl+c, alt+tab, win"),
    e("routine_list", "List automatic routines", "রুটিন তালিকা", "—"),
    e("routine_disable", "Turn a routine off", "routine বন্ধ করো", "target? (app name)"),
    e("routine_enable", "Turn a routine back on", "routine চালু করো", "target? (app name)"),
    e("stop", "Stop the running task", "থামো / stop", "—"),
    e("ping", "Check the agent is alive", "আছো কি", "—"),
    e("help", "List commands", "help", "—"),
    // ---- v2 housekeeping ----
    gated("empty_recycle_bin", "Empty the Recycle Bin (permanent)", "Recycle Bin clear করো", "—"),
    e("disk_space", "Free space on each drive", "disk-এ কত জায়গা খালি", "—"),
    e("battery_status", "Battery percent and charging state", "battery কত", "—"),
    gated("restart_pc", "Restart the PC", "PC restart করো", "—"),
    gated("shutdown_pc", "Shut down the PC", "PC shutdown করো", "—"),
    e("show_desktop", "Minimize all windows / show desktop", "সব minimize করো", "—"),
    e("open_task_manager", "Open Task Manager", "task manager খোলো", "—"),
    e("open_settings", "Open Windows Settings", "settings খোলো", "—"),
    e("brightness", "Screen brightness up/down/set", "brightness বাড়াও", "action up|down|set|get, level?, amount?"),
    e("media_control", "Media play/pause, next, previous", "গান চালাও / পরের গান", "action play_pause|next|previous"),
    e("create_folder", "Create a folder (in home, or at a path)", "folder বানাও: Reports", "name, parent?"),
    e("create_file", "Create a new file, empty or with text, in a folder", "file বানাও: notes.txt", "name, parent?, text?"),
    gated("empty_temp_files", "Delete your own temp files, report size freed", "temp files clear করো", "—"),
    e("wifi_status", "Wi-Fi connection status", "wifi status", "—"),
    dangerous("wifi_control", "Turn Wi-Fi on/off", "wifi বন্ধ করো", "action on|off"),
    e("dark_mode", "Windows dark mode on/off/toggle", "dark mode চালু করো", "action on|off|toggle"),
    gated("zip_path", "Zip a file/folder at an explicit path", "zip করো report.pdf", "path"),
    gated("rename_path", "Rename a file/folder at an explicit path", "rename report.pdf to final.pdf", "path, newName"),
    // ---- timers / reminders (built-in, no provider) ----
    e("timer_set", "Set a timer or reminder that notifies when it finishes", "set a timer for 10 minutes / ১০ মিনিটের timer দাও / remind me in 5 minutes to drink water", "seconds, text? (reminder label)"),
    e("timer_list", "List running timers and reminders", "timer list / কী কী timer আছে", "—"),
    e("timer_cancel", "Cancel a timer (all of them, or one by id)", "cancel timer / timer বন্ধ করো", "id?"),
    // ---- keyboard shortcuts (key combos, no provider) ----
    e("next_tab", "Switch to the next tab", "next tab / পরের tab", "—"),
    e("previous_tab", "Switch to the previous tab", "previous tab / আগের tab", "—"),
    e("new_tab", "Open a new tab", "new tab / নতুন tab খোলো", "—"),
    dangerous("close_tab", "Close the current tab", "close tab / tab বন্ধ করো", "—"),
    e("zoom_in", "Zoom in", "zoom in / zoom বাড়াও", "—"),
    e("zoom_out", "Zoom out", "zoom out / zoom কমাও", "—"),
    e("zoom_reset", "Reset zoom to 100%", "zoom reset", "—"),
    e("bold_selection", "Bold the selected text", "bold করো / make it bold", "—"),
    e("italic_selection", "Italicize the selected text", "italic করো", "—"),
    e("underline_selection", "Underline the selected text", "underline করো", "—"),
    e("select_all", "Select all", "select all / সব select করো", "—"),
    e("copy", "Copy the selection", "copy করো", "—"),
    e("paste", "Paste", "paste করো", "—"),
    e("cut", "Cut the selection", "cut করো", "—"),
    e("redo", "Redo (Ctrl+Y)", "redo করো", "—"),
    e("find_in_page", "Find in the current page/app", "find in page / page-এ খোঁজো", "query?"),
    e("refresh_page", "Refresh the current page", "refresh করো / reload", "—"),
    e("browser_back", "Go back", "go back / আগের page-এ যাও", "—"),
    e("browser_forward", "Go forward", "go forward / পরের page-এ যাও", "—"),
    e("minimize_window", "Minimize the current window", "minimize করো", "—"),
    e("maximize_window", "Maximize the current window", "maximize করো", "—"),
    e("task_view", "Show Task View (all open windows)", "task view / সব window দেখাও", "—"),
    e("screenshot_to_clipboard", "Copy a screenshot of the screen to the clipboard", "screenshot clipboard-এ নাও / copy screenshot", "—"),
    // ---- undo + usage ----
    dangerous("undo_last", "Undo the last reversible SayDesk file action (rename, zip, created folder/file, move); otherwise presses Ctrl+Z in the current app", "undo / আগের কাজটা ফেরত নাও", "—"),
    e("usage_status", "Commands and live sessions used today", "usage / আজ কতবার ব্যবহার হলো", "—"),
    // ---- screen record / follow-up / demo ----
    e("screen_record", "Record the screen to a video file on this PC (needs ffmpeg; max 60 seconds)", "record 5 / ৫ সেকেন্ড record করো / stop recording", "seconds?, action? start|stop"),
    e("repeat_last", "Do the last scroll, volume or zoom again (or the other way)", "আরেকটু / a little more / আবার / less", "direction? more|less"),
    e("demo", "Try a demo: a sample plan is shown, nothing is done and no AI is used", "demo / try demo / demo দেখাও", "—"),
    e("send_file", "Send a file from the PC to your phone", "send the latest pdf to my phone / শেষ ছবিটা ফোনে পাঠাও", "query (name, kind or \"latest\"), path?"),
];

pub fn entry(name: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|c| c.name == name)
}

pub fn is_gated(name: &str) -> bool {
    entry(name).is_some_and(|c| c.gated)
}

pub fn is_dangerous(name: &str) -> bool {
    entry(name).is_some_and(|c| c.dangerous)
}

pub fn to_json() -> Value {
    Value::Array(
        CATALOG
            .iter()
            .map(|c| json!({
                "name": c.name, "description": c.description,
                "example": c.example, "params": c.params,
            }))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_v1_25_plus_housekeeping() {
        // 25 v1 + 17 housekeeping + 3 timer + 23 shortcut
        // + undo_last + usage_status + screen_record
        // + repeat_last + demo + 3 for exact places and pictures.
        assert_eq!(CATALOG.len(), 80);
        for name in ["vision_click", "mouse_scroll", "empty_recycle_bin",
                     "restart_pc", "shutdown_pc", "empty_temp_files",
                     "timer_set", "timer_list", "timer_cancel",
                     "next_tab", "previous_tab", "new_tab", "close_tab",
                     "zoom_in", "zoom_out", "zoom_reset",
                     "bold_selection", "italic_selection", "underline_selection",
                     "select_all", "copy", "paste", "cut", "redo",
                     "find_in_page", "refresh_page", "browser_back",
                     "browser_forward", "minimize_window", "maximize_window",
                     "task_view", "screenshot_to_clipboard",
                     "undo_last", "usage_status", "screen_record", "repeat_last", "demo"] {
            assert!(entry(name).is_some(), "{name} missing");
        }
        assert!(is_gated("empty_recycle_bin"));
        assert!(is_gated("lock") && is_gated("sleep"));
        assert!(!is_gated("open_app"));
        // No duplicate names: the dispatcher and planner key on them.
        let mut names: Vec<&str> = CATALOG.iter().map(|c| c.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CATALOG.len(), "duplicate catalog names");
    }
}
