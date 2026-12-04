//! The Accounts page of Settings: each sign-in of a CLI kept in a folder of its own, whether it
//! is signed in and its five-hour use, Sign in and Remove, and a form to add one. Changes save at
//! once into `profiles.toml`; a profile picks its account on the Agents and profiles page.

use std::collections::{BTreeMap, HashMap};

use egui::{Key, Margin, RichText, Ui, vec2};
use tidewatch_core::accounts::Account;

use crate::brand;
use crate::screen_kit::Size;
use crate::settings_ui::{
    self, Control, Tone, button, caption, divider, footer_note, page_header, row, row_with,
    section, text_input,
};
use crate::settings_view::Action;

const ENTRY_GAP: f32 = 10.0;
/// The CLIs that keep their sign-in in a folder Tidewatch can point at, as `(id, label)`.
const CLIS: [(&str, &str); 2] = [("claude", "Claude"), ("codex", "Codex")];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Add { name: String, agent: String },
    Remove(String),
    SignIn(String),
}

/// What the page knows about one account besides its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fact {
    pub(crate) folder: String,
    /// `None` until the first look finishes.
    pub(crate) signed_in: Option<bool>,
    /// The newest five-hour use an agent on this account reported, in percent.
    pub(crate) five_hour: Option<u8>,
}

/// The add form's fields.
#[derive(Default)]
pub(crate) struct Form {
    pub(crate) name: String,
    pub(crate) cli: usize,
}

pub(crate) fn page(
    ui: &mut Ui,
    accounts: &BTreeMap<String, Account>,
    facts: &HashMap<String, Fact>,
    form: &mut Form,
    file: &str,
) -> Option<Action> {
    page_header(ui, "Accounts", "Saved as you change them");
    ui.add_space(12.0);
    caption(
        ui,
        "An account is one sign-in of a CLI in a folder of its own, so agents on two \
         subscriptions run side by side. Your skills, settings, CLAUDE.md and commands are \
         shared into it by link. A profile picks its account on Agents and profiles.",
    );
    let mut change = None;
    section(ui, "Accounts", |ui| {
        if accounts.is_empty() {
            row(ui, "No accounts yet", "Agents use the CLI's own sign-in.", Control::NONE, |_| {});
        }
        for (id, account) in accounts {
            let fact = facts.get(id).cloned().unwrap_or_default();
            if let Some(picked) = account_row(ui, id, account, &fact) {
                change = Some(picked);
            }
        }
    });
    section(ui, "Add an account", |ui| {
        if let Some(added) = add_form(ui, form) {
            change = Some(added);
        }
    });
    footer_note(ui, file);
    change.map(Action::Account)
}

/// `Claude · ~/.tidewatch/accounts/work · Signed in · 62% of 5 h used`.
pub(crate) fn describe(account: &Account, fact: &Fact) -> String {
    let cli =
        CLIS.iter().find(|(id, _)| *id == account.agent).map_or(account.agent.as_str(), |c| c.1);
    let status = match fact.signed_in {
        None => "Checking",
        Some(true) => "Signed in",
        Some(false) => "Not signed in",
    };
    let mut parts = vec![cli.to_owned(), fact.folder.clone(), status.to_owned()];
    if let Some(pct) = fact.five_hour {
        parts.push(format!("{pct}% of 5 h used"));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

fn account_row(ui: &mut Ui, id: &str, account: &Account, fact: &Fact) -> Option<Change> {
    let sign_in = if fact.signed_in == Some(true) { "Sign in again" } else { "Sign in" };
    let width = settings_ui::button_width(ui, sign_in, Size::Compact)
        + settings_ui::button_width(ui, "Remove", Size::Compact)
        + ENTRY_GAP;
    let tone = if fact.signed_in == Some(false) { Tone::Primary } else { Tone::Quiet };
    let line = describe(account, fact);
    ui.push_id(id, |ui| {
        row_with(
            ui,
            Control::new(width, Size::Compact.height()),
            |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(&account.name).size(14.0).color(brand::text()));
                ui.label(RichText::new(&line).size(13.0).color(brand::muted()));
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = ENTRY_GAP;
                let remove = button(ui, "Remove", Tone::Quiet, Size::Compact).clicked();
                let sign = button(ui, sign_in, tone, Size::Compact).clicked();
                if sign {
                    Some(Change::SignIn(id.to_owned()))
                } else {
                    remove.then(|| Change::Remove(id.to_owned()))
                }
            },
        )
    })
    .inner
}

