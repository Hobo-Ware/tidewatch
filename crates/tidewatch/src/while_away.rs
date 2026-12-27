//! What happened while the window was away: agents that finished or failed, and pull requests that
//! were approved, merged or failed their checks. One line on the Overview, each part a click.

use egui::{Label, RichText, Sense, Ui};
use tidewatch_core::panel_view::Tone;
use tidewatch_core::pr_status::{Decision, State, Summary, SummaryChecks};

use crate::brand;
use crate::icons::Icon;
use crate::light;
use crate::overview_view::SECTION_RADIUS;
use crate::screen_kit::{Size, TEXT_SECONDARY, icon_button};

const MIN_AWAY_MS: i64 = 60_000;
const PAD: f32 = 14.0;

/// What one agent's tab looked like at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snap {
    pub(crate) tab: u64,
    pub(crate) name: String,
    pub(crate) tone: Tone,
    pub(crate) pr: Option<Summary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct News {
    pub(crate) tab: u64,
    pub(crate) text: String,
}

fn changed(before: &Snap, after: &Snap) -> Option<String> {
    if before.tone != after.tone {
        match after.tone {
            Tone::Failed => return Some(format!("{} failed", after.name)),
            Tone::Done => return Some(format!("{} finished", after.name)),
            _ => {}
        }
    }
    None
}

fn pr_changed(before: &Snap, after: &Snap) -> Option<String> {
    let now = after.pr.as_ref()?;
    let old = before.pr.as_ref().filter(|old| old.number == now.number);
    let pr = format!("PR #{}", now.number);
    if now.state != State::Open {
        let was_open = old.is_none_or(|old| old.state == State::Open);
        let end = if now.state == State::Merged { "merged" } else { "closed" };
        return was_open.then(|| format!("{pr} was {end}"));
    }
    let is_new = |same: fn(&Summary, &Summary) -> bool| old.is_none_or(|old| !same(old, now));
    if now.checks == SummaryChecks::Failed && is_new(|a, b| a.checks == b.checks) {
        return Some(format!("{pr} failed its checks"));
    }
    if !is_new(|a, b| a.decision == b.decision) {
        return None;
    }
    match now.decision {
        Decision::Approved => Some(format!("{pr} was approved")),
        Decision::ChangesRequested => Some(format!("{pr} got change requests")),
        Decision::None | Decision::ReviewRequired => None,
    }
}

/// What changed between two looks, in the order of the chat list. A tab opened since is left
/// out, and a pull request two tabs share is told once.
pub(crate) fn news(before: &[Snap], after: &[Snap]) -> Vec<News> {
    let mut found: Vec<News> = Vec::new();
    let all = after
        .iter()
        .filter_map(|now| Some((before.iter().find(|old| old.tab == now.tab)?, now)))
        .flat_map(|(old, now)| {
            [changed(old, now), pr_changed(old, now)]
                .into_iter()
                .flatten()
                .map(|text| News { tab: now.tab, text })
        });
    for item in all {
        if !found.iter().any(|known| known.text == item.text) {
            found.push(item);
        }
    }
    found
}

#[derive(Debug, Default)]
pub(crate) struct WhileAway {
    left: Option<(i64, Vec<Snap>)>,
    focused: bool,
    news: Vec<News>,
}

impl WhileAway {
    /// One frame. `look` is asked only when the window loses or gets the focus.
    pub(crate) fn frame(&mut self, focused: bool, now_ms: i64, look: impl FnOnce() -> Vec<Snap>) {
        if std::mem::replace(&mut self.focused, focused) == focused {
            return;
        }
        if !focused {
            self.left = Some((now_ms, look()));
        } else if let Some((left_ms, before)) = self.left.take()
            && now_ms - left_ms >= MIN_AWAY_MS
        {
            self.news = news(&before, &look());
        }
    }

    pub(crate) fn news(&self) -> &[News] {
        &self.news
    }

    pub(crate) fn dev_news(&mut self, news: Vec<News>) {
        self.news = news;
    }

    /// News about a chat the owner has since opened or closed is old.
    pub(crate) fn drop_old(&mut self, on_show: &[u64], is_open: impl Fn(u64) -> bool) {
        self.news.retain(|item| is_open(item.tab) && !on_show.contains(&item.tab));
    }

