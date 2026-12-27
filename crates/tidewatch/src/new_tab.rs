//! The new-tab form's state and rules, without drawing: the kind, the picks, the level (YOLO only
//! in a worktree tab, D11), the worktree name and start branch, and the request Start turns into.

use std::path::PathBuf;
use std::sync::Arc;

use tidewatch_core::agents::{Agent, Level};
use tidewatch_core::branch_name::{self, Problem};
use tidewatch_core::names;
use tidewatch_core::prefs::NewTabPrefs;
use tidewatch_core::providers::{CustomModel, LaunchSpec, known_models};
use tidewatch_core::start_base;

use crate::catalog::Catalog;
use crate::repo_base::RepoFacts;
use crate::slash::Entry as SlashEntry;
use crate::tokens;

pub(crate) mod source;

const COPILOT_TRUST_HINT: &str = "Copilot asks to trust a new worktree on its first start. Trust ~/.tidewatch once to skip that.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Repo,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Agent,
    Shell,
    Resume,
}

impl Kind {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Agent => "New agent",
            Self::Shell => "New shell",
            Self::Resume => "Resume a session",
        }
    }
}

/// The dropdown of the form a key or a click opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picker {
    Model,
    Effort,
}

/// What the Model dropdown has picked: the provider's default model, or a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModelPick {
    Default,
    Named(String),
}

/// The rows of the Model dropdown, in the order they are drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelMenu {
    pub(crate) pick: ModelPick,
    /// The provider's default model, shown beside the Default row; empty when the CLI picks its own.
    pub(crate) default_name: String,
    pub(crate) known: Vec<String>,
    pub(crate) custom: Vec<CustomModel>,
}

/// Where a new tab's worktree is cut. The default is the plain way: a name from `names`, off the
/// current commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Placement {
    pub(crate) name: Option<String>,
    /// The branch the worktree starts from; `None` starts from HEAD.
    pub(crate) base: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AgentRequest {
    pub(crate) spec: LaunchSpec,
    pub(crate) agent: Agent,
    /// Given to the agent at launch as its first prompt (`prepare::task_args`); empty starts it idle.
    pub(crate) task: String,
    pub(crate) placement: Placement,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Shell,
    Agent(Box<AgentRequest>),
}

/// Why `level` cannot be picked for `agent` in `group`, or `None` when it can.
pub(crate) fn level_refusal(group: Group, agent: &Agent, level: Level) -> Option<String> {
    if agent.level_args(level).is_none() {
        return Some(format!(
            "{} has no flags for {}. Add {key} = \"...\" under [agent.{}.permissions] in profiles.toml.",
            agent.name,
            level.label(),
            agent.id,
            key = format!("{level:?}").to_lowercase(),
        ));
    }
    (level == Level::Yolo && group == Group::Other)
        .then(|| "YOLO only runs in an agent worktree tab, not in Other.".to_owned())
}

pub(crate) fn level_hint(level: Level) -> &'static str {
    match level {
        Level::Plan => "Changes nothing.",
        Level::Ask => "Asks before every step.",
        Level::Edits => "Edits alone, asks before commands.",
        Level::Auto => "Stops at risky commands.",
        Level::Yolo => "Never asks.",
    }
}

/// The level a form opens at. A task folder outside git starts on the lowest level that can still
/// make files, whatever the provider's default says; the person raises it from the form.
fn opening_level(group: Group, agent: &Agent, wanted: Level) -> Level {
    let wanted = if group == Group::Other { Level::Ask } else { wanted };
    [wanted, Level::Auto]
        .into_iter()
        .chain(Level::ALL)
        .find(|level| level_refusal(group, agent, *level).is_none())
        .unwrap_or(wanted)
}

fn matches_filter(filter: &str, texts: &[&str]) -> bool {
    let needle = filter.trim().to_lowercase();
    needle.is_empty() || texts.iter().any(|text| text.to_lowercase().contains(&needle))
}

/// Whether the worktree name still follows the message, or the user has typed one.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Name {
    Follows,
    Typed(String),
}

/// The branch the worktree starts from: what Settings says (the checked-out branch or the default
/// branch), or the user's pick.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Base {
    Default,
    Picked(String),
}

/// What is wrong with the worktree name, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameCheck {
    Fine,
    Invalid(Problem),
    Taken { suggestion: String },
}

