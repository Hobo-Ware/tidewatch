//! The right pane's tabs and which one shows (pure): Progress, History (Changes, the commit graph
//! and an open file's diff) and Preview only while something is previewed.

use crate::progress_view::{self, Side};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PaneTab {
    Progress,
    History,
    Preview,
}

impl PaneTab {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Progress => "Progress",
            Self::History => "History",
            Self::Preview => "Preview",
        }
    }

    pub(crate) const fn of_side(side: Side) -> Self {
        match side {
            Side::Progress => Self::Progress,
            Side::Changes | Side::History => Self::History,
        }
    }
}

/// The tabs in their order. Progress shows only on a tab with something to report, as the side
/// switch did; Preview only while a preview is open.
pub(crate) const fn tabs(has_progress: bool, previewing: bool) -> &'static [PaneTab] {
    use PaneTab::{History, Preview, Progress};
    match (has_progress, previewing) {
        (true, true) => &[Progress, History, Preview],
        (true, false) => &[Progress, History],
        (false, true) => &[History, Preview],
        (false, false) => &[History],
    }
}

/// The two parts of the History tab, each a History card side with its pane label.
pub(crate) const PARTS: [(Side, &str); 2] =
    [(Side::Changes, "Changes"), (Side::History, "Commits")];

/// The part of the History tab that shows for the card's `side`.
pub(crate) const fn part_of(side: Side) -> Side {
    match side {
        Side::Changes => Side::Changes,
        Side::Progress | Side::History => Side::History,
    }
}

/// What the pane decides from: an open file shows in History, then the preview while it is open
/// and chosen, else the History card's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) file_open: bool,
    pub(crate) previewing: bool,
    pub(crate) chosen: Option<PaneTab>,
    pub(crate) side: Side,
}

pub(crate) fn shown(facts: Facts) -> PaneTab {
    if facts.file_open {
        return PaneTab::History;
    }
    if facts.previewing && facts.chosen == Some(PaneTab::Preview) {
        return PaneTab::Preview;
    }
    PaneTab::of_side(facts.side)
}

/// What the window draws itself under the tab row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Room {
    Preview,
    File,
}

/// What a click in the tab row asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Show a History card side, closing an open file first.
    Side(Side),
    /// Show the preview, closing an open file first.
    Preview,
    /// Close the preview, which takes its tab away.
    ClosePreview,
}

pub(crate) const fn pick(picked: PaneTab) -> Pick {
    match picked {
        PaneTab::Progress => Pick::Side(Side::Progress),
        PaneTab::History => Pick::Side(Side::History),
        PaneTab::Preview => Pick::Preview,
    }
}

/// Preview stays chosen until a side is picked or the preview closes.
pub(crate) fn remember(state: &mut progress_view::TabState, pick: Pick) {
    match pick {
        Pick::Side(side) => {
            state.chosen = Some(side);
            state.pane = None;
        }
        Pick::Preview => state.pane = Some(PaneTab::Preview),
        Pick::ClosePreview => state.pane = None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_file_shows_history_then_an_open_chosen_preview_then_the_card_side() {
        let facts =
            |file_open, previewing, chosen, side| Facts { file_open, previewing, chosen, side };
        let preview = Some(PaneTab::Preview);
        let cases = [
            (facts(true, true, preview, Side::Progress), PaneTab::History),
            (facts(true, false, None, Side::Changes), PaneTab::History),
            (facts(false, true, preview, Side::History), PaneTab::Preview),
            (facts(false, false, preview, Side::Progress), PaneTab::Progress),
            (facts(false, true, None, Side::Progress), PaneTab::Progress),
            (facts(false, false, None, Side::Changes), PaneTab::History),
            (facts(false, false, None, Side::History), PaneTab::History),
        ];
        for (facts, want) in cases {
            assert_eq!(shown(facts), want, "{facts:?}");
        }
    }

    #[test]
    fn the_pane_offers_progress_and_history_and_preview_only_while_previewing() {
        let labels = |has, previewing| {
            tabs(has, previewing).iter().map(|tab| tab.label()).collect::<Vec<_>>()
        };
        assert_eq!(labels(true, false), ["Progress", "History"]);
        assert_eq!(labels(false, false), ["History"]);
        assert_eq!(labels(true, true), ["Progress", "History", "Preview"]);
        assert_eq!(labels(false, true), ["History", "Preview"]);
    }

    #[test]
    fn changes_and_history_are_parts_of_the_history_tab() {
        for side in [Side::Changes, Side::History] {
            assert_eq!(PaneTab::of_side(side), PaneTab::History);
            assert_eq!(part_of(side), side);
        }
        assert_eq!(PaneTab::of_side(Side::Progress), PaneTab::Progress);
        assert_eq!(part_of(Side::Progress), Side::History);
    }

    #[test]
    fn a_pick_sets_the_side_or_the_preview_and_closing_the_preview_forgets_it() {
        let cases = [
            (PaneTab::History, Pick::Side(Side::History), Some(Side::History), None),
            (PaneTab::Progress, Pick::Side(Side::Progress), Some(Side::Progress), None),
            (PaneTab::Preview, Pick::Preview, None, Some(PaneTab::Preview)),
        ];
        for (tab, want, side, pane) in cases {
            assert_eq!(pick(tab), want, "{tab:?}");
            let mut state = progress_view::TabState::default();
            remember(&mut state, pick(tab));
            assert_eq!((state.chosen, state.pane), (side, pane), "{tab:?}");
        }
        let mut state = progress_view::TabState::default();
        remember(&mut state, Pick::Preview);
        remember(&mut state, Pick::ClosePreview);
        assert_eq!(state.pane, None);
        remember(&mut state, Pick::Preview);
        remember(&mut state, pick(PaneTab::Progress));
        assert_eq!((state.chosen, state.pane), (Some(Side::Progress), None));
    }
}
