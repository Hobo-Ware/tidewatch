//! The tab strip of a repo's terminal view: stdusk's own tab (`draw_tab_sized`) per shell and a
//! plus button after them, drawn over a band of the window.

use egui::{Rect, Stroke, UiBuilder, pos2, vec2};
use stdusk_core::progress::Progress;
use stdusk_core::terminal::CmdState;
use stdusk_egui::ui::{TAB_FIXED_W, TAB_H, TAB_MIN_W, TabMetrics, draw_tab_sized};

use crate::brand;
use crate::icons::Icon;
use crate::screen_kit::{Size, icon_button};

const TOP_GAP: f32 = 6.0;
pub(crate) const HEIGHT: f32 = TAB_H + TOP_GAP;
const SIDE: f32 = 8.0;
const GAP: f32 = 4.0;

/// One shell's tab.
pub(crate) struct StripTab {
    pub(crate) id: u64,
    pub(crate) title: String,
    /// The main shell: it stays, and stdusk draws its pin.
    pub(crate) pinned: bool,
    pub(crate) progress: Progress,
    pub(crate) cmd: CmdState,
}

/// What the strip was asked for, as positions in the tabs it was given.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Out {
    pub(crate) select: Option<usize>,
    pub(crate) close: Option<usize>,
    pub(crate) new: bool,
}

/// Every tab the same width: an even share of the room, never wider than stdusk's standard tab and
/// never narrower than its floor. Past the floor the extra tabs run under the plus button's end of the strip, clipped.
fn tab_width(room: f32, count: usize) -> f32 {
    let gaps = GAP * count.saturating_sub(1) as f32;
    ((room - gaps) / count.max(1) as f32).clamp(TAB_MIN_W, TAB_FIXED_W)
}

pub(crate) fn show(
    ui: &mut egui::Ui,
    band: Rect,
    tabs: &[StripTab],
    active: usize,
    new_tip: &str,
) -> Out {
    let mut out = Out::default();
    let painter = ui.painter();
    painter.rect_filled(band, 0.0, brand::bar());
    painter.hline(band.x_range(), band.bottom() - 0.5, Stroke::new(1.0, brand::sidebar_line()));
    let inner = Rect::from_min_max(
        pos2(band.left() + SIDE, band.top() + TOP_GAP),
        pos2(band.right() - SIDE, band.bottom()),
    );
    let plus = Size::Compact.height();
    let tabs_rect = Rect::from_min_max(inner.min, pos2(inner.right() - plus - GAP, inner.bottom()));
    let width = tab_width(tabs_rect.width(), tabs.len());
    let mut end = tabs_rect.left();
    ui.scope_builder(UiBuilder::new().max_rect(tabs_rect), |ui| {
        ui.set_clip_rect(tabs_rect.intersect(ui.clip_rect()));
        ui.horizontal(|ui| {
            ui.set_min_height(TAB_H);
            ui.spacing_mut().item_spacing.x = GAP;
            for (position, tab) in tabs.iter().enumerate() {
                let (response, close) = draw_tab_sized(
                    ui,
                    Some(position + 1),
                    tab.id,
                    &tab.title,
                    position == active,
                    tab.pinned,
                    None,
                    tab.progress,
                    tab.cmd,
                    &[],
                    None,
                    Some(width),
                    TabMetrics::COMPACT,
                );
                end = response.rect.right();
                if close {
                    out.close = Some(position);
                } else if response.clicked() {
                    out.select = Some(position);
                }
            }
        });
    });
    let at = pos2((end + GAP).min(inner.right() - plus), inner.top() + (TAB_H - plus) / 2.0);
    ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(plus, plus))), |ui| {
        out.new = icon_button(ui, Icon::Add, new_tip, Size::Compact).clicked();
    });
    out
}

#[cfg(test)]
mod tests;