impl NameCheck {
    pub(crate) fn is_fine(&self) -> bool {
        *self == Self::Fine
    }
}

fn is_taken(facts: Option<&RepoFacts>, name: &str) -> bool {
    facts.is_some_and(|facts| facts.taken.contains(name))
}

/// The fields behind More options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Details {
    Folded,
    JustOpened,
    Open,
}

/// What the form starts, on one line: `Claude Code · opus · medium effort`, then the branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(crate) agent: String,
    /// The worktree name and the branch it starts from; none where no worktree is made.
    pub(crate) branch: Option<(String, String)>,
}

/// Where the cursor of the message box goes on the next draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Cursor {
    #[default]
    Stay,
    End,
}

pub(crate) struct NewTab {
    group: Group,
    label: String,
    repo: PathBuf,
    kind: Kind,
    last_agent: Option<String>,
    filter: String,
    agent_pick: usize,
    resume_pick: usize,
    level: Level,
    defaults: NewTabPrefs,
    running_here: Vec<String>,
    message: String,
    name: Name,
    base: Base,
    seed: u64,
    settled: bool,
    /// Hands the keyboard to the message box on the next draw: set when the form opens, and by Enter or /.
    pub(crate) focus_message: bool,
    /// The repo's files an `@` in the message box offers, listed off the frame by the window.
    pub(crate) files: Arc<Vec<String>>,
    /// The slash commands the message box offers, filled by the window while the text starts with a slash.
    pub(crate) commands: Arc<Vec<SlashEntry>>,
    pub(crate) scroll_to_selected: bool,
    pub(crate) error: Option<String>,
    level_note: Option<String>,
    /// The account picked for this tab and the agent it was picked on; another agent follows its
    /// own default account again.
    account: Option<(String, String)>,
    /// The model typed for this tab and the agent it was typed on; another agent follows its own
    /// default model again.
    model: Option<(String, String)>,
    /// The effort picked for this tab and the agent it was picked on; an empty value is the model's
    /// default. Another agent, and a tab that picked nothing, follow the model.
    effort: Option<(String, String)>,
    /// Set by M or E to open that dropdown on the next draw.
    pub(crate) open_picker: Option<Picker>,
    details: Details,
    pub(crate) source: source::Source,
    pub(crate) cursor: Cursor,
}

impl NewTab {
    pub(crate) fn open(
        group: Group,
        label: String,
        repo: PathBuf,
        running_here: Vec<String>,
        last_agent: Option<&str>,
        seed: u64,
    ) -> Self {
        Self {
            group,
            label,
            repo,
            kind: Kind::Agent,
            last_agent: last_agent.map(str::to_owned),
            filter: String::new(),
            agent_pick: 0,
            resume_pick: 0,
            level: Level::Auto,
            defaults: NewTabPrefs::default(),
            running_here,
            message: String::new(),
            name: Name::Follows,
            base: Base::Default,
            seed,
            settled: false,
            focus_message: true,
            files: Arc::default(),
            commands: Arc::default(),
            scroll_to_selected: true,
            error: None,
            level_note: None,
            account: None,
            model: None,
            effort: None,
            open_picker: None,
            details: Details::Folded,
            source: source::Source::default(),
            cursor: Cursor::Stay,
        }
    }

    /// Opens the fields behind More options, where the agent, model, effort, account and branch are picked.
    pub(crate) fn open_details(&mut self) {
        if self.details == Details::Folded {
            self.details = Details::JustOpened;
        }
    }

    /// Whether the fields behind More options opened since the last call, so the view scrolls to them.
    pub(crate) fn take_just_opened(&mut self) -> bool {
        let just_opened = self.details == Details::JustOpened;
        if just_opened {
            self.details = Details::Open;
        }
        just_opened
    }

    pub(crate) fn close_details(&mut self) {
        self.details = Details::Folded;
    }

    /// Whether the fields behind More options show: the person opened them, or one of them has a problem.
    pub(crate) fn shows_details(&self, catalog: &Catalog, facts: Option<&RepoFacts>) -> bool {
        self.details != Details::Folded || self.details_problem(catalog, facts).is_some()
    }

