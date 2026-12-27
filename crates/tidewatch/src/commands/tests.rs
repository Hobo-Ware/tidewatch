use std::collections::HashSet;

use egui::{Event, RawInput, Rect, pos2, vec2};

use super::*;
use crate::tabs::Step;

const PLATFORMS: [Platform; 2] = [Platform::Mac, Platform::Linux];
const TAB_SHORTCUTS: usize = 9;

fn bound_to_a_chord(action: Action) -> bool {
    match action {
        Action::New
        | Action::CloseActive
        | Action::SelectNth(_)
        | Action::NextGroup
        | Action::PrevGroup
        | Action::MoveActive(_) => true,
        Action::Close(_) | Action::Select(_) | Action::ShowGroup(_) | Action::Move(..) => false,
    }
}

fn press(platform: Platform, chord: Chord) -> Vec<Event> {
    vec![Event::Key {
        key: chord.key,
        physical_key: Some(chord.key),
        pressed: true,
        repeat: false,
        modifiers: chord.held(platform),
    }]
}

fn pressed_with(
    platform: Platform,
    events: Vec<Event>,
    wanted: impl Fn(Command) -> bool,
) -> Vec<Command> {
    let ctx = egui::Context::default();
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
        events,
        ..Default::default()
    };
    let mut commands = Vec::new();
    let _ = ctx.run_ui(raw, |ui| commands = consume(ui.ctx(), platform, &wanted));
    commands
}

#[test]
fn no_two_commands_share_an_id_or_a_title() {
    let ids: HashSet<_> = TABLE.iter().map(|entry| entry.id).collect();
    let titles: HashSet<_> = TABLE.iter().map(|entry| entry.title).collect();
    assert_eq!(ids.len(), TABLE.len());
    assert_eq!(titles.len(), TABLE.len());
}

#[test]
fn every_command_has_its_own_chord_on_each_platform() {
    for platform in PLATFORMS {
        let bound: Vec<_> = TABLE.iter().filter_map(|entry| entry.chord(platform)).collect();
        let chords: HashSet<_> = bound.iter().collect();
        assert_eq!(chords.len(), bound.len(), "{platform:?}");
        let labels: HashSet<_> = bound.iter().map(|chord| chord.label()).collect();
        assert_eq!(labels.len(), bound.len(), "{platform:?}");
        let unbound: Vec<_> =
            TABLE.iter().filter(|entry| entry.chord(platform).is_none()).map(|e| e.id).collect();
        assert_eq!(unbound, ["amphetamine", "away", "restart-agent"], "{platform:?}");
    }
}

#[test]
fn a_press_runs_exactly_its_own_command_even_when_a_shorter_chord_shares_the_key() {
    for platform in PLATFORMS {
        for entry in &TABLE {
            let Some(chord) = entry.chord(platform) else { continue };
            let got = pressed_with(platform, press(platform, chord), |_| true);
            assert_eq!(got, [entry.command], "{platform:?} {}", chord.label());
        }
    }
}

#[test]
fn every_action_that_has_a_chord_is_in_the_table() {
    let actions =
        [Action::New, Action::CloseActive, Action::Close(0), Action::Select(0), Action::NextGroup]
            .into_iter()
            .chain([Action::PrevGroup, Action::Move(1, Step::Left)])
            .chain([Action::MoveActive(Step::Left), Action::MoveActive(Step::Right)])
            .chain((0..TAB_SHORTCUTS).map(Action::SelectNth));
    for action in actions {
        let listed = TABLE.iter().any(|entry| entry.command.action() == Some(action));
        assert_eq!(listed, bound_to_a_chord(action), "{action:?}");
    }
    let tabs = TABLE.iter().filter(|entry| matches!(entry.command, Command::SelectTab(_))).count();
    assert_eq!(tabs, TAB_SHORTCUTS);
}

#[test]
fn macos_chords_are_the_ones_the_app_shipped_with() {
    let shipped = [
        ("new-tab", "Cmd+T"),
        ("close-tab", "Cmd+W"),
        ("tab-1", "Cmd+1"),
        ("tab-9", "Cmd+9"),
        ("next-repo", "Cmd+Ctrl+]"),
        ("prev-repo", "Cmd+Ctrl+["),
        ("overview", "Cmd+0"),
        ("focus", "Cmd+."),
        ("reader", "Cmd+Shift+T"),
        ("settings", "Cmd+,"),
        ("open-repo", "Cmd+O"),
        ("confirm", "Cmd+Enter"),
    ];
    for (id, keys) in shipped {
        let entry = TABLE.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.chord(Platform::Mac).unwrap().label(), keys, "{id}");
    }
}

