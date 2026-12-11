//! The settings editor's state for the provider defaults in `profiles.toml`: one draft per agent,
//! text in and out of the fields, validation and the providers to save. No drawing;
//! `providers_view` draws it.
//!
//! Saving rewrites the whole file, so comments in it are not kept. The `[agent.<id>]`, `[account.<id>]`
//! and legacy `[profile.<id>]` tables are carried over untouched; the Accounts page saves the accounts.

use std::collections::BTreeMap;

use tidewatch_core::accounts::{self, Account};
use tidewatch_core::agents::{ArgList, Level};
use tidewatch_core::providers::{CustomModel, ProviderDefaults, Providers, default_effort};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) agent: String,
    pub(crate) name: String,
    pub(crate) model: String,
    pub(crate) effort: String,
    pub(crate) level: Level,
    pub(crate) extra_args: String,
    /// The account id, empty for the CLI's own folder.
    pub(crate) account: String,
    /// The rows of the Custom models list, blank names and all until the save drops them.
    pub(crate) custom_models: Vec<CustomModel>,
}

impl Draft {
    fn from_defaults(agent: &str, name: &str, defaults: &ProviderDefaults) -> Self {
        Self {
            agent: agent.to_owned(),
            name: name.to_owned(),
            model: defaults.model.clone().unwrap_or_default(),
            effort: defaults.effort.clone().unwrap_or_default(),
            level: defaults.level,
            extra_args: shell_words::join(defaults.extra_args.iter()),
            account: defaults.account.clone().unwrap_or_default(),
            custom_models: defaults.custom_models.clone(),
        }
    }

    pub(crate) fn follow_model(&mut self, previous_model: &str) {
        let followed = default_effort(previous_model).unwrap_or_default();
        if self.effort.trim() == followed {
            self.effort = default_effort(&self.model).unwrap_or_default().to_owned();
        }
    }

    /// The custom models to save: names trimmed, rows with no name dropped, an empty effort left out.
    fn listed_models(&self) -> Vec<CustomModel> {
        self.custom_models
            .iter()
            .filter(|model| !model.name.trim().is_empty())
            .map(|model| CustomModel {
                name: model.name.trim().to_owned(),
                beta: model.beta,
                effort: model.effort.clone().filter(|effort| !effort.trim().is_empty()),
            })
            .collect()
    }

    fn to_defaults(&self) -> Result<ProviderDefaults, String> {
        let extra = shell_words::split(&self.extra_args)
            .map_err(|e| format!("{}: extra arguments: {e}", self.name))?;
        let optional = |text: &str| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
        Ok(ProviderDefaults {
            model: optional(&self.model),
            effort: optional(&self.effort),
            level: self.level,
            account: optional(&self.account),
            extra_args: ArgList(extra),
            custom_models: self.listed_models(),
        })
    }
}

pub(crate) struct Editor {
    base: Providers,
    pub(crate) drafts: Vec<Draft>,
    pub(crate) selected: usize,
    pub(crate) error: Option<String>,
    pub(crate) dirty: bool,
    pub(crate) saving: bool,
}

impl Editor {
    /// `agents` are `(id, display name)` for every agent in the table.
    pub(crate) fn new(providers: &Providers, agents: &[(String, String)]) -> Self {
        Self {
            base: providers.clone(),
            drafts: drafts_of(providers, agents),
            selected: 0,
            error: None,
            dirty: false,
            saving: false,
        }
    }

    pub(crate) fn selected_draft(&mut self) -> Option<&mut Draft> {
        self.drafts.get_mut(self.selected)
    }

    pub(crate) fn select(&mut self, index: usize) {
        if index < self.drafts.len() {
            self.selected = index;
        }
    }

    pub(crate) fn touched(&mut self) {
        self.dirty = true;
        self.error = None;
    }

    /// The providers to write: every draft validated, the other tables as loaded. A provider that
    /// is still the plain default and was not in the file is left out.
    pub(crate) fn build(&self) -> Result<Providers, String> {
        let mut provider = BTreeMap::new();
        for draft in &self.drafts {
            let defaults = draft.to_defaults()?;
            if self.base.provider.contains_key(&draft.agent)
                || defaults != ProviderDefaults::default()
            {
                provider.insert(draft.agent.clone(), defaults);
            }
        }
        Ok(Providers { provider, ..self.base.clone() })
    }

    /// Saved: the written providers become the baseline.
    pub(crate) fn saved(&mut self, providers: Providers) {
        self.base = providers;
        self.saving = false;
        self.dirty = false;
        self.error = None;
    }

    /// The Accounts page saved `providers`: its account table and the defaults that lost a removed
    /// account become the baseline, and unsaved edits to other fields stay unsaved.
    pub(crate) fn accounts_saved(&mut self, providers: Providers) {
        self.base = providers;
    }

    pub(crate) fn accounts(&self) -> &BTreeMap<String, Account> {
        &self.base.account
    }

