//! The History page: jobs the AI did, with the pictures it kept.
//! Pictures are read off the window thread, so a long list never makes
//! the window stutter.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slint::{ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};

use crate::adapter::JobRecord;
use crate::{ui, AppState, AppWindow, Desk, JobItem, StepItem};

type Pixels = SharedPixelBuffer<Rgb8Pixel>;

fn load(file: &Path, width: Option<u32>) -> Option<Pixels> {
    let mut picture = image::load_from_memory(&std::fs::read(file).ok()?).ok()?.into_rgb8();
    if let Some(width) = width.filter(|w| *w < picture.width()) {
        let height = (picture.height() * width / picture.width()).max(1);
        picture = image::imageops::thumbnail(&picture, width, height);
    }
    Some(Pixels::clone_from_slice(picture.as_raw(), picture.width(), picture.height()))
}

/// "Today 14:05 · 42 s · 6 steps"
fn facts(job: &JobRecord, today: &str) -> String {
    let when = match job.started.split_once(' ') {
        Some((day, time)) if day == today => format!("Today {time}"),
        Some((day, time)) => {
            let day = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
                .map(|d| d.format("%-d %b").to_string())
                .unwrap_or_else(|_| day.to_string());
            format!("{day}, {time}")
        }
        None => job.started.clone(),
    };
    let long = match job.seconds {
        s if s < 60 => format!("{s} s"),
        s => format!("{} min {} s", s / 60, s % 60),
    };
    let steps = match job.steps.len() {
        1 => "1 step".to_string(),
        n => format!("{n} steps"),
    };
    format!("{when}  ·  {long}  ·  {steps}")
}

/// The picture for a step: its own, or the last one before it.
fn picture_for(job: &JobRecord, step: usize) -> Option<&PathBuf> {
    job.steps.iter().take(step + 1).rev().find_map(|s| s.picture.as_ref())
        .or_else(|| job.steps.iter().find_map(|s| s.picture.as_ref()))
        .or(job.last_picture.as_ref())
}

fn item(job: &JobRecord, picture: Option<Pixels>) -> JobItem {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    JobItem {
        id: job.id.clone().into(),
        goal: job.goal.clone().into(),
        facts: facts(job, &today).into(),
        message: job.message.clone().into(),
        ok: job.ok,
        has_picture: picture.is_some(),
        picture: picture.map(Image::from_rgb8).unwrap_or_default(),
    }
}

fn show_step(app: &AppWindow, state: &Arc<AppState>, id: String, step: usize) {
    app.set_job_step(step as i32);
    let (w, state) = (app.as_weak(), state.clone());
    std::thread::spawn(move || {
        let picture = state.adapter.jobs().iter().find(|j| j.id == id)
            .and_then(|job| picture_for(job, step).cloned())
            .and_then(|file| load(&file, None));
        ui(&w, move |app| {
            // Another one was opened in the meantime.
            if app.get_open_job().id != id.as_str() || app.get_job_step() != step as i32 {
                return;
            }
            app.set_has_step_picture(picture.is_some());
            app.set_step_picture(picture.map(Image::from_rgb8).unwrap_or_default());
        });
    });
}

pub fn attach(app: &AppWindow, state: &Arc<AppState>) {
    let (w, st) = (app.as_weak(), state.clone());
    app.global::<Desk>().on_jobs_wanted(move || {
        let (w, st) = (w.clone(), st.clone());
        std::thread::spawn(move || {
            let rows: Vec<(JobRecord, Option<Pixels>)> = st.adapter.jobs().into_iter()
                .map(|job| {
                    let small = picture_for(&job, job.steps.len()).and_then(|f| load(f, Some(208)));
                    (job, small)
                })
                .collect();
            ui(&w, move |app| {
                let rows: Vec<JobItem> = rows.into_iter().map(|(job, small)| item(&job, small)).collect();
                app.set_jobs(ModelRc::new(VecModel::from(rows)));
            });
        });
    });
    let (w, st) = (app.as_weak(), state.clone());
    app.global::<Desk>().on_job_opened(move |id| {
        let Some(app) = w.upgrade() else { return };
        app.set_has_step_picture(false);
        let Some(job) = st.adapter.jobs().into_iter().find(|j| j.id == id.as_str()) else {
            app.set_open_job(JobItem::default());
            return;
        };
        let steps: Vec<StepItem> = job.steps.iter()
            .map(|s| StepItem {
                what: s.what.clone().into(),
                note: s.note.clone().into(),
                ok: s.ok,
                has_picture: s.picture.is_some(),
            })
            .collect();
        app.set_job_steps(ModelRc::new(VecModel::from(steps)));
        app.set_open_job(item(&job, None));
        show_step(&app, &st, job.id, 0);
    });
    let (w, st) = (app.as_weak(), state.clone());
    app.global::<Desk>().on_step_wanted(move |step| {
        let Some(app) = w.upgrade() else { return };
        let id = app.get_open_job().id.to_string();
        show_step(&app, &st, id, step.max(0) as usize);
    });
    let (w, st) = (app.as_weak(), state.clone());
    app.global::<Desk>().on_jobs_forget(move || {
        st.adapter.forget_jobs();
        if let Some(app) = w.upgrade() {
            app.global::<Desk>().invoke_jobs_wanted();
        }
    });
    let (w, st) = (app.as_weak(), state.clone());
    app.global::<Desk>().on_undo_last(move || crate::notice(&w, st.adapter.undo_last_file()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::StepRecord;

    fn job() -> JobRecord {
        let step = |picture: Option<&str>| StepRecord {
            what: "Clicking".into(), note: String::new(), ok: true, picture: picture.map(PathBuf::from),
        };
        JobRecord {
            started: "2026-12-29 14:05".into(),
            seconds: 72,
            steps: vec![step(None), step(Some("1.jpg")), step(None), step(Some("2.jpg"))],
            last_picture: Some("end.jpg".into()),
            ..JobRecord::default()
        }
    }

    #[test]
    fn facts_are_short() {
        assert_eq!(facts(&job(), "2026-12-29"), "Today 14:05  ·  1 min 12 s  ·  4 steps");
        assert_eq!(facts(&job(), "2026-12-30"), "29 Dec, 14:05  ·  1 min 12 s  ·  4 steps");
    }

    #[test]
    fn a_step_without_a_picture_shows_the_one_before_it() {
        let job = job();
        let name = |step| picture_for(&job, step).unwrap().to_str().unwrap().to_string();
        assert_eq!([name(0), name(1), name(2), name(3)], ["1.jpg", "1.jpg", "1.jpg", "2.jpg"]);
    }
}
