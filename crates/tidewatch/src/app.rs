//! The `eframe::App`: tab strip on top, the active tab's terminal below it, then the History and
//! Diff panes. Frame work collects `tabs::Action`s and applies them after drawing.
//! Git work for worktree tabs and for the panes runs on `jobs` threads; its results are applied at
//! the top of the next frame.

mod accounts;
mod agents;
mod amphetamine;
mod aside;
mod autofetch;
mod away;
mod bar;
mod beside;
mod broadcast;
mod budget;
mod central;
mod chat_header;
pub(crate) mod chat_list;
mod closed;
mod dev;
mod flow;
mod frame;
mod github_events;
mod image_paste;
mod keep_awake;
mod leaving;
mod merge_groups;
mod moving_on;
mod new_task;
mod open_link;
mod overlays;
mod palette;
mod panes;
mod peek;
mod pr;
mod preview;
mod progress;
mod rail;
mod repos;
mod restart;
mod restart_agent;
mod review;
mod reviewing;
mod services;
mod settings;
mod shells;
mod slow;
mod start_sheet;
pub(crate) mod strip;
mod subagents;
mod tabs;
mod terminal;
mod terminal_split;
mod workflow;
mod workspaces;

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::Path;

use kelp_ui::avatars::AvatarStore;
use stdusk_core::config::TerminalConfig;
use stdusk_core::terminal::PtyTerm;
use stdusk_egui::colors;
use stdusk_egui::ui::BellFlash;
use tidewatch_core::notes::NotesWriter;
use tidewatch_core::paths::TidewatchPaths;
use tidewatch_core::prefs::{ChatPrefs, CloseEnter, NewTabPrefs, Prefs, TerminalPrefs};
use tidewatch_core::restore::RealDisk;
use tidewatch_core::run_marker;
use tidewatch_core::tools::Tools;
use tidewatch_core::update::fake_release;

use self::open_link::LinkDone;
use self::repos::Picker;
use crate::agent_events::{self, Hooks};
use crate::agent_jobs;
use crate::amphetamine_glue;
use crate::amphetamine_view;
use crate::appearance;
use crate::autofetch_glue;
use crate::avatar_glue;
use crate::away_model::Presence;
use crate::brand;
use crate::budget_glue;
use crate::catalog::Catalog;
use crate::close_dialog::Closing;
use crate::dev_agent::{DevAgent, DevDraft};
use crate::dev_flow::DevFlow;
use crate::dev_link::DevLink;
use crate::dev_panes::DevPanes;
use crate::dev_reader::DevReader;
use crate::dev_screenshot::DevScreenshot;
use crate::dev_session::DevSession;
use crate::dev_view::{DevCopy, DevKeys, DevPaste, DevScroll, DevView};
use crate::dev_worktree::DevWorktree;
use crate::emoji_motion;
use crate::flow::Flow;
use crate::folder_panel::Folders;
use crate::handoff;
use crate::held_keys::HeldKeys;
use crate::image_paste as picture_paste;
use crate::job_glue;
use crate::jobs::Jobs;
use crate::keep_awake_glue;
use crate::keep_awake_hold::Hold;
use crate::keep_awake_hold::RealHold;
use crate::last_used::LastUsed;
use crate::layout;
use crate::leftover_glue;
use crate::link_glue;
use crate::me_glue;
use crate::new_tab::Request;
use crate::notify::Notifier;
use crate::open_link::OpenLink;
use crate::os::RealOs;
use crate::overview_checklist;
use crate::palette::Palette;
use crate::pane::Pane;
use crate::pane_jobs;
use crate::panel_host;
use crate::pr_glue;
use crate::progress_glue;
use crate::progress_view;
use crate::pty::spawn_shell;
use crate::repo::Workspace;
use crate::repo_base::Bases;
use crate::repo_close::RepoClose;
use crate::restore_glue::{self};
use crate::services_glue;
use crate::services_view;
use crate::session_glue::Saver;
use crate::settings::Settings;
use crate::shell::{self, Shell};
use crate::slash_glue;
use crate::split::Splits;
use crate::subagents_glue;
use crate::sync_glue;
use crate::tab_view::TabView;
use crate::tabs::Tabs;
use crate::terminal_font;
use crate::toast::Toast;
use crate::trust_glue::Trust;
use crate::updates::{Updates, fake_state};
use crate::welcome::{Recent, recent_repos};
use crate::window_chrome;
use crate::workflow_glue;
use crate::worktree_jobs::Done;
use crate::{closed_jobs, closed_state};

