//! The apps of this PC, and those the user connected to SayDesk.
//!
//! Connecting takes one press and no setup. SayDesk finds out by itself
//! how it can work with an app: with the app's own commands, with
//! scripts, or on the screen like a person. Every app works without
//! being connected too; a connected one comes first when several would
//! do, and the AI and the voice know its name.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::app_launch::compact_key;

/// How SayDesk works with an app, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The app has commands for an AI.
    Inside,
    /// By scripts, with a guide that says how.
    Scripts,
    /// It looks, clicks and types.
    Screen,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PcApp {
    pub name: String,
    /// What Windows calls it in the Start menu.
    #[serde(default)]
    pub id: String,
}

static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

fn file() -> PathBuf {
    FILE.lock().unwrap_or_else(|e| e.into_inner()).clone()
        .unwrap_or_else(|| crate::config::app_data_dir().join("my-apps.json"))
}

/// Programs that take scripts, and for which there is a guide or which
/// Windows can steer itself.
const SCRIPTED: [&str; 17] = [
    "photoshop", "illustrator", "indesign", "premiere", "aftereffects", "mediaencoder", "blender", "davinciresolve", "excel", "word",
    "powerpoint", "outlook", "gimp", "inkscape", "krita", "ffmpeg", "audacity",
];

pub fn way_of(name: &str) -> Way {
    let key = compact_key(name);
    if crate::apps::all().iter().any(|a| compact_key(&a.name) == key) {
        return Way::Inside;
    }
    // "Adobe Photoshop 2026", "Word": as a word of its own, so that
    // WordPad is not Word.
    let words: Vec<String> = name.split_whitespace().map(compact_key).collect();
    let scripted = SCRIPTED.iter().any(|s| (1..=2).any(|n| words.windows(n).any(|w| w.concat() == *s)));
    if scripted { Way::Scripts } else { Way::Screen }
}

/// Entries of the Start menu that are no apps.
fn is_an_app(name: &str, id: &str) -> bool {
    let (name, id) = (name.to_lowercase(), id.to_lowercase());
    let words = ["uninstall", "readme", "read me", "release notes", "documentation", "user guide", "manual", "help", "website", "homepage",
                 "license", "changelog", "on the web", "support center", "faq", "what's new", "report a bug"];
    let ends = [".txt", ".html", ".htm", ".pdf", ".chm", ".url", ".ini", ".rtf", ".md"];
    !name.trim().is_empty()
        && !words.iter().any(|w| name.split(|c: char| !c.is_alphanumeric() && c != '\'').collect::<Vec<_>>().join(" ").contains(w) && name != "get help")
        && !ends.iter().any(|e| id.ends_with(e))
        && !id.starts_with("http")
}

fn tidy(found: Vec<PcApp>) -> Vec<PcApp> {
    let mut apps: Vec<PcApp> = Vec::new();
    for app in found {
        if is_an_app(&app.name, &app.id) && !apps.iter().any(|a| a.name.eq_ignore_ascii_case(&app.name)) {
            apps.push(app);
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Every app in the Start menu. Takes a second or two.
pub fn installed() -> Vec<PcApp> {
    #[cfg(windows)]
    let found = crate::platform_windows::all_start_apps().into_iter().map(|a| PcApp { name: a.name, id: a.app_id }).collect();
    #[cfg(not(windows))]
    let found = Vec::new();
    let mut apps = tidy(found);
    // Those found by themselves are apps too, also without an entry.
    for inside in crate::apps::all() {
        if !apps.iter().any(|a| compact_key(&a.name) == compact_key(&inside.name)) {
            apps.push(PcApp { name: inside.name, id: String::new() });
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// The apps the user connected.
pub fn connected() -> Vec<PcApp> {
    std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn connect(app: &PcApp, on: bool) -> Result<(), String> {
    let mut apps = connected();
    apps.retain(|a| !a.name.eq_ignore_ascii_case(&app.name));
    if on {
        apps.push(app.clone());
    }
    let file = file();
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let text = serde_json::to_string_pretty(&apps).unwrap_or_default();
    std::fs::write(file, text).map_err(|e| format!("It could not be saved: {e}"))
}

/// For the AI. Empty when nothing is connected.
pub fn told() -> String {
    told_of(&connected())
}

fn told_of(apps: &[PcApp]) -> String {
    if apps.is_empty() {
        return String::new();
    }
    let list: Vec<String> = apps.iter().take(40).map(|a| {
        let way = match way_of(&a.name) {
            Way::Inside => "its own commands (action app)",
            Way::Scripts => "scripts first (action run), then the screen",
            Way::Screen => "the screen",
        };
        format!("{}: {way}", a.name.replace(['\n', '"', '{', '}'], " "))
    }).collect();
    format!(
        "THE USER'S OWN APPS, connected to you: {}. Open them by these names. When a job could be done in several apps and the \
         user names none, take one of these.",
        list.join("; ")
    )
}

/// Only the names, for the voice: it hears them better then.
pub fn names() -> String {
    connected().into_iter().take(40).map(|a| a.name).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, id: &str) -> PcApp {
        PcApp { name: name.into(), id: id.into() }
    }

    #[test]
    fn only_apps_are_listed_and_each_once() {
        let found = vec![
            app("Spotify", "Spotify.Spotify_zpdnekdrzrea0!Spotify"),
            app("7-Zip Help", "{6D80}\\7-Zip\\7-zip.chm"),
            app("Uninstall Git", "{6D80}\\Git\\unins000.exe"),
            app("Google Chrome", "Chrome"),
            app("google chrome", "Chrome.2"),
            app("Git Release Notes", "{6D80}\\Git\\ReleaseNotes.html"),
            app("VLC media player - reset", "vlc.exe"),
            app("Get Help", "Microsoft.GetHelp_8wekyb3d8bbwe!App"),
            app("Node.js website", "https://nodejs.org/"),
            app("Excel", "Microsoft.Office.EXCEL.EXE.15"),
        ];
        let names: Vec<String> = tidy(found).into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Excel", "Get Help", "Google Chrome", "Spotify", "VLC media player - reset"]);
    }

    #[test]
    fn the_way_fits_the_app() {
        for name in ["Adobe Photoshop 2026", "Adobe After Effects 2026", "Blender 5.0", "Word", "DaVinci Resolve", "Adobe Premiere Pro 2026"] {
            assert_eq!(way_of(name), Way::Scripts, "{name}");
        }
        for name in ["WordPad", "Spotify", "Messenger", "Wordle"] {
            assert_eq!(way_of(name), Way::Screen, "{name}");
        }
    }

    #[test]
    fn connecting_is_remembered_and_the_ai_is_told() {
        let dir = std::env::temp_dir().join(format!("saydesk-my-apps-{}", std::process::id()));
        *FILE.lock().unwrap() = Some(dir.join("my-apps.json"));
        assert!(connected().is_empty() && told().is_empty());
        connect(&app("Spotify", "x"), true).unwrap();
        connect(&app("Blender 5.0", "y"), true).unwrap();
        connect(&app("SPOTIFY", "x"), true).unwrap();
        assert_eq!(names(), "Blender 5.0, SPOTIFY", "never twice");
        let told = told();
        assert!(told.contains("Blender 5.0: scripts first") && told.contains("SPOTIFY: the screen"), "{told}");
        connect(&app("spotify", ""), false).unwrap();
        assert_eq!(names(), "Blender 5.0");
        *FILE.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(dir);
    }
}
