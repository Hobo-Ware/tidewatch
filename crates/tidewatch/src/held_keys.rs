//! What the owner types into a terminal while Tidewatch types a message there: it waits and follows
//! the message, so the two never mix in the agent's input box.

use std::collections::HashMap;

use egui::{Event, Key, Modifiers};

#[derive(Debug, Default)]
pub(crate) struct HeldKeys {
    tabs: HashMap<u64, Vec<Event>>,
}

fn is_input(event: &Event) -> bool {
    matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Ime(_))
}

impl HeldKeys {
    /// Takes the typed input out of this frame's `events` while `holding`, and puts it back in front
    /// of them on the first frame after. Returns whether the frame got any back.
    pub(crate) fn sift(&mut self, tab: u64, holding: bool, events: &mut Vec<Event>) -> bool {
        if holding {
            let (held, rest) = std::mem::take(events).into_iter().partition(is_input);
            *events = rest;
            self.add(tab, held);
            return false;
        }
        let Some(mut held) = self.tabs.remove(&tab) else { return false };
        held.append(events);
        *events = held;
        true
    }

    fn add(&mut self, tab: u64, events: Vec<Event>) {
        if !events.is_empty() {
            self.tabs.entry(tab).or_default().extend(events);
        }
    }

    pub(crate) fn paste(&mut self, tab: u64, text: String) {
        self.add(tab, vec![Event::Paste(text)]);
    }

    pub(crate) fn ctrl_v(&mut self, tab: u64) {
        let press = Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        };
        self.add(tab, vec![press]);
    }

    pub(crate) fn forget(&mut self, tab: u64) {
        self.tabs.remove(&tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Event {
        Event::Text(text.to_owned())
    }

    #[test]
    fn keys_typed_during_a_message_follow_it_in_order_and_none_is_lost() {
        let mut held = HeldKeys::default();
        let mut frame = vec![text("a"), Event::PointerGone];
        assert!(!held.sift(1, true, &mut frame));
        assert_eq!(frame, [Event::PointerGone], "the pointer still works");
        held.paste(1, "/p/a.png".into());
        held.sift(1, true, &mut vec![text("b")]);
        let mut frame = vec![text("c")];
        assert!(held.sift(1, false, &mut frame));
        assert_eq!(frame, [text("a"), Event::Paste("/p/a.png".into()), text("b"), text("c")]);
        assert!(!held.sift(1, false, &mut Vec::new()), "given back once");
    }

    #[test]
    fn a_copy_still_works_and_another_tab_gets_nothing() {
        let mut held = HeldKeys::default();
        let mut frame = vec![Event::Copy, text("a")];
        held.sift(1, true, &mut frame);
        assert_eq!(frame, [Event::Copy]);
        assert!(!held.sift(2, false, &mut Vec::new()));
        held.forget(1);
        assert!(!held.sift(1, false, &mut Vec::new()));
    }
}
