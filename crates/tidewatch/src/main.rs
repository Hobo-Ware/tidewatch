//! Tidewatch - a window per git repo with stdusk terminal tabs on top and Kelp panels below.
//! The `eframe::App` loop lives in `app.rs`; tabs, layout math and the repo probe are pure
//! modules with unit tests. A folder that is not a git repo opens in the "Other" group.

mod accessibility;
mod accounts_glue;
mod accounts_view;
mod agent_avatar;
mod agent_events;
mod agent_frame;
mod agent_jobs;
mod agent_process;
mod agent_ready;
mod agent_run;
mod agent_status_line;
mod amphetamine_glue;
mod amphetamine_icon;
mod amphetamine_menu;
mod amphetamine_motion;
mod amphetamine_pill;
mod amphetamine_view;
mod app;
mod appearance;
mod aside_model;
mod aside_view;
mod ask_model;
mod at_files;
mod at_files_view;
mod attachments;
mod autofetch_glue;
mod avatar_glue;
mod avatar_redraw;
mod away_model;
mod branch_files_glue;
mod brand;
mod broadcast;
mod broadcast_view;
mod bubble_toolbar;
mod budget_glue;
mod bullets;
mod catalog;
mod changes_view;
mod checkout;
mod choice;
mod cli;
mod close_dialog;
mod closed_jobs;
mod closed_state;
mod closed_view;
mod code_block;
mod commands;
mod commit_files;
mod commit_search;
mod composer;
mod composer_md;
mod crash_log;
mod delivery_card;
mod dev_agent;
mod dev_flow;
mod dev_link;
mod dev_panes;
mod dev_reader;
mod dev_screenshot;
mod dev_see;
mod dev_session;
mod dev_view;
mod dev_worktree;
mod diff_pane;
mod emoji_motion;
mod emoji_pack;
mod emoji_paint;
mod emoji_pick;
mod emoji_text;
mod emoji_view;
mod fake_tab_names;
mod file_drop;
mod file_nav;
mod file_view;
mod files_glue;
mod fix_dialog;
mod flow;
mod flow_glue;
mod flow_jobs;
mod folder_panel;
mod folder_view;
mod font_view;
mod fonts;
mod general_view;
mod github_view;
mod guard;
mod handoff;
mod held_keys;
mod held_view;
mod history_pane;
mod hotkey;
mod house_style_scan;
mod house_style_view;
mod icons;
mod image_paste;
mod inline_code;
mod job_glue;
mod job_model;
mod job_view;
mod jobs;
mod keep_awake_glue;
mod keep_awake_hold;
mod last_used;
mod layout;
mod left_off;
mod leftover_glue;
mod leftover_jobs;
mod leftover_view;
mod leftovers;
mod level_tiles;
mod light;
mod link_chip;
mod link_filter;
mod link_glue;
mod link_model;
mod link_text;
mod link_view;
mod links;
mod login_item;
mod long_step;
mod long_step_view;
mod macos;
mod mascot;
mod mascot_motion;
mod md_blocks;
mod md_view;
mod me_face;
mod me_glue;
mod merge_cleanup;
mod merge_groups;
mod middle_cut;
mod move_on;
mod new_tab;
mod new_tab_fields;
mod new_tab_form;
mod new_tab_lane;
mod new_tab_layout;
mod new_tab_pickers;
mod new_tab_prefs_view;
mod new_tab_source_view;
mod next_step;
mod note_actions;
mod note_send;
mod notes_strip;
mod notice;
mod notify;
mod open_link;
mod open_link_view;
mod os;
mod outbox;
mod overview;
mod overview_agents;
mod overview_agents_view;
mod overview_cards;
mod overview_cards_view;
mod overview_checklist;
mod overview_fake;
mod overview_rail;
mod overview_view;
mod palette;
mod palette_view;
mod pane;
mod pane_jobs;
mod pane_tabs;
mod panel_blocks;
mod panel_fake;
mod panel_host;
mod panel_rail;
mod permission_card;
mod pictures;
mod plan_asks;
mod plan_asks_view;
mod plan_rail;
mod plan_rail_view;
mod post_confirm;
mod pr_card_model;
mod pr_cards_view;
mod pr_glue;
mod pr_jobs;
mod pr_state;
mod pr_strip;
mod pr_timeline;
mod pr_watch;
mod prefs_save;
mod preview_child;
mod preview_glue;
mod preview_load;
mod preview_model;
mod preview_view;
mod progress_blocks;
mod progress_glue;
mod progress_model;
mod progress_now_view;
mod progress_ring;
mod progress_sections;
mod progress_sections_view;
mod progress_state;
mod progress_view;
mod prompt_ghost;
mod provider_editor;
mod providers_view;
mod pty;
mod quake;
mod question_bulk;
mod question_card;
mod question_screen;
mod question_view;
mod quiet_notes;
mod reader;
mod reader_chat_view;
mod reader_feed;
mod reader_glue;
mod reader_keys;
mod reader_markdown;
mod reader_rows;
mod reader_scroll;
mod reader_sent;
mod reader_turns;
mod reader_view;
mod ready_card;
mod recall;
mod reply_reason;
mod reply_store;
mod repo;
mod repo_base;
mod repo_close;
mod repo_terminal;
mod restart_agent;
mod restore_glue;
mod restore_jobs;
mod review;
mod review_pane;
mod review_row_view;
mod review_view;
mod screen_kit;
mod search_bar;
mod seen_files;
mod segmented;
mod selectable;
mod send_line;
mod services_glue;
mod services_view;
mod session_glue;
mod session_save;
mod session_writer;
mod settings;
mod settings_icons;
mod settings_ui;
mod settings_view;
mod setup_editor;
mod shell;
mod shell_plan;
mod shortcuts_view;
mod single_instance;
mod slash;
mod slash_glue;
mod slash_view;
mod split;
mod status_view;
mod statusline;
mod step_replies;
mod step_tick;
mod stopped_view;
mod subagent_chat;
mod subagent_chat_view;
mod subagents_glue;
mod subagents_model;
mod subagents_view;
mod sync_glue;
mod sync_view;
mod tab_title;
mod tab_view;
mod tabs;
mod task_files;
mod task_name;
mod task_name_view;
mod task_undo;
mod terminal_font;
mod terminal_strip;
#[cfg(all(test, unix))]
mod test_exec;
#[cfg(test)]
mod test_support;
mod tidewatch_view;
mod toast;
mod today_folds;
mod token_budget;
mod token_view;
mod tokens;
mod top_facts;
mod touch_id;
mod touch_id_view;
mod trash;
mod tray;
mod trust_glue;
mod trust_view;
mod turn_view;
mod typing;
mod update_chip;
mod updates;
mod updates_view;
mod waiting_notes;
mod wake;
mod welcome;
mod welcome_view;
mod while_away;
mod window_chrome;
mod window_settings;
mod window_view;
mod workflow_glue;
mod workflow_view;
mod worktree_jobs;
mod worktree_setup_view;

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use app::Tidewatch;
use dev_screenshot::DevScreenshot;
use repo::{Repo, Workspace};
use shell::{Setup, WINDOW_SIZE};
use shell_plan::{Env, Launch, Plan};
use single_instance::{Run, Start};
use tidewatch_core::claude_memory;
use tidewatch_core::instance::Command;
use tidewatch_core::last_workspace;
use tidewatch_core::path_env;
use tidewatch_core::paths::{TidewatchPaths, home_dir};
use tidewatch_core::prefs::Prefs;
use tidewatch_core::session::Session;
use window_chrome::Desktop;

