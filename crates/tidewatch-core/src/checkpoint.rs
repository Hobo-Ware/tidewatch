//! Undo last change for a task folder outside git: a copy of the folder before each turn, put back
//! newest first; whatever Undo replaces moves aside instead of being deleted.

use std::io;
use std::path::{Path, PathBuf};

/// How big a folder may be and still get a checkpoint before each turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_files: usize,
    pub max_bytes: u64,
}

pub const LIMITS: Limits = Limits { max_files: 5_000, max_bytes: 500 * 1024 * 1024 };

/// How many checkpoints a tab keeps; the oldest goes when a new one is taken.
pub const KEEP: usize = 10;

const FILES: &str = "files";
const UNDONE: &str = "undone";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    Saved(u64),
    TooBig,
}

/// What Undo changed, as paths relative to the folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub put_back: Vec<PathBuf>,
    pub set_aside: Vec<PathBuf>,
}

/// Copies `folder` into a new checkpoint under `store`.
pub fn take(folder: &Path, store: &Path, limits: Limits) -> io::Result<Taken> {
    let Some(files) = listing(folder, limits)? else { return Ok(Taken::TooBig) };
    let id = ids(store)?.last().map_or(1, |last| last + 1);
    let target = store.join(id.to_string()).join(FILES);
    for file in &files {
        copy_into(&folder.join(file), &target.join(file))?;
    }
    std::fs::create_dir_all(&target)?;
    prune(store)?;
    Ok(Taken::Saved(id))
}

/// Puts the newest checkpoint back into `folder` and drops it. `None` when there is none.
pub fn undo_last(folder: &Path, store: &Path) -> io::Result<Option<Restored>> {
    let Some(id) = ids(store)?.last().copied() else { return Ok(None) };
    let checkpoint = store.join(id.to_string());
    let saved_root = checkpoint.join(FILES);
    let aside_root = store.join(format!("{id}-{UNDONE}"));
    let saved = listing(&saved_root, Limits { max_files: usize::MAX, max_bytes: u64::MAX })?
        .unwrap_or_default();
    let now =
        listing(folder, Limits { max_files: usize::MAX, max_bytes: u64::MAX })?.unwrap_or_default();
    let mut restored = Restored::default();
    for file in now.iter().filter(|file| !saved.contains(file)) {
        move_into(&folder.join(file), &aside_root.join(file))?;
        restored.set_aside.push(file.clone());
    }
    for file in &saved {
        let live = folder.join(file);
        let kept = saved_root.join(file);
        if same_bytes(&live, &kept)? {
            continue;
        }
        if live.exists() {
            move_into(&live, &aside_root.join(file))?;
        }
        copy_into(&kept, &live)?;
        restored.put_back.push(file.clone());
    }
    std::fs::remove_dir_all(&checkpoint)?;
    restored.put_back.sort();
    restored.set_aside.sort();
    Ok(Some(restored))
}

/// The checkpoint ids under `store`, oldest first.
pub fn ids(store: &Path) -> io::Result<Vec<u64>> {
    let entries = match std::fs::read_dir(store) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut ids: Vec<u64> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

fn prune(store: &Path) -> io::Result<()> {
    let ids = ids(store)?;
    for id in ids.iter().take(ids.len().saturating_sub(KEEP)) {
        std::fs::remove_dir_all(store.join(id.to_string()))?;
        let aside = store.join(format!("{id}-{UNDONE}"));
        if aside.exists() {
            std::fs::remove_dir_all(aside)?;
        }
    }
    Ok(())
}

/// Every regular file under `root`, relative and sorted; symlinks are left alone. `None` once the
/// folder passes `limits`.
fn listing(root: &Path, limits: Limits) -> io::Result<Option<Vec<PathBuf>>> {
    let mut files = Vec::new();
    let mut bytes = 0u64;
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound && dir == root => return Ok(Some(files)),
            Err(e) => return Err(e),
        };
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                bytes += entry.metadata()?.len();
                let Ok(relative) = entry.path().strip_prefix(root).map(Path::to_path_buf) else {
                    continue;
                };
                files.push(relative);
                if files.len() > limits.max_files || bytes > limits.max_bytes {
                    return Ok(None);
                }
            }
        }
    }
    files.sort();
    Ok(Some(files))
}