#[test]
fn linux_never_binds_a_plain_ctrl_letter_or_digit_the_shell_needs() {
    let no_control_code = [Key::Comma, Key::Period, Key::Enter];
    for entry in &TABLE {
        let Some(chord) = entry.chord(Platform::Linux) else { continue };
        assert!(!chord.has(CMD), "{}: Cmd does not exist on Linux", entry.id);
        if chord.mods == CTRL {
            assert!(no_control_code.contains(&chord.key), "{}: {}", entry.id, chord.label());
        }
    }
}

#[test]
fn a_real_ctrl_press_on_macos_is_not_a_command_chord() {
    let ctrl_t = ctrl(Key::T);
    assert_eq!(
        pressed_with(Platform::Mac, press(Platform::Mac, ctrl_t), |_| true),
        Vec::<Command>::new()
    );
}

#[test]
fn a_filtered_command_leaves_its_press_for_whoever_reads_it_next() {
    let enter = TABLE.iter().find(|entry| entry.command == Command::Confirm).unwrap();
    for platform in PLATFORMS {
        let events = press(platform, enter.chord(platform).unwrap());
        assert_eq!(pressed_with(platform, events.clone(), Command::global), Vec::<Command>::new());
        let only = |command| command == Command::Confirm;
        assert_eq!(pressed_with(platform, events, only), [Command::Confirm]);
    }
}

#[test]
fn labels_follow_the_platform() {
    let reader = TABLE.iter().find(|entry| entry.command == Command::Reader).unwrap();
    assert_eq!(reader.chord(Platform::Mac).unwrap().label(), "Cmd+Shift+T");
    assert_eq!(reader.chord(Platform::Linux).unwrap().label(), "Ctrl+Shift+R");
    assert_eq!(Command::Reader.keys(), reader.chord(Platform::CURRENT).unwrap().label());
}

#[test]
fn the_nine_tab_chords_make_one_row() {
    let mac = rows(Platform::Mac);
    let tabs: Vec<_> = mac.iter().filter(|row| row.title.starts_with("Switch")).collect();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].keys, "Cmd+1 to 9");
    let linux = rows(Platform::Linux);
    assert_eq!(
        linux.iter().find(|row| row.title.starts_with("Switch")).unwrap().keys,
        "Alt+1 to 9"
    );
    assert_eq!(mac.len(), linux.len());
}

#[test]
fn the_palette_lists_what_a_person_would_look_for() {
    let listed: Vec<_> =
        TABLE.iter().filter(|entry| entry.command.in_palette()).map(|entry| entry.id).collect();
    assert_eq!(
        listed,
        [
            "new-tab",
            "close-tab",
            "move-tab-left",
            "move-tab-right",
            "split-right",
            "split-down",
            "next-repo",
            "prev-repo",
            "terminal",
            "new-shell",
            "next-needs",
            "next-shell",
            "prev-shell",
            "overview",
            "focus",
            "fold-panel",
            "zoom-in",
            "zoom-out",
            "zoom-reset",
            "reader",
            "file-view",
            "find-commit",
            "settings",
            "shortcuts",
            "amphetamine",
            "away",
            "restart-agent"
        ]
    );
}

#[test]
fn the_palette_chord_is_cmd_shift_p_and_ctrl_shift_p() {
    assert_eq!(Command::Palette.keys_on(Platform::Mac), "Cmd+Shift+P");
    assert_eq!(Command::Palette.keys_on(Platform::Linux), "Ctrl+Shift+P");
}

#[test]
fn the_find_commit_chord_is_cmd_f_and_ctrl_shift_f() {
    assert_eq!(Command::FindCommit.keys_on(Platform::Mac), "Cmd+F");
    assert_eq!(Command::FindCommit.keys_on(Platform::Linux), "Ctrl+Shift+F");
    assert_eq!(command_of("find-commit"), Some(Command::FindCommit));
    assert!(Command::FindCommit.in_palette());
}

