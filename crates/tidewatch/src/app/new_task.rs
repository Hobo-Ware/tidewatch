//! New task in the app: the name dialog, making the folder under `~/Tidewatch` on a job thread,
//! and opening it as a group of the window with the new-agent form in front.

use std::path::PathBuf;

use tidewatch_core::task_folder;

use super::Tidewatch;
use crate::repo::Workspace;
use crate::task_name::NewTask;
use crate::task_name_view::{self, Outcome};

impl Tidewatch {
    pub(super) fn open_new_task_dialog(&mut self) {
        if self.new_task.is_none() {
            self.new_task = Some(NewTask::open());
        }
    }

    pub(super) fn show_new_task(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.new_task.take() else { return };
        let home = tidewatch_core::paths::home_dir();
        match task_name_view::show(ctx, &mut dialog, home.as_deref()) {
            None => self.new_task = Some(dialog),
            Some(Outcome::Close) => {}
            Some(Outcome::Create) => {
                self.make_task_folder(&mut dialog, ctx);
                self.new_task = Some(dialog);
            }
        }
    }

    fn make_task_folder(&self, dialog: &mut NewTask, ctx: &egui::Context) {
        let name = dialog.name.clone();
        dialog.making = true;
        dialog.error = None;
        self.task_jobs.spawn(ctx, move || task_folder::create(&name).map_err(|e| e.to_string()));
    }

    /// `TIDEWATCH_DEV_NEW_TASK=<name>` opens the dialog with that name typed; with
    /// `TIDEWATCH_DEV_START=1` it also presses Create.
    pub(super) fn run_dev_new_task(&mut self, ctx: &egui::Context) {
        let Some(name) = self.dev_new_task.take() else { return };
        let mut dialog = NewTask { name, ..NewTask::open() };
        if std::env::var_os("TIDEWATCH_DEV_START").is_some() {
            self.make_task_folder(&mut dialog, ctx);
        }
        self.new_task = Some(dialog);
    }

    pub(super) fn drain_task_jobs(&mut self, ctx: &egui::Context) {
        for made in self.task_jobs.drain() {
            match made {
                Ok(dir) => {
                    self.new_task = None;
                    self.open_task_folder(dir, ctx);
                }
                Err(error) => {
                    if let Some(dialog) = &mut self.new_task {
                        dialog.making = false;
                        dialog.error = Some(format!("Could not make the folder: {error}"));
                    }
                }
            }
        }
    }

    /// Adds `dir` as a task group, never asking git about it: a task made inside a home folder
    /// that is itself a repo is still a task.
    fn open_task_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        let label = dir
            .file_name()
            .map_or_else(|| dir.display().to_string(), |name| name.to_string_lossy().into_owned());
        self.adopt_workspace(Workspace::Other { dir, label }, ctx);
        self.new_tab_on(ctx, None);
    }
}
