//! Per-provider defaults and agent overrides in `~/.config/tidewatch/profiles.toml`: load, save,
//! first-launch seeding, and the migration of the `[profile.*]` tables older versions wrote.
//!
//! A provider is an agent CLI. `[provider.<id>]` holds what a new tab of that CLI opens with: model,
//! effort, permission level, account and extra arguments. [`LaunchSpec`] is what one launch resolves
//! to. The old `[profile.*]` tables are read, never edited: they turn into provider defaults once and
//! stay so a session saved by an older version still resumes with its own model and effort.
//!
//! A bad file never stops the app: it loads as the defaults (no providers, built-in agents) with a
//! stderr note, and is left on disk for the user to fix.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::accounts::Account;
use crate::agents::{Agent, AgentOverride, AgentTable, ArgList, Level};
use crate::fsutil::save_toml;
use crate::paths::TidewatchPaths;
use crate::prefs::Prefs;

fn no_args(args: &ArgList) -> bool {
    args.is_empty()
}

fn edits() -> Level {
    Level::Edits
}

/// One launch: which agent, with what model and freedom. Resolved from a provider's defaults and
/// what the new-agent form changed, or from a saved tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    /// The agent's display name, what the UI calls the tab's agent.
    pub name: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub level: Level,
    pub extra_args: ArgList,
    /// The `[account.<id>]` the agent signs in with; `None` is the CLI's own folder.
    pub account: Option<String>,
}

impl LaunchSpec {
    /// The effort a launch passes: the spec's own, else the model's default, else none.
    #[must_use]
    pub fn effective_effort(&self) -> Option<&str> {
        let own = self.effort.as_deref().filter(|effort| !effort.is_empty());
        own.or_else(|| default_effort_for(&self.agent, self.model.as_deref().unwrap_or_default()))
    }

    /// The same launch on `model`. An effort that was only the old model's default follows the new
    /// model; one picked on purpose stays.
    #[must_use]
    pub fn with_model(self, model: Option<String>) -> Self {
        let old_default =
            default_effort_for(&self.agent, self.model.as_deref().unwrap_or_default());
        let followed = self.effort.is_none() || self.effort.as_deref() == old_default;
        Self { effort: if followed { None } else { self.effort }, model, ..self }
    }
}

/// A model name the new-agent form offers beside the CLI's own, for a beta model no list knows yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomModel {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub beta: bool,
    /// The effort a tab on this model starts with unless one is picked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// `[provider.<id>]`: what a new agent of that CLI opens with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDefaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default = "edits", rename = "level", alias = "permissions")]
    pub level: Level,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "no_args")]
    pub extra_args: ArgList,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_models: Vec<CustomModel>,
}

impl ProviderDefaults {
    /// The effort a custom model of this provider is listed with, if it is listed with one.
    #[must_use]
    pub fn custom_effort(&self, model: &str) -> Option<&str> {
        let custom = self.custom_models.iter().find(|custom| custom.name == model)?;
        custom.effort.as_deref().filter(|effort| !effort.is_empty())
    }

    /// The effort a model starts with when nobody picked one: its custom entry's, else the CLI's own default.
    #[must_use]
    pub fn model_effort(&self, agent: &str, model: &str) -> Option<&str> {
        self.custom_effort(model).or_else(|| default_effort_for(agent, model))
    }
}

impl Default for ProviderDefaults {
    fn default() -> Self {
        Self {
            model: None,
            effort: None,
            level: Level::Edits,
            account: None,
            extra_args: ArgList::default(),
            custom_models: Vec::new(),
        }
    }
}

/// A `[profile.<id>]` of an older version. Kept only to resume saved tabs and to derive provider
/// defaults from; nothing in the app edits one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyProfile {
    #[serde(default)]
    pub name: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "permissions", alias = "level")]
    pub level: Level,
    #[serde(default, skip_serializing_if = "no_args")]
    pub extra_args: ArgList,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

