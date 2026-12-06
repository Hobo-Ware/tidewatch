//! What the title bar says between the Find an agent field and the Amphetamine button: a tab
//! change that waits and a call that takes long (each with a Cancel), a failed background fetch,
//! and at the right the plan limit meters and the keep-awake mark. The logic is pure; `show` only
//! draws.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};

use crate::agent_avatar::{self, Face};
use crate::brand;
use crate::screen_kit::{
    FACE, Size, TEXT_SECONDARY, TEXT_TAG, body, button_width, mono, quiet_button,
};
use crate::token_budget::Meter;

const GAP: f32 = 18.0;
const FACE_GAP: f32 = 6.0;
const FONT: f32 = TEXT_SECONDARY;
const AWAKE_R: f32 = 5.0;
const FETCH_FAILED: &str = "Fetch failed";
const SWITCHING_TITLE_CHARS: usize = 36;
const METER_GAP: f32 = 14.0;
const METER_PART_GAP: f32 = 6.0;
const TRACK_W: f32 = 56.0;
const TRACK_H: f32 = 5.0;
const TRACK_RADIUS: u8 = 3;

pub(crate) mod slow;

/// What the bar says while a tab change waits for the agent's turn to end.
pub(crate) fn switching_text(title: &str) -> String {
    let mut chars = title.chars();
    let short: String = chars.by_ref().take(SWITCHING_TITLE_CHARS).collect();
    let cut = if chars.next().is_some() { "..." } else { "" };
    format!("Switching {short}{cut} when its turn ends")
}

/// The tab change that waits: its line and the face of the tab it is for, when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Switching {
    pub(crate) text: String,
    pub(crate) face: Option<Face>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// The tooltip of the mark that shows while the computer is kept awake.
    pub(crate) awake: Option<String>,
    /// The tooltip of `Fetch failed`, which shows after a background fetch of the repo on show failed.
    pub(crate) fetch_failed: Option<String>,
    /// A tab change that waits for the agent's turn to end, with a Cancel.
    pub(crate) switching: Option<Switching>,
    /// The oldest git or gh call that has run longer than 10 s, with a Cancel.
    pub(crate) slow: Option<slow::Line>,
    /// The plan limits with a current reading, five-hour first.
    pub(crate) meters: Vec<Meter>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Clicks {
    pub(crate) cancel_switch: bool,
    pub(crate) cancel_slow: Option<u64>,
}

#[derive(Clone, Copy)]
enum Cancelling {
    Switch,
    Slow(u64),
}

struct MeterLayout<'a> {
    meter: &'a Meter,
    label: std::sync::Arc<egui::Galley>,
    label_slot: f32,
    percent: std::sync::Arc<egui::Galley>,
}

impl MeterLayout<'_> {
    fn width(&self) -> f32 {
        self.label_slot + METER_PART_GAP + TRACK_W + METER_PART_GAP + self.percent.size().x
    }
}

