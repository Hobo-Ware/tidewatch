//! The machine side of process questions: `ps` with `TZ=UTC` (Claude writes `procStart` in UTC),
//! `lsof` or `/proc` for who holds a folder, and when an agent CLI last wrote a session file for a
//! folder. The `System` seam lets a fake stand in for the machine. Call it off the UI thread.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use crate::limited;
use crate::process_table::normalize_start;
use crate::restore::codex_session_id;
use crate::tools::Tools;
use crate::transcript_locate::claude_project_dir_name;

const CODEX_RECENT_FILES: usize = 30;
const COPILOT_RECENT_DIRS: usize = 40;

pub trait System {
    fn ps(&self) -> Option<String>;
    /// Every process whose working directory is `dir` or inside it. `None` when it cannot look.
    fn cwd_holders(&self, dir: &Path) -> Option<Vec<u32>>;
    fn alive(&self, pid: u32) -> Option<String>;
}

pub struct RealSystem {
    tools: Tools,
}

impl Default for RealSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl RealSystem {
    #[must_use]
    pub fn new() -> Self {
        Self { tools: Tools::system() }
    }

    fn run(&self, program: &str, args: &[&str]) -> Option<String> {
        let output = limited::output(
            self.tools
                .command(program, Path::new("/"))
                .env("TZ", "UTC")
                .env("LC_ALL", "C")
                .args(args)
                .stderr(Stdio::null()),
            self.tools.limit(),
        )
        .ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl System for RealSystem {
    fn ps(&self) -> Option<String> {
        self.run("ps", &["-axo", "pid,ppid,lstart,args"])
    }

    #[cfg(target_os = "macos")]
    fn cwd_holders(&self, dir: &Path) -> Option<Vec<u32>> {
        let output = limited::output(
            self.tools
                .command("lsof", Path::new("/"))
                .env("LC_ALL", "C")
                .args(["-w", "-d", "cwd", "-Fpn"])
                .stderr(Stdio::null()),
            self.tools.limit(),
        )
        .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        (output.status.success() || !text.trim().is_empty())
            .then(|| parse_lsof_holders(&text, &folder_forms(dir)))
    }

    #[cfg(not(target_os = "macos"))]
    fn cwd_holders(&self, dir: &Path) -> Option<Vec<u32>> {
        let forms = folder_forms(dir);
        let mut holders = Vec::new();
        for entry in fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            if fs::read_link(entry.path().join("cwd")).is_ok_and(|cwd| inside(&forms, &cwd)) {
                holders.push(pid);
            }
        }
        Some(holders)
    }

    fn alive(&self, pid: u32) -> Option<String> {
        let out = self.run("ps", &["-o", "stat=,lstart=", "-p", &pid.to_string()])?;
        let (stat, start) = out.trim().split_once(char::is_whitespace)?;
        (!stat.starts_with('Z')).then(|| normalize_start(start))
    }
}

fn folder_forms(dir: &Path) -> Vec<PathBuf> {
    let mut forms = vec![dir.to_path_buf()];
    if let Ok(real) = fs::canonicalize(dir)
        && real != dir
    {
        forms.push(real);
    }
    forms
}

fn inside(forms: &[PathBuf], cwd: &Path) -> bool {
    forms.iter().any(|form| cwd.starts_with(form))
}

#[cfg(any(target_os = "macos", test))]
fn parse_lsof_holders(output: &str, forms: &[PathBuf]) -> Vec<u32> {
    let mut holders = Vec::new();
    let mut pid = None;
    for line in output.lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse::<u32>().ok();
        } else if let (Some(name), Some(pid)) = (line.strip_prefix('n'), pid)
            && inside(forms, Path::new(name))
            && !holders.contains(&pid)
        {
            holders.push(pid);
        }
    }
    holders
}

/// Where the CLIs keep their session files.
#[derive(Clone, Debug)]
pub struct ScanEnv {
    pub home: PathBuf,
    pub claude_dir: PathBuf,
    pub codex_home: Option<PathBuf>,
    pub copilot_home: Option<PathBuf>,
    pub own_pid: u32,
}

impl ScanEnv {
    #[must_use]
    pub fn from_env() -> Self {
        let var = |key: &str| {
            std::env::var_os(key).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
        };
        let home = var("HOME").unwrap_or_default();
        Self {
            claude_dir: var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")),
            codex_home: var("CODEX_HOME"),
            copilot_home: var("COPILOT_HOME"),
            home,
            own_pid: std::process::id(),
        }
    }

    /// Where an app that keeps its files under `paths` finds the CLIs' session files: the home
    /// folder above `.tidewatch` and the Claude folder `paths` names.
    #[must_use]
    pub fn for_paths(paths: &crate::paths::TidewatchPaths) -> Self {
        let from_env = Self::from_env();
        let home = paths.root().parent().map_or(from_env.home, Path::to_path_buf);
        Self { home, claude_dir: paths.claude_dir().to_path_buf(), ..from_env }
    }

    fn codex_sessions(&self) -> PathBuf {
        self.codex_home.clone().unwrap_or_else(|| self.home.join(".codex")).join("sessions")
    }

