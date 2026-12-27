//! Screenshot harness: with TIDEWATCH_SCREENSHOT set to a PNG path, render a few frames, save the
//! window and quit. TIDEWATCH_SCREENSHOT_WAIT (seconds) waits longer first, for a slow shell.
//! TIDEWATCH_SCREENSHOT_FRAMES=<n> saves n frames drawn one after the other, to look for flicker.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{UserData, ViewportCommand};

const SETTLE_FRAMES: u32 = 3;
const POLL: Duration = Duration::from_millis(50);
const DEFAULT_WAIT: Duration = Duration::from_millis(1500);
/// A frame of a Retina window is about 16 MB, and all of them stay in memory until the last one.
const MAX_FRAMES: usize = 60;

/// The PNG of a captured frame, written to `path`; a failure goes to stderr.
pub(crate) fn save_png(path: &std::path::Path, image: &egui::ColorImage) {
    let [w, h] = image.size;
    let rgba: Vec<u8> = image.pixels.iter().flat_map(egui::Color32::to_array).collect();
    if let Err(e) = image::save_buffer(path, &rgba, w as u32, h as u32, image::ColorType::Rgba8) {
        eprintln!("tidewatch: screenshot failed: {e}");
    }
}

pub(crate) struct DevScreenshot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    wait: Duration,
    started: Option<Instant>,
    wanted: usize,
    film: Vec<Arc<egui::ColorImage>>,
}

/// Where frame `index` of a run goes: `chat.png` gives `chat-001.png`, `chat-002.png`.
fn frame_path(path: &Path, index: usize) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}-{:03}.png", index + 1))
}

impl DevScreenshot {
    pub(crate) fn from_env() -> Option<Self> {
        let path = std::env::var_os("TIDEWATCH_SCREENSHOT")?;
        let wait = std::env::var("TIDEWATCH_SCREENSHOT_WAIT")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .map_or(DEFAULT_WAIT, Duration::from_secs_f32);
        let wanted = std::env::var("TIDEWATCH_SCREENSHOT_FRAMES")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .map_or(1, |frames| frames.clamp(1, MAX_FRAMES));
        Some(Self {
            path: path.into(),
            frames: 0,
            requested: false,
            wait,
            started: None,
            wanted,
            film: Vec::new(),
        })
    }

    pub(crate) fn tick(&mut self, ctx: &egui::Context) {
        let captured = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = captured {
            self.film.push(image);
            if self.film.len() < self.wanted {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
                ctx.request_repaint();
                return;
            }
            self.save_film();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if !self.requested {
            self.frames += 1;
            let started = *self.started.get_or_insert_with(Instant::now);
            if self.frames > SETTLE_FRAMES && started.elapsed() >= self.wait {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
                self.requested = true;
            }
        }
        ctx.request_repaint_after(POLL);
    }

    fn save_film(&self) {
        if let [only] = self.film.as_slice() {
            save_png(&self.path, only);
            return;
        }
        for (index, image) in self.film.iter().enumerate() {
            save_png(&frame_path(&self.path, index), image);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frames_of_a_run_are_numbered_beside_the_path() {
        let path = Path::new("/tmp/out/chat.png");
        assert_eq!(frame_path(path, 0), Path::new("/tmp/out/chat-001.png"));
        assert_eq!(frame_path(path, 41), Path::new("/tmp/out/chat-042.png"));
    }
}
