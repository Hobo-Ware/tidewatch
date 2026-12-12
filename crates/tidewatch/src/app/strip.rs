//! The top bar: the Find an agent field over the chat list (a click opens the palette), the
//! leftovers chip, the window's facts in the room between (`top_facts.rs`), and at the right end
//! the Amphetamine button, the services pill, the update chip and the settings button. The tabs
//! live in the chat list on the left (`chat_list.rs`).

use egui::{CornerRadius, Frame, Margin};
use stdusk_egui::ui::icons;
use stdusk_egui::widgets::{IconButtonSize, chip, icon_button_sized, menu_item, style_menu};

use super::Tidewatch;
use super::frame::FrameIntent;
use super::repos::RepoCommand;
use crate::amphetamine_view;
use crate::brand;
use crate::commands::Command;
use crate::light;
use crate::services_view;
use crate::top_facts;
use crate::window_chrome::{self, Chrome};

mod find_field;

pub(crate) const STRIP_H: f32 = 48.0;
pub(crate) const TAB_H: f32 = 36.0;
pub(crate) const ICON_BOX: f32 = 36.0;
pub(crate) const ICON_GLYPH: f32 = 22.0;
const ROUND_RADIUS: f32 = 18.0;
const STRIP_VERTICAL_MARGIN: i8 = 6;
const STRIP_SIDE_MARGIN: i8 = 8;
const STRIP_GAP: f32 = 4.0;
const STRIP_CORNER: u8 = 10;
const FACTS_GAP: f32 = 16.0;

impl Tidewatch {
    pub(super) fn show_tab_strip(&mut self, ui: &mut egui::Ui, now: f64, frame: &mut FrameIntent) {
        let service_rows = self.services_rows();
        let here_label = self.workspaces[self.tabs.active_group()].chip_label();
        let mut service_action = None;
        let facts = self.title_facts(ui.ctx());
        let mut title_clicks = top_facts::Clicks::default();
        let chrome = self.shell.chrome();
        let drawn = chrome == Chrome::Drawn;
        let buttons_width = self.desktop.controls_width();
        let controls = if drawn && buttons_width > 0.0 { buttons_width + STRIP_GAP } else { 0.0 };
        let corner = if drawn { 0 } else { STRIP_CORNER };
        let margin = Margin {
            left: STRIP_SIDE_MARGIN,
            right: STRIP_SIDE_MARGIN,
            top: STRIP_VERTICAL_MARGIN,
            bottom: STRIP_VERTICAL_MARGIN,
        };
        egui::Panel::top("tabbar")
            .exact_size(STRIP_H)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(brand::sidebar())
                    .corner_radius(CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 })
                    .inner_margin(margin),
            )
            .show(ui, |ui| {
                light::sky(ui.painter(), ui.ctx().content_rect(), ui.max_rect() + margin);
                if drawn {
                    window_chrome::title_bar(ui, ui.max_rect() + margin, &self.desktop);
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(TAB_H);
                    ui.spacing_mut().item_spacing.x = STRIP_GAP;
                    ui.add_space(4.0);
                    if self.welcome.is_some() {
                        Self::welcome_strip(ui, frame, controls);
                        if drawn {
                            window_chrome::controls(ui, &self.desktop);
                        }
                        return;
                    }
                    self.find_field(ui);
                    self.leftovers.chip(ui);
                    let left_end = ui.next_widget_position().x;
                    let pill_width = self.updates.pill_width(ui);
                    let services_width = services_view::pill_width(ui, service_rows.len());
                    let tail = [pill_width, services_width]
                        .into_iter()
                        .filter(|width| *width > 0.0)
                        .map(|width| width + STRIP_GAP)
                        .sum::<f32>();
                    ui.add_space(
                        (ui.available_width()
                            - ICON_BOX
                            - tail
                            - controls
                            - amphetamine_view::SLOT_W
                            - STRIP_GAP)
                            .max(0.0),
                    );
                    let slot_left = ui.next_widget_position().x;
                    self.amphetamine_button(ui, slot_left - left_end, now);
                    let capsule_left = self.amphetamine_view.pill_left().unwrap_or(slot_left);
                    let room = egui::Rect::from_x_y_ranges(
                        left_end + FACTS_GAP..=capsule_left - FACTS_GAP,
                        ui.max_rect().y_range(),
                    );
                    if room.width() > 0.0 {
                        title_clicks = top_facts::show(ui, room, &facts);
                    }
                    service_action =
                        services_view::pill(ui, &service_rows, &here_label, &mut self.services_ui);
                    self.updates.pill(ui);
                    if strip_button(
                        ui,
                        icons::GEAR,
                        &format!("Providers ({})", Command::Settings.keys()),
                        ROUND_RADIUS,
                    )
                    .clicked()
                    {
                        frame.toggle_settings = true;
                    }
                    if drawn {
                        window_chrome::controls(ui, &self.desktop);
                    }
                });
            });
        Self::apply_title_clicks(title_clicks);
        if let Some(action) = service_action {
            self.apply_service_action(action, ui.ctx());
        }
    }

    /// Each repo's label and how many of its tabs wait on you.
    pub(super) fn waiting_by_repo(&self) -> Vec<(String, usize)> {
        self.workspaces
            .iter()
            .enumerate()
            .map(|(group, workspace)| {
                let waiting = self
                    .tabs
                    .items()
                    .iter()
                    .filter(|tab| tab.group == group && super::chat_list::needs_you(&tab.pane))
                    .count();
                (workspace.chip_label(), waiting)
            })
            .collect()
    }

    fn amphetamine_button(&mut self, ui: &mut egui::Ui, gap: f32, now: f64) {
        let wall = super::amphetamine::wall_secs();
        let input = amphetamine_view::Input {
            look: self.amphetamine.look(now),
            session: self.amphetamine.state(),
            wall,
            total: self.amphetamine.total(),
            lid: self.amphetamine.lid(),
            route: self.amphetamine.route(),
            gap,
            force_short: self.amphetamine.short(),
            pinned: self.amphetamine.pinned(),
            away: self.away.is_away(),
        };
        let out = amphetamine_view::show(ui, &input, &mut self.amphetamine_view, now);
        if let Some(action) = out.action {
            self.apply_amphetamine(action, ui.ctx());
        }
    }

    fn welcome_strip(ui: &mut egui::Ui, frame: &mut FrameIntent, controls: f32) {
        let resp = chip(ui, "No repo", false);
        egui::Popup::menu(&resp).show(|ui| {
            style_menu(ui);
            if menu_item(ui, "Open repo...", &Command::OpenRepo.keys()).clicked() {
                frame.repo_command = Some(RepoCommand::Open);
                ui.close();
            }
        });
        let gap = (ui.available_width() - ICON_BOX - controls).max(0.0);
        ui.add_space(gap);
        if strip_button(
            ui,
            icons::GEAR,
            &format!("Providers ({})", Command::Settings.keys()),
            ROUND_RADIUS,
        )
        .clicked()
        {
            frame.toggle_settings = true;
        }
    }

    fn find_field(&mut self, ui: &mut egui::Ui) {
        let width = super::chat_list::rows_right() - ui.next_widget_position().x;
        if find_field::show(ui, width, &crate::commands::palette_keys()).clicked() {
            self.toggle_palette();
        }
    }
}

fn strip_button(ui: &mut egui::Ui, icon: &str, tip: &str, radius: f32) -> egui::Response {
    icon_button_sized(
        ui,
        icon,
        tip,
        IconButtonSize { width: ICON_BOX, height: ICON_BOX, glyph: ICON_GLYPH, radius },
    )
}