#[test]
fn the_split_and_pane_focus_chords_run_their_commands() {
    let cases = [
        ("split-right", Command::SplitRight, "Cmd+D", "Ctrl+Shift+D"),
        ("split-down", Command::SplitDown, "Cmd+Shift+D", "Ctrl+Alt+D"),
        ("pane-left", Command::FocusPane(Dir::Left), "Cmd+Alt+Left", "Alt+Shift+Left"),
        ("pane-right", Command::FocusPane(Dir::Right), "Cmd+Alt+Right", "Alt+Shift+Right"),
        ("pane-up", Command::FocusPane(Dir::Up), "Cmd+Alt+Up", "Alt+Shift+Up"),
        ("pane-down", Command::FocusPane(Dir::Down), "Cmd+Alt+Down", "Alt+Shift+Down"),
    ];
    for (id, command, mac, linux) in cases {
        assert_eq!(command_of(id), Some(command), "{id}");
        assert_eq!(command.action(), None, "{id}");
        for (platform, keys) in [(Platform::Mac, mac), (Platform::Linux, linux)] {
            assert_eq!(command.keys_on(platform), keys, "{id} {platform:?}");
            let chord = entry_of(command).unwrap().chord(platform).unwrap();
            let got = pressed_with(platform, press(platform, chord), |_| true);
            assert_eq!(got, [command], "{id} {platform:?}");
        }
    }
}

#[test]
fn the_pane_focus_chords_are_not_in_the_palette_but_the_splits_are() {
    assert!(Command::SplitRight.in_palette() && Command::SplitDown.in_palette());
    for dir in [Dir::Left, Dir::Right, Dir::Up, Dir::Down] {
        assert!(!Command::FocusPane(dir).in_palette(), "{dir:?}");
    }
}

#[test]
fn the_move_tab_chords() {
    let table = [
        ("move-tab-left", "Cmd+Shift+Left", "Ctrl+Shift+PageUp"),
        ("move-tab-right", "Cmd+Shift+Right", "Ctrl+Shift+PageDown"),
    ];
    for (id, mac, linux) in table {
        let entry = TABLE.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.chord(Platform::Mac).unwrap().label(), mac, "{id}");
        assert_eq!(entry.chord(Platform::Linux).unwrap().label(), linux, "{id}");
    }
    assert_eq!(Command::MoveTabLeft.action(), Some(Action::MoveActive(Step::Left)));
    assert_eq!(Command::MoveTabRight.action(), Some(Action::MoveActive(Step::Right)));
}

#[test]
fn the_file_view_chords() {
    let table = [
        ("file-view", "Cmd+J", "Ctrl+Shift+J"),
        ("back-to-terminal", "Esc", "Esc"),
        ("prev-file", "Up", "Up"),
        ("next-file", "Down", "Down"),
        ("prev-commit", "[", "["),
        ("next-commit", "]", "]"),
    ];
    for (id, mac, linux) in table {
        let entry = TABLE.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.chord(Platform::Mac).unwrap().label(), mac, "{id}");
        assert_eq!(entry.chord(Platform::Linux).unwrap().label(), linux, "{id}");
    }
}

#[test]
fn cmd_k_is_a_second_chord_for_the_palette() {
    let quick = TABLE.iter().find(|entry| entry.id == super::QUICK_PALETTE).unwrap();
    assert_eq!(quick.command, Command::Palette);
    assert_eq!(quick.chord(Platform::Mac).unwrap().label(), "Cmd+K");
    assert_eq!(quick.chord(Platform::Linux).unwrap().label(), "Alt+K");
    assert_eq!(Command::Palette.id(), "palette", "the palette keeps its own id");
    for platform in PLATFORMS {
        let chord = quick.chord(platform).unwrap();
        let got = pressed_with(platform, press(platform, chord), |_| true);
        assert_eq!(got, [Command::Palette], "{platform:?}");
    }
}

#[test]
fn every_command_knows_its_id() {
    for entry in TABLE.iter().filter(|entry| entry.id != super::QUICK_PALETTE) {
        assert_eq!(entry.command.id(), entry.id);
    }
}

#[test]
fn shortcuts_doc() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/shortcuts.md");
    let wanted = markdown();
    if std::env::var_os("TIDEWATCH_BLESS").is_some() {
        std::fs::write(&path, &wanted).unwrap();
    }
    let found = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(found, wanted, "docs/shortcuts.md is out of date: run with TIDEWATCH_BLESS=1");
}

