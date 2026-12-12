//! The permission card over the reply box: all of what the agent wants to run, and the answers.
//! `plan` measures it, so the dock and the drawing agree on its height.

use std::sync::Arc;

use egui::epaint::text::{LayoutJob, TextWrapping};
use egui::{
    Align, CornerRadius, Galley, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, pos2, vec2,
};
use tidewatch_core::permission_answer::Always;

use crate::brand;
use crate::question_view::{CARD_PAD_X, card_frame, card_header};
use crate::reader_keys::Answer;
use crate::reader_rows::ToolKind;
use crate::reader_turns;
use crate::reader_view::INSET;
use crate::screen_kit::{
    Size, body, button_width, danger_button, danger_button_keyed, keyed_button_width, mono,
    primary_button, primary_button_keyed, quiet_button, quiet_button_keyed,
};
use crate::selectable;

const BARE_H: f32 = 80.0 + Size::Compact.height();
const SECTION_GAP: f32 = 14.0;
const BUTTON_GAP: f32 = 8.0;
const BOX_RADIUS: u8 = 10;
const BOX_PAD_X: f32 = 15.0;
const BOX_PAD_Y: f32 = 13.0;
const DOLLAR_GAP: f32 = 10.0;
const MAX_LINES: usize = 6;
const ALWAYS_MAX_W: f32 = 420.0;
const FONT: f32 = 13.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PermissionClick {
    Answer(Answer),
    SwitchToTerminal,
}

/// What the card shows. `answers` is empty for a CLI whose keys are not verified.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask<'a> {
    pub(crate) tool: Option<(&'a str, &'a str)>,
    pub(crate) time: Option<&'a str>,
    pub(crate) answers: &'a [Answer],
    pub(crate) always: Option<&'a Always>,
    /// The number keys answer: each answer shows its key.
    pub(crate) keys: bool,
}

/// A command or a path in its box, scrolling past `MAX_LINES`.
pub(crate) struct TextBox {
    galley: Arc<Galley>,
    dollar: Option<Arc<Galley>>,
    view_h: f32,
}

impl TextBox {
    pub(crate) fn lay_out(ui: &Ui, text: &str, command: bool, width: f32) -> Self {
        let painter = ui.painter();
        let dollar =
            command.then(|| painter.layout_no_wrap("$".to_owned(), mono(FONT), brand::faint()));
        let indent = dollar.as_ref().map_or(0.0, |dollar| dollar.size().x + DOLLAR_GAP);
        let room = width - 2.0 * BOX_PAD_X - indent - brand::SCROLL_ROOM;
        let mut job = LayoutJob::simple(text.to_owned(), mono(FONT), brand::text(), room);
        job.wrap = TextWrapping { max_width: room, break_anywhere: false, ..job.wrap };
        let galley = painter.layout_job(job);
        let view_h =
            galley.rows.get(MAX_LINES - 1).map_or(galley.size().y, |row| row.rect().bottom());
        Self { galley, dollar, view_h }
    }

    pub(crate) fn height(&self) -> f32 {
        self.view_h + 2.0 * BOX_PAD_Y
    }

    pub(crate) fn show(&self, ui: &mut Ui, id: &str) {
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), self.height()), Sense::hover());
        ui.painter().rect(
            rect,
            CornerRadius::same(BOX_RADIUS),
            brand::sunken(),
            Stroke::new(1.0, brand::item_line()),
            StrokeKind::Inside,
        );
        let inner = rect.shrink2(vec2(BOX_PAD_X, BOX_PAD_Y));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id));
        ScrollArea::vertical()
            .id_salt((id, self.galley.text()))
            .max_height(self.view_h)
            .auto_shrink(false)
            .show(&mut child, |ui| {
                let size = vec2(ui.available_width(), self.galley.size().y);
                let (text, _) = ui.allocate_exact_size(size, Sense::hover());
                let mut x = text.left();
                if let Some(dollar) = &self.dollar {
                    ui.painter().galley(text.min, dollar.clone(), brand::faint());
                    x += dollar.size().x + DOLLAR_GAP;
                }
                selectable::galley(ui, pos2(x, text.top()), self.galley.clone(), brand::text());
            });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Button {
    label: String,
    key: Option<String>,
    click: PermissionClick,
}

pub(crate) struct Plan {
    command: Option<TextBox>,
    rules: Option<TextBox>,
    rows: Vec<Vec<Button>>,
    pub(crate) height: f32,
}

