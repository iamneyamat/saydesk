//! v2 housekeeping parser cases: Bangla / Banglish / English variants.

use agent_core::parser::parse;

fn check(text: &str, command: &str, key: Option<(&str, &str)>) {
    let parsed = parse(text).unwrap_or_else(|| panic!("{text:?} did not parse"));
    assert_eq!(parsed.command, command, "{text:?}");
    if let Some((k, v)) = key {
        let actual = parsed.params.get(k).map(|x| match x {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        });
        assert_eq!(actual.as_deref(), Some(v), "{text:?} param {k}");
    }
}

#[test]
fn housekeeping_variants() {
    // Recycle Bin clear (destructive, gated) + open
    check("Recycle Bin clear করো", "empty_recycle_bin", None);
    check("recycle bin empty করো", "empty_recycle_bin", None);
    check("রিসাইকেল বিন খালি করো", "empty_recycle_bin", None);
    check("Recycle Bin খোলো", "open_folder", Some(("path", "recycle bin")));
    check("open recycle bin", "open_folder", Some(("path", "recycle bin")));
    // Known folders
    check("downloads খোলো", "open_folder", Some(("path", "downloads")));
    check("documents ফোল্ডার খোলো", "open_folder", Some(("path", "documents")));
    check("desktop খোলো", "open_folder", Some(("path", "desktop")));
    // Disk / battery
    check("disk-এ কত জায়গা খালি", "disk_space", None);
    check("কত জায়গা খালি আছে", "disk_space", None);
    check("battery কত", "battery_status", None);
    check("ব্যাটারি কত পারসেন্ট", "battery_status", None);
    // Restart / shutdown (gated)
    check("PC restart করো", "restart_pc", None);
    check("পিসি রিস্টার্ট করো", "restart_pc", None);
    check("restart", "restart_pc", None);
    check("PC shutdown করো", "shutdown_pc", None);
    check("পিসি বন্ধ করো", "shutdown_pc", None);
    // Show desktop / task manager / settings
    check("সব minimize করো", "show_desktop", None);
    check("show desktop", "show_desktop", None);
    check("ডেস্কটপ দেখাও", "show_desktop", None);
    check("task manager খোলো", "open_task_manager", None);
    check("টাস্ক ম্যানেজার খোলো", "open_task_manager", None);
    check("settings খোলো", "open_settings", None);
    check("সেটিংস খোলো", "open_settings", None);
    // Brightness
    check("brightness বাড়াও", "brightness", Some(("action", "up")));
    check("ব্রাইটনেস কমাও", "brightness", Some(("action", "down")));
    check("brightness 70", "brightness", Some(("action", "set")));
    check("brightness কত", "brightness", Some(("action", "get")));
    // Media
    check("গান চালাও", "media_control", Some(("action", "play_pause")));
    check("play pause করো", "media_control", Some(("action", "play_pause")));
    check("পরের গান", "media_control", Some(("action", "next")));
    check("next song", "media_control", Some(("action", "next")));
    check("আগের গান", "media_control", Some(("action", "previous")));
    // Create folder
    check("folder বানাও: Reports", "create_folder", Some(("name", "Reports")));
    check("create folder Reports", "create_folder", Some(("name", "Reports")));
    check("নতুন ফোল্ডার বানাও ছবি", "create_folder", None);
    check("file বানাও: notes.txt", "create_file", Some(("name", "notes.txt")));
    check("create file Todo.md", "create_file", Some(("name", "Todo.md")));
    check("notes.txt নামে একটা ফাইল বানাও", "create_file", Some(("name", "notes.txt")));
    // Empty temp (gated)
    check("temp files clear করো", "empty_temp_files", None);
    check("টেম্প ফাইল মুছে দাও", "empty_temp_files", None);
    // Wi-Fi
    check("wifi status", "wifi_status", None);
    check("ওয়াইফাই কেমন আছে", "wifi_status", None);
    check("wifi বন্ধ করো", "wifi_control", Some(("action", "off")));
    check("wifi চালু করো", "wifi_control", Some(("action", "on")));
    // Dark mode
    check("dark mode চালু করো", "dark_mode", Some(("action", "on")));
    check("ডার্ক মোড বন্ধ করো", "dark_mode", Some(("action", "off")));
    check("dark mode toggle করো", "dark_mode", Some(("action", "toggle")));
    // Zip / rename: explicit path only
    check("zip করো report.pdf", "zip_path", Some(("path", "report.pdf")));
    check("rename report.pdf to final.pdf", "rename_path", Some(("path", "report.pdf")));
    check("rename report.pdf to final.pdf", "rename_path", Some(("newName", "final.pdf")));
}

#[test]
fn housekeeping_no_false_positives() {
    // App restart is not PC restart.
    assert_ne!(parse("chrome restart করো").map(|p| p.command), Some("restart_pc".into()));
    // Zip without explicit path does not guess.
    assert_ne!(parse("zip করো").map(|p| p.command), Some("zip_path".into()));
    // Plain battery ask stays system_info (v1 cases).
    check("ব্যাটারি কত", "system_info", None);
}
