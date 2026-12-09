//! The right pane's tabs and which one shows (pure): Plan (the agent's report as a checklist),
//! Changes, History (the commit graph) and Preview only while something is previewed.

use crate::progress_view::{self, Side};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PaneTab {
    Plan,
    Changes,
    History,
    Preview,
}

impl PaneTab {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Plan => "Plan",
            Self::Changes => "Changes",
            Self::History => "History",
            Self::Preview => "Preview",
        }
    }

    pub(crate) const fn of_side(side: Side) -> Self {
        match side {
            Side::Progress => Self::Plan,
            Side::Changes => Self::Changes,
            Side::History => Self::History,
        }
    }
}

/// The tabs in their order. Plan shows on an agent's tab, even before its first report; Preview
/// only while a preview is open.
pub(crate) const fn tabs(agent: bool, previewing: bool) -> &'static [PaneTab] {
    use PaneTab::{Changes, History, Plan, Preview};
    match (agent, previewing) {
        (true, true) => &[Plan, Changes, History, Preview],
        (true, false) => &[Plan, Changes, History],
        (false, true) => &[Changes, History, Preview],
        (false, false) => &[Changes, History],
    }
}

/// The tabs of a task folder outside git: Plan, the Files list (the Changes tab) and Preview only
/// while something is previewed.
pub(crate) const fn folder_tabs(previewing: bool) -> &'static [PaneTab] {
    use PaneTab::{Changes, Plan, Preview};
    if previewing { &[Plan, Changes, Preview] } else { &[Plan, Changes] }
}

/// What the pane decides from: an open file shows in Changes, or in History when that is where it
/// was opened from, then the preview while it is open and chosen, else the card's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) file_open: bool,
    pub(crate) previewing: bool,
    pub(crate) chosen: Option<PaneTab>,
    pub(crate) side: Side,
}

pub(crate) fn shown(facts: Facts) -> PaneTab {
    if facts.file_open {
        return match PaneTab::of_side(facts.side) {
            PaneTab::History => PaneTab::History,
            _ => PaneTab::Changes,
        };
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
    /// Show a card side, closing an open file first.
    Side(Side),
    /// Show the preview, closing an open file first.
    Preview,
    /// Close the preview, which takes its tab away.
    ClosePreview,
}

pub(crate) const fn pick(picked: PaneTab) -> Pick {
    match picked {
        PaneTab::Plan => Pick::Side(Side::Progress),
        PaneTab::Changes => Pick::Side(Side::Changes),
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
    fn an_open_file_shows_changes_or_history_then_an_open_chosen_preview_then_the_card_side() {
        let facts =
            |file_open, previewing, chosen, side| Facts { file_open, previewing, chosen, side };
        let preview = Some(PaneTab::Preview);
        let cases = [
            (facts(true, true, preview, Side::Progress), PaneTab::Changes),
            (facts(true, false, None, Side::Changes), PaneTab::Changes),
            (facts(true, false, None, Side::History), PaneTab::History),
            (facts(false, true, preview, Side::History), PaneTab::Preview),
            (facts(false, false, preview, Side::Progress), PaneTab::Plan),
            (facts(false, true, None, Side::Progress), PaneTab::Plan),
            (facts(false, false, None, Side::Changes), PaneTab::Changes),
            (facts(false, false, None, Side::History), PaneTab::History),
        ];
        for (facts, want) in cases {
            assert_eq!(shown(facts), want, "{facts:?}");
        }
    }

    #[test]
    fn an_agent_pane_offers_plan_changes_and_history_and_preview_only_while_previewing() {
        let labels = |agent, previewing| {
            tabs(agent, previewing).iter().map(|tab| tab.label()).collect::<Vec<_>>()
        };
        assert_eq!(labels(true, false), ["Plan", "Changes", "History"]);
        assert_eq!(labels(false, false), ["Changes", "History"]);
        assert_eq!(labels(true, true), ["Plan", "Changes", "History", "Preview"]);
        assert_eq!(labels(false, true), ["Changes", "History", "Preview"]);
    }

    #[test]
    fn every_side_has_its_own_tab_and_a_click_on_a_tab_picks_that_side() {
        for (side, tab) in [
            (Side::Progress, PaneTab::Plan),
            (Side::Changes, PaneTab::Changes),
            (Side::History, PaneTab::History),
        ] {
            assert_eq!(PaneTab::of_side(side), tab);
            assert_eq!(pick(tab), Pick::Side(side));
        }
    }

    #[test]
    fn a_pick_sets_the_side_or_the_preview_and_closing_the_preview_forgets_it() {
        let cases = [
            (PaneTab::History, Some(Side::History), None),
            (PaneTab::Changes, Some(Side::Changes), None),
            (PaneTab::Plan, Some(Side::Progress), None),
            (PaneTab::Preview, None, Some(PaneTab::Preview)),
        ];
        for (tab, side, pane) in cases {
            let mut state = progress_view::TabState::default();
            remember(&mut state, pick(tab));
            assert_eq!((state.chosen, state.pane), (side, pane), "{tab:?}");
        }
        let mut state = progress_view::TabState::default();
        remember(&mut state, Pick::Preview);
        remember(&mut state, Pick::ClosePreview);
        assert_eq!(state.pane, None);
        remember(&mut state, Pick::Preview);
        remember(&mut state, pick(PaneTab::Plan));
        assert_eq!((state.chosen, state.pane), (Some(Side::Progress), None));
    }
}