    /// The saved providers with a new account named `name` for `agent`, and its id.
    pub(crate) fn with_account(&self, name: &str, agent: &str) -> (Providers, String) {
        let mut providers = self.base.clone();
        let id = accounts::new_id(name, |id| providers.account.contains_key(id));
        let account = Account { name: name.trim().to_owned(), agent: agent.to_owned() };
        providers.account.insert(id.clone(), account);
        (providers, id)
    }

    /// The saved providers without account `id`; a provider that used it goes back to the CLI's own
    /// folder, in the drafts too.
    pub(crate) fn without_account(&mut self, id: &str) -> Providers {
        let mut providers = self.base.clone();
        providers.account.remove(id);
        for defaults in providers.provider.values_mut() {
            if defaults.account.as_deref() == Some(id) {
                defaults.account = None;
            }
        }
        for draft in &mut self.drafts {
            if draft.account == id {
                draft.account.clear();
            }
        }
        providers
    }

    pub(crate) fn revert(&mut self) {
        let agents: Vec<(String, String)> =
            self.drafts.iter().map(|d| (d.agent.clone(), d.name.clone())).collect();
        self.drafts = drafts_of(&self.base, &agents);
        self.dirty = false;
        self.error = None;
    }

    pub(crate) fn save_failed(&mut self, message: String) {
        self.saving = false;
        self.error = Some(message);
    }
}