impl LegacyProfile {
    fn defaults(&self) -> ProviderDefaults {
        ProviderDefaults {
            model: self.model.clone(),
            effort: self.effort.clone(),
            level: self.level,
            account: self.account.clone(),
            extra_args: self.extra_args.clone(),
            custom_models: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Providers {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provider: BTreeMap<String, ProviderDefaults>,
    #[serde(default)]
    pub agent: BTreeMap<String, AgentOverride>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub account: BTreeMap<String, Account>,
    #[serde(default, rename = "profile", skip_serializing_if = "BTreeMap::is_empty")]
    pub legacy: BTreeMap<String, LegacyProfile>,
}

/// Agents ordered by how good a default they make: verified ones first, Codex last.
const SEED_ORDER: [&str; 4] = ["claude", "gemini", "copilot", "codex"];

impl Providers {
    /// Parses the file text. A legacy profile without a `name` is named after its key.
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut parsed: Self = toml::from_str(text)?;
        for (id, profile) in &mut parsed.legacy {
            if profile.name.is_empty() {
                profile.name.clone_from(id);
            }
        }
        Ok(parsed)
    }

    /// A missing file is the defaults. An unreadable or invalid one is the defaults plus a stderr note.
    #[must_use]
    pub fn load(file: &Path) -> Self {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("tidewatch: cannot read {} ({e}); using defaults", file.display());
                return Self::default();
            }
        };
        Self::parse(&text).unwrap_or_else(|e| {
            eprintln!("tidewatch: profiles.toml is invalid ({e}); using defaults");
            Self::default()
        })
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        save_toml(file, self)
    }

    /// First launch: when `profiles.toml` does not exist, seed defaults for the agents found on
    /// `path_var` and write the file. Afterwards it only loads, so the user's edits are never
    /// reseeded. A file with `[profile.*]` tables and no `[provider.*]` for their agents gets the
    /// provider defaults derived from them and is rewritten once.
    #[must_use]
    pub fn load_or_seed(paths: &TidewatchPaths, path_var: Option<&OsStr>) -> Self {
        let file = paths.profiles_file();
        if file.exists() {
            let mut providers = Self::load(&file);
            let preferred = Prefs::load(paths).new_tab.agent;
            if providers.migrate_legacy(preferred.as_deref())
                && let Err(e) = providers.save(&file)
            {
                eprintln!("tidewatch: cannot write {} ({e})", file.display());
            }
            return providers;
        }
        let found = AgentTable::builtin().found_on_path(path_var);
        let seeded = Self::seeded(&found);
        if let Err(e) = seeded.save(&file) {
            eprintln!("tidewatch: cannot write {} ({e})", file.display());
        }
        seeded
    }

    /// Gives each agent that has legacy profiles and no `[provider.<id>]` the defaults of one of
    /// them: the one the new-tab setting named (`preferred`, a profile key), else the first by key.
    /// Returns whether anything changed.
    pub fn migrate_legacy(&mut self, preferred: Option<&str>) -> bool {
        let mut changed = false;
        let preferred = preferred.and_then(|key| self.legacy.get(key));
        let mut derived: BTreeMap<String, ProviderDefaults> = BTreeMap::new();
        for profile in self.legacy.values() {
            if !self.provider.contains_key(&profile.agent) {
                derived.entry(profile.agent.clone()).or_insert_with(|| profile.defaults());
            }
        }
        if let Some(profile) = preferred
            && derived.contains_key(&profile.agent)
        {
            derived.insert(profile.agent.clone(), profile.defaults());
        }
        for (agent, defaults) in derived {
            self.provider.insert(agent, defaults);
            changed = true;
        }
        changed
    }

    /// Defaults for each agent in `found` that Tidewatch knows. Claude opens on opus at its default
    /// effort, every agent at Auto edit.
    #[must_use]
    pub fn seeded(found: &[String]) -> Self {
        let table = AgentTable::builtin();
        let provider = SEED_ORDER
            .iter()
            .filter(|id| found.iter().any(|f| f == *id))
            .filter_map(|id| table.get(id))
            .map(|agent| (agent.id.clone(), seed_defaults(agent)))
            .collect();
        Self { provider, ..Self::default() }
    }