fn add_form(ui: &mut Ui, form: &mut Form) -> Option<Change> {
    let labels: Vec<&str> = CLIS.iter().map(|(_, label)| *label).collect();
    egui::Frame::new().inner_margin(Margin::symmetric(18, 14)).show(ui, |ui| {
        if let Some(picked) = settings_ui::pick(ui, "account-cli", &labels, Some(form.cli)) {
            form.cli = picked;
        }
    });
    divider(ui);
    let added = egui::Frame::new()
        .inner_margin(Margin::symmetric(18, 12))
        .show(ui, |ui| {
            let button_w = settings_ui::button_width(ui, "Add", Size::Compact);
            let field_w = (ui.available_width() - button_w - ENTRY_GAP).max(120.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = ENTRY_GAP;
                let enter = ui
                    .allocate_ui(vec2(field_w, 38.0), |ui| {
                        ui.push_id("account-name", |ui| {
                            let response = text_input(ui, &mut form.name, "Work or Personal");
                            response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
                        })
                        .inner
                    })
                    .inner;
                let clicked = button(ui, "Add", Tone::Quiet, Size::Compact).clicked();
                (clicked || enter) && !form.name.trim().is_empty()
            })
            .inner
        })
        .inner;
    added.then(|| submit(form)).flatten()
}

/// The account the form adds, emptying the name field. Nothing for a blank name.
fn submit(form: &mut Form) -> Option<Change> {
    let name = std::mem::take(&mut form.name).trim().to_owned();
    if name.is_empty() {
        return None;
    }
    let agent = CLIS.get(form.cli).map_or(CLIS[0].0, |c| c.0).to_owned();
    Some(Change::Add { name, agent })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(agent: &str) -> Account {
        Account { name: "Work".into(), agent: agent.into() }
    }

    #[test]
    fn the_line_under_an_account_says_its_cli_folder_sign_in_and_use() {
        let folder = "~/.tidewatch/accounts/work".to_owned();
        let cases = [
            (
                Fact { folder: folder.clone(), signed_in: None, five_hour: None },
                "claude",
                "Claude · ~/.tidewatch/accounts/work · Checking",
            ),
            (
                Fact { folder: folder.clone(), signed_in: Some(false), five_hour: None },
                "codex",
                "Codex · ~/.tidewatch/accounts/work · Not signed in",
            ),
            (
                Fact { folder, signed_in: Some(true), five_hour: Some(62) },
                "claude",
                "Claude · ~/.tidewatch/accounts/work · Signed in · 62% of 5 h used",
            ),
        ];
        for (fact, agent, want) in cases {
            assert_eq!(describe(&account(agent), &fact), want);
        }
    }

    #[test]
    fn the_form_adds_a_trimmed_name_on_the_picked_cli_and_empties_the_field() {
        let mut form = Form { name: "  Work ".into(), cli: 1 };
        assert_eq!(
            submit(&mut form),
            Some(Change::Add { name: "Work".into(), agent: "codex".into() })
        );
        assert_eq!(form.name, "");
        assert_eq!(submit(&mut Form { name: "   ".into(), cli: 0 }), None);
    }

    #[test]
    fn the_page_draws_every_account_and_the_form_headless() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::definitions());
        let accounts: BTreeMap<String, Account> =
            [("work".to_owned(), account("claude")), ("side".to_owned(), account("codex"))].into();
        let facts: HashMap<String, Fact> =
            [("work".to_owned(), Fact { signed_in: Some(true), ..Fact::default() })].into();
        let mut form = Form::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(900.0, 900.0))),
            ..egui::RawInput::default()
        };
        let mut action = Some(Action::Close);
        let output = ctx.run_ui(input, |ui| {
            action = page(ui, &accounts, &facts, &mut form, "profiles.toml");
        });
        assert!(action.is_none(), "nothing changes without a click");
        let mut text = Vec::new();
        for clipped in &output.shapes {
            crate::test_support::painted_strings(&clipped.shape, &mut text);
        }
        for want in ["Accounts", "Add an account", "Sign in again", "Sign in", "Claude", "Codex"] {
            assert!(text.iter().any(|t| t.contains(want)), "{want} in {text:?}");
        }
    }
}
