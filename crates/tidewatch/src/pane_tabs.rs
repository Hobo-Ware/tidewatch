//! The tabs of the right pane (Preview, Progress, Files, Diff, History, Terminal) and which one
//! shows (pure). Progress, Files and History are the History card's own sides; Diff is a file's
//! diff, open while a file is; Preview and Terminal are chosen. A tab keeps its choice in
//! `progress_view::TabState::pane`.

use crate::progress_view::{self, Side};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PaneTab {
    Preview,
    Progress,
    Files,
    Diff,
    History,
    Terminal,
}

impl PaneTab {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Preview => "Preview",
            Self::Progress => "Progress",
            Self::Files => "Files",
            Self::Diff => "Diff",
            Self::History => "History",
            Self::Terminal => "Terminal",
        }
    }

    pub(crate) const fn of_side(side: Side) -> Self {
        match side {
            Side::Progress => Self::Progress,
            Side::Changes => Self::Files,
            Side::History => Self::History,
        }
    }

    /// The History card side this tab draws, `None` for the three the window draws itself.
    pub(crate) const fn side(self) -> Option<Side> {
        match self {
            Self::Progress => Some(Side::Progress),
            Self::Files => Some(Side::Changes),
            Self::History => Some(Side::History),
            Self::Preview | Self::Diff | Self::Terminal => None,
        }
    }
}

/// The tabs in their order. Progress shows only on a tab with something to report, as the side
/// switch did.
pub(crate) const fn tabs(has_progress: bool) -> &'static [PaneTab] {
    use PaneTab::{Diff, Files, History, Preview, Progress, Terminal};
    if has_progress {
        &[Preview, Progress, Files, Diff, History, Terminal]
    } else {
        &[Preview, Files, Diff, History, Terminal]
    }
}

/// What the pane decides from: an open file's diff wins, then a chosen Preview or Terminal, else
/// the History card's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) file_open: bool,
    pub(crate) chosen: Option<PaneTab>,
    pub(crate) side: Side,
}

pub(crate) fn shown(facts: Facts) -> PaneTab {
    if facts.file_open {
        return PaneTab::Diff;
    }
    match facts.chosen {
        Some(tab @ (PaneTab::Preview | PaneTab::Terminal)) => tab,
        _ => PaneTab::of_side(facts.side),
    }
}

/// What a click on `picked` asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Show a History card side, closing an open file first.
    Side(Side),
    /// Show Preview or Terminal, closing an open file first.
    Choose(PaneTab),
    /// Reopen the last file's diff.
    LastFile,
}

pub(crate) const fn pick(picked: PaneTab) -> Pick {
    match picked.side() {
        Some(side) => Pick::Side(side),
        None => match picked {
            PaneTab::Diff => Pick::LastFile,
            other => Pick::Choose(other),
        },
    }
}

/// Preview or Terminal stays chosen until a side is picked.
pub(crate) fn remember(state: &mut progress_view::TabState, pick: Pick) {
    match pick {
        Pick::Side(side) => {
            state.chosen = Some(side);
            state.pane = None;
        }
        Pick::Choose(tab) => state.pane = Some(tab),
        Pick::LastFile => {}
    }
}

/// The line the pane shows in a tab with nothing to draw.
pub(crate) const fn empty_text(tab: PaneTab, agent: bool) -> &'static str {
    match (tab, agent) {
        (PaneTab::Preview, _) => {
            "The preview shows what the chat opens: a page, a picture, a file or a dev server."
        }
        (PaneTab::Terminal, true) => {
            "The agent's own terminal is in the middle. Cmd+Shift+T brings the chat back."
        }
        (PaneTab::Terminal, false) => {
            "Service logs open here: pick Logs on a service in the services pill."
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_file_shows_diff_then_a_chosen_tab_then_the_card_side() {
        let facts = |file_open, chosen, side| Facts { file_open, chosen, side };
        let cases = [
            (facts(true, Some(PaneTab::Preview), Side::History), PaneTab::Diff),
            (facts(false, Some(PaneTab::Preview), Side::History), PaneTab::Preview),
            (facts(false, Some(PaneTab::Terminal), Side::Progress), PaneTab::Terminal),
            (facts(false, None, Side::Changes), PaneTab::Files),
            (facts(false, None, Side::Progress), PaneTab::Progress),
            (facts(false, Some(PaneTab::Diff), Side::History), PaneTab::History),
            (facts(false, Some(PaneTab::Files), Side::History), PaneTab::History),
        ];
        for (facts, want) in cases {
            assert_eq!(shown(facts), want, "{facts:?}");
        }
    }

    #[test]
    fn the_tabs_keep_the_board_order_and_progress_needs_a_report() {
        let labels = |has| tabs(has).iter().map(|tab| tab.label()).collect::<Vec<_>>();
        assert_eq!(labels(true), ["Preview", "Progress", "Files", "Diff", "History", "Terminal"]);
        assert_eq!(labels(false), ["Preview", "Files", "Diff", "History", "Terminal"]);
    }

    #[test]
    fn each_side_maps_to_its_tab_and_back() {
        for side in [Side::Progress, Side::Changes, Side::History] {
            assert_eq!(PaneTab::of_side(side).side(), Some(side));
        }
        for tab in [PaneTab::Preview, PaneTab::Diff, PaneTab::Terminal] {
            assert_eq!(tab.side(), None);
        }
    }

    #[test]
    fn a_pick_sets_the_side_or_the_chosen_tab_and_diff_asks_for_the_last_file() {
        let cases = [
            (PaneTab::History, Pick::Side(Side::History), Some(Side::History), None),
            (PaneTab::Files, Pick::Side(Side::Changes), Some(Side::Changes), None),
            (PaneTab::Preview, Pick::Choose(PaneTab::Preview), None, Some(PaneTab::Preview)),
            (PaneTab::Terminal, Pick::Choose(PaneTab::Terminal), None, Some(PaneTab::Terminal)),
            (PaneTab::Diff, Pick::LastFile, None, None),
        ];
        for (tab, want, side, pane) in cases {
            assert_eq!(pick(tab), want, "{tab:?}");
            let mut state = progress_view::TabState::default();
            remember(&mut state, pick(tab));
            assert_eq!((state.chosen, state.pane), (side, pane), "{tab:?}");
        }
        let mut state = progress_view::TabState::default();
        remember(&mut state, pick(PaneTab::Terminal));
        remember(&mut state, pick(PaneTab::Progress));
        assert_eq!((state.chosen, state.pane), (Some(Side::Progress), None));
    }
}