mod gate {
    use super::*;

    const NONE: Gate = Gate {
        dialog: Dialog::None,
        settings: false,
        overview: false,
        palette: false,
        focus: Focus::Terminal,
        card: Card::History,
        shells: false,
    };

    const FILE_VIEW: Gate = Gate { focus: Focus::FileView, ..NONE };

    const FILE_VIEW_KEYS: [Command; 5] = [
        Command::BackToTerminal,
        Command::PrevFile,
        Command::NextFile,
        Command::PrevCommit,
        Command::NextCommit,
    ];

    fn allowed(gate: Gate) -> Vec<Command> {
        let mut allowed: Vec<Command> = TABLE
            .iter()
            .map(|entry| entry.command)
            .filter(|command| gate.allows(*command))
            .collect();
        allowed.dedup();
        allowed
    }

    #[test]
    fn an_open_workspace_takes_every_global_chord_but_the_file_view_keys() {
        let mut all: Vec<_> = TABLE
            .iter()
            .map(|e| e.command)
            .filter(|c| c.global() && !c.in_file_view_only())
            .filter(|c| !matches!(c, Command::NextShell | Command::PrevShell))
            .collect();
        all.dedup();
        assert_eq!(allowed(NONE), all);
        assert!(allowed(NONE).contains(&Command::FileView));
    }

    #[test]
    fn the_shell_tab_steps_need_the_terminal_view_on_show_and_no_overlay() {
        let view = Gate { shells: true, ..NONE };
        for command in [Command::NextShell, Command::PrevShell] {
            assert!(view.allows(command), "{command:?}");
            assert!(!NONE.allows(command), "{command:?} outside the terminal view");
            for gate in [
                Gate { overview: true, ..view },
                Gate { settings: true, ..view },
                Gate { palette: true, ..view },
                Gate { dialog: Dialog::Other, ..view },
            ] {
                assert!(!gate.allows(command), "{command:?} {gate:?}");
            }
        }
        assert!(NONE.allows(Command::Terminal));
        assert!(!Gate { dialog: Dialog::Other, ..NONE }.allows(Command::Terminal));
    }

    #[test]
    fn finding_a_commit_needs_the_history_side_on_screen_and_no_overlay() {
        assert!(NONE.allows(Command::FindCommit));
        assert!(Gate { focus: Focus::TextField, ..NONE }.allows(Command::FindCommit));
        assert!(Gate { focus: Focus::FileView, ..NONE }.allows(Command::FindCommit));
        for gate in [
            Gate { card: Card::Other, ..NONE },
            Gate { overview: true, ..NONE },
            Gate { settings: true, ..NONE },
            Gate { palette: true, ..NONE },
            Gate { dialog: Dialog::TabChoice, ..NONE },
            Gate { dialog: Dialog::Other, ..NONE },
        ] {
            assert!(!gate.allows(Command::FindCommit), "{gate:?}");
        }
    }

    #[test]
    fn the_find_chord_is_left_alone_while_the_history_side_is_hidden() {
        let hidden = Gate { card: Card::Other, ..NONE };
        for platform in PLATFORMS {
            let entry = TABLE.iter().find(|entry| entry.command == Command::FindCommit).unwrap();
            let events = press(platform, entry.chord(platform).unwrap());
            assert_eq!(
                pressed_with(platform, events.clone(), wanted(hidden)),
                Vec::<Command>::new(),
                "{platform:?}"
            );
            assert_eq!(pressed_with(platform, events, wanted(NONE)), [Command::FindCommit]);
        }
    }

    #[test]
    fn splitting_and_pane_focus_wait_for_a_text_field_and_every_overlay() {
        let commands = [
            Command::SplitRight,
            Command::SplitDown,
            Command::FocusPane(Dir::Left),
            Command::FocusPane(Dir::Down),
        ];
        let blocked = [
            Gate { dialog: Dialog::Other, ..NONE },
            Gate { settings: true, ..NONE },
            Gate { palette: true, ..NONE },
            Gate { overview: true, ..NONE },
            Gate { focus: Focus::TextField, ..NONE },
        ];
        for command in commands {
            assert!(NONE.allows(command), "{command:?}");
            for gate in blocked {
                assert!(!gate.allows(command), "{command:?} {gate:?}");
            }
        }
    }