    /// Why the fields behind More options cannot be folded away now.
    pub(crate) fn details_problem(
        &self,
        catalog: &Catalog,
        facts: Option<&RepoFacts>,
    ) -> Option<&'static str> {
        if !self.name_check(facts).is_fine() {
            return Some("The worktree name needs a change first.");
        }
        (catalog.is_loaded() && self.selected_agent(catalog).is_none())
            .then_some("No agent is picked.")
    }

    pub(crate) fn summary(&self, catalog: &Catalog, facts: Option<&RepoFacts>) -> Summary {
        let branch = self
            .makes_a_worktree()
            .then(|| (self.name(facts), self.base(facts).unwrap_or_else(|| HEAD.to_owned())));
        let (Some(agent), Some(spec)) = (self.selected_agent(catalog), self.launch(catalog)) else {
            let missing =
                if catalog.is_loaded() { "No agent picked" } else { "The agents are loading" };
            return Summary { agent: missing.to_owned(), branch };
        };
        let model = spec.model.clone().unwrap_or_else(|| "default model".to_owned());
        let effort = spec.effective_effort().map(|effort| format!("{effort} effort"));
        let picked = self.account(catalog);
        let account = self
            .account_choices(catalog)
            .into_iter()
            .find(|(id, _)| !id.is_empty() && *id == picked)
            .map(|(_, name)| name);
        let parts: Vec<String> = [Some(agent.name.clone()), Some(model), effort, account]
            .into_iter()
            .flatten()
            .collect();
        Summary { agent: parts.join(" \u{b7} "), branch }
    }

    /// The form opens with what Settings says new tabs start with.
    pub(crate) fn with_defaults(mut self, defaults: NewTabPrefs) -> Self {
        self.defaults = defaults;
        self
    }

    pub(crate) fn group(&self) -> Group {
        self.group
    }

    pub(crate) fn label(&self) -> &str {
        &self.label
    }

    pub(crate) fn repo(&self) -> &std::path::Path {
        &self.repo
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    pub(crate) fn title(&self) -> &'static str {
        self.kind.title()
    }

    pub(crate) fn filter(&self) -> &str {
        &self.filter
    }

    pub(crate) fn level(&self) -> Level {
        self.level
    }

    /// The text the worktree name follows: the first message of an agent.
    pub(crate) fn text(&self) -> &str {
        &self.message
    }

    /// Names this draft's folder for the files its box stages, before any tab or worktree exists.
    /// The sheet was closed and is back: its message and picks stand, the agents running here may not.
    pub(crate) fn opened_again(&mut self, running_here: Vec<String>) {
        self.running_here = running_here;
        self.focus_message = true;
        self.cursor = Cursor::End;
        self.error = None;
    }

    pub(crate) fn draft_key(&self) -> u64 {
        self.seed
    }

    /// Puts files into the message at its cursor and hands it the keyboard, as a paste or a drop does in a reply.
    pub(crate) fn insert_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let targets: Vec<tokens::Target> = paths.into_iter().map(tokens::Target::File).collect();
        crate::composer::insert_targets(
            ctx,
            crate::new_tab_fields::text_id(),
            &mut self.message,
            &targets,
        );
        self.focus_message = true;
    }

    pub(crate) fn set_text(&mut self, text: &str) {
        text.clone_into(&mut self.message);
        self.error = None;
    }

    pub(crate) fn selected(&self) -> usize {
        match self.kind {
            Kind::Agent | Kind::Shell => self.agent_pick,
            Kind::Resume => self.resume_pick,
        }
    }

    /// Picks the closed session at `index` of the `count` the Resume list shows, held in the list.
    pub(crate) fn pick_resume(&mut self, index: usize, count: usize) {
        self.resume_pick = index.min(count.saturating_sub(1));
    }

    /// Whether the form has a worktree to name and a branch to start from.
    pub(crate) fn makes_a_worktree(&self) -> bool {
        self.group == Group::Repo
    }

    pub(crate) fn shows_name_fields(&self) -> bool {
        self.makes_a_worktree() && matches!(self.kind, Kind::Agent | Kind::Shell)
    }

    /// Settles the form on the catalog the first time it is known: the default agent, else the
    /// last used one, with its level or the default permission.
    pub(crate) fn settle(&mut self, catalog: &Catalog) {
        if self.settled || !catalog.is_loaded() {
            return;
        }
        self.settled = true;
        let visible = self.visible(catalog);
        let default = self.defaults.agent.as_deref().and_then(|saved| agent_of(saved, catalog));
        let default = default.filter(|id| visible.contains(id));
        let wanted = default.or_else(|| self.last_agent.clone());
        if let Some(wanted) = wanted {
            self.select_id(&wanted, catalog);
        }
        self.apply_selection(catalog);
        if let Some(level) = self.defaults.permission.filter(|_| self.group == Group::Repo)
            && !self.set_level(level, catalog)
            && let Some(agent) = self.selected_agent(catalog)
        {
            let fallback = opening_level(self.group, agent, Level::Auto);
            let reason = self.level_note.take().unwrap_or_default();
            self.level = fallback;
            self.level_note = Some(format!("{reason} Opened at {} instead.", fallback.label()));
        }
    }

    pub(crate) fn jump(&mut self, preselect: &str, catalog: &Catalog) {
        if preselect == "resume" {
            self.enter(Kind::Resume);
            return;
        }
        self.enter(Kind::Agent);
        self.select_id(preselect, catalog);
    }

    /// Shell is a request at once; Agent and Resume switch the form.
    pub(crate) fn choose(&mut self, kind: Kind) -> Option<Request> {
        match kind {
            Kind::Shell => return Some(Request::Shell),
            Kind::Agent | Kind::Resume => {
                if kind != self.kind {
                    self.enter(kind);
                }
            }
        }
        None
    }

    fn enter(&mut self, kind: Kind) {
        self.kind = kind;
        self.error = None;
        self.scroll_to_selected = true;
        self.focus_message &= kind != Kind::Resume;
    }

    pub(crate) fn set_filter(&mut self, text: &str, catalog: &Catalog) {
        if self.filter != text {
            text.clone_into(&mut self.filter);
            self.agent_pick = 0;
            self.apply_selection(catalog);
        }
    }

    /// The ids of the agents that match the filter, in the table's order: what the number keys pick from.
    pub(crate) fn visible(&self, catalog: &Catalog) -> Vec<String> {
        if self.kind == Kind::Resume {
            return Vec::new();
        }
        catalog
            .launchable()
            .into_iter()
            .filter(|agent| {
                let spec = catalog.spec(&agent.id);
                let model = spec.as_ref().and_then(|spec| spec.model.as_deref());
                let level = spec.as_ref().map(|spec| spec.level.label());
                matches_filter(
                    &self.filter,
                    &[&agent.name, &agent.id, model.unwrap_or_default(), level.unwrap_or_default()],
                )
            })
            .map(|agent| agent.id.clone())
            .collect()
    }

    pub(crate) fn selected_id(&self, catalog: &Catalog) -> Option<String> {
        self.visible(catalog).into_iter().nth(self.selected())
    }

    /// `(id, name)` of each account the selected agent can run on, its own sign-in first with an
    /// empty id. Empty when it has no account to pick.
    pub(crate) fn account_choices(&self, catalog: &Catalog) -> Vec<(String, String)> {
        let Some(agent) = self.selected_agent(catalog) else { return Vec::new() };
        let Some(providers) = catalog.defaults() else { return Vec::new() };
        let named: Vec<(String, String)> = providers
            .account
            .iter()
            .filter(|(_, account)| account.agent == agent.id)
            .map(|(id, account)| (id.clone(), account.name.clone()))
            .collect();
        if named.is_empty() {
            return Vec::new();
        }
        std::iter::once((String::new(), "Own sign-in".to_owned())).chain(named).collect()
    }

    /// The account the tab starts on: the one picked here for this agent, else its default.
    pub(crate) fn account(&self, catalog: &Catalog) -> String {
        let id = self.selected_id(catalog);
        match &self.account {
            Some((agent, account)) if Some(agent) == id.as_ref() => account.clone(),
            _ => self.selected_defaults(catalog).and_then(|spec| spec.account).unwrap_or_default(),
        }
    }

    pub(crate) fn set_account(&mut self, account: String, catalog: &Catalog) {
        self.account = self.selected_id(catalog).map(|agent| (agent, account));
    }

    /// The model the tab starts on, empty for the CLI's own: the one typed here for this agent, else
    /// its default.
    pub(crate) fn model(&self, catalog: &Catalog) -> String {
        let id = self.selected_id(catalog);
        match &self.model {
            Some((agent, model)) if Some(agent) == id.as_ref() => model.clone(),
            _ => self.selected_defaults(catalog).and_then(|spec| spec.model).unwrap_or_default(),
        }
    }

    pub(crate) fn set_model(&mut self, model: &str, catalog: &Catalog) {
        self.model = self.selected_id(catalog).map(|agent| (agent, model.to_owned()));
        self.error = None;
    }

    /// Back to the provider's default model, which follows what Settings says.
    pub(crate) fn reset_model(&mut self) {
        self.model = None;
        self.error = None;
    }

    pub(crate) fn model_menu(&self, catalog: &Catalog) -> ModelMenu {
        let id = self.selected_id(catalog).unwrap_or_default();
        let defaults = catalog.defaults().map(|providers| providers.defaults(&id));
        let pick = match &self.model {
            Some((agent, model)) if *agent == id && !model.is_empty() => {
                ModelPick::Named(model.clone())
            }
            _ => ModelPick::Default,
        };
        ModelMenu {
            pick,
            default_name: self
                .selected_defaults(catalog)
                .and_then(|spec| spec.model)
                .unwrap_or_default(),
            known: known_models(&id).iter().map(|name| (*name).to_owned()).collect(),
            custom: defaults.map_or_default(|defaults| defaults.custom_models),
        }
    }

    /// Whether the selected agent's CLI takes an effort flag.
    pub(crate) fn supports_effort(&self, catalog: &Catalog) -> bool {
        self.selected_agent(catalog).is_some_and(|agent| agent.effort.is_some())
    }

    /// The effort the dropdown picked for this agent, empty for the model's default.
    fn picked_effort(&self, catalog: &Catalog) -> Option<&str> {
        let id = self.selected_id(catalog)?;
        self.effort.as_ref().filter(|(agent, _)| *agent == id).map(|(_, effort)| effort.as_str())
    }

    pub(crate) fn set_effort(&mut self, effort: &str, catalog: &Catalog) {
        self.effort = self.selected_id(catalog).map(|agent| (agent, effort.to_owned()));
        self.error = None;
    }

    /// The effort the dropdown shows: what was picked, empty while the model's own default stands.
    pub(crate) fn effort(&self, catalog: &Catalog) -> String {
        let launched = self.launch(catalog).and_then(|spec| spec.effort).unwrap_or_default();
        let picked = self.picked_effort(catalog).is_some_and(|effort| !effort.is_empty());
        let default = self.effort_default(catalog);
        if !picked && default.as_deref() == Some(launched.as_str()) {
            String::new()
        } else {
            launched
        }
    }

    /// What the Default effort means for the model the tab starts on.
    pub(crate) fn effort_default(&self, catalog: &Catalog) -> Option<String> {
        let id = self.selected_id(catalog)?;
        let model = self.model(catalog);
        let defaults = catalog.defaults()?.defaults(&id);
        defaults.model_effort(&id, model.trim()).map(str::to_owned)
    }

    /// What the selected agent's provider defaults say, before this tab's picks.
    pub(crate) fn selected_defaults(&self, catalog: &Catalog) -> Option<LaunchSpec> {
        if self.kind != Kind::Agent {
            return None;
        }
        catalog.spec(&self.selected_id(catalog)?)
    }

    /// The launch the form would start: the defaults with this tab's model, effort, level and account.
    /// An effort nobody picked follows the model: a custom model's own, else the CLI's default for it.
    pub(crate) fn launch(&self, catalog: &Catalog) -> Option<LaunchSpec> {
        let defaults = self.selected_defaults(catalog)?;
        let model = Some(self.model(catalog).trim().to_owned()).filter(|model| !model.is_empty());
        let account = Some(self.account(catalog)).filter(|account| !account.is_empty());
        let mut spec = defaults.with_model(model.clone());
        if self.supports_effort(catalog) {
            let listed = catalog.defaults().zip(model.as_deref()).and_then(|(providers, model)| {
                providers.defaults(&spec.agent).custom_effort(model).map(str::to_owned)
            });
            spec.effort = match self.picked_effort(catalog) {
                Some(picked) if !picked.is_empty() => Some(picked.to_owned()),
                Some(_) => listed,
                None => spec.effort.or(listed),
            };
        }
        Some(LaunchSpec { level: self.level, account, ..spec })
    }

    /// The agent CLI the form would start.
    pub(crate) fn selected_agent<'a>(&self, catalog: &'a Catalog) -> Option<&'a Agent> {
        if self.kind != Kind::Agent {
            return None;
        }
        let id = self.selected_id(catalog)?;
        catalog.agent(&id)
    }

    pub(crate) fn select_id(&mut self, id: &str, catalog: &Catalog) {
        if let Some(index) = self.visible(catalog).iter().position(|x| x == id) {
            self.select(index, catalog);
        }
    }

    pub(crate) fn select(&mut self, index: usize, catalog: &Catalog) {
        if index < self.visible(catalog).len() && index != self.selected() {
            match self.kind {
                Kind::Agent | Kind::Shell => self.agent_pick = index,
                Kind::Resume => self.resume_pick = index,
            }
            self.apply_selection(catalog);
        } else {
            self.scroll_to_selected = true;
        }
    }

    fn apply_selection(&mut self, catalog: &Catalog) {
        self.error = None;
        self.level_note = None;
        self.scroll_to_selected = true;
        if let (Some(spec), Some(agent)) =
            (self.selected_defaults(catalog), self.selected_agent(catalog))
        {
            self.level = opening_level(self.group, agent, spec.level);
        }
    }

    /// Picks `level` when it is open for the selected agent. Returns whether it was taken; a
    /// refusal leaves its reason in [`NewTab::level_note`].
    pub(crate) fn set_level(&mut self, level: Level, catalog: &Catalog) -> bool {
        let Some(agent) = self.selected_agent(catalog) else { return false };
        if let Some(reason) = level_refusal(self.group, agent, level) {
            self.level_note = Some(reason);
            return false;
        }
        self.level = level;
        self.level_note = None;
        self.error = None;
        true
    }

    /// Why the level the person just tried, or the one the form opened without, is not the pick.
    pub(crate) fn level_note(&self) -> Option<&str> {
        self.level_note.as_deref()
    }

    /// Left and Right: the next open level in that direction, staying put at the end.
    pub(crate) fn step_level(&mut self, forward: bool, catalog: &Catalog) -> bool {
        let Some(agent) = self.selected_agent(catalog) else { return false };
        let at = Level::ALL.iter().position(|level| *level == self.level).unwrap_or_default();
        let candidates: Vec<Level> = if forward {
            Level::ALL[at + 1..].to_vec()
        } else {
            Level::ALL[..at].iter().rev().copied().collect()
        };
        let next = candidates
            .iter()
            .copied()
            .find(|level| level_refusal(self.group, agent, *level).is_none())
            .or_else(|| candidates.first().copied());
        next.is_some_and(|level| self.set_level(level, catalog))
    }

    /// The name shown in the field: what the user typed, else a slug of the text, else an
    /// adjective-noun nobody has.
    pub(crate) fn name(&self, facts: Option<&RepoFacts>) -> String {
        match &self.name {
            Name::Typed(name) => name.clone(),
            Name::Follows => {
                let slug = self.slug();
                if slug.is_empty() {
                    names::pick(self.seed, |name| is_taken(facts, name))
                } else {
                    slug
                }
            }
        }
    }

    /// Whether the name is a slug of the text right now, which the field says.
    pub(crate) fn name_follows_text(&self) -> bool {
        self.name == Name::Follows && !self.slug().is_empty()
    }

    fn slug(&self) -> String {
        let text = tokens::plain(self.text());
        branch_name::slug(text.strip_prefix(source::LEAD).unwrap_or(&text))
    }

    pub(crate) fn type_name(&mut self, name: &str) {
        self.name = Name::Typed(name.to_owned());
        self.details = Details::Open;
        self.error = None;
    }

    pub(crate) fn name_check(&self, facts: Option<&RepoFacts>) -> NameCheck {
        if !self.shows_name_fields() {
            return NameCheck::Fine;
        }
        let name = self.name(facts);
        if let Err(problem) = branch_name::check(&name) {
            return NameCheck::Invalid(problem);
        }
        if is_taken(facts, &name) {
            let suggestion = branch_name::next_free(&name, |name| is_taken(facts, name));
            return NameCheck::Taken { suggestion };
        }
        NameCheck::Fine
    }

    /// The branch the worktree starts from, `None` for HEAD. By default the remote's default branch
    /// as `origin/main`, which the job fetches first; a repo with no such remote falls back to its
    /// local default branch, then the checked-out one.
    pub(crate) fn base(&self, facts: Option<&RepoFacts>) -> Option<String> {
        match &self.base {
            Base::Picked(branch) => Some(branch.clone()),
            Base::Default => facts.and_then(|facts| facts.default_base(self.defaults.start_from())),
        }
    }

    pub(crate) fn pick_base(&mut self, branch: &str) {
        self.base = if branch == HEAD { Base::Default } else { Base::Picked(branch.to_owned()) };
    }

    /// Every branch the field offers: the remote default first, then the checked-out one (or HEAD
    /// when none is), then the other local branches.
    pub(crate) fn base_options(facts: Option<&RepoFacts>) -> Vec<String> {
        let Some(facts) = facts else { return Vec::new() };
        let remote = facts.remote_default.as_deref().map(start_base::remote_ref);
        let first = facts.checked_out.clone().unwrap_or_else(|| HEAD.to_owned());
        let rest = facts.branches.iter().filter(|branch| **branch != first).cloned();
        remote.into_iter().chain(std::iter::once(first.clone())).chain(rest).collect()
    }

    /// What Start does: the request, or the reason it cannot start.
    pub(crate) fn start_request(
        &self,
        catalog: &Catalog,
        facts: Option<&RepoFacts>,
    ) -> Result<Request, String> {
        if let Some(side) = self.source.unpicked() {
            return Err(format!("No {} picked yet. Pick one, or choose Blank.", side.noun()));
        }
        match self.name_check(facts) {
            NameCheck::Fine => {}
            NameCheck::Invalid(problem) => return Err(problem.message()),
            NameCheck::Taken { suggestion } => {
                return Err(format!("{} is taken. Try {suggestion}.", self.name(facts)));
            }
        }
        self.request(catalog, facts)
    }

    /// The request for the picked agent, whatever the fields say about the name and the message.
    pub(crate) fn request(
        &self,
        catalog: &Catalog,
        facts: Option<&RepoFacts>,
    ) -> Result<Request, String> {
        match self.kind {
            Kind::Shell => Ok(Request::Shell),
            Kind::Agent => self.agent_request(catalog, facts),
            Kind::Resume => Err("Pick a session to resume.".to_owned()),
        }
    }

    fn placement(&self, facts: Option<&RepoFacts>) -> Placement {
        if self.makes_a_worktree() {
            Placement { name: Some(self.name(facts)), base: self.base(facts) }
        } else {
            Placement::default()
        }
    }

    fn agent_request(
        &self,
        catalog: &Catalog,
        facts: Option<&RepoFacts>,
    ) -> Result<Request, String> {
        if !catalog.is_loaded() {
            return Err("Agents are still loading.".to_owned());
        }
        let Some(id) = self.selected_id(catalog) else {
            return Err("No agent CLI found on PATH.".to_owned());
        };
        let (Some(spec), Some(agent)) = (self.launch(catalog), self.selected_agent(catalog)) else {
            return Err(format!("{id} is no longer available"));
        };
        if let Some(reason) = level_refusal(self.group, agent, self.level) {
            return Err(reason);
        }
        Ok(Request::Agent(Box::new(AgentRequest {
            spec,
            agent: agent.clone(),
            task: tokens::sendable(self.message.trim()),
            placement: self.placement(facts),
        })))
    }

    pub(crate) fn warnings(&self, catalog: &Catalog) -> Vec<String> {
        let Some(agent) = self.selected_agent(catalog) else { return Vec::new() };
        let mut warnings = Vec::new();
        if !agent.verified {
            warnings.push(format!("{} support is experimental.", agent.name));
        }
        if agent.id == "copilot" && self.group == Group::Repo {
            warnings.push(COPILOT_TRUST_HINT.to_owned());
        }
        if self.group == Group::Other && !self.running_here.is_empty() {
            warnings.push(same_folder_warning(&self.running_here));
        }
        warnings
    }
}

/// The agent a saved new-tab setting names: an agent id, or the key of a profile from before
/// providers, which runs that profile's agent.
fn agent_of(saved: &str, catalog: &Catalog) -> Option<String> {
    let legacy = catalog.defaults().and_then(|providers| providers.legacy_agent(saved));
    catalog.agent(saved).map(|agent| agent.id.clone()).or_else(|| legacy.map(str::to_owned))
}

const HEAD: &str = "HEAD";

pub(crate) fn same_folder_warning(names: &[String]) -> String {
    match names {
        [one] => format!(
            "The {one} tab already has an agent in this folder. They can overwrite each other's files."
        ),
        many => format!(
            "The {} tabs already have an agent in this folder. They can overwrite each other's files.",
            many.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests;
