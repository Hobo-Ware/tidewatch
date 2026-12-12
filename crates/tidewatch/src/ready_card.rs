//! The Ready card: what a finished turn left to open, in the place of its footer row. `ready`
//! decides from facts alone (pure, table-tested) and `show` draws.

use std::sync::Arc;

use egui::{Margin, OpenUrl, Sense, Ui, pos2, vec2};
use tidewatch_core::branch_files::FileStat;
use tidewatch_core::text::plural;

use crate::brand;
use crate::light;
use crate::preview_model::{self, Source};
use crate::reader_turns::{self, Group};
use crate::reader_view::{ellipsized, item_frame};
use crate::screen_kit::{
    Size, TEXT_SECONDARY, TEXT_TITLE, body, button_width, heading, primary_button, quiet_button,
};
use crate::selectable;

const MAX_W: f32 = 560.0;
const PAD: i8 = 14;
const LINE_GAP: f32 = 4.0;
const BUTTONS_GAP: f32 = 10.0;
const BUTTON_GAP: f32 = 8.0;
/// A preview or a pull request is told by a hook that can land just after the turn's last line.
const LATE_MS: i64 = 10_000;

/// Something that was opened or seen, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seen<T> {
    pub(crate) what: T,
    pub(crate) at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PrLink {
    pub(crate) label: String,
    pub(crate) url: String,
}

impl PrLink {
    /// `#419` for a GitHub pull request address; `None` for anything else.
    pub(crate) fn of(url: &str) -> Option<Self> {
        let (_, tail) = url.split_once("/pull/")?;
        let number: String = tail.chars().take_while(char::is_ascii_digit).collect();
        (!number.is_empty() && url.starts_with("https://"))
            .then(|| Self { label: format!("#{number}"), url: url.to_owned() })
    }
}

/// A running service that serves pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WebService {
    pub(crate) name: String,
    pub(crate) port: u16,
}

/// What the tab has to open, read each frame for the newest turn.
#[derive(Clone, Debug, Default)]
pub(crate) struct Finds {
    pub(crate) files: Arc<Vec<FileStat>>,
    pub(crate) prs: Vec<Seen<PrLink>>,
    /// Every preview shown in the tab, oldest first.
    pub(crate) previews: Vec<Seen<Source>>,
    pub(crate) service: Option<WebService>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Open {
    Preview(Source),
    Changes,
    Pr(PrLink),
}

impl Open {
    fn label(&self) -> String {
        match self {
            Self::Preview(_) => "Open preview".to_owned(),
            Self::Changes => "See changes".to_owned(),
            Self::Pr(pr) => format!("PR {}", pr.label),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ready {
    pub(crate) line: String,
    pub(crate) main: Open,
    pub(crate) others: Vec<Open>,
}

fn address(source: &Source) -> String {
    preview_model::title(source, None).1
}

/// The card of `turn`, or None when the footer row says it all: the turn left no page, file or pull
/// request to open. What the tab had before the turn counts only when the turn edited files.
pub(crate) fn ready(finds: &Finds, turn: &Group) -> Option<Ready> {
    let (started, ended) = (turn.started_ms?, turn.ended_ms?);
    let edited = turn.edited();
    let counts = |at_ms: i64| at_ms <= ended + LATE_MS && (edited || at_ms >= started);
    let shown = finds.previews.iter().rev().find(|seen| counts(seen.at_ms));
    let page = shown.map(|seen| (seen.what.clone(), address(&seen.what))).or_else(|| {
        let service = finds.service.as_ref().filter(|_| edited)?;
        let source = preview_model::from_port(service.port);
        let label = format!("{} on {}", service.name, address(&source));
        Some((source, label))
    });
    if page.is_none() && !finds.prs.iter().any(|seen| counts(seen.at_ms)) {
        return None;
    }
    let files = finds.files.len();
    let took = turn.elapsed_ms().filter(|ms| *ms >= 1000).map(reader_turns::duration_label);
    let facts = [
        page.as_ref().map(|(_, label)| label.clone()),
        (files > 0).then(|| format!("{} changed", plural(files, "file", "files"))),
        took,
    ];
    let line = facts.into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    let mut opens = page
        .map(|(source, _)| Open::Preview(source))
        .into_iter()
        .chain((files > 0).then_some(Open::Changes))
        .chain(finds.prs.iter().map(|seen| Open::Pr(seen.what.clone())));
    let main = opens.next()?;
    Some(Ready { line, main, others: opens.collect() })
}

fn files_tip(files: &[FileStat]) -> String {
    files
        .iter()
        .map(|file| match file.lines {
            Some((added, removed)) => format!("{} +{added} \u{2212}{removed}", file.path),
            None => file.path.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn button(ui: &mut Ui, open: &Open, main: bool, files: &[FileStat]) -> bool {
    let label = open.label();
    let response = if main {
        primary_button(ui, &label, true, Size::Compact)
    } else {
        quiet_button(ui, &label, true, Size::Compact)
    };
    let tip = match open {
        Open::Preview(Source::Url(url)) => url.clone(),
        Open::Preview(Source::File(path)) => path.display().to_string(),
        Open::Changes => files_tip(files),
        Open::Pr(pr) => pr.url.clone(),
    };
    response.on_hover_text(tip).clicked()
}

/// Draws the card and opens what a click asks for. Returns whether the owner wants the changes,
/// which only the window can show.
pub(crate) fn show(ui: &mut Ui, ready: &Ready, files: &[FileStat], column: f32) -> bool {
    let mut picked = None;
    let width = column.min(MAX_W) - 2.0 * f32::from(PAD) - 2.0;
    light::lit_frame(ui, item_frame().inner_margin(Margin::same(PAD)), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(BUTTON_GAP, BUTTON_GAP);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = LINE_GAP;
            let title = ui.painter().layout_no_wrap(
                "Ready to try".to_owned(),
                heading(TEXT_TITLE),
                brand::text(),
            );
            let (at, _) = ui.allocate_exact_size(vec2(width, title.size().y), Sense::hover());
            selectable::galley(ui, at.min, title, brand::text());
            let font = body(TEXT_SECONDARY);
            let line = ellipsized(ui.painter(), &ready.line, font, brand::muted(), width);
            let (at, _) = ui.allocate_exact_size(vec2(width, line.size().y), Sense::hover());
            let cut = line.elided;
            let shown = selectable::galley(ui, pos2(at.left(), at.top()), line, brand::muted());
            if cut {
                shown.on_hover_text(&ready.line);
            }
        });
        ui.add_space(BUTTONS_GAP - BUTTON_GAP);
        let opens = std::iter::once(&ready.main).chain(&ready.others);
        let mut left = opens.enumerate().peekable();
        while left.peek().is_some() {
            ui.horizontal(|ui| {
                let mut room = width;
                while let Some((n, open)) = left.next_if(|(_, open)| {
                    let needs = button_width(ui, &open.label(), Size::Compact);
                    room >= width || needs <= room
                }) {
                    room -= button_width(ui, &open.label(), Size::Compact) + BUTTON_GAP;
                    if button(ui, open, n == 0, files) {
                        picked = Some(open.clone());
                    }
                }
            });
        }
    });
    match picked {
        Some(Open::Preview(source)) => crate::preview_glue::request(ui.ctx(), source),
        Some(Open::Pr(pr)) => ui.ctx().open_url(OpenUrl::new_tab(&pr.url)),
        Some(Open::Changes) => return true,
        None => {}
    }
    false
}

#[cfg(test)]
mod tests;
