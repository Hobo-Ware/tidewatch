//! What the app knows about agents: the loaded provider defaults, the agent table built from them and which
//! CLIs were found on `PATH`. Filled by `agent_jobs`, read by the new-tab dialog and the settings.

use std::collections::HashMap;
use std::ffi::OsString;

use tidewatch_core::agents::{Agent, AgentTable};
use tidewatch_core::providers::{LaunchSpec, Providers};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Availability {
    Probing,
    Found(Option<String>),
    Missing,
}

pub(crate) struct Catalog {
    providers: Option<Providers>,
    table: AgentTable,
    availability: HashMap<String, Availability>,
    pub(crate) path: OsString,
}

impl Catalog {
    pub(crate) fn new(path: OsString) -> Self {
        Self { providers: None, table: AgentTable::builtin(), availability: HashMap::new(), path }
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.providers.is_some()
    }

    pub(crate) fn defaults(&self) -> Option<&Providers> {
        self.providers.as_ref()
    }

    /// `(id, display name)` of every agent, built-in and custom.
    pub(crate) fn agent_names(&self) -> Vec<(String, String)> {
        self.table.iter().map(|a| (a.id.clone(), a.name.clone())).collect()
    }

    pub(crate) fn agent(&self, id: &str) -> Option<&Agent> {
        self.table.get(id)
    }

    pub(crate) fn table(&self) -> &AgentTable {
        &self.table
    }

    /// Takes the loaded (or saved) provider defaults and returns the agents still to probe as `(id, bin)`:
    /// every agent seen for the first time, and any whose binary changed.
    pub(crate) fn set_providers(&mut self, providers: Providers) -> Vec<(String, String)> {
        let previous: HashMap<String, String> =
            self.table.iter().map(|a| (a.id.clone(), a.bin.clone())).collect();
        self.table = providers.agent_table();
        self.providers = Some(providers);
        let mut to_probe = Vec::new();
        for agent in self.table.iter() {
            let unchanged = previous.get(&agent.id) == Some(&agent.bin)
                && self.availability.contains_key(&agent.id);
            if !unchanged {
                self.availability.insert(agent.id.clone(), Availability::Probing);
                to_probe.push((agent.id.clone(), agent.bin.clone()));
            }
        }
        to_probe
    }

    pub(crate) fn set_availability(&mut self, agent: &str, availability: Availability) {
        if self.table.get(agent).is_some() {
            self.availability.insert(agent.to_owned(), availability);
        }
    }

    pub(crate) fn availability(&self, agent: &str) -> Availability {
        self.availability.get(agent).cloned().unwrap_or(Availability::Missing)
    }

    /// The agents a new tab can start, in table order: every one not known to be missing.
    pub(crate) fn launchable(&self) -> Vec<&Agent> {
        if self.providers.is_none() {
            return Vec::new();
        }
        self.table
            .iter()
            .filter(|agent| self.availability(&agent.id) != Availability::Missing)
            .collect()
    }

    /// The launch a new agent of `agent` starts with: its provider's defaults.
    pub(crate) fn spec(&self, agent: &str) -> Option<LaunchSpec> {
        Some(self.defaults()?.spec(self.table.get(agent)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::agents::Level;

    fn catalog() -> Catalog {
        Catalog::new(OsString::from("/usr/bin"))
    }

    fn seeded() -> Providers {
        Providers::seeded(&["claude".to_owned(), "gemini".to_owned()])
    }

    fn ids(catalog: &Catalog) -> Vec<String> {
        catalog.launchable().into_iter().map(|agent| agent.id.clone()).collect()
    }

    #[test]
    fn nothing_is_loaded_until_the_defaults_arrive() {
        let catalog = catalog();
        assert!(!catalog.is_loaded());
        assert_eq!(catalog.launchable().len(), 0);
        assert_eq!(catalog.spec("claude"), None);
    }

    #[test]
    fn loading_asks_to_probe_every_agent_once() {
        let mut catalog = catalog();
        let ids: Vec<String> =
            catalog.set_providers(seeded()).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["claude", "codex", "gemini", "copilot"]);
        assert_eq!(catalog.availability("claude"), Availability::Probing);
        catalog.set_availability("claude", Availability::Found(Some("2.1.296".into())));
        assert_eq!(catalog.set_providers(seeded()), Vec::<(String, String)>::new());
        assert_eq!(catalog.availability("claude"), Availability::Found(Some("2.1.296".into())));
    }

    #[test]
    fn a_changed_binary_is_probed_again() {
        let mut catalog = catalog();
        catalog.set_providers(seeded());
        catalog.set_availability("claude", Availability::Missing);
        let mut changed = seeded();
        changed.agent.insert(
            "claude".into(),
            tidewatch_core::agents::AgentOverride {
                bin: Some("claude-next".into()),
                ..Default::default()
            },
        );
        assert_eq!(
            catalog.set_providers(changed),
            [("claude".to_owned(), "claude-next".to_owned())]
        );
        assert_eq!(catalog.availability("claude"), Availability::Probing);
    }

    #[test]
    fn unknown_agents_are_missing_and_cannot_be_marked() {
        let mut catalog = catalog();
        catalog.set_providers(seeded());
        catalog.set_availability("ghost", Availability::Found(None));
        assert_eq!(catalog.availability("ghost"), Availability::Missing);
    }

    #[test]
    fn the_providers_are_the_agents_not_known_to_be_missing_with_their_defaults() {
        let mut catalog = catalog();
        catalog.set_providers(seeded());
        assert_eq!(ids(&catalog), ["claude", "codex", "gemini", "copilot"]);
        catalog.set_availability("codex", Availability::Missing);
        catalog.set_availability("copilot", Availability::Missing);
        catalog.set_availability("claude", Availability::Found(None));
        assert_eq!(ids(&catalog), ["claude", "gemini"]);
        let spec = catalog.spec("claude").unwrap();
        assert_eq!((spec.model.as_deref(), spec.level), (Some("opus"), Level::Edits));
        assert_eq!(catalog.spec("ghost"), None);
    }
}