fn card_width(strip_w: f32) -> f32 {
    strip_w - 2.0 * INSET - 2.0 * f32::from(CARD_PAD_X) - 2.0
}

struct ButtonRow {
    count: usize,
    used: f32,
}

fn buttons_per_row(widths: &[f32], room: f32) -> Vec<usize> {
    let mut rows: Vec<ButtonRow> = Vec::new();
    for width in widths {
        match rows.last_mut() {
            Some(row) if row.used + BUTTON_GAP + width <= room => {
                row.count += 1;
                row.used += BUTTON_GAP + width;
            }
            _ => rows.push(ButtonRow { count: 1, used: *width }),
        }
    }
    rows.into_iter().map(|row| row.count).collect()
}

fn width_of(ui: &Ui, button: &Button) -> f32 {
    match &button.key {
        Some(key) => keyed_button_width(ui, &button.label, key, Size::Compact),
        None => button_width(ui, &button.label, Size::Compact),
    }
}

pub(crate) fn plan(ui: &Ui, strip_w: f32, ask: &Ask<'_>) -> Plan {
    let width = card_width(strip_w);
    let command = ask.tool.filter(|(_, argument)| !argument.is_empty()).map(|(name, argument)| {
        TextBox::lay_out(ui, argument, ToolKind::of(name) == ToolKind::Command, width)
    });
    let listed = ask.always.filter(|always| {
        button_width(ui, &always.label(), Size::Compact) > width.min(ALWAYS_MAX_W)
    });
    let rules =
        listed.map(|always| TextBox::lay_out(ui, &always.covers().join("\n"), false, width));
    let always = ask
        .always
        .map(|always| if listed.is_some() { always.short_label() } else { always.label() });
    let answer = |answer: Answer, label: String| Button {
        label,
        key: None,
        click: PermissionClick::Answer(answer),
    };
    let mut buttons = Vec::new();
    for given in ask.answers {
        match given {
            Answer::Allow => {
                buttons.push(answer(Answer::Allow, "Allow once".to_owned()));
                buttons.extend(always.clone().map(|label| answer(Answer::Always, label)));
            }
            Answer::Deny => buttons.push(answer(Answer::Deny, "Deny".to_owned())),
            Answer::Always => {}
        }
    }
    for (index, button) in buttons.iter_mut().enumerate().filter(|_| ask.keys) {
        button.key = Some((index + 1).to_string());
    }
    let terminal =
        if ask.answers.is_empty() { "Answer it in the terminal" } else { "Open in terminal" };
    buttons.push(Button {
        label: terminal.to_owned(),
        key: None,
        click: PermissionClick::SwitchToTerminal,
    });
    let widths: Vec<f32> = buttons.iter().map(|button| width_of(ui, button)).collect();
    let mut left = buttons.into_iter();
    let rows: Vec<Vec<Button>> = buttons_per_row(&widths, width)
        .into_iter()
        .map(|count| left.by_ref().take(count).collect())
        .collect();
    let boxes: f32 =
        [&command, &rules].into_iter().flatten().map(|shown| shown.height() + SECTION_GAP).sum();
    let more_rows = rows.len().saturating_sub(1) as f32 * (Size::Compact.height() + BUTTON_GAP);
    Plan { command, rules, rows, height: BARE_H + boxes + more_rows }
}

fn header(ui: &mut Ui, ask: &Ask<'_>) {
    let (head, label_right) = card_header(ui, "Needs your OK", brand::orange());
    let painter = ui.painter();
    if let Some((name, _)) = ask.tool {
        let words = format!("\u{b7} {}", reader_turns::permission_words(ToolKind::of(name)));
        let galley = painter.layout_no_wrap(words, body(12.0), brand::faint());
        painter.galley(
            pos2(label_right + 6.0, head.center().y - galley.size().y / 2.0),
            galley,
            brand::faint(),
        );
    }
    if let Some(time) = ask.time {
        let galley = painter.layout_no_wrap(time.to_owned(), body(12.0), brand::faint());
        painter.galley(
            pos2(head.right() - galley.size().x, head.center().y - galley.size().y / 2.0),
            galley,
            brand::faint(),
        );
    }
}

