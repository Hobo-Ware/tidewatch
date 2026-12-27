//! The window's side of a picture on the clipboard: a Cmd+V the key monitor took from egui becomes
//! a job, and what it resolves to goes to the tab whose box has the keyboard. A dropped file goes to
//! the chat it was dropped on.

use std::path::PathBuf;

use tidewatch_core::image_paste::{Target, ctrl_v};

use super::frame::FrameIntent;
use super::{Tidewatch, wall_ms};
use crate::image_paste::{Delivery, Done, dropped};
use crate::pane::{Body, Pane};
use crate::reader::Shown;
use crate::reader_glue;
use crate::split::Splits;
use stdusk_core::paste::prepare;
use stdusk_core::terminal::PtyTerm;
use stdusk_egui::terminal_view::paste_into;

use super::terminal::paste_rules;

fn composer_focused(ctx: &egui::Context) -> bool {
    crate::reader_view::reply_has_focus(ctx)
        || crate::reader_view::composer_has_focus(ctx)
        || ctx.memory(|memory| memory.has_focus(crate::new_tab_fields::text_id()))
}

/// The peek's tab while a field in the peek has the keyboard, else the tab in front.
fn keyboard_tab(ctx: &egui::Context, peek: Option<u64>, active: u64) -> u64 {
    let in_peek = ctx
        .memory(egui::Memory::focused)
        .and_then(|field| ctx.read_response(field))
        .is_some_and(|field| field.layer_id == super::peek::layer());
    peek.filter(|_| in_peek).unwrap_or(active)
}

/// The screen point `mouse` in the window's own points, which the interface size scales.
fn in_window(mouse: egui::Pos2, zoom: f32, window: egui::Rect) -> egui::Pos2 {
    (mouse.to_vec2() / zoom - window.min.to_vec2()).to_pos2()
}

/// Where a drop landed. A drag from another app sends no pointer events, so the system is asked.
fn drop_point(ctx: &egui::Context) -> Option<egui::Pos2> {
    let window = ctx.input(|i| i.viewport().inner_rect);
    window
        .zip(crate::macos::mouse_position())
        .map(|(window, mouse)| in_window(mouse, ctx.zoom_factor(), window))
        .or_else(|| ctx.input(|i| i.pointer.latest_pos()))
}

/// The id files for the New agent sheet travel under, which no tab has.
const SHEET: u64 = u64::MAX;

/// Where the files a tab's message box stages go: its state folder.
fn staging_dir(pane: &Pane<PtyTerm>) -> Option<PathBuf> {
    pane.agent
        .as_ref()
        .and_then(|agent| agent.run.notes_file.as_deref())
        .and_then(std::path::Path::parent)
        .map(std::path::Path::to_path_buf)
}

pub(crate) fn appended(reply: &str, text: &str) -> String {
    if reply.is_empty() || reply.ends_with(char::is_whitespace) {
        format!("{reply}{text}")
    } else {
        format!("{reply} {text}")
    }
}

/// The shell a picture pasted on a tab goes to: the focused pane when the tab is split.
fn focused_shell<'a>(
    body: &'a mut Body<PtyTerm>,
    splits: Option<&'a mut Splits<PtyTerm>>,
) -> Option<&'a mut PtyTerm> {
    let Body::Shell(main) = body else { return None };
    Some(match splits {
        Some(splits) => splits.focused_term_mut(main),
        None => main,
    })
}

fn type_dropped(term: &mut PtyTerm, paths: &[PathBuf]) {
    for text in dropped_text(paths) {
        term.paste(&text);
    }
}

fn dropped_text(paths: &[PathBuf]) -> Vec<String> {
    dropped(paths, Target::Terminal(None))
        .into_iter()
        .filter_map(|delivery| match delivery {
            Delivery::Text(text) => Some(text),
            _ => None,
        })
        .collect()
}