/// Draws the meters with their right edge at `right` and returns where the room left of them
/// ends. They give way to the lines on the left: when all do not fit between `left` and `right`
/// the fullest one is drawn alone, and when that does not fit none is.
fn draw_meters(ui: &Ui, meters: &[Meter], band: (f32, f32), left: f32, right: f32) -> f32 {
    let (y, height) = band;
    let laid: Vec<MeterLayout<'_>> = meters
        .iter()
        .map(|meter| {
            let layout =
                |text: String| ui.painter().layout_no_wrap(text, mono(TEXT_TAG), brand::muted());
            let label = layout(meter.label.clone());
            let widest = layout(meter.widest.clone());
            MeterLayout {
                meter,
                label_slot: label.size().x.max(widest.size().x),
                label,
                percent: layout(meter.percent_text()),
            }
        })
        .collect();
    let total = |parts: &[&MeterLayout<'_>]| {
        parts.iter().map(|part| part.width()).sum::<f32>()
            + METER_GAP * parts.len().saturating_sub(1) as f32
    };
    let all: Vec<&MeterLayout<'_>> = laid.iter().collect();
    let fullest = laid.iter().max_by_key(|part| part.meter.percent);
    let shown: Vec<&MeterLayout<'_>> = if left + total(&all) <= right {
        all
    } else {
        fullest.into_iter().filter(|part| left + part.width() <= right).collect()
    };
    if shown.is_empty() {
        return right;
    }
    let mut x = right - total(&shown);
    let start = x;
    for part in shown {
        let meter = part.meter;
        let hit = Rect::from_min_size(pos2(x, y - height / 2.0), vec2(part.width(), height));
        ui.painter().galley(
            pos2(x + part.label_slot - part.label.size().x, y - part.label.size().y / 2.0),
            part.label.clone(),
            brand::muted(),
        );
        x += part.label_slot + METER_PART_GAP;
        let track = Rect::from_min_size(pos2(x, y - TRACK_H / 2.0), vec2(TRACK_W, TRACK_H));
        ui.painter().rect_filled(track, CornerRadius::same(TRACK_RADIUS), brand::field_line());
        let fill = Rect::from_min_size(track.min, vec2(TRACK_W * meter.fraction(), TRACK_H));
        let ink = if meter.hot { brand::orange() } else { brand::teal() };
        ui.painter().rect_filled(fill, CornerRadius::same(TRACK_RADIUS), ink);
        x += TRACK_W + METER_PART_GAP;
        ui.painter().galley(
            pos2(x, y - part.percent.size().y / 2.0),
            part.percent.clone(),
            brand::muted(),
        );
        x += part.percent.size().x + METER_GAP;
        ui.interact(hit, Id::new(("title-bar-meter", &meter.key)), Sense::hover())
            .on_hover_text(meter.tip.as_str());
    }
    start - GAP
}

