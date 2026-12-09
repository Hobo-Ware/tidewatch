//! The New task dialog's state: the name typed so far and the folder it would make (pure).

use std::path::Path;

use tidewatch_core::folder_repos::tilde;
use tidewatch_core::task_folder::{self, folder_name};

#[derive(Debug, Default)]
pub(crate) struct NewTask {
    pub(crate) name: String,
    /// Set until the field has been given the keyboard once.
    pub(crate) focus: bool,
    pub(crate) error: Option<String>,
    /// The folder is being made: a second Create waits for it.
    pub(crate) making: bool,
}

impl NewTask {
    pub(crate) fn open() -> Self {
        Self { focus: true, ..Self::default() }
    }

    /// Whether the name holds anything a folder can be named after and no folder is being made.
    pub(crate) fn ready(&self) -> bool {
        !self.making && !self.name.trim().is_empty()
    }

    /// The folder this name makes, `~` form, or the hint while the name is empty.
    pub(crate) fn preview(&self, home: Option<&Path>) -> String {
        let Some(root) = task_folder::root() else { return String::new() };
        let folder = root.join(folder_name(&self.name));
        format!("Makes {}", tilde(&folder, home))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_ready_once_it_holds_more_than_whitespace() {
        let mut task = NewTask::open();
        assert!(task.focus && !task.ready());
        "  \t".clone_into(&mut task.name);
        assert!(!task.ready());
        "Lisbon trip".clone_into(&mut task.name);
        assert!(task.ready());
    }

    #[test]
    fn the_preview_names_the_folder_under_tidewatch_in_home_form() {
        let home = task_folder::root().and_then(|root| root.parent().map(Path::to_path_buf));
        let task = NewTask { name: "Lisbon / trip".to_owned(), ..NewTask::default() };
        assert_eq!(task.preview(home.as_deref()), "Makes ~/Tidewatch/Lisbon trip");
    }
}