impl Tidewatch {
    pub(super) fn drive_file_drop(&mut self, ctx: &egui::Context, intent: &FrameIntent) {
        let mut paths = crate::file_drop::dropped(ctx);
        if self.starting.with_box().is_some() {
            if paths.is_empty() {
                paths = self.image_paste.take_dev_drop();
            }
            if !paths.is_empty() {
                self.attach_files(ctx, SHEET, paths);
            }
            return;
        }
        let screen_free = !self.overview && self.settings.is_none() && self.welcome.is_none();
        let dropped_at = (!paths.is_empty()).then(|| drop_point(ctx)).flatten();
        let peeked = dropped_at.and_then(|at| self.peek_at(ctx, at));
        if intent.keys.modal_open || (!screen_free && peeked.is_none()) {
            return;
        }
        let tab = peeked.unwrap_or(intent.active_id);
        let held = self.main_is_being_typed_into(tab);
        let Some(found) = self.tabs.get_mut(tab) else { return };
        let pane = &mut found.pane;
        let reader =
            matches!(reader_glue::shown(pane), Some(Shown::Reader)) && pane.agent.is_some();
        if reader && paths.is_empty() {
            paths = self.image_paste.take_dev_drop();
        }
        if paths.is_empty() {
            return;
        }
        if reader {
            self.attach_files(ctx, tab, paths);
        } else if peeked.is_some() {
            self.show_toast("Open this agent's chat to add files to it", ctx);
        } else if let Body::Shell(term) = &mut pane.body {
            if held {
                for text in dropped_text(&paths) {
                    self.held_keys.paste(tab, text);
                }
            } else {
                type_dropped(term, &paths);
            }
        }
    }

    pub(super) fn drive_image_paste(
        &mut self,
        ctx: &egui::Context,
        now: f64,
        intent: &FrameIntent,
    ) {
        self.image_paste.tick_dev(now, ctx);
        let typed_in = keyboard_tab(ctx, self.peeked(), intent.active_id);
        for done in self.image_paste.drain() {
            self.deliver_picture(done, ctx, typed_in);
        }
        if self.image_paste.take_requests() > 0 {
            self.start_picture_paste(ctx, intent);
        }
    }

    fn start_picture_paste(&mut self, ctx: &egui::Context, intent: &FrameIntent) {
        if self.starting.with_box().is_some() {
            if let Some(dir) = self.tab_dir(SHEET).and_then(|dir| self.pastes_dir(Some(dir))) {
                self.image_paste.start(ctx, (SHEET, Target::TextField), dir, wall_ms());
            }
            return;
        }
        let screen_free = !self.overview && self.settings.is_none() && self.welcome.is_none();
        let typing = intent.keys.typing_in_a_panel;
        if !typing && (intent.keys.modal_open || !screen_free) {
            return;
        }
        let tab = keyboard_tab(ctx, self.peeked(), intent.active_id);
        let Some(found) = self.tabs.get_mut(tab) else { return };
        let pane = &mut found.pane;
        let reader_shown = matches!(reader_glue::shown(pane), Some(Shown::Reader));
        let agent_id = pane.agent.as_ref().map(|agent| agent.run.agent_id.clone());
        let tab_dir = staging_dir(pane);
        let is_shell = matches!(pane.body, Body::Shell(_));
        let target = if typing || reader_shown {
            Target::TextField
        } else if is_shell {
            let wiring = agent_id.and_then(|id| self.catalog.agent(&id)).map(|agent| agent.wiring);
            Target::Terminal(wiring)
        } else {
            return;
        };
        let Some(dir) = self.pastes_dir(tab_dir) else {
            self.show_toast("No place to save the picture", ctx);
            return;
        };
        self.image_paste.start(ctx, (tab, target), dir, wall_ms());
    }

    fn pastes_dir(&self, tab_dir: Option<PathBuf>) -> Option<PathBuf> {
        let state = self.paths.as_ref().map(tidewatch_core::paths::TidewatchPaths::state_dir);
        tab_dir.or(state).map(|dir| dir.join(crate::pictures::PASTES_DIR))
    }

    /// The folder a box's files are staged in: the sheet's goes away when it closes blank.
    fn tab_dir(&mut self, tab: u64) -> Option<PathBuf> {
        if tab == SHEET {
            let key = self.starting.with_box()?.draft_key();
            return self.paths.as_ref().map(|paths| paths.draft_dir(key));
        }
        staging_dir(&self.tabs.get_mut(tab)?.pane)
    }

    fn attach_files(&mut self, ctx: &egui::Context, tab: u64, paths: Vec<PathBuf>) {
        let tab_dir = self.tab_dir(tab);
        let copies = paths.iter().any(|path| !tidewatch_core::image_paste::is_image_file(path));
        match self.pastes_dir(tab_dir).filter(|_| copies) {
            Some(dir) => self.image_paste.stage(ctx, tab, dir, paths),
            None => self.attach_to_box(ctx, tab, paths),
        }
    }