    fn copilot_state(&self) -> PathBuf {
        self.copilot_home
            .clone()
            .unwrap_or_else(|| self.home.join(".copilot"))
            .join("session-state")
    }
}

/// A session id is typed into a shell line: only the characters of a UUID or a short id.
fn is_session_id(text: &str) -> bool {
    (8..=64).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn unix_ms(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn modified_ms(path: &Path) -> Option<i64> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok().map(unix_ms)
}

fn newest_first(dir: &Path, wanted: impl Fn(&Path) -> bool) -> Vec<(PathBuf, i64)> {
    let mut files: Vec<(PathBuf, i64)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| wanted(path))
        .filter_map(|path| Some((modified_ms(&path)?, path)))
        .map(|(at, path)| (path, at))
        .collect();
    files.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    files
}

fn is_gemini_chat(path: &Path) -> bool {
    let named =
        path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("session-"));
    named && path.extension().is_some_and(|ext| ext == "jsonl")
}

fn first_line(path: &Path) -> Option<String> {
    use std::io::BufRead as _;
    let mut line = String::new();
    std::io::BufReader::new(fs::File::open(path).ok()?).read_line(&mut line).ok()?;
    Some(line)
}

/// When an agent session of any CLI last wrote for `folder`, whether or not its process is still
/// there. `None` when none left a file.
#[must_use]
pub fn newest_session_write(env: &ScanEnv, folder: &Path) -> Option<SystemTime> {
    let newest = folder_forms(folder)
        .iter()
        .flat_map(|form| {
            [
                claude_writes(env, form),
                codex_writes(env, form),
                gemini_writes(env, form),
                copilot_writes(env, form),
            ]
            .concat()
        })
        .max()?;
    u64::try_from(newest).ok().map(|ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms))
}

fn claude_writes(env: &ScanEnv, folder: &Path) -> Vec<i64> {
    let dir = env.claude_dir.join("projects").join(claude_project_dir_name(folder));
    let is_session = |path: &Path| path.extension().is_some_and(|ext| ext == "jsonl");
    newest_first(&dir, is_session)
        .into_iter()
        .filter(|(path, _)| {
            path.file_stem().and_then(|stem| stem.to_str()).is_some_and(is_session_id)
        })
        .map(|(_, at)| at)
        .collect()
}

fn codex_writes(env: &ScanEnv, folder: &Path) -> Vec<i64> {
    let mut files: Vec<PathBuf> = Vec::new();
    for year in descending_numbers(&env.codex_sessions(), 4) {
        for month in descending_numbers(&year, 2) {
            for day in descending_numbers(&month, 2) {
                let mut names: Vec<PathBuf> =
                    fs::read_dir(day).into_iter().flatten().flatten().map(|e| e.path()).collect();
                names.sort();
                files.extend(names.into_iter().rev());
            }
            if files.len() >= CODEX_RECENT_FILES {
                break;
            }
        }
        if files.len() >= CODEX_RECENT_FILES {
            break;
        }
    }
    files
        .into_iter()
        .take(CODEX_RECENT_FILES)
        .filter(|path| codex_cwd_is(path, folder))
        .filter(|path| codex_session_id(path).is_some())
        .filter_map(|path| modified_ms(&path))
        .collect()
}

fn descending_numbers(dir: &Path, digits: usize) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.len() == digits && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    found.sort();
    found.reverse();
    found
}

fn codex_cwd_is(rollout: &Path, folder: &Path) -> bool {
    let Some(meta) =
        first_line(rollout).and_then(|l| serde_json::from_str::<serde_json::Value>(&l).ok())
    else {
        return false;
    };
    meta["type"].as_str() == Some("session_meta")
        && meta["payload"]["thread_source"].as_str() != Some("subagent")
        && meta["payload"]["cwd"].as_str().is_some_and(|cwd| Path::new(cwd) == folder)
}

fn gemini_writes(env: &ScanEnv, folder: &Path) -> Vec<i64> {
    let Some(slug) = folder.file_name() else { return Vec::new() };
    newest_first(&env.home.join(".gemini").join("tmp").join(slug).join("chats"), is_gemini_chat)
        .into_iter()
        .filter(|(path, _)| {
            first_line(path)
                .and_then(|line| serde_json::from_str::<serde_json::Value>(&line).ok())
                .is_some_and(|head| head["sessionId"].as_str().is_some_and(is_session_id))
        })
        .map(|(_, at)| at)
        .collect()
}

fn copilot_writes(env: &ScanEnv, folder: &Path) -> Vec<i64> {
    newest_first(&env.copilot_state(), Path::is_dir)
        .into_iter()
        .take(COPILOT_RECENT_DIRS)
        .filter_map(|(dir, at)| {
            let yaml = fs::read_to_string(dir.join("workspace.yaml")).ok()?;
            let cwd = yaml.lines().find_map(|line| line.strip_prefix("cwd: "))?;
            let id = dir.file_name()?.to_str()?;
            (Path::new(cwd.trim()) == folder && is_session_id(id)).then_some(at)
        })
        .collect()
}

#[cfg(test)]
mod tests;
