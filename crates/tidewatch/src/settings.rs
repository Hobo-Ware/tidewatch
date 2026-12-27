//! What the settings view holds: the provider and window editors and which page shows.
//! Pure state; `settings_view` draws it and the app saves what `Save` builds.

use tidewatch_core::providers::Providers;

use tidewatch_core::prefs::WindowPrefs;

use crate::accounts_view;
use crate::font_view;
use crate::login_item;
use crate::provider_editor;
use crate::setup_editor;
use crate::sync_view;
use crate::window_settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    General,
    Providers,
    Accounts,
    Trust,
    Shortcuts,
    HouseStyle,
    WorktreeSetup,
}

pub(crate) struct Settings {
    pub(crate) section: Section,
    pub(crate) providers: provider_editor::Editor,
    pub(crate) window: window_settings::Editor,
    pub(crate) font: font_view::Picker,
    pub(crate) login: login_item::Row,
    pub(crate) setup: setup_editor::Editor,
    pub(crate) sync: sync_view::Editor,
    pub(crate) account_form: accounts_view::Form,
}

impl Settings {
    /// `agents` are `(id, display name)` of every agent in the table.
    pub(crate) fn new(
        providers: &Providers,
        agents: &[(String, String)],
        window: &WindowPrefs,
    ) -> Self {
        Self {
            section: Section::Providers,
            providers: provider_editor::Editor::new(providers, agents),
            window: window_settings::Editor::new(window),
            font: font_view::Picker::default(),
            login: login_item::Row::default(),
            setup: setup_editor::Editor::default(),
            sync: sync_view::Editor::default(),
            account_form: accounts_view::Form::default(),
        }
    }

    pub(crate) fn sections(&self) -> [(Section, &'static str, bool); 7] {
        [
            (Section::General, "General", false),
            (Section::Providers, "Providers", self.providers.dirty),
            (Section::Accounts, "Accounts", false),
            (Section::Trust, "Folder trust", false),
            (Section::Shortcuts, "Shortcuts", false),
            (Section::HouseStyle, "House style", false),
            (Section::WorktreeSetup, "Worktree setup", false),
        ]
    }

    /// The providers were replaced on disk by a sync. A page with unsaved edits keeps its drafts; a
    /// page without any shows what arrived.
    pub(crate) fn pulled(&mut self, providers: &Providers, agents: &[(String, String)]) {
        if !self.providers.dirty {
            let selected = self.providers.selected;
            self.providers = provider_editor::Editor::new(providers, agents);
            self.providers.selected = selected.min(self.providers.drafts.len().saturating_sub(1));
        }
    }

    pub(crate) fn providers_saved(&mut self, providers: &Providers) {
        self.providers.saved(providers.clone());
    }
}

/// Unsaved provider edits of a Settings screen that was left, shown again when it reopens.
#[derive(Default)]
pub(crate) struct Parked(Option<provider_editor::Editor>);

impl Parked {
    pub(crate) fn close(&mut self, settings: &mut Option<Settings>) {
        if let Some(closed) = settings.take()
            && closed.providers.dirty
        {
            self.0 = Some(closed.providers);
        }
    }

    pub(crate) fn reopen(&mut self, settings: &mut Settings, providers: &Providers) {
        if let Some(mut editor) = self.0.take() {
            editor.accounts_saved(providers.clone());
            settings.providers = editor;
        }
    }

    pub(crate) fn saved(&mut self) {
        self.0 = None;
    }

    pub(crate) fn save_failed(&mut self, message: &str) {
        if let Some(editor) = &mut self.0 {
            editor.save_failed(message.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agents() -> Vec<(String, String)> {
        vec![
            ("claude".to_owned(), "Claude Code".to_owned()),
            ("codex".to_owned(), "Codex".to_owned()),
        ]
    }

    fn settings() -> Settings {
        let providers = Providers::seeded(&["claude".to_owned(), "codex".to_owned()]);
        Settings::new(&providers, &agents(), &WindowPrefs::default())
    }

    fn pulled_providers() -> Providers {
        let mut providers = Providers::seeded(&["claude".to_owned()]);
        providers.provider.get_mut("claude").unwrap().model = Some("sonnet".into());
        providers
    }

    #[test]
    fn unsaved_provider_edits_are_back_when_settings_opens_again() {
        let mut open = Some(settings());
        let page = open.as_mut().unwrap();
        page.providers.drafts[0].model = "haiku".into();
        page.providers.touched();
        let mut parked = Parked::default();
        parked.close(&mut open);
        assert!(open.is_none());
        parked.save_failed("Could not save: disk full");
        let mut reopened = settings();
        parked.reopen(&mut reopened, &pulled_providers());
        assert_eq!(reopened.providers.drafts[0].model, "haiku");
        assert!(reopened.providers.dirty);
        assert_eq!(reopened.providers.error.as_deref(), Some("Could not save: disk full"));
    }

    #[test]
    fn a_page_without_edits_or_already_saved_reopens_from_disk() {
        for edited in [false, true] {
            let mut open = Some(settings());
            let page = open.as_mut().unwrap();
            page.providers.drafts[0].model = "haiku".into();
            if edited {
                page.providers.touched();
            }
            let mut parked = Parked::default();
            parked.close(&mut open);
            if edited {
                parked.saved();
            }
            let mut reopened = settings();
            parked.reopen(&mut reopened, &pulled_providers());
            assert!(!reopened.providers.dirty, "edited: {edited}");
            assert_ne!(reopened.providers.drafts[0].model, "haiku", "edited: {edited}");
        }
    }

    #[test]
    fn a_pull_replaces_the_page_nobody_edited() {
        let mut settings = settings();
        settings.pulled(&pulled_providers(), &agents());
        assert_eq!(settings.providers.drafts[0].model, "sonnet");
        assert!(!settings.providers.dirty);
    }

    #[test]
    fn a_pull_never_throws_away_a_page_with_unsaved_edits() {
        let mut settings = settings();
        settings.providers.drafts[0].model = "mine".into();
        settings.providers.touched();
        settings.pulled(&pulled_providers(), &agents());
        assert_eq!(settings.providers.drafts[0].model, "mine");
        assert!(settings.providers.dirty);
    }

    #[test]
    fn the_selection_stays_in_range_when_the_pull_has_fewer_agents() {
        let mut settings = settings();
        settings.providers.selected = 1;
        settings.pulled(&pulled_providers(), &agents()[..1]);
        assert_eq!(settings.providers.selected, 0);
    }

    #[test]
    fn settings_open_on_providers_with_nothing_unsaved() {
        let settings = settings();
        assert_eq!(settings.section, Section::Providers);
        assert_eq!(
            settings.sections(),
            [
                (Section::General, "General", false),
                (Section::Providers, "Providers", false),
                (Section::Accounts, "Accounts", false),
                (Section::Trust, "Folder trust", false),
                (Section::Shortcuts, "Shortcuts", false),
                (Section::HouseStyle, "House style", false),
                (Section::WorktreeSetup, "Worktree setup", false),
            ]
        );
        assert!(!settings.providers.dirty);
    }

    #[test]
    fn an_item_is_marked_only_while_its_own_page_has_unsaved_edits() {
        let mut settings = settings();
        let marks: Vec<bool> = settings.sections().iter().map(|item| item.2).collect();
        assert_eq!(marks, [false; 7]);
        settings.providers.touched();
        let marks: Vec<bool> = settings.sections().iter().map(|item| item.2).collect();
        assert_eq!(marks, [false, true, false, false, false, false, false]);
    }
}