fn button(ui: &mut Ui, button: &Button, always: Option<&Always>) -> bool {
    let label = button.label.as_str();
    let key = button.key.as_deref();
    match button.click {
        PermissionClick::Answer(Answer::Allow) => match key {
            Some(key) => primary_button_keyed(ui, label, key, true, Size::Compact),
            None => primary_button(ui, label, true, Size::Compact),
        },
        PermissionClick::Answer(Answer::Deny) => match key {
            Some(key) => danger_button_keyed(ui, label, key, Size::Compact),
            None => danger_button(ui, label, Size::Compact),
        },
        PermissionClick::Answer(Answer::Always) => {
            let response = match key {
                Some(key) => quiet_button_keyed(ui, label, key, Size::Compact),
                None => quiet_button(ui, label, true, Size::Compact),
            };
            match always {
                Some(always) => response.on_hover_text(always.tooltip()),
                None => response,
            }
        }
        PermissionClick::SwitchToTerminal => {
            let width = button_width(ui, label, Size::Compact);
            ui.add_space((ui.available_width() - width).max(0.0));
            quiet_button(ui, label, true, Size::Compact)
        }
    }
    .clicked()
}

pub(crate) fn show(ui: &mut Ui, strip: Rect, ask: &Ask<'_>) -> Option<PermissionClick> {
    let plan = plan(ui, strip.width(), ask);
    let card = strip.shrink2(vec2(INSET, 0.0));
    let mut clicked = None;
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing.y = SECTION_GAP;
    card_frame(18, 20).show(&mut child, |ui| {
        ui.set_width(card_width(strip.width()));
        header(ui, ask);
        if let Some(command) = &plan.command {
            command.show(ui, "permission-command");
        }
        if let Some(rules) = &plan.rules {
            rules.show(ui, "permission-rules");
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(BUTTON_GAP, BUTTON_GAP);
            for row in &plan.rows {
                ui.horizontal(|ui| {
                    for shown in row {
                        if button(ui, shown, ask.always) {
                            clicked = Some(shown.click);
                        }
                    }
                });
            }
        });
    });
    clicked.or_else(|| pressed(ui, &plan, ask.keys))
}