fn drafts_of(providers: &Providers, agents: &[(String, String)]) -> Vec<Draft> {
    agents
        .iter()
        .map(|(id, name)| Draft::from_defaults(id, name, &providers.defaults(id)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agents() -> Vec<(String, String)> {
        vec![
            ("claude".into(), "Claude Code".into()),
            ("codex".into(), "Codex".into()),
            ("gemini".into(), "Gemini CLI".into()),
        ]
    }

    fn editor() -> Editor {
        Editor::new(&Providers::seeded(&["claude".to_owned(), "codex".to_owned()]), &agents())
    }

    #[test]
    fn there_is_one_draft_per_agent_in_table_order_and_untouched_ones_stay_out_of_the_file() {
        let providers = Providers::seeded(&["claude".to_owned(), "codex".to_owned()]);
        let editor = Editor::new(&providers, &agents());
        let ids: Vec<&str> = editor.drafts.iter().map(|d| d.agent.as_str()).collect();
        assert_eq!(ids, ["claude", "codex", "gemini"]);
        assert_eq!(editor.build().unwrap(), providers);
    }

    #[test]
    fn a_changed_default_is_written_even_for_an_agent_the_file_did_not_have() {
        let mut editor = editor();
        editor.drafts[2].level = Level::Plan;
        let built = editor.build().unwrap();
        assert_eq!(built.provider["gemini"].level, Level::Plan);
        editor.drafts[2].level = Level::Edits;
        assert!(!editor.build().unwrap().provider.contains_key("gemini"));
    }

    #[test]
    fn an_account_added_saves_with_the_providers_and_a_provider_keeps_its_pick() {
        let mut editor = editor();
        let (providers, id) = editor.with_account("Work", "claude");
        assert_eq!(id, "work");
        assert_eq!(
            providers.account["work"],
            Account { name: "Work".into(), agent: "claude".into() }
        );
        editor.accounts_saved(providers);
        assert!(!editor.dirty);
        editor.drafts[0].account = "work".into();
        let built = editor.build().unwrap();
        assert_eq!(built.provider["claude"].account.as_deref(), Some("work"));
        assert!(built.account.contains_key("work"), "saving providers keeps the account table");
        assert_eq!(editor.with_account("Work", "claude").1, "work-2");
    }

    #[test]
    fn removing_an_account_moves_its_provider_back_to_the_own_sign_in_and_keeps_other_edits() {
        let mut editor = editor();
        let (mut providers, _) = editor.with_account("Work", "claude");
        providers.provider.get_mut("claude").unwrap().account = Some("work".into());
        editor = Editor::new(&providers, &agents());
        editor.drafts[1].model = "gpt-5".into();
        editor.touched();
        let without = editor.without_account("work");
        assert!(without.account.is_empty());
        assert_eq!(without.provider["claude"].account, None);
        assert_eq!(editor.drafts[0].account, "");
        editor.accounts_saved(without);
        assert!(editor.dirty, "the edited model is still unsaved");
        assert_eq!(editor.build().unwrap().provider["codex"].model.as_deref(), Some("gpt-5"));
    }

    #[test]
    fn an_effort_nobody_chose_follows_the_model_and_a_chosen_one_stays() {
        let mut draft = editor().drafts[0].clone();
        assert_eq!((draft.model.as_str(), draft.effort.as_str()), ("opus", "medium"));
        let steps = [("haiku", "xhigh"), ("sonnet", "high"), ("gpt-5", ""), ("opus", "medium")];
        for (model, want) in steps {
            let previous = std::mem::replace(&mut draft.model, model.to_owned());
            draft.follow_model(&previous);
            assert_eq!(draft.effort, want, "model {model}");
        }
        draft.effort = "max".into();
        let previous = std::mem::replace(&mut draft.model, "sonnet".to_owned());
        draft.follow_model(&previous);
        assert_eq!(draft.effort, "max");
    }

    #[test]
    fn extra_arguments_keep_words_with_spaces_through_edit_and_save() {
        let mut editor = editor();
        editor.drafts[0].extra_args = "--add-dir '../shared lib' --verbose".into();
        let built = editor.build().unwrap();
        assert_eq!(
            built.provider["claude"].extra_args.0,
            ["--add-dir", "../shared lib", "--verbose"]
        );
        let reopened = Editor::new(&built, &agents());
        assert_eq!(reopened.drafts[0].extra_args, "--add-dir '../shared lib' --verbose");
    }

    #[test]
    fn empty_model_and_effort_are_left_out() {
        let mut editor = editor();
        editor.drafts[0].model = "  ".into();
        editor.drafts[0].effort = String::new();
        let defaults = &editor.build().unwrap().provider["claude"];
        assert_eq!((defaults.model.clone(), defaults.effort.clone()), (None, None));
    }

    #[test]
    fn bad_extra_arguments_block_the_save_with_the_agents_name() {
        let mut editor = editor();
        editor.drafts[0].extra_args = "--flag 'unclosed".into();
        let error = editor.build().unwrap_err();
        assert!(error.contains("Claude Code") && error.contains("extra arguments"), "{error}");
    }

    #[test]
    fn the_other_tables_are_carried_over_untouched() {
        let providers = Providers::parse(
            "[provider.claude]\nmodel = \"opus\"\n[agent.aider]\nbin = \"aider\"\n\
             [profile.old]\nagent = \"claude\"\npermissions = \"plan\"\n",
        )
        .unwrap();
        let built = Editor::new(&providers, &agents()).build().unwrap();
        assert_eq!(built.agent, providers.agent);
        assert_eq!(built.legacy, providers.legacy);
        assert!(!built.agent.is_empty() && !built.legacy.is_empty());
    }

    #[test]
    fn saving_clears_the_dirty_flag_and_a_failure_keeps_the_edits() {
        let mut editor = editor();
        editor.touched();
        editor.saving = true;
        editor.save_failed("disk full".into());
        assert_eq!(
            (editor.dirty, editor.saving, editor.error.as_deref()),
            (true, false, Some("disk full"))
        );
        editor.saved(Providers::default());
        assert_eq!((editor.dirty, editor.error.clone()), (false, None));
    }

    #[test]
    fn revert_puts_back_the_saved_defaults_and_keeps_the_selection() {
        let mut editor = editor();
        editor.select(1);
        editor.drafts[1].model = "changed".into();
        editor.drafts[1].level = Level::Yolo;
        editor.touched();
        editor.error = Some("x".into());
        editor.revert();
        assert_eq!(editor.drafts[1].model, "");
        assert_eq!(editor.drafts[1].level, Level::Edits);
        assert_eq!((editor.dirty, editor.error.clone(), editor.selected), (false, None, 1));
    }

    #[test]
    fn selecting_outside_the_list_changes_nothing() {
        let mut editor = editor();
        editor.select(2);
        editor.select(9);
        assert_eq!(editor.selected, 2);
        assert!(!editor.dirty, "choosing an agent is not an edit");
    }

    #[test]
    fn custom_models_round_trip_and_blank_rows_are_dropped() {
        let providers = Providers::parse(
            "[provider.claude]\nmodel = \"opus\"\n\
             custom_models = [{ name = \"next-beta\", beta = true, effort = \"high\" }]\n",
        )
        .unwrap();
        let mut editor = Editor::new(&providers, &agents());
        assert_eq!(editor.drafts[0].custom_models.len(), 1);
        editor.drafts[0]
            .custom_models
            .push(CustomModel { name: "  ".into(), ..Default::default() });
        editor.drafts[0].custom_models.push(CustomModel {
            name: " plain ".into(),
            beta: false,
            effort: Some(" ".into()),
        });
        let built = editor.build().unwrap();
        assert_eq!(
            built.provider["claude"].custom_models,
            [
                CustomModel { name: "next-beta".into(), beta: true, effort: Some("high".into()) },
                CustomModel { name: "plain".into(), beta: false, effort: None },
            ]
        );
    }

    #[test]
    fn a_provider_with_only_custom_models_is_kept_in_the_file() {
        let mut editor = editor();
        editor.drafts[2].custom_models.push(CustomModel { name: "x".into(), ..Default::default() });
        assert_eq!(editor.build().unwrap().provider["gemini"].custom_models.len(), 1);
    }
}