const FONT_SIZE: f32 = 13.0;
const ANIMATION_FRAME_MS: u64 = 40;

pub(crate) struct Tidewatch {
    workspaces: Vec<Workspace>,
    terminal_font: terminal_font::Host,
    terminal_prefs: TerminalPrefs,
    chat_prefs: ChatPrefs,
    reduce_motion: emoji_motion::ReduceMotion,
    terminal_config: TerminalConfig,
    pending_pastes: VecDeque<(u64, String)>,
    held_keys: HeldKeys,
    bell: BellFlash,
    paths: Option<TidewatchPaths>,
    tabs: Tabs<Pane<PtyTerm>>,
    main_splits: HashMap<u64, Splits<PtyTerm>>,
    terminals: crate::repo_terminal::Terminals,
    jobs: Jobs<Done>,
    closing: Option<Closing>,
    leftovers: leftover_glue::Host,
    dev: Option<DevWorktree>,
    dev_agent: Option<DevAgent>,
    dev_draft: Option<DevDraft>,
    dev_form_start: Option<Request>,
    starting: start_sheet::Starting,
    dev_panes: DevPanes,
    dev_fold: Option<usize>,
    dev_peek: Option<usize>,
    dev_beside: Option<usize>,
    peek: Option<peek::Peek>,
    /// The chat row under the pointer and its top, as the list drew it last.
    hovered_row: Option<(u64, f32)>,
    beside: beside::Beside,
    dev_left: Option<i64>,
    while_away: crate::while_away::WhileAway,
    parked_providers: crate::settings::Parked,
    keyboard_return: frame::KeyboardReturn,
    screenshot: Option<DevScreenshot>,
    views: HashMap<u64, TabView>,
    pane_jobs: Jobs<pane_jobs::Done>,
    folders: Folders,
    workspace_jobs: Jobs<Workspace>,
    group_merge: merge_groups::Host,
    closed: closed_state::State,
    closed_jobs: Jobs<closed_jobs::Done>,
    picker: Picker,
    open_link: Option<OpenLink>,
    link_jobs: Jobs<LinkDone>,
    new_task: Option<crate::task_name::NewTask>,
    task_undo: crate::task_undo::Undo,
    dev_new_task: Option<String>,
    task_jobs: Jobs<Result<std::path::PathBuf, String>>,
    dev_link: Option<DevLink>,
    repo_close: Option<RepoClose>,
    notes_writer: NotesWriter,
    avatars: AvatarStore,
    toast: Option<Toast>,
    catalog: Catalog,
    agent_jobs: Jobs<agent_jobs::Done>,
    settings: Option<Settings>,
    palette: Option<Palette>,
    broadcast: Option<crate::broadcast::Sheet>,
    broadcast_draft: String,
    dev_broadcast: Option<String>,
    last_agent: Option<String>,
    new_tab_prefs: NewTabPrefs,
    welcome: Option<Vec<Recent>>,
    bases: Bases,
    hooks: Hooks,
    flow: Flow,
    pr: pr_glue::Host,
    github_events: tidewatch_core::github_events::Host,
    progress: progress_glue::Host,
    job_live: job_glue::Host,
    panel: panel_host::Host,
    link_live: link_glue::Host,
    subagent_live: subagents_glue::Host,
    subagent_chat: crate::subagent_chat::Host,
    preview: crate::preview_glue::Host,
    dev_links: Option<crate::link_view::LinkView>,
    me: me_glue::Host,
    avatar_live: avatar_glue::Host,
    avatar_redraws: crate::avatar_redraw::Waiting,
    keep_awake: keep_awake_glue::Host<RealHold>,
    budget: budget_glue::Host,
    accounts: crate::accounts_glue::Host,
    autofetch: autofetch_glue::Host,
    amphetamine: amphetamine_glue::Host<Box<dyn Hold>>,
    amphetamine_view: amphetamine_view::Memory,
    away: Presence,
    away_watch: crate::away_model::Watch,
    progress_ui: progress_view::Memory,
    /// The rows and the report each tab's replies were last read at.
    step_replies_read: HashMap<u64, (u64, Option<i64>)>,
    checklist: overview_checklist::Host,
    overview_state: crate::overview_view::State,
    today_folds: crate::today_folds::Folds,
    ask_given: HashMap<u64, crate::ask_model::Answered>,
    answered: Option<moving_on::Answered>,
    /// The tab whose chat this frame drew in the middle, with its answer card when it has one.
    chat_on_screen: Option<u64>,
    slash: slash_glue::Host,
    files: crate::files_glue::Host,
    branch_files: crate::branch_files_glue::Host,
    dev_flow: DevFlow,
    notifier: Notifier,
    overview: bool,
    /// The main tab of a repo the owner just opened: once its saved tabs are back, a repo with no
    /// agent opens the new-agent form instead of leaving the bare terminal on show.
    draft_when_settled: Option<u64>,
    focus: bool,
    side_fraction: f32,
    status_log: bool,
    close_enter: CloseEnter,
    dev_keys: Option<DevKeys>,
    dev_paste: Option<DevPaste>,
    image_paste: picture_paste::Host,
    dev_scroll: Option<DevScroll>,
    dev_hover: Option<egui::Pos2>,
    dev_hover_files: Option<std::path::PathBuf>,
    dev_copy: Option<DevCopy>,
    dev_terminal: Option<usize>,
    dev_reader: DevReader,
    trust: Trust,
    saver: Saver,
    last_used: LastUsed,
    dev_session: DevSession,
    restore: restore_glue::Host,
    restarts: restart_agent::Restarts,
    copies: aside::Copies,
    notice: Option<String>,
    updates: Updates,
    settings_sync: sync_glue::Host,
    shell: Shell<RealOs>,
    desktop: window_chrome::Desktop,
    services: services_glue::Host,
    services_ui: services_view::Memory,
    workflow: workflow_glue::Host,
    house_style_scan: crate::house_style_scan::Host,
}

