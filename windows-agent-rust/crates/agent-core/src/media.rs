//! Pictures for a design: drawings (SVG) and photos that may be used and
//! changed, also for business. Searched in two free collections,
//! Iconify and Openverse; only the word that is looked for goes out.

use serde_json::Value;
use std::path::Path;
use std::time::Duration;

const LARGEST: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
struct Found {
    title: String,
    url: String,
    license: String,
    credit: String,
}

fn get(url: &str) -> Result<ureq::Response, String> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().timeout(Duration::from_secs(25)).user_agent("SayDesk").build())
        .get(url).call().map_err(|e| match e {
            ureq::Error::Status(429, _) => "The picture collection is busy, try again in a minute.".into(),
            ureq::Error::Status(code, _) => format!("The picture collection answered {code}."),
            _ => "The picture collection cannot be reached.".to_string(),
        })
}

fn ask(url: &str) -> Result<Value, String> {
    get(url)?.into_json().map_err(|e| e.to_string())
}

fn in_address(text: &str) -> String {
    text.bytes().map(|b| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// The collections whose drawings look best in a design.
const BEST: [&str; 5] = ["fluent-emoji-flat", "noto", "streamline-plump-color", "twemoji", "openmoji"];

/// One of every set, so that there is a choice of styles and not one
/// drawing in five sizes; the name that fits best, the best sets first.
fn from_iconify(answer: &Value, what: &str) -> Vec<Found> {
    let word = what.trim().to_lowercase().replace(' ', "-");
    let mut found: Vec<((usize, usize), String, Found)> = answer["icons"].as_array().into_iter().flatten().filter_map(|icon| {
        let (set, name) = icon.as_str()?.split_once(':')?;
        let about = &answer["collections"][set];
        let license = about["license"]["title"].as_str()?.to_string();
        let maker = about["author"]["name"].as_str().unwrap_or(set);
        let fits = if name == word { 0 } else { 1 + name.len() };
        let rank = BEST.iter().position(|b| *b == set).unwrap_or(BEST.len());
        Some(((fits, rank), set.to_string(), Found {
            title: name.replace('-', " "),
            url: format!("https://api.iconify.design/{set}/{name}.svg?height=512"),
            credit: format!("{name} from {} by {maker}, {license}", about["name"].as_str().unwrap_or(set)),
            license,
        }))
    }).collect();
    found.sort_by_key(|(rank, ..)| *rank);
    let mut sets = std::collections::HashSet::new();
    found.retain(|(_, set, _)| sets.insert(set.clone()));
    found.into_iter().map(|(.., f)| f).collect()
}

fn from_openverse(answer: &Value) -> Vec<Found> {
    answer["results"].as_array().into_iter().flatten().filter(|r| r["mature"] != true).filter_map(|r| {
        Some(Found {
            title: r["title"].as_str().unwrap_or("").chars().take(60).collect(),
            url: r["url"].as_str().filter(|u| u.starts_with("https://"))?.to_string(),
            license: format!("{} {}", r["license"].as_str()?, r["license_version"].as_str().unwrap_or("")).trim().to_string(),
            credit: r["attribution"].as_str().unwrap_or("").to_string(),
        })
    }).collect()
}

/// Looks for it, saves the best into `assets` and answers where they are
/// and under which licence.
/// With a picture of all of them, in rows of four.
pub fn find(what: &str, kind: &str, folder: &Path) -> Result<(String, Option<crate::platform::Capture>), String> {
    let word = in_address(what.trim());
    let openverse = |more: &str| ask(&format!(
        "https://api.openverse.org/v1/images/?q={word}&license_type=commercial,modification&page_size=8{more}"
    )).map(|a| from_openverse(&a));
    let photo = kind == "photo";
    let (found, trouble) = if photo {
        match openverse("&category=photograph") {
            Ok(found) => (found.into_iter().take(6).collect::<Vec<_>>(), None),
            Err(e) => (Vec::new(), Some(e)),
        }
    } else {
        // Asked for apart: among all of them the coloured ones are lost.
        let icons = |more: &str| ask(&format!("https://api.iconify.design/search?query={word}{more}&limit=64")).map(|a| from_iconify(&a, what));
        let (coloured, plain, drawings) = std::thread::scope(|s| {
            let coloured = s.spawn(|| icons("%20palette%3Dtrue"));
            let plain = s.spawn(|| icons("%20palette%3Dfalse"));
            let drawings = openverse("&extension=svg");
            let none = |_| Err("It did not work.".into());
            (coloured.join().unwrap_or_else(none), plain.join().unwrap_or_else(none), drawings)
        });
        let trouble = [&coloured, &plain, &drawings].iter().find_map(|r| r.as_ref().err().cloned());
        let coloured: Vec<_> = coloured.unwrap_or_default().into_iter().take(5).collect();
        let few = if coloured.is_empty() { 4 } else { 1 };
        (coloured.into_iter().chain(plain.unwrap_or_default().into_iter().take(few))
            .chain(drawings.unwrap_or_default().into_iter().take(2)).collect(), trouble)
    };
    if found.is_empty() {
        return Err(trouble.unwrap_or_else(|| format!("Nothing free was found for \"{what}\". Try one simple English word.")));
    }
    let place = folder.join("assets");
    std::fs::create_dir_all(&place).map_err(|e| e.to_string())?;
    let stem: String = what.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(30).collect();
    let saved: Vec<Option<(std::path::PathBuf, &Found)>> = std::thread::scope(|s| {
        let jobs: Vec<_> = found.iter().enumerate().map(|(at, f)| {
            let (place, stem) = (&place, &stem);
            s.spawn(move || save(f, place, &format!("{stem}-{}", at + 1)).map(|p| (p, f)))
        }).collect();
        jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
    });
    let saved: Vec<_> = saved.into_iter().flatten().collect();
    if saved.is_empty() {
        return Err("The pictures were found but could not be downloaded.".into());
    }
    // One look at all of them, and every drawing also as a PNG without a
    // ground, since most programs take no SVG.
    let files: Vec<std::path::PathBuf> = saved.iter().map(|(p, _)| p.clone()).collect();
    let cell = if photo { 400 } else { 1_000 };
    let sheet = crate::workshop::sheet_of(&files, cell, folder).ok();
    let mut as_png = vec![false; files.len()];
    if let Some(sheet) = &sheet {
        for (at, file) in files.iter().enumerate().filter(|(_, f)| f.extension().is_some_and(|e| e == "svg")) {
            let at_x = at as u32 % 4 * cell;
            as_png[at] = image::imageops::crop_imm(sheet, at_x, at as u32 / 4 * cell, cell, cell).to_image()
                .save(file.with_extension("png")).is_ok();
        }
    }
    let mut credits = String::new();
    let mut told = String::from("Saved (free to use and change, also for business; with \"by\" the maker must be named, with \"by-sa\" the result has to be shared alike):");
    for ((path, f), png) in saved.iter().zip(&as_png) {
        let also = if *png { " (and .png)" } else { "" };
        told.push_str(&format!("\n- {}{also} \"{}\" [{}]", path.display(), f.title, f.license));
        credits.push_str(&format!("{}: {} ({})\n", path.file_name().unwrap_or_default().to_string_lossy(), f.credit, f.url));
    }
    use std::io::Write;
    let list = place.join("credits.txt");
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(&list).and_then(|mut f| f.write_all(credits.as_bytes()));
    let seen = sheet.and_then(|s| crate::workshop::on_white(&s).ok());
    told.push_str(&format!("\nWho made them: {}.{}", list.display(), match seen {
        Some(_) => " The next picture you get shows them in this order, four in a row. Choose the most beautiful fitting one.",
        None => " Look at one before you use it.",
    }));
    Ok((told, seen))
}

/// Only what really is a picture is kept.
fn save(found: &Found, place: &Path, stem: &str) -> Option<std::path::PathBuf> {
    use std::io::Read;
    let mut bytes = Vec::new();
    get(&found.url).ok()?.into_reader().take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
    let end = kind_of(&bytes)?;
    if bytes.len() as u64 > LARGEST {
        return None;
    }
    let file = place.join(format!("{stem}.{end}"));
    std::fs::write(&file, bytes).ok()?;
    Some(file)
}

fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(2_000)]).to_lowercase();
    match bytes {
        [0xff, 0xd8, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        _ if start.contains("<svg") && !start.contains("<html") => Some("svg"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_best_drawing_of_every_set_comes_first_and_licences_are_kept() {
        let answer = json!({"icons": ["mdi:fish-off", "mdi:fish", "noto:tropical-fish", "noto:fish"], "collections": {
            "mdi": {"name": "Material", "author": {"name": "P"}, "license": {"title": "Apache 2.0"}, "palette": false},
            "noto": {"name": "Noto", "author": {"name": "G"}, "license": {"title": "Apache 2.0"}, "palette": true}
        }});
        let found = from_iconify(&answer, "Fish");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].url, "https://api.iconify.design/noto/fish.svg?height=512");
        assert_eq!(found[0].credit, "fish from Noto by G, Apache 2.0");
        let answer = json!({"results": [
            {"title": "A", "url": "https://x/a.svg", "license": "by", "license_version": "4.0", "attribution": "A by B"},
            {"title": "C", "url": "https://x/c.svg", "license": "by", "mature": true}
        ]});
        let found = from_openverse(&answer);
        assert_eq!((found.len(), found[0].license.as_str()), (1, "by 4.0"));
        assert_eq!(in_address("red fish"), "red%20fish");
    }

    #[test]
    fn a_page_is_not_taken_for_a_picture() {
        assert_eq!(kind_of(b"<?xml version='1.0'?><svg xmlns=''/>"), Some("svg"));
        assert_eq!(kind_of(b"<html><svg></svg></html>"), None);
        assert_eq!(kind_of(b"MZ\x90"), None);
    }

    #[test]
    #[ignore = "asks the real collections"]
    fn real_pictures_are_found() {
        let dir = std::env::temp_dir().join("saydesk-media-test");
        for (what, kind) in [("fish", "vector"), ("mountain", "photo")] {
            let (told, seen) = find(what, kind, &dir).unwrap();
            println!("{told}");
            std::fs::write(dir.join(format!("{what}-sheet.jpg")), seen.unwrap().bytes).unwrap();
        }
        assert!(dir.join("assets/fish-1.png").is_file());
        if std::env::var_os("SAYDESK_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