    fn attach_to_box(&mut self, ctx: &egui::Context, tab: u64, paths: Vec<PathBuf>) {
        if tab == SHEET {
            if let Some(form) = self.starting.with_box() {
                form.insert_files(ctx, paths);
            }
        } else if let Some(agent) = self.tabs.agent_mut(tab) {
            agent.reader.view.insert_files(ctx, paths);
        }
    }

    fn deliver_picture(&mut self, done: Done, ctx: &egui::Context, typed_in: u64) {
        let Done { tab, target, delivery } = done;
        match delivery {
            Delivery::Nothing => {}
            Delivery::Failed(message) => self.show_toast(message, ctx),
            Delivery::CtrlV => {
                if self.main_is_being_typed_into(tab) {
                    self.held_keys.ctrl_v(tab);
                } else if let Some(term) = self.picture_shell_mut(tab) {
                    term.send(ctrl_v());
                }
            }
            Delivery::Text(text) => match target {
                Target::Terminal(_) if self.main_is_being_typed_into(tab) => {
                    self.held_keys.paste(tab, text);
                }
                Target::Terminal(_) => {
                    let rules = paste_rules(&self.terminal_config);
                    if let (Some(term), Some(text)) =
                        (self.picture_shell_mut(tab), prepare(&text, rules))
                    {
                        paste_into(term, &text);
                    }
                }
                Target::TextField => self.insert_into_field(ctx, tab, typed_in, text),
            },
            Delivery::Pictures(paths) => self.attach_pictures(ctx, tab, typed_in, paths),
            Delivery::Files(staged) => {
                if !staged.notes.is_empty() {
                    self.show_toast(staged.notes.join(". "), ctx);
                }
                self.attach_to_box(ctx, tab, staged.paths);
            }
        }
    }

    fn insert_into_field(&mut self, ctx: &egui::Context, tab: u64, typed_in: u64, text: String) {
        if (tab == typed_in || tab == SHEET) && ctx.text_edit_focused() {
            crate::image_paste::inject_paste(ctx, text);
            return;
        }
        let agent = self.tabs.agent_mut(tab);
        if let Some(agent) = agent {
            agent.reader.view.reply = appended(&agent.reader.view.reply, &text);
            agent.reader.view.request_reply_focus();
            ctx.request_repaint();
        }
    }

    fn attach_pictures(
        &mut self,
        ctx: &egui::Context,
        tab: u64,
        typed_in: u64,
        paths: Vec<std::path::PathBuf>,
    ) {
        let other_field_focused =
            (tab == typed_in || tab == SHEET) && ctx.text_edit_focused() && !composer_focused(ctx);
        if other_field_focused {
            let text = if crate::composer::any_has_focus(ctx) {
                let mut chips = String::new();
                crate::tokens::append(
                    &mut chips,
                    paths.into_iter().map(crate::tokens::Target::File),
                );
                chips
            } else {
                tidewatch_core::image_paste::path_text(&paths)
            };
            crate::image_paste::inject_paste(ctx, text);
            return;
        }
        self.attach_files(ctx, tab, paths);
    }

    fn main_is_being_typed_into(&self, tab: u64) -> bool {
        self.flow.enter_pending(tab) && self.main_splits.get(&tab).is_none_or(Splits::main_focused)
    }

    fn picture_shell_mut(&mut self, tab: u64) -> Option<&mut PtyTerm> {
        let body = &mut self.tabs.get_mut(tab)?.pane.body;
        focused_shell(body, self.main_splits.get_mut(&tab))
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, DroppedFile, HoveredFile, RawInput, Rect, UiBuilder, pos2, vec2};

    use super::*;
    use crate::composer::{self, Draft, Spec};

    #[test]
    fn a_path_is_added_after_the_text_already_typed() {
        let cases = [
            ("", "/s/shot-1.png", "/s/shot-1.png"),
            ("look at ", "/s/shot-1.png", "look at /s/shot-1.png"),
            ("look at", "/s/shot-1.png", "look at /s/shot-1.png"),
            ("a\n", "/s/shot-1.png", "a\n/s/shot-1.png"),
        ];
        for (reply, text, want) in cases {
            assert_eq!(appended(reply, text), want, "{reply:?}");
        }
    }

