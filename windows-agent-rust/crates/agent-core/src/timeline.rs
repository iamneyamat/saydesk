//! What the AI did, step by step, with the pictures it saw. Kept only
//! on this PC, so that the user can look back: "what did it press?"
//!
//! The pictures are the ones the AI needed anyway; they are only made
//! smaller. A hidden (private) screen gives no picture.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::platform::Capture;

/// Older jobs than these go away by themselves.
const MOST_JOBS: usize = 30;
const LONGEST_DAYS: i64 = 14;
const PICTURE_WIDTH: u32 = 720;
/// A job that wanders on for hours does not fill the disk.
const MOST_PICTURES: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Step {
    /// "Clicking Save"
    pub what: String,
    pub ok: bool,
    /// What came of it, when it did not work.
    pub note: String,
    /// The screen before this step: a file in the folder of the job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    pub goal: String,
    pub started: String,
    pub seconds: u64,
    pub ok: bool,
    pub message: String,
    pub steps: Vec<Step>,
    /// The screen at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_picture: Option<String>,
}

struct Running {
    job: Job,
    began: std::time::Instant,
    /// Seen since the last step, not on the disk yet.
    latest: Option<Vec<u8>>,
    pictures: usize,
}

pub struct Timeline {
    folder: Mutex<Option<PathBuf>>,
    running: Mutex<Option<Running>>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { folder: Mutex::new(None), running: Mutex::new(None) }
    }
}

impl Timeline {
    /// Nothing is kept until the app says where. None = keep nothing.
    pub fn keep_in(&self, folder: Option<PathBuf>) {
        *self.folder.lock().unwrap() = folder;
    }

    pub fn begin(&self, goal: &str) {
        let now = chrono::Local::now();
        let id = format!("{}-{}", now.format("%Y%m%d-%H%M%S"), &crate::protocol::short_id()[..4]);
        *self.running.lock().unwrap() = Some(Running {
            job: Job {
                id,
                goal: goal.trim().chars().take(300).collect(),
                started: now.format("%Y-%m-%d %H:%M").to_string(),
                ..Default::default()
            },
            began: std::time::Instant::now(),
            latest: None,
            pictures: 0,
        });
    }

    /// The AI looks at the screen.
    pub fn saw(&self, capture: &Capture) {
        if capture.masked || capture.format == "png" {
            return;
        }
        if let Some(running) = self.running.lock().unwrap().as_mut() {
            running.latest = Some(capture.bytes.clone());
        }
    }

    pub fn step(&self, what: &str, result: &Result<String, String>) {
        let folder = self.folder.lock().unwrap().clone();
        let mut guard = self.running.lock().unwrap();
        let Some(running) = guard.as_mut() else { return };
        let seen = running.latest.take().filter(|_| running.pictures < MOST_PICTURES);
        let picture = seen.zip(folder).map(|(bytes, folder)| {
            running.pictures += 1;
            let name = format!("{}.jpg", running.pictures);
            let place = folder.join(&running.job.id);
            let file = place.join(&name);
            // The step does not wait for this.
            std::thread::spawn(move || {
                if let Some(small) = smaller(&bytes, PICTURE_WIDTH, 70) {
                    let _ = std::fs::create_dir_all(&place);
                    let _ = std::fs::write(file, small);
                }
            });
            name
        });
        running.job.steps.push(Step {
            what: what.chars().take(160).collect(),
            ok: result.is_ok(),
            note: result.as_ref().err().map(|e| e.chars().take(300).collect()).unwrap_or_default(),
            picture,
        });
    }

    /// The job is over. `end` = the screen now, if it may be seen.
    pub fn end(&self, ok: bool, message: &str, end: Option<&Capture>) -> Option<Job> {
        let mut running = self.running.lock().unwrap().take()?;
        running.job.ok = ok;
        running.job.message = message.trim().chars().take(500).collect();
        running.job.seconds = running.began.elapsed().as_secs();
        let folder = self.folder.lock().unwrap().clone();
        if let (Some(folder), false) = (folder, running.job.steps.is_empty()) {
            let place = folder.join(&running.job.id);
            let _ = std::fs::create_dir_all(&place);
            let end = end.filter(|c| !c.masked).and_then(|c| smaller(&c.bytes, PICTURE_WIDTH, 70));
            if let Some(bytes) = end {
                if std::fs::write(place.join("end.jpg"), bytes).is_ok() {
                    running.job.last_picture = Some("end.jpg".into());
                }
            }
            if let Ok(text) = serde_json::to_string_pretty(&running.job) {
                let _ = std::fs::write(place.join("job.json"), text);
            }
            self.tidy();
        }
        Some(running.job)
    }

    /// Newest first.
    pub fn jobs(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = self
            .job_folders()
            .into_iter()
            .filter_map(|(id, place)| {
                let text = std::fs::read_to_string(place.join("job.json")).ok()?;
                let mut job: Job = serde_json::from_str(&text).ok()?;
                job.id = id;
                Some(job)
            })
            .collect();
        jobs.sort_by(|a, b| b.id.cmp(&a.id));
        jobs
    }

