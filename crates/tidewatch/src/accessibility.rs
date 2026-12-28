//! What the accessibility layer is told about focus.

/// Points reported focus at the window when the focused widget is not drawn this frame.
///
/// egui keeps a requested focus for one frame even if its widget is gone, such as the reply box of
/// the tab a new agent just replaced. `AccessKit` panics on a focus that is not among its nodes.
pub(crate) struct FocusGuard;

impl egui::Plugin for FocusGuard {
    fn debug_name(&self) -> &'static str {
        "accessibility focus guard"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Some(update) = &mut output.platform_output.accesskit_update else { return };
        let Some(root) = update.tree.as_ref().map(|tree| tree.root) else { return };
        if !update.nodes.iter().any(|(id, _)| *id == update.focus) {
            update.focus = root;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Id, TextEdit};

    fn reported_focus_is_drawn(ctx: &egui::Context, draw: Id, focus: Id) -> (bool, bool) {
        let mut text = String::new();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.add(TextEdit::singleline(&mut text).id(draw));
            ui.memory_mut(|memory| memory.request_focus(focus));
        });
        let update = output.platform_output.accesskit_update.expect("accessibility is on");
        let drawn = update.nodes.iter().any(|(id, _)| *id == update.focus);
        (drawn, update.focus == focus.accesskit_id())
    }

    #[test]
    fn focus_on_a_box_that_is_gone_is_reported_as_the_window() {
        let (here, gone) = (Id::new("new-tab-box"), Id::new("closed-tab-box"));
        let bare = egui::Context::default();
        bare.enable_accesskit();
        assert_eq!(reported_focus_is_drawn(&bare, here, gone), (false, true), "egui alone");

        let guarded = egui::Context::default();
        guarded.enable_accesskit();
        guarded.add_plugin(FocusGuard);
        assert_eq!(reported_focus_is_drawn(&guarded, here, gone), (true, false));
        assert_eq!(reported_focus_is_drawn(&guarded, here, here), (true, true));
    }
}