    struct Window {
        ctx: Context,
        reply: String,
        focus: bool,
        pastes: tempfile::TempDir,
    }

    struct Seen {
        rings: Vec<f32>,
        chips: Vec<Rect>,
        sent: Option<String>,
    }

    fn key(pressed: egui::Key) -> egui::Event {
        egui::Event::Key {
            key: pressed,
            physical_key: Some(pressed),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    impl Window {
        fn new() -> Self {
            let ctx = Context::default();
            crate::fonts::install(&ctx);
            Self { ctx, reply: String::new(), focus: true, pastes: tempfile::tempdir().unwrap() }
        }

        fn frame(&mut self, hovered: &[&str], drops: &[&str]) -> Vec<f32> {
            self.run(hovered, drops, Vec::new()).rings
        }

        fn run(&mut self, hovered: &[&str], drops: &[&str], events: Vec<egui::Event>) -> Seen {
            let files =
                |names: &[&str]| -> Vec<PathBuf> { names.iter().map(PathBuf::from).collect() };
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
                hovered_files: files(hovered)
                    .into_iter()
                    .map(|path| HoveredFile { path: Some(path), ..HoveredFile::default() })
                    .collect(),
                dropped_files: files(drops)
                    .into_iter()
                    .map(|path| DroppedFile { path: Some(path), ..DroppedFile::default() })
                    .collect(),
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut sent = None;
            let out = self.ctx.run_ui(raw, |ui| {
                let paths = crate::file_drop::dropped(ui.ctx());
                if !paths.is_empty() {
                    let staged = crate::attachments::stage(&paths, self.pastes.path());
                    let targets: Vec<_> =
                        staged.paths.into_iter().map(crate::tokens::Target::File).collect();
                    composer::insert_targets(
                        ui.ctx(),
                        egui::Id::new("reply-box"),
                        &mut self.reply,
                        &targets,
                    );
                }
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(Rect::from_min_size(pos2(8.0, 200.0), vec2(580.0, 190.0))),
                );
                let draft = Draft { text: &mut self.reply, focus: &mut self.focus, recall: None };
                let spec = Spec {
                    id: egui::Id::new("reply-box"),
                    hint: "Reply",
                    enabled: true,
                    commands: &[],
                    ghost: None,
                    mode: composer::Mode::Reply,
                    stop: false,
                    up: None,
                    account: None,
                    files: None,
                };
                sent = composer::show(&mut child, draft, &spec).sent;
            });
            let mut rings = Vec::new();
            let mut chips = Vec::new();
            for clipped in &out.shapes {
                collect_rings(&clipped.shape, &mut rings);
                collect_chips(&clipped.shape, &mut chips);
            }
            Seen { rings, chips, sent }
        }
    }

    fn collect_chips(shape: &egui::Shape, out: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().for_each(|shape| collect_chips(shape, out)),
            egui::Shape::Rect(rect)
                if rect.fill == crate::brand::sunken()
                    && rect.rect.height() == crate::screen_kit::Size::Tag.height() =>
            {
                out.push(rect.rect);
            }
            _ => {}
        }
    }