/// The answer whose number key was pressed, while nothing else has the keyboard.
fn pressed(ui: &Ui, plan: &Plan, keys: bool) -> Option<PermissionClick> {
    if !keys || ui.memory(egui::Memory::focused).is_some() {
        return None;
    }
    let digits = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3];
    plan.rows
        .iter()
        .flatten()
        .filter(|button| button.key.is_some())
        .zip(digits)
        .find(|(_, key)| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, *key)))
        .map(|(button, _)| button.click)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::painted_text_rects;
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, RawInput};
    use serde_json::json;

    const BOTH: &[Answer] = &[Answer::Allow, Answer::Deny];

    fn always(destination: &str, rules: &[&str]) -> Always {
        let rules: Vec<_> =
            rules.iter().map(|rule| json!({"toolName": "Bash", "ruleContent": rule})).collect();
        Always::from_payload(&json!({"permission_suggestions": [{"type": "addRules",
            "behavior": "allow", "destination": destination, "rules": rules}]}))
        .unwrap()
    }

    struct Run {
        ctx: egui::Context,
        texts: Vec<(String, Rect, Rect)>,
        clicked: Option<PermissionClick>,
        height: f32,
        focused: bool,
    }

    impl Run {
        fn new(ask: &Ask<'_>, width: f32) -> Self {
            let mut run = Self {
                ctx: crate::fonts::test_context(),
                texts: Vec::new(),
                clicked: None,
                height: 0.0,
                focused: false,
            };
            run.frame(ask, width, vec![]);
            run.frame(ask, width, vec![]);
            run
        }

        fn frame(&mut self, ask: &Ask<'_>, width: f32, events: Vec<Event>) {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 700.0))),
                events,
                focused: true,
                ..RawInput::default()
            };
            let output = self.ctx.run_ui(raw, |ui| {
                self.height = plan(ui, width, ask).height;
                let strip = Rect::from_min_size(pos2(0.0, 100.0), vec2(width, self.height));
                self.clicked = show(ui, strip, ask).or(self.clicked);
            });
            self.focused = self.ctx.memory(|memory| memory.focused().is_some());
            self.texts.clear();
            for clipped in &output.shapes {
                let mut found = Vec::new();
                painted_text_rects(&clipped.shape, &mut found);
                self.texts
                    .extend(found.into_iter().map(|(text, rect)| (text, rect, clipped.clip_rect)));
            }
        }

        fn at(&self, text: &str) -> (Rect, Rect) {
            let found = self.texts.iter().find(|(shown, ..)| shown == text);
            let (_, rect, clip) = found.unwrap_or_else(|| panic!("{text:?}: {:?}", self.texts));
            (*rect, *clip)
        }

        fn click(&mut self, ask: &Ask<'_>, width: f32, text: &str) {
            let pos = self.at(text).0.center();
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(ask, width, vec![Event::PointerMoved(pos)]);
            self.frame(ask, width, vec![press(true)]);
            self.frame(ask, width, vec![press(false)]);
        }
    }

    fn ask<'a>(command: &'a str, always: Option<&'a Always>) -> Ask<'a> {
        Ask {
            tool: Some(("Bash", command)),
            time: Some("16:02"),
            answers: BOTH,
            always,
            keys: false,
        }
    }

    #[test]
    fn a_long_command_is_drawn_whole_and_scrolls_past_six_lines() {
        let command = format!("{} && git push --force origin main", "npm run build ".repeat(80));
        let ask = ask(&command, None);
        let mut run = Run::new(&ask, 700.0);
        let (text, clip) = run.at(&command);
        assert!(text.height() > clip.height(), "the text is longer than the view");
        let one = Run::new(&self::ask("ls", None), 700.0);
        let line = one.at("ls").0.height();
        assert!((run.height - one.height - 5.0 * line).abs() < 6.0, "six lines show");
        let over = clip.center();
        for _ in 0..40 {
            run.frame(
                &ask,
                700.0,
                vec![
                    Event::PointerMoved(over),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0.0, -200.0),
                        phase: egui::TouchPhase::Move,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        let (text, clip) = run.at(&command);
        assert!(text.bottom() <= clip.bottom() + 1.0, "{text:?} {clip:?}: the end can be read");
    }

    #[test]
    fn a_short_command_takes_one_line_and_line_breaks_are_kept() {
        let one = Run::new(&ask("cargo test", None), 700.0);
        let two = Run::new(&ask("cargo test\ngit push", None), 700.0);
        assert!((one.height - (108.0 + 57.0)).abs() < 3.0, "{}", one.height);
        assert!(two.height > one.height + 10.0);
        two.at("cargo test\ngit push");
    }

    #[test]
    fn always_names_its_rule_and_shows_only_when_claude_suggested_one() {
        let rule = always("localSettings", &["npm install *"]);
        let with = ask("npm install zod", Some(&rule));
        let mut run = Run::new(&with, 700.0);
        run.click(&with, 700.0, "Always: npm install *");
        assert_eq!(run.clicked, Some(PermissionClick::Answer(Answer::Always)));
        assert!(!run.focused, "the card never takes the keyboard");
        let without = Run::new(&ask("npm install zod", None), 700.0);
        assert!(!without.texts.iter().any(|(text, ..)| text.starts_with("Always")));
        let codex = Ask { answers: &[], ..with };
        let codex = Run::new(&codex, 700.0);
        assert!(!codex.texts.iter().any(|(text, ..)| text.starts_with("Always")));
        codex.at("Answer it in the terminal");
    }

    #[test]
    fn rules_too_long_for_the_button_are_listed_whole_over_it() {
        let long =
            ["cargo test --workspace --all-features *", "git commit -m *", "git push origin *"];
        let rule = always("userSettings", &long);
        let run = Run::new(&ask("x", Some(&rule)), 700.0);
        run.at(&long.join("\n"));
        run.at("Always, in every project: the 3 rules above");
    }

    #[test]
    fn every_button_stays_inside_the_card_at_any_width() {
        let rule = always("localSettings", &["npm install --save-exact *"]);
        for width in [360.0, 420.0, 560.0, 900.0] {
            let run = Run::new(&ask("npm install zod", Some(&rule)), width);
            let card = Rect::from_min_size(pos2(0.0, 100.0), vec2(width, run.height))
                .shrink2(vec2(INSET, 0.0));
            for label in
                ["Allow once", "Always: npm install --save-exact *", "Deny", "Open in terminal"]
            {
                let (rect, _) = run.at(label);
                assert!(card.contains_rect(rect), "{label} at {width}: {rect:?} in {card:?}");
            }
        }
    }
}
