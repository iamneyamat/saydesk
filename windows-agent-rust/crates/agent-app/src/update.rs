//! Is there a newer SayDesk? Looks at the project's public release page
//! once a day and only tells; downloading and installing stay with the
//! person. Nothing about this PC is sent.

use crate::prefs;
use serde_json::Value;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/iamneyamat/saydesk/releases/latest";
/// Where the person gets it, whatever the answer above contains.
pub const PAGE: &str = "https://github.com/iamneyamat/saydesk/releases/latest";
const ONCE_A_DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub fn wanted() -> bool {
    prefs::load("update-check").as_deref() != Some("off")
}

pub fn set_wanted(on: bool) {
    prefs::save("update-check", if on { "on" } else { "off" });
}

/// Calls `found` with the version number, now and then daily. Runs
/// until the program ends.
pub fn watch(found: impl Fn(String) + Send + 'static) {
    std::thread::spawn(move || {
        // The connections and the window come first.
        std::thread::sleep(Duration::from_secs(20));
        loop {
            if wanted() {
                if let Some(version) = newer() {
                    found(version);
                }
            }
            std::thread::sleep(ONCE_A_DAY);
        }
    });
}

fn newer() -> Option<String> {
    let answer: Value = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build()
        .get(LATEST)
        .set("User-Agent", "SayDesk")
        .set("Accept", "application/vnd.github+json")
        .call()
        .ok()?
        .into_json()
        .ok()?;
    newer_than(env!("CARGO_PKG_VERSION"), answer.get("tag_name")?.as_str()?)
}

/// `tag` as a plain version when it is higher than `mine`.
fn newer_than(mine: &str, tag: &str) -> Option<String> {
    let numbers = |text: &str| -> Option<[u32; 3]> {
        let mut parts = text.split('.').map(|p| p.parse::<u32>().ok());
        let found = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(found)
    };
    let version = tag.trim().trim_start_matches(['v', 'V']);
    (numbers(version)? > numbers(mine)?).then(|| version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_plain_version_is_news() {
        assert_eq!(newer_than("2.4.4", "v2.5.0").as_deref(), Some("2.5.0"));
        assert_eq!(newer_than("2.4.4", "2.4.10").as_deref(), Some("2.4.10"));
        for tag in ["v2.4.4", "v2.4.3", "v1.9.9", "nightly", "v3", "v2.5.0-beta", "v9.9.9.9", ""] {
            assert!(newer_than("2.4.4", tag).is_none(), "{tag}");
        }
    }
}
