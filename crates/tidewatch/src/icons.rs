//! The icons on buttons, from the Phosphor font the app already ships, and the one table that says
//! which words carry which icon, so the same action looks the same on every screen.

/// One icon of the bundled font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Add,
    Archive,
    Ask,
    Back,
    Branch,
    Changes,
    Check,
    Close,
    Columns,
    Copy,
    Deny,
    Edit,
    Eye,
    Fold,
    FoldRight,
    Folder,
    Go,
    History,
    Issue,
    Merge,
    More,
    OpenOut,
    Panel,
    Pick,
    Plan,
    Play,
    PullRequest,
    Question,
    Reader,
    Refresh,
    Remove,
    Review,
    Rows,
    Save,
    Send,
    Shield,
    Split,
    Stop,
    Terminal,
    Undo,
    Up,
    Wrench,
}

impl Icon {
    pub(crate) const fn glyph(self) -> &'static str {
        match self {
            Self::Add => "\u{e3d4}",
            Self::Archive => "\u{e00c}",
            Self::Ask => "\u{e17a}",
            Self::Back => "\u{e058}",
            Self::Branch => "\u{e278}",
            Self::Changes => "\u{e27c}",
            Self::Check => "\u{e182}",
            Self::Close => "\u{e4f6}",
            Self::Columns => "\u{e546}",
            Self::Copy => "\u{e1ca}",
            Self::Deny => "\u{e3de}",
            Self::Edit => "\u{e3b4}",
            Self::Eye => "\u{e220}",
            Self::Fold => "\u{e136}",
            Self::FoldRight => "\u{e130}",
            Self::Folder => "\u{e256}",
            Self::Go => "\u{e06c}",
            Self::History => "\u{e1a0}",
            Self::Issue => "\u{e244}",
            Self::Merge => "\u{e280}",
            Self::More => "\u{e1fe}",
            Self::OpenOut => "\u{e5de}",
            Self::Panel => "\u{ec24}",
            Self::Pick => "\u{e422}",
            Self::Plan => "\u{eadc}",
            Self::Play => "\u{e3d0}",
            Self::PullRequest => "\u{e282}",
            Self::Question => "\u{e3e8}",
            Self::Reader => "\u{e0e6}",
            Self::Refresh => "\u{e036}",
            Self::Remove => "\u{e4a6}",
            Self::Review => "\u{e34c}",
            Self::Rows => "\u{e5a2}",
            Self::Save => "\u{e248}",
            Self::Send => "\u{e398}",
            Self::Shield => "\u{e40c}",
            Self::Split => "\u{e870}",
            Self::Stop => "\u{e46c}",
            Self::Terminal => "\u{eae8}",
            Self::Undo => "\u{e038}",
            Self::Up => "\u{e08e}",
            Self::Wrench => "\u{e5d4}",
        }
    }
}

/// Labels that are one of a kind, matched whole.
const WORDS: [(&str, Icon); 73] = [
    ("Accept", Icon::Check),
    ("Add", Icon::Add),
    ("Add model", Icon::Add),
    ("Allow", Icon::Check),
    ("Allow once", Icon::Check),
    ("Answer", Icon::Check),
    ("Apply again", Icon::Refresh),
    ("Ask", Icon::Ask),
    ("Ask again", Icon::Ask),
    ("Back", Icon::Back),
    ("Back to Reader", Icon::Reader),
    ("Back to chat", Icon::Back),
    ("Back to terminal", Icon::Back),
    ("Browse folders...", Icon::Folder),
    ("Cancel", Icon::Close),
    ("Change", Icon::Edit),
    ("Check now", Icon::Refresh),
    ("Close", Icon::Close),
    ("Close tab and clean up", Icon::Check),
    ("Copy", Icon::Copy),
    ("Create", Icon::Add),
    ("Delete branch", Icon::Remove),
    ("Deny", Icon::Deny),
    ("Discard", Icon::Remove),
    ("Discard, delete branch", Icon::Remove),
    ("Discard, keep branch", Icon::Branch),
    ("Dismiss", Icon::Close),
    ("Edit", Icon::Edit),
    ("Edit notes", Icon::Edit),
    ("Go on with the review", Icon::Changes),
    ("Got it", Icon::Check),
    ("Keep branch", Icon::Branch),
    ("Keep it", Icon::Check),
    ("Keep worktree", Icon::Folder),
    ("Let's chat about this", Icon::Ask),
    ("New agent", Icon::Add),
    ("Next", Icon::Go),
    ("No, keep asking me", Icon::Close),
    ("Not now", Icon::Close),
    ("Open chat", Icon::Ask),
    ("Open in the file view", Icon::Changes),
    ("Open preview", Icon::Eye),
    ("Open repo...", Icon::Folder),
    ("Post to PR", Icon::PullRequest),
    ("Quit and fix", Icon::Wrench),
    ("Remove", Icon::Remove),
    ("Remove worktree and branch", Icon::Remove),
    ("Reply on PR", Icon::PullRequest),
    ("Resolve answered", Icon::Check),
    ("Restart agent", Icon::Refresh),
    ("Resume", Icon::Play),
    ("Revert", Icon::Undo),
    ("Save", Icon::Save),
    ("See changes", Icon::Changes),
    ("Send", Icon::Send),
    ("Send now", Icon::Send),
    ("Switch to terminal", Icon::Terminal),
    ("Take it back", Icon::Undo),
    ("Trust the Tidewatch folder", Icon::Shield),
    ("Undo", Icon::Undo),
    ("Undo last change", Icon::Undo),
    ("Answer it in the terminal", Icon::Terminal),
    ("Ask for a PR", Icon::PullRequest),
    ("Ask for a new PR", Icon::PullRequest),
    ("Ask to fix checks", Icon::Wrench),
    ("Ask to fix conflicts", Icon::Wrench),
    ("Ask to fix review", Icon::Wrench),
    ("Ask to push", Icon::Up),
    ("Go there", Icon::Go),
    ("Just ask", Icon::Ask),
    ("Open", Icon::Go),
    ("Open in terminal", Icon::Terminal),
    ("Reply", Icon::Ask),
];