    /// What a new agent of `agent` opens with: its `[provider.<id>]`, else the plain defaults.
    #[must_use]
    pub fn defaults(&self, agent: &str) -> ProviderDefaults {
        self.provider.get(agent).cloned().unwrap_or_default()
    }

    /// The launch a new agent of `agent` starts with, before the form changes anything.
    #[must_use]
    pub fn spec(&self, agent: &Agent) -> LaunchSpec {
        let defaults = self.defaults(&agent.id);
        LaunchSpec {
            name: agent.name.clone(),
            agent: agent.id.clone(),
            model: defaults.model,
            effort: defaults.effort,
            level: defaults.level,
            extra_args: defaults.extra_args,
            account: defaults.account,
        }
    }

    /// The legacy profile a saved tab names, by key or by display name.
    #[must_use]
    pub fn legacy_profile(&self, key: &str) -> Option<&LegacyProfile> {
        self.legacy.get(key).or_else(|| self.legacy.values().find(|p| p.name == key))
    }

    /// The agent a legacy profile key runs. A new-tab setting saved before providers holds a key.
    #[must_use]
    pub fn legacy_agent(&self, key: &str) -> Option<&str> {
        self.legacy_profile(key).map(|profile| profile.agent.as_str())
    }

    /// Built-in agents with this file's `[agent.<id>]` changes applied, plus its custom agents.
    #[must_use]
    pub fn agent_table(&self) -> AgentTable {
        AgentTable::with_overrides(&self.agent)
    }
}

fn seed_defaults(agent: &Agent) -> ProviderDefaults {
    let mut defaults = ProviderDefaults::default();
    if agent.id == "claude" {
        defaults.model = Some("opus".to_owned());
        defaults.effort = default_effort("opus").map(str::to_owned);
    }
    defaults
}

/// The effort a Claude model runs at when nobody picked one: opus medium, sonnet high, haiku xhigh.
/// Matches the model family anywhere in the name, ignoring case; any other model has no default.
#[must_use]
pub fn default_effort(model: &str) -> Option<&'static str> {
    let model = model.to_ascii_lowercase();
    [("opus", "medium"), ("sonnet", "high"), ("haiku", "xhigh")]
        .into_iter()
        .find_map(|(family, effort)| model.contains(family).then_some(effort))
}

/// The model names an agent's CLI is known to take, what the new-agent form lists before the custom ones.
#[must_use]
pub fn known_models(agent: &str) -> &'static [&'static str] {
    if agent == "claude" { &["opus", "sonnet", "haiku"] } else { &[] }
}