    pub fn picture(&self, job: &str, name: &str) -> Option<PathBuf> {
        let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c));
        let folder = self.folder.lock().unwrap().clone()?;
        let place = folder.join(job).join(name);
        (plain(job) && plain(name) && place.is_file()).then_some(place)
    }

    pub fn forget_all(&self) {
        for (_, place) in self.job_folders() {
            let _ = std::fs::remove_dir_all(place);
        }
    }

    /// Only folders this file made: the name starts with a day.
    fn job_folders(&self) -> Vec<(String, PathBuf)> {
        let Some(folder) = self.folder.lock().unwrap().clone() else { return Vec::new() };
        let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let day = name.get(..15)?;
                let ours = day.char_indices().all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() });
                (ours && e.path().is_dir()).then_some((name, e.path()))
            })
            .collect()
    }

    fn tidy(&self) {
        let mut all = self.job_folders();
        all.sort_by(|a, b| b.0.cmp(&a.0));
        let oldest = (chrono::Local::now() - chrono::Duration::days(LONGEST_DAYS)).format("%Y%m%d").to_string();
        for (at, (name, place)) in all.iter().enumerate() {
            if at >= MOST_JOBS || name[..8] < *oldest {
                let _ = std::fs::remove_dir_all(place);
            }
        }
    }
}

/// The same picture, not wider than this.
pub fn smaller(jpeg: &[u8], width: u32, quality: u8) -> Option<Vec<u8>> {
    let picture = image::load_from_memory(jpeg).ok()?.into_rgb8();
    let picture = match picture.width() > width {
        true => {
            let height = (picture.height() as u64 * width as u64 / picture.width() as u64).max(1) as u32;
            image::imageops::thumbnail(&picture, width, height)
        }
        false => picture,
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&picture).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(masked: bool) -> Capture {
        let picture = image::RgbImage::from_pixel(1600, 900, image::Rgb([20, 90, 160]));
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes).encode_image(&picture).unwrap();
        Capture { bytes, format: "jpeg".into(), width: 1600, height: 900, masked, mask_reason: None }
    }

    fn folder() -> PathBuf {
        std::env::temp_dir().join(format!("saydesk-timeline-{}", crate::protocol::short_id()))
    }

    fn wait_for(file: &PathBuf) {
        for _ in 0..500 {
            if std::fs::metadata(file).is_ok_and(|m| m.len() > 0) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never written: {file:?}");
    }

    #[test]
    fn a_job_is_kept_with_what_was_on_the_screen() {
        let (here, line) = (folder(), Timeline::default());
        line.keep_in(Some(here.clone()));
        line.begin("write a note");
        line.saw(&seen(false));
        line.step("Clicking New note", &Ok("Clicked".into()));
        // Two steps after one look: one picture is enough.
        line.step("Typing", &Err("The box is gone.".into()));
        let job = line.end(true, "Note saved.", Some(&seen(false))).unwrap();
        assert_eq!(job.steps[0].picture.as_deref(), Some("1.jpg"));
        assert_eq!((job.steps[1].picture.clone(), job.steps[1].note.as_str()), (None, "The box is gone."));
        assert_eq!(line.jobs(), [job.clone()]);
        let file = here.join(&job.id).join("1.jpg");
        wait_for(&file);
        assert_eq!(image::open(line.picture(&job.id, "end.jpg").unwrap()).unwrap().width(), PICTURE_WIDTH);
        assert!(line.picture("..", "job.json").is_none());
        assert!(line.picture(&job.id, "..\\..\\x").is_none());
        line.forget_all();
        assert!(line.jobs().is_empty());
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn a_hidden_screen_is_never_written_down() {
        let (here, line) = (folder(), Timeline::default());
        line.keep_in(Some(here.clone()));
        line.begin("log in");
        line.saw(&seen(true));
        line.step("Clicking Next", &Ok(String::new()));
        let job = line.end(false, "", Some(&seen(true))).unwrap();
        assert!(job.steps[0].picture.is_none() && job.last_picture.is_none());
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn old_jobs_go_and_other_folders_stay() {
        let (here, line) = (folder(), Timeline::default());
        line.keep_in(Some(here.clone()));
        for n in 0..MOST_JOBS + 5 {
            std::fs::create_dir_all(here.join(format!("20991231-1200{n:02}-abcd"))).unwrap();
        }
        std::fs::create_dir_all(here.join("20200101-120000-abcd")).unwrap();
        std::fs::create_dir_all(here.join("my own things")).unwrap();
        line.tidy();
        assert_eq!(line.job_folders().len(), MOST_JOBS);
        assert!(here.join("my own things").is_dir());
        assert!(!here.join("20200101-120000-abcd").exists());
        let _ = std::fs::remove_dir_all(here);
    }

    #[test]
    fn without_a_folder_nothing_is_written() {
        let line = Timeline::default();
        line.begin("x");
        line.saw(&seen(false));
        line.step("Typing", &Ok(String::new()));
        assert_eq!(line.end(true, "ok", None).unwrap().steps[0].picture, None);
        assert!(line.jobs().is_empty());
    }
}