    #[test]
    fn moving_a_tab_waits_for_a_text_field_and_every_overlay() {
        let moves = [Command::MoveTabLeft, Command::MoveTabRight];
        let typing = Gate { focus: Focus::TextField, ..NONE };
        let blocked = [
            typing,
            Gate { overview: true, ..NONE },
            Gate { settings: true, ..NONE },
            Gate { palette: true, ..NONE },
            Gate { dialog: Dialog::TabChoice, ..NONE },
            Gate { dialog: Dialog::Other, ..NONE },
        ];
        for command in moves {
            assert!(NONE.allows(command), "{command:?}");
            assert!(FILE_VIEW.allows(command), "{command:?}");
            for gate in blocked {
                assert!(!gate.allows(command), "{command:?} in {gate:?}");
            }
        }
    }

    #[test]
    fn a_move_chord_is_left_for_the_text_field_that_has_the_keyboard() {
        let typing = Gate { focus: Focus::TextField, ..NONE };
        for platform in PLATFORMS {
            for command in [Command::MoveTabLeft, Command::MoveTabRight] {
                let entry = TABLE.iter().find(|entry| entry.command == command).unwrap();
                let events = press(platform, entry.chord(platform).unwrap());
                assert_eq!(
                    pressed_with(platform, events.clone(), wanted(typing)),
                    Vec::<Command>::new(),
                    "{platform:?} {command:?} was taken from a text field"
                );
                assert_eq!(pressed_with(platform, events, wanted(NONE)), [command]);
            }
        }
    }

    #[test]
    fn the_file_view_adds_its_keys_and_keeps_the_rest() {
        let got = allowed(FILE_VIEW);
        for command in FILE_VIEW_KEYS {
            assert!(got.contains(&command), "{command:?}");
        }
        assert!(got.contains(&Command::FileView));
        assert!(got.contains(&Command::NewTab));
    }

    #[test]
    fn no_overlay_lets_the_file_view_keys_through() {
        let overlays = [
            Gate { settings: true, ..FILE_VIEW },
            Gate { palette: true, ..FILE_VIEW },
            Gate { overview: true, ..FILE_VIEW },
            Gate { dialog: Dialog::Other, ..FILE_VIEW },
            Gate { dialog: Dialog::TabChoice, ..FILE_VIEW },
        ];
        for gate in overlays {
            for command in FILE_VIEW_KEYS {
                assert!(!gate.allows(command), "{gate:?} {command:?}");
            }
        }
    }

    #[test]
    fn the_toggle_follows_the_reader_toggle_over_dialogs_and_the_overview() {
        assert!(!Gate { settings: true, ..NONE }.allows(Command::FileView));
        assert!(!Gate { overview: true, ..NONE }.allows(Command::FileView));
        assert!(!Gate { dialog: Dialog::Other, ..NONE }.allows(Command::FileView));
    }

    #[test]
    fn the_file_view_keys_stay_with_the_terminal_and_text_fields_until_the_file_view_has_focus() {
        for platform in PLATFORMS {
            for command in FILE_VIEW_KEYS {
                let entry = TABLE.iter().find(|entry| entry.command == command).unwrap();
                let events = press(platform, entry.chord(platform).unwrap());
                assert_eq!(
                    pressed_with(platform, events.clone(), wanted(NONE)),
                    Vec::<Command>::new(),
                    "{platform:?} {command:?} was taken from the terminal"
                );
                assert_eq!(pressed_with(platform, events, wanted(FILE_VIEW)), [command]);
            }
        }
    }