/// `default_effort` for what an agent runs: only Claude's own models have one.
#[must_use]
pub fn default_effort_for(agent: &str, model: &str) -> Option<&'static str> {
    (agent == "claude").then(|| default_effort(model)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    const OWNERS_FILE: &str = "[profile.builder]\nname = \"Builder\"\nagent = \"claude\"\n\
        model = \"opus\"\neffort = \"medium\"\npermissions = \"yolo\"\n\
        [profile.scanner]\nname = \"Scanner\"\nagent = \"claude\"\nmodel = \"haiku\"\n\
        effort = \"xhigh\"\npermissions = \"plan\"\n\
        [profile.codex-reviewer]\nname = \"Codex Reviewer\"\nagent = \"codex\"\npermissions = \"plan\"\n\
        [profile.copilot-builder]\nname = \"Copilot Builder\"\nagent = \"copilot\"\n\
        model = \"claude-sonnet-4.5\"\npermissions = \"edits\"\n\
        [profile.copilot-reviewer]\nname = \"Copilot Reviewer\"\nagent = \"copilot\"\n\
        permissions = \"plan\"\n\
        [account.work]\nname = \"Work\"\nagent = \"claude\"\n";

    fn path_with(bins: &[&str]) -> (tempfile::TempDir, std::ffi::OsString) {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        for bin in bins {
            let file = dir.path().join(bin);
            std::fs::write(&file, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = std::env::join_paths([dir.path()]).unwrap();
        (dir, path)
    }

    fn saved(text: &str) -> (tempfile::TempDir, TidewatchPaths) {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(paths.profiles_file(), text).unwrap();
        (home, paths)
    }

    fn summary(defaults: &ProviderDefaults) -> (Option<&str>, Option<&str>, Level) {
        (defaults.model.as_deref(), defaults.effort.as_deref(), defaults.level)
    }

    #[test]
    fn seeding_gives_each_found_agent_its_defaults_and_only_claude_a_model() {
        let seeded = Providers::seeded(&found(&["codex", "claude", "gemini"]));
        let ids: Vec<_> = seeded.provider.keys().map(String::as_str).collect();
        assert_eq!(ids, ["claude", "codex", "gemini"]);
        assert_eq!(
            summary(&seeded.provider["claude"]),
            (Some("opus"), Some("medium"), Level::Edits)
        );
        assert_eq!(summary(&seeded.provider["codex"]), (None, None, Level::Edits));
        assert!(seeded.legacy.is_empty());
    }

    #[test]
    fn no_agents_found_seeds_nothing() {
        assert_eq!(Providers::seeded(&[]), Providers::default());
    }

    #[test]
    fn nothing_is_seeded_at_yolo() {
        let seeded = Providers::seeded(&found(&["claude", "codex", "gemini", "copilot"]));
        assert!(seeded.provider.values().all(|p| p.level != Level::Yolo));
    }

    const WITH_CUSTOM: &str = "[provider.claude]\nmodel = \"opus\"\n\
        custom_models = [{ name = \"claude-next-beta\", beta = true, effort = \"high\" }, \
        { name = \"claude-plain\" }]\n";

    #[test]
    fn custom_models_load_with_their_beta_flag_and_effort() {
        let providers = Providers::parse(WITH_CUSTOM).unwrap();
        let models = &providers.provider["claude"].custom_models;
        assert_eq!(
            models,
            &[
                CustomModel {
                    name: "claude-next-beta".into(),
                    beta: true,
                    effort: Some("high".into())
                },
                CustomModel { name: "claude-plain".into(), beta: false, effort: None },
            ]
        );
    }

    #[test]
    fn custom_models_survive_a_save_and_load() {
        let providers = Providers::parse(WITH_CUSTOM).unwrap();
        let (_home, paths) = saved("");
        providers.save(&paths.profiles_file()).unwrap();
        let text = std::fs::read_to_string(paths.profiles_file()).unwrap();
        assert!(!text.contains("beta = false"), "{text}");
        assert_eq!(Providers::load(&paths.profiles_file()), providers);
    }

    #[test]
    fn a_file_without_custom_models_loads_unchanged_and_writes_no_key() {
        let old = "[provider.claude]\nmodel = \"opus\"\neffort = \"medium\"\n";
        let providers = Providers::parse(old).unwrap();
        assert_eq!(providers.provider["claude"].custom_models, Vec::<CustomModel>::new());
        let (_home, paths) = saved("");
        providers.save(&paths.profiles_file()).unwrap();
        let text = std::fs::read_to_string(paths.profiles_file()).unwrap();
        assert!(!text.contains("custom_models"), "{text}");
        assert_eq!(Providers::load(&paths.profiles_file()), providers);
    }

    #[test]
    fn a_custom_models_effort_is_the_default_of_that_model() {
        let defaults = &Providers::parse(WITH_CUSTOM).unwrap().provider["claude"];
        let cases = [
            ("claude-next-beta", Some("high")),
            ("claude-plain", None),
            ("opus", Some("medium")),
            ("unlisted", None),
        ];
        for (model, want) in cases {
            assert_eq!(defaults.model_effort("claude", model), want, "model {model:?}");
        }
    }

    #[test]
    fn only_claude_has_known_model_names() {
        assert_eq!(known_models("claude"), ["opus", "sonnet", "haiku"]);
        for agent in ["codex", "gemini", "copilot", "custom"] {
            assert_eq!(known_models(agent), Vec::<&str>::new(), "{agent}");
        }
    }

    #[test]
    fn the_default_effort_follows_the_model_family() {
        let cases = [
            ("opus", Some("medium")),
            ("claude-opus-5-5", Some("medium")),
            ("OPUS", Some("medium")),
            ("sonnet", Some("high")),
            ("sonnet[1m]", Some("high")),
            ("claude-sonnet-5-5", Some("high")),
            ("haiku", Some("xhigh")),
            ("Claude-Haiku-4-5", Some("xhigh")),
            ("gpt-5", None),
            ("gemini-2.5-pro", None),
            ("", None),
        ];
        for (model, want) in cases {
            assert_eq!(default_effort(model), want, "model {model:?}");
        }
    }

    #[test]
    fn only_claude_gets_a_default_effort() {
        assert_eq!(default_effort_for("claude", "haiku"), Some("xhigh"));
        assert_eq!(default_effort_for("copilot", "claude-haiku-4.5"), None);
    }

    #[test]
    fn a_spec_takes_the_providers_defaults_and_the_agents_display_name() {
        let providers = Providers::seeded(&found(&["claude"]));
        let table = providers.agent_table();
        let spec = providers.spec(table.get("claude").unwrap());
        assert_eq!(
            (spec.name.as_str(), spec.model.as_deref(), spec.level, spec.account.as_deref()),
            ("Claude Code", Some("opus"), Level::Edits, None)
        );
        assert_eq!(spec.effective_effort(), Some("medium"));
        let bare = providers.spec(table.get("codex").unwrap());
        assert_eq!(
            (bare.model.as_deref(), bare.effective_effort(), bare.level),
            (None, None, Level::Edits)
        );
    }

    #[test]
    fn a_new_model_keeps_an_effort_picked_on_purpose_and_drops_one_that_was_the_old_default() {
        let spec = |model: &str, effort: Option<&str>| LaunchSpec {
            name: "Claude Code".into(),
            agent: "claude".into(),
            model: Some(model.into()),
            effort: effort.map(str::to_owned),
            level: Level::Edits,
            extra_args: ArgList::default(),
            account: None,
        };
        let cases = [
            (spec("opus", Some("medium")), "haiku", None),
            (spec("opus", None), "haiku", None),
            (spec("opus", Some("max")), "haiku", Some("max")),
            (spec("haiku", Some("xhigh")), "sonnet", None),
        ];
        for (before, model, effort) in cases {
            let after = before.clone().with_model(Some(model.into()));
            assert_eq!((after.model.as_deref(), after.effort.as_deref()), (Some(model), effort));
        }
        let mut codex = spec("gpt-5", Some("high"));
        codex.agent = "codex".into();
        assert_eq!(codex.with_model(Some("o3".into())).effort.as_deref(), Some("high"));
    }

    #[test]
    fn the_owners_profiles_become_one_default_per_agent_from_the_first_profile() {
        let mut providers = Providers::parse(OWNERS_FILE).unwrap();
        assert!(providers.migrate_legacy(None));
        let ids: Vec<_> = providers.provider.keys().map(String::as_str).collect();
        assert_eq!(ids, ["claude", "codex", "copilot"]);
        assert_eq!(
            summary(&providers.provider["claude"]),
            (Some("opus"), Some("medium"), Level::Yolo)
        );
        assert_eq!(summary(&providers.provider["codex"]), (None, None, Level::Plan));
        assert_eq!(
            summary(&providers.provider["copilot"]),
            (Some("claude-sonnet-4.5"), None, Level::Edits)
        );
    }

    #[test]
    fn the_profile_the_new_tab_setting_named_wins_for_its_agent() {
        let mut providers = Providers::parse(OWNERS_FILE).unwrap();
        assert!(providers.migrate_legacy(Some("scanner")));
        assert_eq!(
            summary(&providers.provider["claude"]),
            (Some("haiku"), Some("xhigh"), Level::Plan)
        );
        assert_eq!(summary(&providers.provider["copilot"]).2, Level::Edits);
        let mut unknown = Providers::parse(OWNERS_FILE).unwrap();
        unknown.migrate_legacy(Some("gone"));
        assert_eq!(unknown.provider["claude"].model.as_deref(), Some("opus"));
    }

    #[test]
    fn migrating_never_overwrites_a_provider_the_file_already_has() {
        let mut providers = Providers::parse(OWNERS_FILE).unwrap();
        providers.provider.insert(
            "claude".into(),
            ProviderDefaults { model: Some("sonnet".into()), ..ProviderDefaults::default() },
        );
        assert!(providers.migrate_legacy(Some("scanner")));
        assert_eq!(providers.provider["claude"].model.as_deref(), Some("sonnet"));
        assert!(!providers.migrate_legacy(Some("scanner")));
    }

    #[test]
    fn loading_the_owners_file_migrates_once_and_keeps_the_profiles_and_accounts() {
        let (_home, paths) = saved(OWNERS_FILE);
        let loaded = Providers::load_or_seed(&paths, Some(OsStr::new("")));
        assert_eq!(loaded.provider.len(), 3);
        assert_eq!(loaded.legacy.len(), 5);
        assert!(loaded.account.contains_key("work"));
        let rewritten = std::fs::read_to_string(paths.profiles_file()).unwrap();
        assert!(rewritten.contains("[provider.claude]"), "{rewritten}");
        assert_eq!(Providers::load(&paths.profiles_file()), loaded);
        assert_eq!(Providers::load_or_seed(&paths, Some(OsStr::new(""))), loaded);
        assert_eq!(std::fs::read_to_string(paths.profiles_file()).unwrap(), rewritten);
    }

    #[test]
    fn loading_reads_the_new_tab_setting_for_the_default_profile() {
        let (_home, paths) = saved(OWNERS_FILE);
        std::fs::write(paths.prefs_file(), "[new_tab]\nagent = \"scanner\"\n").unwrap();
        let loaded = Providers::load_or_seed(&paths, Some(OsStr::new("")));
        assert_eq!(loaded.provider["claude"].model.as_deref(), Some("haiku"));
    }

    #[test]
    fn a_saved_tab_finds_its_legacy_profile_by_key_or_by_name() {
        let providers = Providers::parse(OWNERS_FILE).unwrap();
        for key in ["scanner", "Scanner"] {
            let found = providers.legacy_profile(key).unwrap();
            assert_eq!(
                (
                    found.agent.as_str(),
                    found.model.as_deref(),
                    found.effort.as_deref(),
                    found.level
                ),
                ("claude", Some("haiku"), Some("xhigh"), Level::Plan),
                "key {key}"
            );
        }
        assert_eq!(providers.legacy_agent("codex-reviewer"), Some("codex"));
        assert_eq!(providers.legacy_profile("nope"), None);
    }

    #[test]
    fn a_file_without_profiles_or_providers_is_not_rewritten() {
        let text = "# mine\n[agent.aider]\nbin = \"aider\"\n";
        let (_home, paths) = saved(text);
        let loaded = Providers::load_or_seed(&paths, Some(OsStr::new("")));
        assert!(loaded.provider.is_empty());
        assert_eq!(std::fs::read_to_string(paths.profiles_file()).unwrap(), text);
    }

    #[test]
    fn round_trip_keeps_providers_agent_overrides_and_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("profiles.toml");
        let mut providers = Providers::seeded(&found(&["claude", "copilot"]));
        providers.provider.get_mut("claude").unwrap().extra_args =
            ArgList(vec!["--verbose".into(), "two words".into()]);
        providers.provider.get_mut("copilot").unwrap().account = Some("work".into());
        providers.agent = toml::from_str::<Providers>(
            "[agent.claude.permissions]\nedits = \"--permission-mode acceptEdits --verbose\"\n\
             [agent.aider]\nbin = \"aider\"\n[agent.aider.permissions]\nplan = \"--chat-mode ask\"\n\
             [account.work]\nname = \"Work\"\nagent = \"claude\"\n",
        )
        .unwrap()
        .agent;
        providers.save(&file).unwrap();
        assert_eq!(Providers::load(&file), providers);
        assert_eq!(providers.agent_table().get("aider").unwrap().bin, "aider");
    }

    #[test]
    fn provider_tables_parse_with_defaults_and_both_level_keys() {
        let parsed = Providers::parse(
            "[provider.claude]\nmodel = \"opus\"\neffort = \"high\"\nlevel = \"auto\"\n\
             extra_args = \"--verbose --foo\"\naccount = \"work\"\n\
             [provider.codex]\npermissions = \"plan\"\n[provider.gemini]\n",
        )
        .unwrap();
        let claude = &parsed.provider["claude"];
        assert_eq!(summary(claude), (Some("opus"), Some("high"), Level::Auto));
        assert_eq!(claude.extra_args.0, ["--verbose", "--foo"]);
        assert_eq!(claude.account.as_deref(), Some("work"));
        assert_eq!(parsed.provider["codex"].level, Level::Plan);
        assert_eq!(parsed.provider["gemini"], ProviderDefaults::default());
    }

    #[test]
    fn a_legacy_table_with_setup_house_style_or_never_push_still_loads() {
        let parsed = Providers::parse(
            "[profile.builder]\nagent = \"claude\"\npermissions = \"edits\"\nsetup = \"npm ci\"\n\
             house_style = false\nnever_push = true\n[profile.old]\nagent = \"gemini\"\nlevel = \"plan\"\n",
        )
        .unwrap();
        assert_eq!(parsed.legacy["builder"].level, Level::Edits);
        let old = &parsed.legacy["old"];
        assert_eq!((old.name.as_str(), old.level), ("old", Level::Plan));
    }

    #[test]
    fn bad_file_loads_as_defaults_and_stays_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("profiles.toml");
        for bad in [
            "[[[",
            "[profile.x]\nagent = \"claude\"\npermissions = \"godmode\"\n",
            "[profile.x]\npermissions = \"plan\"\n",
            "[provider.x]\nlevel = \"godmode\"\n",
        ] {
            std::fs::write(&file, bad).unwrap();
            assert_eq!(Providers::load(&file), Providers::default(), "text {bad:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
        }
    }

    #[test]
    fn missing_file_loads_as_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Providers::load(&dir.path().join("none.toml")), Providers::default());
    }

    #[test]
    fn first_launch_seeds_from_path_writes_the_file_then_never_reseeds() {
        let home = tempfile::tempdir().unwrap();
        let paths = TidewatchPaths::new(home.path());
        let (_bin_dir, path) = path_with(&["claude", "copilot"]);

        let first = Providers::load_or_seed(&paths, Some(&path));
        assert_eq!(first.provider.keys().collect::<Vec<_>>(), ["claude", "copilot"]);
        assert!(paths.profiles_file().exists());

        let mut edited = first.clone();
        edited.provider.remove("copilot");
        edited.save(&paths.profiles_file()).unwrap();
        let (_other_dir, other_path) = path_with(&["claude", "gemini", "codex"]);
        assert_eq!(Providers::load_or_seed(&paths, Some(&other_path)), edited);
    }

    #[test]
    fn first_launch_with_a_bad_file_does_not_overwrite_it() {
        let (_home, paths) = saved("[[[");
        let (_bin_dir, path) = path_with(&["claude"]);
        assert_eq!(Providers::load_or_seed(&paths, Some(&path)), Providers::default());
        assert_eq!(std::fs::read_to_string(paths.profiles_file()).unwrap(), "[[[");
    }
}
