//! What a professional knows about a program or a kind of work: which way
//! works, the exact commands, what goes wrong. The AI gets the fitting
//! guide before its first step, or takes it when it needs it. The user
//! can add guides: `skills\<name>\SKILL.md` next to the settings, in the
//! usual form (`name:` and `description:` between two `---`).

use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub name: String,
    pub about: String,
    /// Words of the user that call for it.
    words: Vec<String>,
    /// The user wrote it; its words alone call for it.
    own: bool,
    pub text: String,
}

/// Beginnings of words that say something is to be made or changed.
/// "Play a video" and "open Photoshop" need no guide and no long thinking.
const MAKING: &[&str] = &[
    "make", "create", "creat", "build", "design", "edit", "cut", "trim", "crop", "remov", "add", "chang", "fix", "improv", "clean",
    "animat", "render", "color", "colour", "grad", "retouch", "draw", "convert", "combin", "join", "merg", "export", "cinematic", "intro",
    "bana", "bani", "kato", "kete", "kat", "shaja", "saja", "thik", "bodl", "toiri", "nois",
    "বানা", "বানি", "এডিট", "সম্পাদ", "কাট", "কেটে", "কাটো", "সরা", "সরি", "মুছ", "যোগ", "বসা", "বসি", "বদল", "বদলা", "পাল্ট", "ঠিক", "সাজ",
    "সুন্দর", "রেন্ডার", "অ্যানিমে", "এনিমে", "রং", "রঙ", "কালার", "তৈরি", "ডিজাইন", "আঁক", "জোড়", "পরিষ্কার", "নয়েজ", "সিনেমাটিক", "ইন্ট্রো",
];

const OURS: &[&str] = &[
    include_str!("../guides/design.md"),
    include_str!("../guides/photoshop.md"),
    include_str!("../guides/illustrator.md"),
    include_str!("../guides/premiere.md"),
    include_str!("../guides/after-effects.md"),
    include_str!("../guides/blender.md"),
    include_str!("../guides/effectcraft.md"),
    include_str!("../guides/davinci.md"),
    include_str!("../guides/affinity.md"),
    include_str!("../guides/film.md"),
];

pub fn all() -> Vec<Guide> {
    let mut guides = users(&crate::config::app_data_dir().join("skills"));
    for ours in OURS.iter().filter_map(|t| read(t, "")) {
        if !guides.iter().any(|g| g.name == ours.name) {
            guides.push(ours);
        }
    }
    guides
}

fn users(folder: &Path) -> Vec<Guide> {
    let mut folders: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    folders.sort();
    folders.iter().take(40).filter_map(|f| {
        let name = f.file_name()?.to_str()?;
        read(&std::fs::read_to_string(f.join("SKILL.md")).ok()?, name)
    }).collect()
}

fn read(text: &str, folder: &str) -> Option<Guide> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (head, body) = text.strip_prefix("---\n")?.split_once("\n---")?;
    let value = |key: &str| head.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim().trim_matches('"').to_string());
    let name = value("name:").filter(|n| !n.is_empty()).unwrap_or_else(|| folder.to_string());
    let mut words: Vec<String> = value("words:").unwrap_or_default().split(',')
        .map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect();
    words.push(name.to_lowercase().replace('-', " "));
    Some(Guide {
        about: value("description:").unwrap_or_default().chars().take(200).collect(),
        text: body.trim_start_matches('-').trim().chars().take(9_000).collect(),
        name, words, own: !folder.is_empty(),
    })
}

pub fn find(name: &str) -> Option<Guide> {
    let plain = |t: &str| t.to_lowercase().replace([' ', '-', '_'], "");
    all().into_iter().find(|g| plain(&g.name) == plain(name))
}

/// Single words with one space around each. A file's address is left
/// out: "make" in the name of a folder is no wish.
fn plain_words(goal: &str) -> String {
    format!(" {} ", goal.to_lowercase().split_whitespace().filter(|w| !w.contains(['\\', '/'])).collect::<Vec<_>>().join(" ")
        .chars().map(|c| if c.is_alphanumeric() || ('\u{980}'..='\u{9ff}').contains(&c) { c } else { ' ' })
        .collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Is something to be made or changed, not only opened or played?
pub fn is_making(goal: &str) -> bool {
    let goal = plain_words(goal);
    MAKING.iter().any(|w| goal.contains(&format!(" {w}")))
}

/// The guides this job will need, the user's own first.
pub fn for_goal(goal: &str) -> Vec<Guide> {
    // Whole words: "ae" is After Effects, but not in "aeroplane".
    // A Bangla word may carry an ending ("ফটোশপে").
    let making = is_making(goal);
    let goal = plain_words(goal);
    all().into_iter().filter(|g| g.own || making).filter(|g| g.words.iter().any(|w| match w.is_ascii() {
        true => goal.contains(&format!(" {w} ")),
        false => goal.contains(&format!(" {w}")),
    })).take(3).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_guide_of_ours_is_whole() {
        let ours: Vec<Guide> = OURS.iter().map(|t| read(t, "").expect("a guide without a head")).collect();
        for g in &ours {
            assert!(!g.name.is_empty() && !g.about.is_empty() && g.text.len() > 200, "{}", g.name);
            assert!(g.text.chars().count() < 9_000, "{} is cut off", g.name);
        }
    }

    #[test]
    fn the_words_of_the_user_bring_the_guide() {
        let names = |goal: &str| for_goal(goal).into_iter().map(|g| g.name).collect::<Vec<_>>();
        assert_eq!(names("ফটোশপে একটা ব্যানার বানাও")[..2], ["design", "photoshop"]);
        assert!(names("C:/a/chair.mp4 এই ভিডিওর নয়েজ সরাও").contains(&"film".to_string()));
        assert!(names("make this in After Effects").contains(&"after-effects".to_string()));
        assert!(names("Blender diye ekta cup banao").contains(&"blender".to_string()));
        assert!(names("আমার ভিডিওটা এডিট করো").contains(&"film".to_string()));
        assert!(names("open chrome and search for aeroplanes").is_empty());
        assert!(names("notepad e likho hello").is_empty());
        for quick in ["ইউটিউবে একটা ভিডিও চালাও", "open photoshop", "ফটোশপ খোলো", "play the last video"] {
            assert!(names(quick).is_empty(), "{quick}");
        }
    }

    #[test]
    fn a_guide_of_the_user_is_found_by_its_folder() {
        let dir = std::env::temp_dir().join(format!("saydesk-guides-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("my-logo")).unwrap();
        std::fs::write(dir.join("my-logo/SKILL.md"), "---\r\ndescription: \"How my logo is used\"\r\n---\r\nAlways blue.").unwrap();
        let found = users(&dir);
        assert_eq!((found[0].name.as_str(), found[0].about.as_str(), found[0].text.as_str()), ("my-logo", "How my logo is used", "Always blue."));
        let _ = std::fs::remove_dir_all(dir);
    }
}