    #[test]
    fn a_modified_arrow_or_bracket_is_not_a_file_view_key() {
        let held = [
            egui::Modifiers::ALT,
            egui::Modifiers::SHIFT,
            egui::Modifiers::CTRL,
            egui::Modifiers::COMMAND,
        ];
        for key in [Key::ArrowUp, Key::ArrowDown, Key::OpenBracket, Key::CloseBracket, Key::Escape]
        {
            for modifiers in held {
                let events = vec![Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers,
                }];
                let got = pressed_with(Platform::Mac, events, |c| FILE_VIEW_KEYS.contains(&c));
                assert_eq!(got, Vec::<Command>::new(), "{key:?} with {modifiers:?}");
            }
        }
    }

    #[test]
    fn the_file_view_keys_are_not_in_the_palette_but_the_toggle_is() {
        for command in FILE_VIEW_KEYS {
            assert!(!command.in_palette(), "{command:?}");
        }
        assert!(Command::FileView.in_palette());
    }

    #[test]
    fn the_overview_keeps_its_tab_chords_but_not_close() {
        let got = allowed(Gate { overview: true, ..NONE });
        assert!(got.contains(&Command::NewTab));
        assert!(!got.contains(&Command::CloseTab));
        assert!(!got.contains(&Command::Reader));
    }

    #[test]
    fn settings_can_close_itself_and_reach_the_palette() {
        let got = allowed(Gate { settings: true, ..NONE });
        assert!(got.contains(&Command::Settings));
        assert!(got.contains(&Command::Palette));
        assert!(!got.contains(&Command::NewTab));
    }

    #[test]
    fn the_close_dialog_takes_only_its_own_keys() {
        let got = allowed(Gate { dialog: Dialog::TabChoice, ..NONE });
        assert_eq!(got, Vec::<Command>::new());
    }

    #[test]
    fn an_open_palette_takes_nothing_but_its_own_chord() {
        let open = Gate { palette: true, ..NONE };
        assert_eq!(allowed(open), [Command::Palette]);
        assert!(open.modal_open());
    }

    #[test]
    fn a_dialog_keeps_the_screen_under_it() {
        let got = allowed(Gate { dialog: Dialog::Other, ..NONE });
        for command in [Command::Settings, Command::Shortcuts, Command::Overview] {
            assert!(!got.contains(&command), "{command:?}");
        }
        assert!(got.contains(&Command::ZoomIn));
    }

    #[test]
    fn escape_closes_the_top_layer_before_the_overview() {
        let overview = Gate { overview: true, ..NONE };
        assert!(overview.escape_leaves_overview());
        let covered = [
            Gate { dialog: Dialog::Other, ..overview },
            Gate { dialog: Dialog::TabChoice, ..overview },
            Gate { settings: true, ..overview },
            Gate { palette: true, ..overview },
            NONE,
        ];
        for gate in covered {
            assert!(!gate.escape_leaves_overview(), "{gate:?}");
        }
    }

    #[test]
    fn a_dialog_keeps_the_palette_closed() {
        let got = allowed(Gate { dialog: Dialog::Other, ..NONE });
        assert!(!got.contains(&Command::Palette));
    }
}

#[test]
fn amphetamine_is_palette_only_and_known_by_its_other_name() {
    assert_eq!(command_of("amphetamine"), Some(Command::Amphetamine));
    assert_eq!(command_of("away"), Some(Command::Away));
    assert_eq!(Command::Amphetamine.keys_on(Platform::Mac), "");
    assert_eq!(Command::Amphetamine.alias(), Some("cocaine"));
    assert_eq!(Command::Settings.alias(), None);
    assert_eq!(press_event(Command::Amphetamine), None);
}

fn events_left_after(platform: Platform, events: Vec<Event>) -> Vec<Event> {
    let ctx = egui::Context::default();
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
        events,
        ..Default::default()
    };
    let mut left = Vec::new();
    let _ = ctx.run_ui(raw, |ui| {
        consume(ui.ctx(), platform, |_| true);
        left = ui.input(|input| input.events.clone());
    });
    left
}

#[test]
fn an_alt_chord_does_not_also_type_its_key_into_the_terminal() {
    let alt_chords: Vec<_> = TABLE
        .iter()
        .filter_map(|entry| entry.chord(Platform::Linux))
        .filter(|chord| chord.types_its_key())
        .collect();
    assert!(alt_chords.len() >= 12, "{}", alt_chords.len());
    for chord in alt_chords {
        let mut events = press(Platform::Linux, chord);
        events.push(Event::Text(chord.key.symbol_or_name().to_owned()));
        events.push(Event::Text("x".to_owned()));
        let left = events_left_after(Platform::Linux, events);
        assert_eq!(left, [Event::Text("x".to_owned())], "{}", chord.label());
    }
}