    fn collect_rings(shape: &egui::Shape, out: &mut Vec<f32>) {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().for_each(|shape| collect_rings(shape, out)),
            egui::Shape::Rect(rect)
                if rect.fill == egui::Color32::TRANSPARENT && rect.stroke.width > 4.0 =>
            {
                out.push(rect.stroke.width);
            }
            _ => {}
        }
    }

    fn made_file(dir: &std::path::Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn dropped_files_all_become_chips_in_the_order_they_came_with_no_word_between() {
        let mut window = Window::new();
        let from = tempfile::tempdir().unwrap();
        let notes = made_file(from.path(), "notes.txt", b"hello");
        let spaced = made_file(from.path(), "a b.md", b"# hi");
        let note = notes.to_string_lossy().into_owned();
        let spaced_name = spaced.to_string_lossy().into_owned();
        window.frame(&[], &[]);
        window.frame(&[], &[&note, &spaced_name, "/work/shot.png"]);
        let pastes = window.pastes.path();
        assert_eq!(crate::tokens::plain(&window.reply).trim(), "");
        let want =
            [pastes.join("notes.txt"), pastes.join("a b.md"), PathBuf::from("/work/shot.png")];
        assert_eq!(crate::tokens::targets(&window.reply), want.map(crate::tokens::Target::File));
    }

    #[test]
    fn a_paste_goes_to_the_peek_only_while_a_field_in_the_peek_has_the_keyboard() {
        let ctx = crate::fonts::test_context();
        let boxes =
            [("reply-box", egui::Order::Background), ("reply-box-peek", egui::Order::Middle)];
        let mut texts = [String::new(), String::new()];
        let mut frame = |focus: Option<usize>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                focused: true,
                ..RawInput::default()
            };
            let _ = ctx.run_ui(raw, |ui| {
                for (at, (id, order)) in boxes.iter().enumerate() {
                    let mut wants = focus == Some(at);
                    let draft = Draft { text: &mut texts[at], focus: &mut wants, recall: None };
                    let spec = Spec {
                        id: egui::Id::new(*id),
                        hint: "Reply",
                        enabled: true,
                        commands: &[],
                        ghost: None,
                        mode: composer::Mode::Reply,
                        stop: false,
                        up: None,
                        account: None,
                        files: None,
                    };
                    let layer = match order {
                        egui::Order::Middle => super::super::peek::layer().id,
                        _ => egui::Id::new("main-chat"),
                    };
                    egui::Area::new(layer)
                        .order(*order)
                        .fixed_pos(pos2(20.0, 40.0 + 260.0 * at as f32))
                        .show(ui.ctx(), |ui| {
                            ui.set_width(500.0);
                            composer::show(ui, draft, &spec);
                        });
                }
            });
            keyboard_tab(&ctx, Some(7), 1)
        };
        frame(None);
        assert_eq!(frame(None), 1, "no box has the keyboard");
        frame(Some(1));
        assert_eq!(frame(None), 7, "the peek's box has it");
        frame(Some(0));
        assert_eq!(frame(None), 1, "the main box has it");
    }

    #[test]
    fn a_drop_on_the_screen_is_placed_in_the_window_at_any_interface_size() {
        let window = Rect::from_min_size(pos2(100.0, 50.0), vec2(1000.0, 700.0));
        for (mouse, zoom, want) in [
            (pos2(400.0, 300.0), 1.0, pos2(300.0, 250.0)),
            (pos2(360.0, 270.0), 0.9, pos2(300.0, 250.0)),
        ] {
            let got = in_window(mouse, zoom, window);
            assert!((got - want).length() < 0.01, "{mouse:?} at {zoom}: {got:?}");
        }
    }

    #[test]
    fn a_dropped_csv_is_a_chip_as_tall_as_a_picture_chip_and_goes_to_the_agent_as_a_path_in_place()
    {
        let mut window = Window::new();
        let from = tempfile::tempdir().unwrap();
        let csv = made_file(from.path(), "sales q3.csv", b"a,b\n1,2\n");
        let csv_name = csv.to_string_lossy().into_owned();
        window.reply = "look at  now".into();
        window.frame(&[], &[]);
        window.frame(&[], &[]);
        let mut state =
            egui::TextEdit::load_state(&window.ctx, egui::Id::new("reply-box")).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(8))));
        state.store(&window.ctx, egui::Id::new("reply-box"));
        window.run(&[], &[&csv_name, "/work/shot.png"], Vec::new());
        let seen = window.run(&[], &[], Vec::new());
        let copy = window.pastes.path().join("sales q3.csv");
        assert_eq!(std::fs::read(&copy).unwrap(), b"a,b\n1,2\n");
        assert_eq!(seen.chips.len(), 2);
        let (file_chip, picture_chip) = (seen.chips[0], seen.chips[1]);
        assert_eq!(file_chip.size().y, picture_chip.size().y);
        assert_eq!(file_chip.height(), crate::screen_kit::Size::Tag.height());
        assert_eq!(file_chip.top(), picture_chip.top());
        assert!(file_chip.right() < picture_chip.left());
        let sent = window.run(&[], &[], vec![key(egui::Key::Enter)]).sent.unwrap();
        let quoted = tidewatch_core::image_paste::path_text(std::slice::from_ref(&copy));
        assert_eq!(sent, format!("look at {quoted} /work/shot.png now"));
        assert_eq!(window.reply, "");
        let (said, chips) = (crate::tokens::from_sent(&sent, &|_| true), crate::tokens::targets);
        assert_eq!(
            chips(&said),
            [
                crate::tokens::Target::File(copy),
                crate::tokens::Target::File("/work/shot.png".into())
            ]
        );
    }

    #[test]
    fn nothing_changes_while_files_only_hover_and_the_box_is_lit_meanwhile() {
        let mut window = Window::new();
        window.reply = "look at".into();
        assert_eq!(window.frame(&[], &[]).len(), 0);
        let lit = window.frame(&["/work/shot.png"], &[]);
        assert_eq!(lit.len(), 1, "the drop highlight is drawn");
        assert_eq!(window.reply, "look at");
        assert_eq!(crate::tokens::targets(&window.reply), Vec::<crate::tokens::Target>::new());
        let dropped_on = window.frame(&[], &["/work/shot.png"]);
        assert_eq!(dropped_on.len(), 0, "the highlight ends with the drop");
        assert_eq!(
            crate::tokens::targets(&window.reply),
            [crate::tokens::Target::File("/work/shot.png".into())]
        );
    }

    #[test]
    fn files_dropped_into_a_terminal_are_typed_as_one_line_of_paths() {
        let paths = [PathBuf::from("/work/a.png"), PathBuf::from("/work/My Docs/b.txt")];
        let got = crate::image_paste::dropped(&paths, Target::Terminal(None));
        assert_eq!(got, [Delivery::Text("/work/a.png '/work/My Docs/b.txt' ".into())]);
        assert_eq!(crate::image_paste::dropped(&[], Target::Terminal(None)), []);
        assert_eq!(crate::image_paste::dropped(&[], Target::TextField), []);
    }

    fn echoing_terminal() -> PtyTerm {
        use std::collections::BTreeMap;
        use stdusk_core::repaint::Repaint;
        use stdusk_core::shell::ShellProfile;
        use stdusk_core::terminal::SpawnOpts;
        PtyTerm::spawn(
            80,
            24,
            Repaint::none(),
            &SpawnOpts {
                detect_progress: false,
                shell_integration: false,
                autosuggestions: false,
                scrollback_lines: 200,
                word_separators: " ".into(),
                bold_bright: false,
                agent_tracking: None,
                cwd: None,
                profile: Some(ShellProfile {
                    shell: Some("/bin/sh".into()),
                    args: vec!["-c".into(), "cat".into()],
                    cwd: None,
                    env: BTreeMap::new(),
                }),
            },
        )
    }

    fn screen_text(term: &PtyTerm) -> String {
        crate::job_glue::screen_rows(&term.grid_snapshot()).join("\n")
    }

    fn screens(body: &mut Body<PtyTerm>, splits: &mut Splits<PtyTerm>) -> (String, String) {
        let Body::Shell(main) = body else { unreachable!("built as a shell") };
        let other = splits.term_mut(main, 1).map_or_default(|term| screen_text(term));
        (screen_text(main), other)
    }

    fn wait_until(mut what: impl FnMut() -> bool) {
        let started = std::time::Instant::now();
        while !what() {
            assert!(started.elapsed() < std::time::Duration::from_secs(10), "never arrived");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_picture_pasted_on_a_split_tab_goes_to_the_focused_pane() {
        use stdusk_core::pane::SplitDir;
        let mut body = Body::Shell(echoing_terminal());
        let mut splits = Splits::single();
        assert!(splits.split(SplitDir::Row, echoing_terminal()));

        splits.focus(1);
        paste_into(focused_shell(&mut body, Some(&mut splits)).unwrap(), "/pastes/right.png");
        wait_until(|| screens(&mut body, &mut splits).1.contains("/pastes/right.png"));

        splits.focus(crate::split::MAIN);
        paste_into(focused_shell(&mut body, Some(&mut splits)).unwrap(), "/pastes/main.png");
        wait_until(|| screens(&mut body, &mut splits).0.contains("/pastes/main.png"));

        let (main, right) = screens(&mut body, &mut splits);
        assert!(!main.contains("right.png") && !right.contains("main.png"), "{main}|{right}");
    }

    #[test]
    fn files_dropped_on_a_terminal_reach_its_pty_as_typed_paths() {
        let mut term = echoing_terminal();
        let paths = [PathBuf::from("/work/a.png"), PathBuf::from("/work/My Docs/b.txt")];
        type_dropped(&mut term, &paths);
        let want = "/work/a.png '/work/My Docs/b.txt'";
        let started = std::time::Instant::now();
        while !screen_text(&term).contains(want) {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(10),
                "{}",
                screen_text(&term)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