    pub(crate) fn take(&mut self, click: &Click) {
        match click {
            Click::Open(tab) => self.news.retain(|item| item.tab != *tab),
            Click::Dismiss => self.news.clear(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Click {
    Open(u64),
    Dismiss,
}

/// The line itself. Draws nothing when there is no news.
pub(crate) fn show(ui: &mut Ui, width: f32, news: &[News]) -> Option<Click> {
    if news.is_empty() {
        return None;
    }
    let mut click = None;
    let frame = egui::Frame::NONE
        .fill(brand::card())
        .stroke(egui::Stroke::new(1.0, brand::card_line()))
        .corner_radius(SECTION_RADIUS)
        .inner_margin(egui::Margin::symmetric(PAD as i8, 7));
    light::lit_frame(ui, frame, |ui| {
        ui.set_width(width - 2.0 * PAD - 2.0);
        ui.horizontal(|ui| {
            let room = ui.available_width() - Size::Compact.height() - 8.0;
            ui.allocate_ui(egui::vec2(room, 0.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(16.0, 4.0);
                    ui.label(
                        RichText::new("While you were away")
                            .size(TEXT_SECONDARY)
                            .color(brand::soft()),
                    );
                    for item in news {
                        let text = RichText::new(&item.text)
                            .size(TEXT_SECONDARY)
                            .color(brand::teal_text());
                        let response = ui
                            .add(Label::new(text).extend().sense(Sense::click()))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Open this chat");
                        if response.hovered() {
                            let line = response.rect.bottom() - 1.0;
                            let stroke = egui::Stroke::new(1.0, brand::teal_text());
                            ui.painter().hline(response.rect.x_range(), line, stroke);
                        }
                        if response.clicked() {
                            click = Some(Click::Open(item.tab));
                        }
                    }
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Hide this line", Size::Compact).clicked() {
                    click = Some(Click::Dismiss);
                }
            });
        });
    });
    click
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(checks: SummaryChecks, decision: Decision, state: State) -> Summary {
        Summary {
            number: 7,
            title: "Totals".to_owned(),
            url: String::new(),
            state,
            checks,
            comments: 0,
            decision,
            conflicting: false,
        }
    }

    fn snap(tone: Tone, pr: Option<Summary>) -> Snap {
        Snap { tab: 3, name: "totals".to_owned(), tone, pr }
    }

    #[test]
    fn only_what_changed_is_news() {
        use Decision::{Approved, None as NoDecision};
        use SummaryChecks::{Failed, Passed, Running};
        let working = || snap(Tone::Working, Some(pr(Running, NoDecision, State::Open)));
        let cases = [
            (working(), vec![]),
            (snap(Tone::Done, Some(pr(Running, NoDecision, State::Open))), vec!["totals finished"]),
            (snap(Tone::Failed, None), vec!["totals failed"]),
            (
                snap(Tone::Working, Some(pr(Failed, NoDecision, State::Open))),
                vec!["PR #7 failed its checks"],
            ),
            (
                snap(Tone::Done, Some(pr(Passed, Approved, State::Open))),
                vec!["totals finished", "PR #7 was approved"],
            ),
            (
                snap(Tone::Working, Some(pr(Passed, Approved, State::Merged))),
                vec!["PR #7 was merged"],
            ),
        ];
        for (after, want) in cases {
            let found: Vec<String> = news(&[working()], std::slice::from_ref(&after))
                .into_iter()
                .map(|item| item.text)
                .collect();
            assert_eq!(found, want, "{after:?}");
        }
    }

    #[test]
    fn a_chat_the_owner_opened_or_closed_is_no_longer_news() {
        let tab = |id: u64, tone| Snap { tab: id, name: format!("task {id}"), tone, pr: None };
        let looked = |tone| move || [3, 4, 5].map(|id| tab(id, tone)).to_vec();
        let mut away = WhileAway::default();
        away.frame(true, 0, Vec::new);
        away.frame(false, 1_000, looked(Tone::Working));
        away.frame(true, 1_000 + MIN_AWAY_MS, looked(Tone::Done));
        away.drop_old(&[], |_| true);
        assert_eq!(away.news().len(), 3);
        away.drop_old(&[3], |id| id != 4);
        assert_eq!(away.news().iter().map(|item| item.tab).collect::<Vec<_>>(), [5]);
    }

    #[test]
    fn a_short_absence_is_no_news_and_a_click_takes_its_tab_off_the_line() {
        let done = || vec![snap(Tone::Done, None)];
        let working = || vec![snap(Tone::Working, None)];
        let mut away = WhileAway::default();
        away.frame(true, 0, Vec::new);
        away.frame(false, 1_000, working);
        away.frame(true, 30_000, done);
        assert_eq!(away.news(), &[]);
        away.frame(false, 40_000, working);
        away.frame(true, 40_000 + MIN_AWAY_MS, done);
        assert_eq!(away.news().len(), 1);
        away.take(&Click::Open(3));
        assert_eq!(away.news(), &[]);
    }
}