#[test]
fn the_zoom_chords_step_the_interface_and_leave_cmd_0_to_the_overview() {
    let events = |key, modifiers| {
        vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]
    };
    let cmd_mods = cmd(Key::T).held(Platform::Mac);
    let cmd_shift = cmd(Key::T).shift().held(Platform::Mac);
    let cases = [
        (Key::Equals, cmd_mods, Command::ZoomIn),
        (Key::Plus, cmd_mods, Command::ZoomIn),
        (Key::Plus, cmd_shift, Command::ZoomIn),
        (Key::Minus, cmd_mods, Command::ZoomOut),
        (Key::Num0, cmd_shift, Command::ZoomReset),
        (Key::Num0, cmd_mods, Command::Overview),
    ];
    for (key, modifiers, want) in cases {
        let got = pressed_with(Platform::Mac, events(key, modifiers), |_| true);
        assert_eq!(got, [want], "{key:?} {modifiers:?}");
    }
    let ctrl_shift = ctrl(Key::T).shift().held(Platform::Linux);
    for (key, want) in [
        (Key::Plus, Command::ZoomIn),
        (Key::Equals, Command::ZoomIn),
        (Key::Minus, Command::ZoomOut),
    ] {
        let got = pressed_with(Platform::Linux, events(key, ctrl_shift), |_| true);
        assert_eq!(got, [want], "{key:?} on Linux");
    }
}

#[test]
fn a_chord_with_ctrl_or_cmd_leaves_the_text_of_other_keys_alone() {
    let chord = cmd(Key::T);
    let mut events = press(Platform::Mac, chord);
    events.push(Event::Text("t".to_owned()));
    assert_eq!(events_left_after(Platform::Mac, events), [Event::Text("t".to_owned())]);
}

#[test]
fn the_linux_shortcuts_chord_also_arrives_as_a_question_mark() {
    let held = Modifiers { ctrl: true, shift: true, command: true, ..Modifiers::default() };
    let key = |key| Event::Key {
        key,
        physical_key: Some(Key::Slash),
        pressed: true,
        repeat: false,
        modifiers: held,
    };
    for pressed in [Key::Slash, Key::Questionmark] {
        let got = pressed_with(Platform::Linux, vec![key(pressed)], |_| true);
        assert_eq!(got, [Command::Shortcuts], "{pressed:?}");
    }
}

#[test]
fn the_zoom_chords_on_each_platform() {
    let want = [
        ("zoom-in", "Cmd+=", "Ctrl+Shift+="),
        ("zoom-out", "Cmd+-", "Ctrl+Shift+-"),
        ("zoom-reset", "Cmd+Shift+0", "Ctrl+Shift+0"),
    ];
    for (id, mac, linux) in want {
        let entry = TABLE.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.chord(Platform::Mac).unwrap().label(), mac, "{id}");
        assert_eq!(entry.chord(Platform::Linux).unwrap().label(), linux, "{id}");
        assert!(entry.command.in_palette(), "{id}");
        assert_eq!(entry.command.action(), None, "{id}");
    }
}

#[test]
fn the_shell_tab_chords_arrive_as_the_curly_brackets_egui_winit_reports_for_shift() {
    let cases = [
        (Key::CloseCurlyBracket, Command::NextShell),
        (Key::OpenCurlyBracket, Command::PrevShell),
        (Key::CloseBracket, Command::NextShell),
        (Key::OpenBracket, Command::PrevShell),
    ];
    for (key, want) in cases {
        let platform = Platform::Mac;
        let event = Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers { command: true, mac_cmd: true, shift: true, ..Modifiers::NONE },
        };
        assert_eq!(pressed_with(platform, vec![event], |_| true), [want], "{key:?}");
    }
}

#[test]
fn the_terminal_chord_is_cmd_backtick_on_macos_and_alt_backtick_on_linux() {
    let entry = TABLE.iter().find(|entry| entry.command == Command::Terminal).unwrap();
    assert_eq!(entry.chord(Platform::Mac).unwrap().label(), "Cmd+`");
    assert_eq!(entry.chord(Platform::Linux).unwrap().label(), "Alt+`");
}

#[test]
fn the_shell_tab_steps_use_stdusks_chords_on_macos() {
    let chord = |id: &str| {
        TABLE.iter().find(|entry| entry.id == id).unwrap().chord(Platform::Mac).unwrap().label()
    };
    assert_eq!(chord("next-shell"), "Cmd+Shift+]");
    assert_eq!(chord("prev-shell"), "Cmd+Shift+[");
}
