//! Accounts: one sign-in of a CLI kept in a config folder of its own, so several logins run side
//! by side. Claude reads `CLAUDE_CONFIG_DIR` and Codex `CODEX_HOME`; a fresh folder starts signed
//! out (checked with `claude auth status --json` on 2.1.337). The owner's skills, settings,
//! instructions and commands are shared into the folder by link, so every account works the same.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub agent: String,
}

/// The variable that points `agent` at a config folder, for the CLIs that have one.
#[must_use]
pub fn config_var(agent: &str) -> Option<&'static str> {
    match agent {
        "claude" => Some("CLAUDE_CONFIG_DIR"),
        "codex" => Some("CODEX_HOME"),
        _ => None,
    }
}

/// What every account of `agent` shares with the default folder. Sign-in, sessions and history
/// stay apart.
#[must_use]
pub fn shared_items(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => &[
            "settings.json",
            "CLAUDE.md",
            "skills",
            "agents",
            "commands",
            "output-styles",
            "plugins",
        ],
        "codex" => &["config.toml", "AGENTS.md", "prompts"],
        _ => &[],
    }
}

/// An id for a new account: its name in lower case with every run of other characters as one
/// hyphen, `account` when nothing is left, with a number added while `taken` says it is used.
#[must_use]
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut slug = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let base = match slug.trim_end_matches('-') {
        "" => "account".to_owned(),
        trimmed => trimmed.to_owned(),
    };
    let mut id = base.clone();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Makes the account folder and links each shared item of `shared`, the CLI's own folder, into
/// it. An item already in the folder is left alone; one missing from `shared` is skipped. Returns
/// the names it linked.
pub fn prepare_dir(dir: &Path, agent: &str, shared: &Path) -> std::io::Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let mut linked = Vec::new();
    for item in shared_items(agent) {
        let (from, to) = (shared.join(item), dir.join(item));
        if !from.exists() || to.symlink_metadata().is_ok() {
            continue;
        }
        link(&from, &to)?;
        linked.push((*item).to_owned());
    }
    Ok(linked)
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() { Ok(()) } else { std::fs::copy(from, to).map(|_| ()) }
}

/// The script a Sign in tab runs in `shell`: the CLI's login, then the shell stays open so the
/// tab shows how it ended.
#[must_use]
pub fn sign_in_script(agent: &str, shell: &str) -> Option<String> {
    let login = match agent {
        "claude" => "claude auth login",
        "codex" => "codex login",
        _ => return None,
    };
    Some(format!("{login}; exec {} -l -i", crate::launch::shell_quote(shell)))
}

/// Who is signed in, from `claude auth status --json`: the email, or `None` when signed out or
/// the text is not that JSON.
#[must_use]
pub fn signed_in_as(status_json: &str) -> Option<Option<String>> {
    let value: serde_json::Value = serde_json::from_str(status_json).ok()?;
    let logged_in = value.get("loggedIn")?.as_bool()?;
    Some(
        logged_in
            .then(|| value.get("email").and_then(|e| e.as_str()).unwrap_or_default().to_owned()),
    )
}

/// The Keychain item Claude keeps the sign-in of config folder `dir` in: Claude Code 2.1.337
/// names it `Claude Code-credentials-` plus the first 8 hex digits of the folder's SHA-256.
#[must_use]
pub fn keychain_service(dir: &Path) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(dir.to_string_lossy().as_bytes());
    let [a, b, c, d, ..] = digest.as_slice() else { return String::new() };
    format!("Claude Code-credentials-{a:02x}{b:02x}{c:02x}{d:02x}")
}

/// Whether the account in `dir` holds a sign-in. Claude on macOS: its Keychain item exists
/// (`security find-generic-password -s`, which reads the item's name only, never its secret);
/// elsewhere the CLI's credentials file. Runs a child process, so call it off the UI thread.
#[must_use]
pub fn signed_in(agent: &str, dir: &Path) -> bool {
    match agent {
        "claude" if cfg!(target_os = "macos") => std::process::Command::new("security")
            .args(["find-generic-password", "-s", &keychain_service(dir)])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success()),
        "claude" => dir.join(".credentials.json").is_file(),
        "codex" => dir.join("auth.json").is_file(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cli_with_a_config_folder_has_its_variable() {
        let cases = [
            ("claude", Some("CLAUDE_CONFIG_DIR")),
            ("codex", Some("CODEX_HOME")),
            ("gemini", None),
            ("copilot", None),
        ];
        for (agent, want) in cases {
            assert_eq!(config_var(agent), want, "{agent}");
        }
    }

    #[test]
    fn an_id_is_a_lowercase_slug_made_unique() {
        let taken = |id: &str| matches!(id, "work" | "work-2");
        let cases = [
            ("Work", "work-3"),
            ("  Personal Max!! ", "personal-max"),
            ("!!!", "account"),
            ("ünï", "n"),
        ];
        for (name, want) in cases {
            assert_eq!(new_id(name, taken), want, "{name}");
        }
    }

    #[test]
    fn a_new_folder_links_what_is_shared_and_keeps_its_own_sign_in() {
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join(".claude");
        std::fs::create_dir_all(claude.join("skills")).unwrap();
        std::fs::write(claude.join("settings.json"), "{}").unwrap();
        std::fs::write(claude.join(".credentials.json"), "secret").unwrap();
        let dir = home.path().join("accounts").join("work");
        let linked = prepare_dir(&dir, "claude", &claude).unwrap();
        assert_eq!(linked, ["settings.json", "skills"]);
        assert!(dir.join("skills").symlink_metadata().unwrap().file_type().is_symlink());
        assert!(!dir.join(".credentials.json").exists(), "the sign-in is never shared");
        assert_eq!(prepare_dir(&dir, "claude", &claude).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn each_account_folder_has_its_own_keychain_item() {
        let work = keychain_service(Path::new("/Users/me/.tidewatch/accounts/work"));
        let personal = keychain_service(Path::new("/Users/me/.tidewatch/accounts/personal"));
        assert_eq!(work, "Claude Code-credentials-0e1464c2");
        assert_eq!(personal, "Claude Code-credentials-80f21330");
    }

    #[test]
    fn a_codex_account_is_signed_in_once_its_auth_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!signed_in("codex", dir.path()));
        std::fs::write(dir.path().join("auth.json"), "{}").unwrap();
        assert!(signed_in("codex", dir.path()));
        assert!(!signed_in("gemini", dir.path()));
    }

    #[test]
    fn a_sign_in_tab_runs_the_clis_login_then_stays_a_shell() {
        let cases = [
            ("claude", Some("claude auth login; exec /bin/zsh -l -i")),
            ("codex", Some("codex login; exec /bin/zsh -l -i")),
            ("gemini", None),
        ];
        for (agent, want) in cases {
            assert_eq!(sign_in_script(agent, "/bin/zsh").as_deref(), want, "{agent}");
        }
    }

    #[test]
    fn the_auth_status_says_who_is_signed_in() {
        let cases = [
            (r#"{"loggedIn": true, "email": "a@b.c"}"#, Some(Some("a@b.c".to_owned()))),
            (r#"{"loggedIn": false, "authMethod": "none"}"#, Some(None)),
            ("not json", None),
        ];
        for (text, want) in cases {
            assert_eq!(signed_in_as(text), want, "{text}");
        }
    }
}