impl Tidewatch {
    pub(crate) fn new(
        cc: &eframe::CreationContext<'_>,
        workspaces: Vec<Workspace>,
        paths: Option<TidewatchPaths>,
        agent_path: OsString,
        screenshot: Option<DevScreenshot>,
        cli_home: Option<&Path>,
        no_restore: bool,
        welcome: bool,
        mut shell: shell::Setup,
        incoming: Option<handoff::Incoming>,
    ) -> Self {
        slow::start_dev();
        let prefs = paths.as_ref().map_or_default(Prefs::load);
        let terminal_prefs = prefs.terminal.clone();
        cc.egui_ctx.add_plugin(crate::accessibility::FocusGuard);
        cc.egui_ctx.options_mut(|options| options.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(tidewatch_core::ui_zoom::render_factor(prefs.window.ui_zoom));
        let terminal_font = terminal_font::Host::start(&cc.egui_ctx, prefs.terminal.font);
        brand::apply(
            &cc.egui_ctx,
            appearance::resolve(prefs.window.appearance, cc.egui_ctx.system_theme()),
        );
        if screenshot.is_some() {
            cc.egui_ctx.all_styles_mut(|s| s.animation_time = 0.0);
        }
        let adopted = incoming.map(|incoming| take_over(&cc.egui_ctx, incoming, &mut shell));
        let hooks_port = adopted.as_ref().and_then(|adopted| adopted.hook_port);
        let (tabs, credentials, notes, focus, kept_services, main_splits) = match adopted {
            Some(adopted) => (
                adopted.tabs,
                adopted.credentials,
                adopted.notes,
                adopted.focus,
                adopted.services,
                adopted.main_splits,
            ),
            None => (
                fresh_tabs(&cc.egui_ctx, &workspaces),
                Vec::new(),
                Vec::new(),
                false,
                Vec::new(),
                HashMap::new(),
            ),
        };
        let recent = welcome.then(|| recent_repos(paths.as_ref()));
        let (hooks, hooks_kept) = match hooks_port {
            Some(port) => Hooks::start_on_port(
                paths.as_ref(),
                &cc.egui_ctx,
                port,
                agent_events::PORT_PATIENCE,
            ),
            None => (Hooks::start(paths.as_ref(), &cc.egui_ctx), false),
        };
        let kept_agents = credentials.len();
        for (tab, credential) in credentials.iter().filter(|_| hooks_kept) {
            hooks.adopt(*tab, credential);
        }
        let notice =
            [handoff::notice(&notes, kept_agents, hooks_kept), hooks.problem().map(str::to_owned)]
                .into_iter()
                .flatten()
                .reduce(|first, second| format!("{first}\n{second}"));
        let restored = hooks_port.is_some();
        let loaded = paths.as_ref().map_or_default(Prefs::load);
        let (new_tab_prefs, close_enter) = (loaded.new_tab, loaded.tabs.close_enter);
        let dev_flow = DevFlow::from_env();
        let flow = Flow::new(Tools::with_path(dev_flow.tool_path(agent_path.clone())));
        let pr = pr_glue::Host::new(
            flow.tools(),
            paths.as_ref().map_or_default(Prefs::load).github,
            pr_glue::Dev::from_env(),
        );
        let github_events = github_events_host(
            flow.tools(),
            paths.clone(),
            &cc.egui_ctx,
            screenshot.is_some() || shell.env.background,
        );
        let progress = progress_glue::Host::new(progress_glue::Dev::from_env());
        let job_live = job_glue::Host::from_env(paths.is_some() && screenshot.is_none());
        let link_live = link_glue::Host::from_env(paths.is_some() && screenshot.is_none());
        let subagent_live = subagents_glue::Host::from_env();
        let subagent_chat = crate::subagent_chat::Host::from_env();
        let preview = crate::preview_glue::Host::from_env();
        let avatar_live = avatar_glue::Host::from_env(paths.is_some() && screenshot.is_none());
        let me = me_glue::Host::start(
            &cc.egui_ctx,
            paths.as_ref(),
            flow.tools(),
            screenshot.is_some() || shell.env.background,
        );
        let keep_awake = keep_awake_glue::Host::new(
            RealHold::default(),
            loaded.keep_awake.enabled,
            !shell.env.background
                || keep_awake_glue::dev_asks(
                    std::env::var("TIDEWATCH_DEV_KEEP_AWAKE").ok().as_deref(),
                ),
        );
        let budget = budget_glue::Host::new(loaded.budget.save_mode, wall_ms() as i64);
        let autofetch = autofetch_glue::Host::new(
            loaded.git,
            screenshot.is_none()
                && (!shell.env.background
                    || keep_awake_glue::dev_asks(
                        std::env::var("TIDEWATCH_DEV_AUTOFETCH").ok().as_deref(),
                    )),
        );
        let amphetamine = amphetamine::host(
            paths.as_ref(),
            screenshot.is_some(),
            shell.env.background,
            &cc.egui_ctx,
        );
        let dev_view = DevView::from_env();
        let panel = panel_host::Host::from_env(
            paths.is_some() && screenshot.is_none(),
            dev_view.status_log,
            paths.as_ref().map(TidewatchPaths::panel_ontime_file),
        );
        let trust = Trust::new(paths.as_ref(), cli_home);
        let dev_session = DevSession::from_env();
        let saver = Saver::new(paths.as_ref(), screenshot.is_none(), dev_session.debounce());
        let crash_loop =
            paths.as_ref().filter(|_| screenshot.is_none()).is_some_and(run_marker::begin);
        let last_used =
            LastUsed::new(paths.as_ref(), screenshot.is_none() && !shell.env.background);
        let updates = Updates::new(
            &cc.egui_ctx,
            prefs.updates,
            fake_release(std::env::var("TIDEWATCH_FAKE_UPDATE").ok().as_deref()),
            screenshot.is_some(),
            paths.as_ref().map_or_else(std::env::temp_dir, TidewatchPaths::state_dir),
        )
        .with_fake_state(fake_state(std::env::var("TIDEWATCH_FAKE_UPDATE_STATE").ok().as_deref()));
        let settings_sync =
            sync_glue::Host::new(paths.as_ref(), flow.tools(), screenshot.is_none(), &cc.egui_ctx);
        let mut services = services_glue::Host::new(
            paths.clone(),
            services_spawner(&cc.egui_ctx),
            services_autostart(screenshot.is_some() || shell.env.background),
            std::env::var(services_glue::FAKE_VAR).is_ok_and(|value| value == "1"),
        );
        services.adopt(kept_services);
        let workflow = workflow_glue::Host::new(
            paths.clone(),
            workflow_glue::Host::mode_from_env(screenshot.is_some() || shell.env.background),
        );
        let mut app = Self {
            terminal_font,
            terminal_config: terminal::terminal_config(terminal_prefs.copy_on_select),
            terminal_prefs,
            chat_prefs: loaded.chat,
            reduce_motion: emoji_motion::ReduceMotion::default(),
            pending_pastes: VecDeque::new(),
            held_keys: HeldKeys::default(),
            bell: BellFlash::default(),
            tabs,
            main_splits,
            terminals: crate::repo_terminal::Terminals::default(),
            jobs: Jobs::new(),
            closing: None,
            leftovers: leftover_glue::Host::new(paths.clone()),
            dev: DevWorktree::from_env(),
            dev_agent: DevAgent::from_env(),
            dev_draft: None,
            dev_form_start: None,
            starting: start_sheet::Starting::default(),
            dev_panes: DevPanes::from_env(),
            dev_left: std::env::var("TIDEWATCH_DEV_LEFT").ok().and_then(|text| text.parse().ok()),
            while_away: crate::while_away::WhileAway::default(),
            parked_providers: crate::settings::Parked::default(),
            keyboard_return: frame::KeyboardReturn::default(),
            dev_peek: dev_number("TIDEWATCH_DEV_PEEK"),
            dev_beside: dev_number("TIDEWATCH_DEV_BESIDE"),
            peek: None,
            hovered_row: None,
            beside: beside::Beside::default(),
            dev_fold: dev_number("TIDEWATCH_DEV_FOLD").filter(|on| *on == 1),
            workspaces,
            paths,
            screenshot,
            views: HashMap::new(),
            pane_jobs: Jobs::new(),
            folders: Folders::new(),
            workspace_jobs: Jobs::new(),
            group_merge: merge_groups::Host::new(),
            closed: closed_state::State::default(),
            closed_jobs: Jobs::new(),
            picker: Picker::new(),
            open_link: None,
            link_jobs: Jobs::new(),
            new_task: None,
            task_undo: crate::task_undo::Undo::new(),
            dev_new_task: std::env::var("TIDEWATCH_DEV_NEW_TASK").ok(),
            task_jobs: Jobs::new(),
            dev_link: DevLink::from_env(),
            repo_close: None,
            notes_writer: NotesWriter::new(),
            avatars: AvatarStore::offline(cc.egui_ctx.clone()),
            toast: None,
            catalog: Catalog::new(agent_path),
            agent_jobs: Jobs::new(),
            settings: None,
            palette: None,
            broadcast: None,
            broadcast_draft: String::new(),
            dev_broadcast: std::env::var("TIDEWATCH_DEV_BROADCAST").ok(),
            last_agent: None,
            new_tab_prefs: new_tab_prefs.clone(),
            welcome: recent,
            bases: Bases::new(),
            hooks,
            flow,
            pr,
            progress,
            job_live,
            panel,
            link_live,
            subagent_live,
            subagent_chat,
            preview,
            dev_links: crate::link_view::LinkView::from_dev(
                std::env::var("TIDEWATCH_DEV_LINKS").ok().as_deref(),
            ),
            me,
            avatar_live,
            avatar_redraws: crate::avatar_redraw::Waiting::default(),
            keep_awake,
            budget,
            accounts: crate::accounts_glue::Host::new(),
            autofetch,
            amphetamine,
            amphetamine_view: amphetamine_view::Memory::from_env(),
            away: Presence::of(loaded.keep_awake.away),
            away_watch: crate::away_model::Watch::default(),
            progress_ui: progress_view::Memory::default(),
            step_replies_read: HashMap::new(),
            checklist: overview_checklist::Host::new(),
            overview_state: crate::overview_fake::initial_state(),
            today_folds: crate::today_folds::Folds::default(),
            ask_given: HashMap::new(),
            answered: None,
            chat_on_screen: None,
            slash: slash_glue::Host::new(),
            files: crate::files_glue::Host::new(),
            branch_files: crate::branch_files_glue::Host::new(),
            dev_flow,
            notifier: Notifier::desktop(),
            overview: dev_view.overview,
            draft_when_settled: None,
            focus: dev_view.focus || focus,
            side_fraction: dev_view.side.unwrap_or(layout::SIDE_FRACTION),
            status_log: dev_view.status_log,
            close_enter,
            dev_keys: dev_view.keys,
            dev_paste: dev_view.paste,
            image_paste: picture_paste::Host::new(&cc.egui_ctx),
            dev_scroll: dev_view.scroll,
            dev_hover: dev_view.hover,
            dev_hover_files: dev_view.hover_files.clone(),
            dev_copy: dev_view.copy,
            dev_terminal: dev_view.terminal,
            dev_reader: DevReader::from_env(),
            trust,
            saver,
            last_used,
            dev_session,
            restarts: restart_agent::Restarts::from_env(),
            copies: aside::Copies::default(),
            restore: restore_glue::Host::new(no_restore, crash_loop, RealDisk::from_env()),
            notice,
            updates,
            settings_sync,
            desktop: shell.desktop.clone(),
            shell: shell::start(&cc.egui_ctx, shell),
            services,
            github_events,
            services_ui: services_view::Memory::from_env(),
            workflow,
            house_style_scan: crate::house_style_scan::Host::new(),
        };
        for (group, workspace) in app.workspaces.iter().enumerate().filter(|_| !welcome) {
            if !restored {
                app.restore.enqueue(group, workspace);
            }
            if workspace.is_repo() {
                app.bases.refresh(&cc.egui_ctx, workspace.dir(), app.paths.as_ref());
            }
        }
        if restored {
            app.restore.mark_settled();
        }
        if let Some(paths) = &app.paths {
            agent_jobs::load(
                &app.agent_jobs,
                &cc.egui_ctx,
                paths.clone(),
                app.catalog.path.clone(),
            );
        }
        if app.dev.is_some() {
            app.open_tab(&cc.egui_ctx, Request::Shell);
        }
        app.tell_listener_away();
        app
    }
}

struct Adopted {
    services: Vec<handoff::ResumedService<PtyTerm>>,
    tabs: Tabs<Pane<PtyTerm>>,
    credentials: Vec<(u64, tidewatch_core::listener::Credential)>,
    notes: Vec<String>,
    focus: bool,
    hook_port: Option<u16>,
    main_splits: HashMap<u64, Splits<PtyTerm>>,
}

/// A screenshot, background or fake-gh run starts no forwarder, so it never makes a webhook on a
/// real repo.
fn github_events_host(
    tools: Tools,
    paths: Option<TidewatchPaths>,
    ctx: &egui::Context,
    throwaway: bool,
) -> tidewatch_core::github_events::Host {
    let fake_gh = std::env::var_os("TIDEWATCH_DEV_GH_DIR").is_some_and(|dir| !dir.is_empty());
    let wake = ctx.clone();
    tidewatch_core::github_events::Host::new(
        tools,
        paths,
        std::sync::Arc::new(move || wake.request_repaint()),
        !throwaway && !fake_gh,
    )
}

fn services_spawner(ctx: &egui::Context) -> services_glue::Spawner {
    let ctx = ctx.clone();
    Box::new(move |repo, command| {
        crate::pty::spawn_service(stdusk_egui::repaint_handle(&ctx), repo, command)
    })
}

/// A screenshot or background run starts no saved service on its own, so a throwaway run in the
/// real home never starts what the owner's repos define, unless `TIDEWATCH_DEV_SERVICES_AUTOSTART=1`.
fn services_autostart(throwaway: bool) -> bool {
    !throwaway || std::env::var("TIDEWATCH_DEV_SERVICES_AUTOSTART").is_ok_and(|v| v == "1")
}

fn fresh_tabs(ctx: &egui::Context, workspaces: &[Workspace]) -> Tabs<Pane<PtyTerm>> {
    let mut shells =
        workspaces.iter().map(|workspace| Pane::shell(spawn_shell(ctx, workspace.dir())));
    let mut tabs = Tabs::new(shells.next().expect("a window opens at least one workspace"));
    for main in shells {
        tabs.add_group(main);
    }
    tabs
}

/// Builds the old window's tabs around the terminals it sent and confirms, so it lets go; then
/// claims the instance socket the old window leaves. A layout that does not line up is refused
/// before anything is confirmed, so the old window keeps everything and this process only ends.
fn take_over(
    ctx: &egui::Context,
    mut incoming: handoff::Incoming,
    shell: &mut shell::Setup,
) -> Adopted {
    let rebuilt = match handoff::adopt(ctx, &mut incoming, 0.0) {
        Ok(rebuilt) => rebuilt,
        Err(reason) => {
            eprintln!("tidewatch: the handed-over window is not usable ({reason}); leaving it be");
            std::process::exit(1);
        }
    };
    let handoff::Rebuilt { mut tabs, credentials, notes, mut services } = rebuilt;
    if let Err(e) = handoff::confirm(&incoming, &mut tabs, &mut services) {
        eprintln!("tidewatch: could not confirm the handover ({e})");
    }
    shell.claim_from_old_window();
    let handover = incoming.session();
    let main_splits = handover
        .splits
        .iter()
        .filter_map(|entry| {
            let tab = tabs.main_id(entry.group)?;
            let dir = &handover.groups.get(entry.group)?.dir;
            Some((tab, Splits::from_saved(&entry.shape, || spawn_shell(ctx, dir))?))
        })
        .collect();
    Adopted {
        tabs,
        credentials,
        notes,
        focus: handover.focus,
        hook_port: handover.hook_port,
        services,
        main_splits,
    }
}

fn dev_number(name: &str) -> Option<usize> {
    std::env::var(name).ok().and_then(|text| text.parse().ok())
}

fn wall_ms() -> u128 {
    u128::try_from(tidewatch_core::clock::now_ms()).unwrap_or(0)
}

impl eframe::App for Tidewatch {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        appearance::sync(&ctx, self.shell.prefs().appearance);
        self.drain_events_and_jobs(&ctx);
        let now = ctx.input(|i| i.time);
        self.drive_background_work(&ctx, now);
        let mut intent = self.read_shortcuts(&ctx);
        self.drive_image_paste(&ctx, now, &intent);
        self.drive_file_drop(&ctx, &intent);
        self.show_tab_strip(ui, now, &mut intent);
        self.show_chat_list(ui, now, &mut intent);
        let middle = ui.available_rect_before_wrap();
        self.show_central_panel(ui, &ctx, now, &mut intent);
        self.show_screen_toast(ui, middle);
        let modal_open = intent.keys.modal_open;
        let covered = modal_open || self.peek.is_some() || egui::Popup::is_any_open(&ctx);
        self.apply_frame_intent(&ctx, intent);
        self.show_peek(&ctx, modal_open);
        self.show_dialogs(&ctx);
        crate::preview_glue::claim_local_links(&ctx);
        self.end_preview_frame(&ctx, frame, covered);
        if self.shell.chrome() == window_chrome::Chrome::Drawn {
            window_chrome::edges(&ctx);
        }
        self.finish_frame(&ctx, now);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(at) = self.dev_hover.take() {
            raw_input.events.push(egui::Event::PointerMoved(at));
            ctx.request_repaint();
        }
        if let Some(path) = &self.dev_hover_files {
            raw_input.hovered_files = vec![egui::HoveredFile {
                path: Some(path.clone()),
                ..egui::HoveredFile::default()
            }];
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.shell.set_closing(ctx.input(|i| i.viewport().close_requested()));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shell.set_closing(true);
        if self.welcome.is_none() {
            self.last_used.record(&workspaces::remembered(&self.workspaces, &self.tabs));
        }
        self.saver.flush(
            self.restore.settled() && !self.restarts.any_swapping(),
            workspaces::window_views(
                &self.workspaces,
                (self.focus, &self.today_folds),
                &self.tabs,
                &self.main_splits,
            ),
            &self.tabs,
        );
        self.amphetamine.shutdown();
        self.services.shutdown();
        self.github_events.shutdown(self.hooks.listener().as_deref());
        if let Some(paths) = self.paths.as_ref().filter(|_| self.screenshot.is_none()) {
            run_marker::end(paths);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let bg = colors::bg();
        egui::Rgba::from(bg).to_array()
    }
}