/// Labels that end in a name or a number, matched by how they start.
const STARTS: [(&str, Icon); 15] = [
    ("Always allow", Icon::Shield),
    ("Ask ", Icon::Ask),
    ("Clean up", Icon::Remove),
    ("Let ", Icon::Pick),
    ("Open PR", Icon::OpenOut),
    ("Open on GitHub", Icon::OpenOut),
    ("Open in ", Icon::OpenOut),
    ("Preview :", Icon::Eye),
    ("Pull PR", Icon::PullRequest),
    ("Re-run", Icon::Refresh),
    ("Review", Icon::Changes),
    ("Send ", Icon::Send),
    ("Start", Icon::Play),
    ("Stop", Icon::Stop),
    ("Yes, trust", Icon::Shield),
];

/// The icon a button with these words carries. Words the app does not know, such as an agent's own
/// answer, carry none.
pub(crate) fn of_words(label: &str) -> Option<Icon> {
    WORDS.iter().find(|(words, _)| *words == label).map(|(_, icon)| *icon).or_else(|| {
        STARTS.iter().find(|(start, _)| label.starts_with(start)).map(|(_, icon)| *icon)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 42] = [
        Icon::Add,
        Icon::Archive,
        Icon::Ask,
        Icon::Back,
        Icon::Branch,
        Icon::Changes,
        Icon::Check,
        Icon::Close,
        Icon::Columns,
        Icon::Copy,
        Icon::Deny,
        Icon::Edit,
        Icon::Eye,
        Icon::Fold,
        Icon::FoldRight,
        Icon::Folder,
        Icon::Go,
        Icon::History,
        Icon::Issue,
        Icon::Merge,
        Icon::More,
        Icon::OpenOut,
        Icon::Panel,
        Icon::Pick,
        Icon::Plan,
        Icon::Play,
        Icon::PullRequest,
        Icon::Question,
        Icon::Reader,
        Icon::Refresh,
        Icon::Remove,
        Icon::Review,
        Icon::Rows,
        Icon::Save,
        Icon::Send,
        Icon::Shield,
        Icon::Split,
        Icon::Stop,
        Icon::Terminal,
        Icon::Undo,
        Icon::Up,
        Icon::Wrench,
    ];

    #[test]
    fn every_icon_is_drawn_by_the_bundled_font_and_no_two_look_the_same() {
        let ctx = crate::fonts::test_context();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::FontId::proportional(16.0);
            for icon in ALL {
                let glyph = icon.glyph().chars().next().unwrap();
                assert!(ui.ctx().fonts_mut(|fonts| fonts.has_glyph(&font, glyph)), "{icon:?}");
            }
        });
        let mut glyphs: Vec<&str> = ALL.iter().map(|icon| icon.glyph()).collect();
        glyphs.sort_unstable();
        glyphs.dedup();
        assert_eq!(glyphs.len(), ALL.len());
    }

    #[test]
    fn known_words_carry_their_icon_and_an_agents_own_answer_carries_none() {
        let cases = [
            ("Allow once", Some(Icon::Check)),
            ("Ask Claude Code to push", Some(Icon::Ask)),
            ("Open PR #42", Some(Icon::OpenOut)),
            ("Send review (3)", Some(Icon::Send)),
            ("Use Postgres", None),
            ("", None),
        ];
        for (words, want) in cases {
            assert_eq!(of_words(words), want, "{words}");
        }
    }
}
