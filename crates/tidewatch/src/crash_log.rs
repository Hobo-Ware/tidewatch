//! Keeps the reason a run stopped. The app has no terminal to print a panic to.

use std::io::Write;
use std::path::{Path, PathBuf};

const FILE: &str = "crash.log";
const MAX_BYTES: u64 = 512 * 1024;

/// Every panic from here on is also written to `crash.log` in `state_dir`.
pub(crate) fn install(state_dir: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let trace = std::backtrace::Backtrace::force_capture();
        let _ = append(&state_dir, &entry(tidewatch_core::clock::now_ms(), panic, &trace));
        before(panic);
    }));
}

fn entry(
    at_ms: impl std::fmt::Display,
    panic: impl std::fmt::Display,
    trace: impl std::fmt::Display,
) -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("--- {at_ms} ms, Tidewatch {version}\n{panic}\n{trace}\n")
}

fn append(state_dir: &Path, entry: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = state_dir.join(FILE);
    let full = std::fs::metadata(&path).is_ok_and(|file| file.len() > MAX_BYTES);
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true).append(!full).truncate(full);
    options.open(path)?.write_all(entry.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crashes_add_up_until_the_file_is_full_and_then_it_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("not-made-yet");
        let read = || std::fs::read_to_string(state.join(FILE)).unwrap();
        append(&state, &entry(1, "focus is gone", "frame a")).unwrap();
        append(&state, &entry(2, "second", "frame b")).unwrap();
        assert!(read().contains("focus is gone\nframe a") && read().contains("second\nframe b"));

        append(&state, &"x".repeat(usize::try_from(MAX_BYTES).unwrap())).unwrap();
        append(&state, "newest").unwrap();
        assert_eq!(read(), "newest");
    }
}
