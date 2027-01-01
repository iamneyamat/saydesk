//! Which Gemini models to ask, strongest first. Google brings new ones
//! every few weeks, so the names come from the user's own key and not
//! from this program. Until they are known, the built-in names do.

use std::sync::Mutex;
use std::time::Duration;

use super::{GEMINI_FALLBACK_MODEL, GEMINI_PRIMARY_MODEL, GEMINI_THIRD_MODEL};

static KNOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Speed counts more than strength for this user.
pub const FASTEST: &str = "fast";

/// (small, version): "gemini-3.8-flash" is (false, 3, 8).
fn kind_of(name: &str) -> Option<(bool, u32, u32)> {
    let rest = name.strip_prefix("gemini-")?;
    let (version, kind) = rest.split_once('-')?;
    // Pro has no free limit. Trial versions, voices and picture makers
    // carry more words in their name.
    let small = match kind {
        "flash" => false,
        "flash-lite" => true,
        _ => return None,
    };
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    Some((small, major.parse().ok()?, minor.parse().ok()?))
}

/// The two strongest and the newest small one: three different limits,
/// so when one is used up or overloaded the next one answers.
fn pick(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut all: Vec<_> = names.into_iter().filter_map(|n| Some((kind_of(&n)?, n))).collect();
    all.sort_by_key(|((small, major, minor), _)| (*small, std::cmp::Reverse((*major, *minor))));
    all.dedup();
    let strong = all.iter().filter(|(k, _)| !k.0).take(2);
    let small = all.iter().filter(|(k, _)| k.0).take(1);
    strong.chain(small).map(|(_, name)| name.clone()).collect()
}

/// The models to ask, in order.
pub fn in_order() -> Vec<String> {
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut models = if known.is_empty() {
        [GEMINI_FALLBACK_MODEL, GEMINI_THIRD_MODEL, GEMINI_PRIMARY_MODEL].map(String::from).to_vec()
    } else {
        known
    };
    if super::model_choice("gemini").as_deref() == Some(FASTEST) {
        models.sort_by_key(|m| !m.ends_with("-lite"));
    }
    models
}

/// Ask Google which models this key may use.
pub fn look_up(key: &str) -> Result<Vec<String>, String> {
    let resp = super::call_with(1, "Gemini", key, &|_| {}, || {
        super::web()
            .get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=200")
            .set("x-goog-api-key", key)
            .timeout(Duration::from_secs(15))
            .call()
    })?;
    let v: serde_json::Value = resp.into_json().unwrap_or_default();
    let names = v["models"].as_array().into_iter().flatten().filter_map(|m| {
        let writes = m["supportedGenerationMethods"].as_array()?.iter().any(|w| w == "generateContent");
        writes.then(|| m["name"].as_str()?.strip_prefix("models/").map(str::to_string))?
    });
    let picked = pick(names);
    if !picked.is_empty() {
        *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = picked;
    }
    Ok(in_order())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_strong_ones_come_first() {
        let names = [
            "gemini-2.5-flash", "gemini-3.5-flash-lite", "gemini-3.8-flash", "gemini-3.10-flash", "gemini-4-pro",
            "gemini-3.8-flash-tts", "gemini-4-flash-preview", "gemini-3.1-flash-lite", "gemma-4-27b", "embedding-1",
        ];
        assert_eq!(
            pick(names.map(String::from)),
            ["gemini-3.10-flash", "gemini-3.8-flash", "gemini-3.5-flash-lite"]
        );
        assert!(pick(["gemini-pro".to_string()]).is_empty(), "then the built-in names stay");
        assert_eq!(in_order()[0], GEMINI_FALLBACK_MODEL);
    }
}
