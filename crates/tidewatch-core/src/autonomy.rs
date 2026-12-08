//! Which tabs run on their own: a YOLO agent. Their PR watch, done check, due items
//! and delivery act without waiting for a click, and their house style says to decide and proceed.
//! They decide product and architecture choices too; only steps that lose data, spend money or
//! cannot be undone outside the repo still go to the owner.

use crate::agents::Level;

#[must_use]
pub fn autonomous(level: Level) -> bool {
    level == Level::Yolo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_yolo_runs_on_its_own() {
        let cases = [
            (Level::Plan, false),
            (Level::Ask, false),
            (Level::Edits, false),
            (Level::Auto, false),
            (Level::Yolo, true),
        ];
        for (level, want) in cases {
            assert_eq!(autonomous(level), want, "{level:?}");
        }
    }
}