fn copy_into(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(from, to).map(|_| ())
}

fn move_into(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(from, to).is_err() {
        std::fs::copy(from, to)?;
        std::fs::remove_file(from)?;
    }
    Ok(())
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(left), Ok(right)) if left.len() != right.len() => Ok(false),
        (Ok(_), Ok(_)) => Ok(std::fs::read(a)? == std::fs::read(b)?),
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(root: &Path, file: &str) -> Option<String> {
        std::fs::read_to_string(root.join(file)).ok()
    }

    #[test]
    fn undo_puts_changed_files_back_and_sets_added_ones_aside_without_deleting_anything() {
        let folder = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        write(folder.path(), "plan.md", "v1");
        write(folder.path(), "notes/a.txt", "keep");
        assert_eq!(take(folder.path(), store.path(), LIMITS).unwrap(), Taken::Saved(1));
        write(folder.path(), "plan.md", "v2");
        write(folder.path(), "hotels.md", "new");
        let restored = undo_last(folder.path(), store.path()).unwrap().unwrap();
        assert_eq!(restored.put_back, [PathBuf::from("plan.md")]);
        assert_eq!(restored.set_aside, [PathBuf::from("hotels.md")]);
        assert_eq!(read(folder.path(), "plan.md").as_deref(), Some("v1"));
        assert_eq!(read(folder.path(), "notes/a.txt").as_deref(), Some("keep"));
        assert_eq!(read(folder.path(), "hotels.md"), None);
        let aside = store.path().join("1-undone");
        assert_eq!(read(&aside, "hotels.md").as_deref(), Some("new"));
        assert_eq!(read(&aside, "plan.md").as_deref(), Some("v2"));
    }

    #[test]
    fn undo_brings_back_a_deleted_file_and_each_undo_goes_one_turn_further_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        write(folder.path(), "a.md", "one");
        take(folder.path(), store.path(), LIMITS).unwrap();
        write(folder.path(), "a.md", "two");
        take(folder.path(), store.path(), LIMITS).unwrap();
        std::fs::remove_file(folder.path().join("a.md")).unwrap();
        undo_last(folder.path(), store.path()).unwrap();
        assert_eq!(read(folder.path(), "a.md").as_deref(), Some("two"));
        undo_last(folder.path(), store.path()).unwrap();
        assert_eq!(read(folder.path(), "a.md").as_deref(), Some("one"));
        assert_eq!(undo_last(folder.path(), store.path()).unwrap(), None);
    }

    #[test]
    fn a_folder_past_the_limits_gets_no_checkpoint() {
        let folder = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        write(folder.path(), "a", "1");
        write(folder.path(), "b", "2");
        let tight = Limits { max_files: 1, max_bytes: u64::MAX };
        assert_eq!(take(folder.path(), store.path(), tight).unwrap(), Taken::TooBig);
        let small = Limits { max_files: 10, max_bytes: 1 };
        assert_eq!(take(folder.path(), store.path(), small).unwrap(), Taken::TooBig);
        assert_eq!(ids(store.path()).unwrap(), Vec::<u64>::new());
    }

    #[test]
    fn only_the_newest_checkpoints_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        write(folder.path(), "a", "1");
        for _ in 0..KEEP + 3 {
            take(folder.path(), store.path(), LIMITS).unwrap();
        }
        let kept = ids(store.path()).unwrap();
        assert_eq!(kept.len(), KEEP);
        assert_eq!(kept.first().copied(), Some(4));
    }

    #[test]
    fn an_empty_or_missing_folder_takes_an_empty_checkpoint() {
        let store = tempfile::tempdir().unwrap();
        let missing = store.path().join("nope");
        assert_eq!(take(&missing, store.path(), LIMITS).unwrap(), Taken::Saved(1));
    }
}