/// The Wayland app id and X11 class: the installed `tidewatch.desktop`, whose icon the desktop shows
/// for the window. eframe would use the app name, `Tidewatch`, which matches no desktop entry.
const APP_ID: &str = "tidewatch";

/// The window icon where the window manager reads it from the window (X11). macOS takes the
/// bundle's icon, which a runtime icon would replace.
const LINUX_ICON: &[u8] = include_bytes!("../../../assets/icon-512.png");

fn main() -> eframe::Result<()> {
    if std::env::args_os().nth(1).is_some_and(|flag| flag == guard::FLAG) {
        std::process::exit(guard::run(&std::env::args_os().skip(2).collect::<Vec<_>>()));
    }
    if std::env::args_os().nth(1).is_some_and(|flag| flag == statusline::FLAG) {
        std::process::exit(statusline::run(&std::env::args_os().skip(2).collect::<Vec<_>>()));
    }
    let args = cli::parse(std::env::args_os().skip(1));
    let home = home_dir();
    let isolated = std::env::var_os("TIDEWATCH_HOME").is_some();
    let data_home = std::env::var_os("TIDEWATCH_HOME").map(PathBuf::from).or_else(|| home.clone());
    let claude_dir = home
        .as_deref()
        .map(|home| claude_memory::config_dir(home, std::env::var_os("CLAUDE_CONFIG_DIR")));
    let paths = data_home.map(|data| {
        let paths = TidewatchPaths::new(&data);
        match claude_dir {
            Some(dir) => paths.with_claude_dir(dir),
            None => paths,
        }
    });
    if args.toggle {
        std::process::exit(single_instance::toggle_running(paths.as_ref()));
    }
    if let Some(paths) = &paths {
        crash_log::install(paths.state_dir());
    }
    let prefs = paths.as_ref().map_or_default(Prefs::load);
    let socket = paths.as_ref().map(TidewatchPaths::app_socket);
    let received = args.handoff.as_deref().map(handoff::Incoming::receive);
    let boot = handoff::boot(received, || {
        socket.as_deref().is_some_and(|socket| UnixStream::connect(socket).is_ok())
    });
    if matches!(boot, handoff::Boot::GiveWay) {
        eprintln!(
            "tidewatch: the handover failed and the old window is still running; leaving it be"
        );
        return Ok(());
    }
    let incoming = match boot {
        handoff::Boot::Adopt(incoming) => Some(incoming),
        handoff::Boot::Normal | handoff::Boot::GiveWay => None,
    };
    let has_path_arg = args.path.is_some();
    let opening = last_workspace::pick(
        args.path,
        std::env::current_dir().ok(),
        paths.as_ref().and_then(last_workspace::load),
        |dir| Repo::discover(dir).is_some(),
        Path::is_dir,
    );
    let welcome = incoming.as_ref().map_or_else(
        || last_workspace::is_blank_launch(has_path_arg, &opening),
        |incoming| incoming.session().welcome,
    );
    let restoring = !args.no_restore && prefs.restore_session;
    let workspaces = incoming.as_ref().map_or_else(
        || open_workspaces(&opening, restoring),
        |incoming| incoming.session().groups.iter().map(|g| Workspace::open(&g.dir)).collect(),
    );
    let workspace = &workspaces[0];
    let agent_path = path_env::for_this_platform(
        std::env::var_os("PATH").as_deref(),
        home.as_deref().unwrap_or_else(|| Path::new(".")),
    );
    let screenshot = DevScreenshot::from_env();
    let background = screenshot.is_some() || std::env::var_os("TIDEWATCH_BACKGROUND").is_some();
    let env = Env::detect(background);
    let window_prefs = prefs.window;
    let plan = Plan::new(env, &window_prefs);

    let key = single_instance::workspace_key(workspace.dir());
    let run = match (screenshot.is_some(), background) {
        (true, _) => Run::Screenshot,
        (false, true) => Run::Background { isolated },
        (false, false) => Run::Foreground,
    };
    let mode = single_instance::mode(run, socket.is_some());
    let replacing = incoming.is_some() && mode != single_instance::Mode::Off;
    let hand_over = Command::Open(key.clone());
    let primary = match socket
        .as_deref()
        .filter(|_| !replacing)
        .map(|socket| single_instance::begin(mode, socket, &hand_over))
    {
        Some(Start::Exit) => return Ok(()),
        Some(Start::Run(primary)) => primary,
        None => None,
    };
    if incoming.is_none()
        && restoring
        && screenshot.is_none()
        && let Some(paths) = &paths
    {
        merge_saved_windows(paths);
    }
    let setup = Setup {
        env,
        prefs: window_prefs,
        label: workspace.chip_label(),
        own_socket: primary.as_ref().and(socket.clone()),
        instance_dir: paths.as_ref().map(TidewatchPaths::instance_dir),
        primary,
        replacing: socket.filter(|_| replacing),
        desktop: if env.own_frame { Desktop::read() } else { Desktop::default() },
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Tidewatch")
        .with_app_id(APP_ID)
        .with_inner_size(dev_view::window_size(WINDOW_SIZE))
        .with_min_inner_size(shell::min_inner_size(plan.quake))
        .with_active(plan.activates)
        .with_decorations(plan.chrome.decorations());
    if cfg!(target_os = "linux")
        && let Ok(icon) = eframe::icon_data::from_png_bytes(LINUX_ICON)
    {
        viewport = viewport.with_icon(icon);
    }
    if plan.quake {
        viewport = viewport.with_resizable(false).with_position([0.0, 0.0]);
    }
    let mut options =
        eframe::NativeOptions { renderer: eframe::Renderer::Glow, viewport, ..Default::default() };
    match plan.launch {
        Launch::Normal => {}
        Launch::NoDockIcon => options.event_loop_builder = Some(Box::new(without_dock_icon)),
        Launch::NoDockIconNoActivation => {
            options.event_loop_builder = Some(Box::new(open_without_taking_focus));
        }
    }
    eframe::run_native(
        "Tidewatch",
        options,
        Box::new(move |cc| {
            Ok(Box::new(Tidewatch::new(
                cc,
                workspaces,
                paths,
                agent_path,
                screenshot,
                home.as_deref(),
                args.no_restore,
                welcome,
                setup,
                incoming,
            )))
        }),
    )
}

/// One saved window per repo: a window whose folder is a linked worktree of another saved window's
/// repo is folded into it, so a session from before worktrees grouped comes back as one group.
fn merge_saved_windows(paths: &TidewatchPaths) {
    let mut session = Session::load(paths);
    let main_of = |dir: &Path| {
        let repo = dir.is_dir().then(|| Repo::discover_main(dir)).flatten()?;
        Some(repo.root)
    };
    if session.merge_linked(main_of) {
        session
            .save(paths)
            .unwrap_or_else(|e| eprintln!("tidewatch: cannot save the session: {e}"));
    }
}

/// The repo in front, then the others a launch brings back, each once however its folder is spelled.
fn open_workspaces(opening: &last_workspace::Opening, restoring: bool) -> Vec<Workspace> {
    let also = opening.also.iter().filter(|_| restoring);
    let mut workspaces = vec![Workspace::open_in_main_repo(&opening.dir)];
    for dir in also {
        let workspace = Workspace::open_in_main_repo(dir);
        let key = single_instance::workspace_key(workspace.dir());
        let known = workspaces.iter().any(|w| single_instance::workspace_key(w.dir()) == key);
        if !known {
            workspaces.push(workspace);
        }
    }
    workspaces
}

/// The quake window has no Dock icon: the menu-bar item and the hotkey are how it is reached.
fn without_dock_icon(builder: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>) {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = builder;
}

/// Dev and screenshot runs must not pull keyboard focus away from the terminal the developer is
/// typing in: no Dock icon and no activation on launch.
fn open_without_taking_focus(builder: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>) {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = builder;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_id_names_the_shipped_desktop_entry_and_its_window_class() {
        let packaging = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging");
        let entry = std::fs::read_to_string(packaging.join(format!("{APP_ID}.desktop"))).unwrap();
        assert!(entry.lines().any(|line| line == format!("StartupWMClass={APP_ID}")), "{entry}");
        assert!(entry.lines().any(|line| line == format!("Icon={APP_ID}")), "{entry}");
    }

    #[test]
    fn the_linux_window_icon_decodes() {
        let icon = eframe::icon_data::from_png_bytes(LINUX_ICON).unwrap();
        assert_eq!((icon.width, icon.height), (512, 512));
    }
}