pub(crate) fn show(ui: &mut Ui, rect: Rect, facts: &Facts) -> Clicks {
    let mut clicks = Clicks::default();
    let painter = ui.painter();
    let (y, height) = (rect.center().y, rect.height());
    let put = |at: Pos2, anchor: Align2, text: &str, font: FontId, color: Color32| {
        painter.text(at, anchor, text, font, color).width()
    };
    let mut x = rect.left();
    let mut right = rect.right();
    if let Some(tip) = &facts.awake {
        let center = pos2(right - AWAKE_R - 1.0, y);
        painter.circle_stroke(center, AWAKE_R, Stroke::new(1.2, brand::soft()));
        painter.circle_filled(center, 1.6, brand::soft());
        let mark = Rect::from_center_size(center, vec2(2.0 * AWAKE_R + 8.0, height));
        ui.interact(mark, Id::new("title-bar-awake"), Sense::hover()).on_hover_text(tip.as_str());
        right -= 2.0 * AWAKE_R + GAP;
    }
    if let Some(why) = &facts.fetch_failed {
        let width = put(pos2(x, y), Align2::LEFT_CENTER, FETCH_FAILED, body(FONT), brand::muted());
        let label = Rect::from_min_size(pos2(x, y - height / 2.0), vec2(width, height));
        ui.interact(label, Id::new("title-bar-fetch"), Sense::hover()).on_hover_text(why.as_str());
        x += width + GAP;
    }
    let cancel_w = button_width(ui, "Cancel", Size::Tag);
    let mut cancels = Vec::new();
    if let Some(switching) = &facts.switching {
        if let Some(face) = &switching.face {
            let plate = Rect::from_center_size(pos2(x + FACE / 2.0, y), vec2(FACE, FACE));
            agent_avatar::paint_face(ui.ctx(), ui.painter(), plate, face);
            x += FACE + FACE_GAP;
        }
        x += put(pos2(x, y), Align2::LEFT_CENTER, &switching.text, body(FONT), brand::teal_text())
            + 10.0;
        cancels.push((Cancelling::Switch, x));
        x += cancel_w + GAP;
    }
    if let Some(line) = &facts.slow {
        let galley = ui.painter().layout_no_wrap(line.text.clone(), body(FONT), brand::orange());
        if slow::fits(x, galley.size().x, cancel_w, right) {
            x += put(pos2(x, y), Align2::LEFT_CENTER, &line.text, body(FONT), brand::orange())
                + 10.0;
            cancels.push((Cancelling::Slow(line.id), x));
            x += cancel_w + GAP;
        }
    }
    draw_meters(ui, &facts.meters, (y, height), x, right);
    for (which, at) in cancels {
        let slot = Rect::from_min_size(
            pos2(at, y - Size::Tag.height() / 2.0),
            vec2(cancel_w, Size::Tag.height()),
        );
        let cancel = ui.scope_builder(
            UiBuilder::new()
                .id_salt(("title-bar-cancel", at.to_bits()))
                .max_rect(slot)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| quiet_button(ui, "Cancel", true, Size::Tag),
        );
        if cancel.inner.clicked() {
            match which {
                Cancelling::Switch => clicks.cancel_switch = true,
                Cancelling::Slow(id) => clicks.cancel_slow = Some(id),
            }
        }
    }
    clicks
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEIGHT: f32 = 36.0;

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn bar(switching: Option<&str>) -> Facts {
        bar_with(switching, None)
    }

    fn slow_line(secs: u64, more: usize) -> slow::Line {
        let text = slow::text("git worktree add", std::time::Duration::from_secs(secs), more);
        slow::Line { id: 5, text }
    }

    fn bar_with(switching: Option<&str>, slow: Option<slow::Line>) -> Facts {
        Facts {
            switching: switching.map(|title| Switching { text: switching_text(title), face: None }),
            slow,
            ..Facts::default()
        }
    }

    fn frame(ctx: &egui::Context, bar: &Facts, events: Vec<egui::Event>) -> Clicks {
        frame_in(ctx, bar, events, 900.0)
    }

    fn frame_in(ctx: &egui::Context, bar: &Facts, events: Vec<egui::Event>, width: f32) -> Clicks {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 120.0))),
            events,
            focused: true,
            ..egui::RawInput::default()
        };
        let mut clicks = Clicks::default();
        let _ = ctx.run_ui(raw, |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, HEIGHT));
            clicks = show(ui, rect, bar);
        });
        clicks
    }

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        ctx
    }

    fn galley_texts(ctx: &egui::Context, bar: &Facts) -> Vec<String> {
        galley_texts_in(ctx, bar, 900.0)
    }

    fn galley_texts_in(ctx: &egui::Context, bar: &Facts, width: f32) -> Vec<String> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 120.0))),
            focused: true,
            ..egui::RawInput::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, HEIGHT));
            show(ui, rect, bar);
        });
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_waiting_switch_wears_the_face_of_its_tab_left_of_the_line() {
        let ctx = context();
        let letter_and_line = |face: Option<Face>| {
            let waiting = Facts {
                switching: Some(Switching { text: switching_text("fix-ci"), face }),
                ..bar(None)
            };
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 120.0))),
                focused: true,
                ..egui::RawInput::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                show(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, HEIGHT)), &waiting);
            });
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                crate::test_support::painted_text_rects(&clipped.shape, &mut texts);
            }
            texts
        };
        let line = "Switching fix-ci when its turn ends";
        let bare = letter_and_line(None);
        assert!(bare.iter().all(|(text, _)| text != "Z"));
        let worn = letter_and_line(Some(Face::of("Zed", "claude", None)));
        let rect = |texts: &[(String, Rect)], wanted: &str| {
            texts.iter().find(|(text, _)| text == wanted).map(|(_, rect)| *rect).unwrap()
        };
        assert!(rect(&worn, "Z").right() < rect(&worn, line).left());
        assert!(rect(&worn, line).left() > rect(&bare, line).left());
    }

    #[test]
    fn the_switch_line_names_the_tab_and_cuts_a_long_title() {
        assert_eq!(switching_text("fix-ci"), "Switching fix-ci when its turn ends");
        let long = "x".repeat(60);
        assert_eq!(
            switching_text(&long),
            format!("Switching {}... when its turn ends", "x".repeat(SWITCHING_TITLE_CHARS))
        );
    }

    #[test]
    fn a_waiting_switch_shows_its_line_with_a_cancel_that_reports_its_click() {
        let ctx = context();
        let waiting = bar(Some("fix-ci"));
        let texts = galley_texts(&ctx, &waiting);
        assert!(texts.iter().any(|t| t == "Switching fix-ci when its turn ends"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Cancel"), "{texts:?}");
        let quiet = galley_texts(&ctx, &bar(None));
        assert!(!quiet.iter().any(|t| t == "Cancel"), "{quiet:?}");

        assert_eq!(frame(&ctx, &waiting, vec![]), Clicks::default());
        let _ = frame(&ctx, &waiting, vec![key(egui::Key::Tab)]);
        let clicks = frame(&ctx, &waiting, vec![key(egui::Key::Enter)]);
        assert_eq!(clicks, Clicks { cancel_switch: true, ..Clicks::default() });
    }

    fn drawn(ctx: &egui::Context, bar: &Facts, width: f32) -> Vec<egui::epaint::ClippedShape> {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 120.0))),
                focused: true,
                ..egui::RawInput::default()
            },
            |ui| {
                show(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(width, HEIGHT)), bar);
            },
        )
        .shapes
    }

    fn meter(label: &'static str, percent: u8, hot: bool) -> Meter {
        Meter {
            key: label.to_owned(),
            label: label.to_owned(),
            widest: label.to_owned(),
            percent,
            hot,
            tip: format!("{label} tip"),
        }
    }

    fn countdown(label: &str) -> Meter {
        Meter {
            key: "5h".to_owned(),
            label: label.to_owned(),
            widest: "4h 59m".to_owned(),
            percent: 31,
            hot: false,
            tip: "5h tip".to_owned(),
        }
    }

    #[test]
    fn the_countdown_takes_the_same_room_whatever_its_label_says() {
        let ctx = context();
        let room_left = |label: &str| {
            let meters = [countdown(label), meter("week", 84, true)];
            let mut left = 0.0;
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 120.0))),
                    ..egui::RawInput::default()
                },
                |ui| left = draw_meters(ui, &meters, (10.0, HEIGHT), 0.0, 1200.0),
            );
            left
        };
        let wide = room_left("4h 59m");
        for label in ["1h 16m", "42m", "1m", "5h"] {
            assert!((room_left(label) - wide).abs() < 0.01, "{label}");
        }
    }

    fn meter_bar(meters: Vec<Meter>) -> Facts {
        Facts { meters, ..bar(None) }
    }

    fn two() -> Facts {
        meter_bar(vec![meter("5h", 31, false), meter("week", 84, true)])
    }

    fn track_fills(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Color32, f32)> {
        shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect) if rect.rect.height() == TRACK_H => {
                    Some((rect.fill, rect.rect.width()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn two_meters_draw_a_label_a_track_and_a_percent_with_the_fill_hot_at_the_threshold() {
        let ctx = context();
        let shapes = drawn(&ctx, &two(), 1200.0);
        let want = [
            (brand::field_line(), TRACK_W),
            (brand::teal(), TRACK_W * 0.31),
            (brand::field_line(), TRACK_W),
            (brand::orange(), TRACK_W * 0.84),
        ];
        let got = track_fills(&shapes);
        assert_eq!(got.len(), want.len());
        for ((got_ink, got_w), (want_ink, want_w)) in got.into_iter().zip(want) {
            assert_eq!(got_ink, want_ink);
            assert!((got_w - want_w).abs() < 0.1, "{got_w} {want_w}");
        }
        let texts = galley_texts(&ctx, &two());
        for want in ["5h", "31%", "week", "84%"] {
            assert_eq!(count(&texts, want), 1, "{want}: {texts:?}");
        }
    }

    #[test]
    fn the_meters_end_at_the_right_edge_in_mono_text_and_keep_14_px_between_them() {
        let ctx = context();
        let bar = two();
        let shapes = drawn(&ctx, &bar, 1200.0);
        let spot = |text: &str| {
            shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some((t.pos.x, t.pos.x + t.galley.size().x))
                }
                _ => None,
            })
        };
        let (week_label, _) = spot("week").unwrap();
        let (_, five_right) = spot("31%").unwrap();
        assert!((week_label - five_right - METER_GAP).abs() < 0.01, "{week_label} {five_right}");
        let (_, week_right) = spot("84%").unwrap();
        assert!((1200.0 - week_right).abs() < 0.01, "{week_right}");
        for clipped in &shapes {
            if let egui::Shape::Text(t) = &clipped.shape
                && ["5h", "31%", "week", "84%"].contains(&t.galley.text())
            {
                assert_eq!(
                    t.galley.job.sections[0].format.font_id.family,
                    egui::FontFamily::Monospace
                );
                assert_eq!(t.galley.job.sections[0].format.font_id.size, TEXT_TAG);
            }
        }
    }

    #[test]
    fn the_keep_awake_mark_takes_the_right_edge_and_the_meters_move_left_of_it() {
        let ctx = context();
        let awake = Facts { awake: Some("Keeping the Mac awake".into()), ..two() };
        let right_of = |facts: &Facts| {
            drawn(&ctx, facts, 1200.0)
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(t) if t.galley.text() == "84%" => {
                        Some(t.pos.x + t.galley.size().x)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!(right_of(&awake) < right_of(&two()) - 2.0 * AWAKE_R);
    }
    #[test]
    fn a_meter_shows_its_tooltip_on_hover() {
        let ctx = context();
        let bar = two();
        let at = drawn(&ctx, &bar, 1200.0)
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(t) if t.galley.text() == "week" => Some(t.pos + vec2(4.0, 6.0)),
                _ => None,
            })
            .unwrap();
        let texts = galley_texts_after_hover(&ctx, &bar, at);
        assert_eq!(count(&texts, "week tip"), 1, "{texts:?}");
        let away = galley_texts_after_hover(&context(), &bar, pos2(5.0, 5.0));
        assert_eq!(count(&away, "week tip"), 0, "{away:?}");
    }

    fn galley_texts_after_hover(ctx: &egui::Context, bar: &Facts, at: egui::Pos2) -> Vec<String> {
        let frame = |events: Vec<egui::Event>, time: f64| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 120.0))),
                    events,
                    focused: true,
                    time: Some(time),
                    ..egui::RawInput::default()
                },
                |ui| {
                    show(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, HEIGHT)), bar);
                },
            )
        };
        let _ = frame(vec![egui::Event::PointerMoved(at)], 0.0);
        let mut out = frame(Vec::new(), 0.1);
        for step in 2..14 {
            out = frame(Vec::new(), 0.1 * f64::from(step));
        }
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_bar_with_no_meters_draws_no_track() {
        let ctx = context();
        assert_eq!(track_fills(&drawn(&ctx, &bar(None), 1200.0)), Vec::new());
    }

    #[test]
    fn a_narrow_bar_keeps_the_fullest_meter_and_a_narrower_one_none() {
        let ctx = context();

        let widths = [1200.0, 260.0, 200.0, 100.0];
        let counted: Vec<usize> = widths
            .iter()
            .map(|width| track_fills(&drawn(&ctx, &two(), *width)).len() / 2)
            .collect();
        assert_eq!(counted, [2, 2, 1, 0], "meters by width {widths:?}");
        let narrow = galley_texts_in(&ctx, &two(), 200.0);
        assert_eq!((count(&narrow, "week"), count(&narrow, "5h")), (1, 0));
    }

    #[test]
    fn the_meters_leave_the_slow_and_switch_lines_their_room() {
        let ctx = context();
        let busy = Facts {
            switching: Some(Switching { text: switching_text("fix-ci"), face: None }),
            ..two()
        };
        let texts = galley_texts(&ctx, &busy);
        assert_eq!(count(&texts, "Switching fix-ci when its turn ends"), 1, "{texts:?}");
        assert_eq!(count(&texts, "31%"), 1);
    }

    fn count(texts: &[String], want: &str) -> usize {
        texts.iter().filter(|text| text.as_str() == want).count()
    }

    #[test]
    fn a_slow_call_shows_its_line_with_a_cancel_that_reports_its_id() {
        let ctx = context();
        let slow = bar_with(None, Some(slow_line(14, 0)));
        let texts = galley_texts(&ctx, &slow);
        let line = "git worktree add is taking long \u{b7} 14 s";
        assert_eq!(count(&texts, line), 1, "{texts:?}");
        assert_eq!(count(&texts, "Cancel"), 1, "{texts:?}");
        let quiet = galley_texts(&ctx, &bar_with(None, None));
        assert_eq!(count(&quiet, "Cancel"), 0, "{quiet:?}");

        assert_eq!(frame(&ctx, &slow, vec![]), Clicks::default());
        let _ = frame(&ctx, &slow, vec![key(egui::Key::Tab)]);
        let clicks = frame(&ctx, &slow, vec![key(egui::Key::Enter)]);
        assert_eq!(clicks, Clicks { cancel_slow: Some(5), ..Clicks::default() });
    }

    #[test]
    fn a_slow_call_with_others_behind_it_says_how_many() {
        let ctx = context();
        let texts = galley_texts(&ctx, &bar_with(None, Some(slow_line(61, 2))));
        let line = "git worktree add is taking long \u{b7} 1 min 1 s \u{b7} and 2 more";
        assert_eq!(count(&texts, line), 1, "{texts:?}");
    }

    #[test]
    fn both_lines_show_with_their_own_cancel_when_the_bar_is_wide() {
        let ctx = context();
        let both = bar_with(Some("fix-ci"), Some(slow_line(14, 0)));
        let texts = galley_texts_in(&ctx, &both, 1600.0);
        assert_eq!(count(&texts, "Switching fix-ci when its turn ends"), 1, "{texts:?}");
        assert_eq!(count(&texts, "git worktree add is taking long \u{b7} 14 s"), 1, "{texts:?}");
        assert_eq!(count(&texts, "Cancel"), 2, "{texts:?}");

        let _ = frame_in(&ctx, &both, vec![key(egui::Key::Tab)], 1600.0);
        let _ = frame_in(&ctx, &both, vec![key(egui::Key::Tab)], 1600.0);
        let clicks = frame_in(&ctx, &both, vec![key(egui::Key::Enter)], 1600.0);
        assert_eq!(clicks, Clicks { cancel_slow: Some(5), ..Clicks::default() });
    }

    #[test]
    fn on_a_narrow_bar_the_switch_line_wins_and_the_slow_line_waits() {
        let ctx = context();
        let both = bar_with(Some("fix-ci"), Some(slow_line(14, 0)));
        let texts = galley_texts_in(&ctx, &both, 450.0);
        assert_eq!(count(&texts, "Switching fix-ci when its turn ends"), 1, "{texts:?}");
        assert_eq!(count(&texts, "git worktree add is taking long \u{b7} 14 s"), 0, "{texts:?}");
        assert_eq!(count(&texts, "Cancel"), 1, "{texts:?}");
    }

    #[test]
    fn a_cancel_in_the_bar_is_a_tag_tall_button_that_fits_inside_it() {
        let ctx = context();
        let both = bar_with(Some("fix-ci"), Some(slow_line(14, 0)));
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 120.0))),
            focused: true,
            ..egui::RawInput::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, HEIGHT));
            show(ui, rect, &both);
        });
        let mut heights = Vec::new();
        for clipped in &out.shapes {
            if let egui::Shape::Rect(rect) = &clipped.shape
                && rect.rect.width() > 40.0
            {
                heights.push(rect.rect.height());
            }
        }
        assert_eq!(heights, vec![Size::Tag.height(); 2]);
        assert!(Size::Tag.height() < HEIGHT);
    }
}
