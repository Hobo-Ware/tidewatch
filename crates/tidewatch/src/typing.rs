//! Pure rules for putting a message into an agent's input box: its pieces, their pace and their order.
//! Claude Code wraps what it takes for a paste in extra tags, so its messages are typed in small
//! pieces; only the path of a picture is pasted, which is what makes it a picture.

use std::collections::VecDeque;
use std::path::Path;

use crate::note_send::ENTER_DELAY_SECS;
use crate::send_line::is_command;
use crate::tokens::{self, Target};

/// Claude Code 2.1.346 took 660 characters in one write as typed and 1,300 as a paste.
const PIECE_CHARS: usize = 200;
const PIECE_GAP_SECS: f64 = 0.005;
/// Text that follows a pasted picture path sooner can land in front of its `[Image #N]`.
const PASTE_GAP_SECS: f64 = 0.3;
/// An escape byte with text right behind it reads as an Alt chord.
const KEYS_GAP_SECS: f64 = 0.1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    Typed(String),
    Pasted(String),
    Keys(Vec<u8>),
}

impl Piece {
    fn gap(&self) -> f64 {
        match self {
            Self::Typed(_) => PIECE_GAP_SECS,
            Self::Pasted(_) => PASTE_GAP_SECS,
            Self::Keys(_) => KEYS_GAP_SECS,
        }
    }
}

/// Whether Claude Code runs `text` itself instead of handing it to the model: a slash command or a
/// `!` shell line. No hook reports either.
pub(crate) fn runs_in_the_cli(text: &str) -> bool {
    is_command(text) || text.starts_with('!')
}

/// `text` as Claude Code can take it from a keyboard: a tab key would pick a suggestion, and a
/// backslash before Enter would make a line break of it.
fn typeable(text: &str) -> String {
    let plain = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
    let mut out: String = plain.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    if out.ends_with('\\') {
        out.push(' ');
    }
    out
}

fn typed(text: &str, into: &mut Vec<Piece>) {
    let mut piece = String::new();
    let mut count = 0;
    for line in text.split_inclusive('\n') {
        let chars = line.chars().count();
        if count > 0 && count + chars > PIECE_CHARS {
            into.push(Piece::Typed(std::mem::take(&mut piece)));
            count = 0;
        }
        for c in line.chars() {
            if count == PIECE_CHARS {
                into.push(Piece::Typed(std::mem::take(&mut piece)));
                count = 0;
            }
            piece.push(c);
            count += 1;
        }
    }
    if !piece.is_empty() {
        into.push(Piece::Typed(piece));
    }
}

/// The pieces of a message for Claude Code. `is_picture` tells the paths that are pictures on disk.
fn pieces_with(text: &str, is_picture: &dyn Fn(&Path) -> bool) -> Vec<Piece> {
    if runs_in_the_cli(text) {
        return vec![Piece::Pasted(text.to_owned())];
    }
    let marked = tokens::from_sent(&typeable(text), is_picture);
    let mut pieces = Vec::new();
    let mut from = 0;
    for token in tokens::find(&marked) {
        let Target::File(path) = &token.target else { continue };
        typed(&marked[from..token.bytes.start], &mut pieces);
        pieces.push(Piece::Pasted(tokens::quoted(path)));
        from = token.bytes.end;
    }
    typed(&marked[from..], &mut pieces);
    pieces
}

pub(crate) fn pieces(text: &str) -> Vec<Piece> {
    pieces_with(text, &|path| tidewatch_core::image_paste::is_image_file(path) && path.exists())
}

#[derive(Debug)]
struct Message {
    tab: u64,
    pieces: VecDeque<Piece>,
    due: f64,
}

/// What `Typing::next` hands out: a piece, and whether the message's Enter comes next.
#[derive(Debug, PartialEq)]
pub(crate) struct Step {
    pub(crate) piece: Piece,
    pub(crate) last: bool,
}

/// The messages being typed, one at a time per tab and in order.
#[derive(Debug, Default)]
pub(crate) struct Typing {
    messages: Vec<Message>,
}

impl Typing {
    pub(crate) fn push(&mut self, tab: u64, pieces: Vec<Piece>, now: f64) {
        if !pieces.is_empty() {
            self.messages.push(Message { tab, pieces: pieces.into(), due: now });
        }
    }

    pub(crate) fn next(&mut self, tab: u64, now: f64) -> Option<Step> {
        let at = self.messages.iter().position(|message| message.tab == tab)?;
        let message = &mut self.messages[at];
        if now < message.due {
            return None;
        }
        let piece = message.pieces.pop_front()?;
        message.due = now + piece.gap();
        let last = message.pieces.is_empty();
        if last {
            self.messages.remove(at);
        }
        Some(Step { piece, last })
    }

    /// Puts `keys` in front of what is left of the message being typed. False when none is, so the
    /// caller sends them itself.
    pub(crate) fn cut_in(&mut self, tab: u64, keys: &[u8]) -> bool {
        let Some(message) = self.messages.iter_mut().find(|message| message.tab == tab) else {
            return false;
        };
        message.pieces.push_front(Piece::Keys(keys.to_vec()));
        true
    }

    /// The Enter of the message before went: the next one starts once the box has taken it.
    pub(crate) fn entered(&mut self, tab: u64, now: f64) {
        for message in self.messages.iter_mut().filter(|message| message.tab == tab) {
            message.due = message.due.max(now + ENTER_DELAY_SECS);
        }
    }

    pub(crate) fn pending(&self, tab: u64) -> bool {
        self.messages.iter().any(|message| message.tab == tab)
    }

    pub(crate) fn tabs(&self) -> Vec<u64> {
        let mut tabs: Vec<u64> = self.messages.iter().map(|message| message.tab).collect();
        tabs.dedup();
        tabs
    }

    /// When the next piece is due, leaving out the tabs in `waits`.
    pub(crate) fn next_due(&self, waits: impl Fn(u64) -> bool) -> Option<f64> {
        let open = self.messages.iter().filter(|message| !waits(message.tab));
        open.map(|message| message.due).reduce(f64::min)
    }

    pub(crate) fn forget(&mut self, tab: u64) {
        self.messages.retain(|message| message.tab != tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Vec<Piece> {
        pieces_with(text, &|_| false)
    }

    fn joined(pieces: &[Piece]) -> String {
        pieces
            .iter()
            .map(|piece| match piece {
                Piece::Typed(text) | Piece::Pasted(text) => text.as_str(),
                Piece::Keys(_) => "",
            })
            .collect()
    }

    #[test]
    fn a_long_message_is_typed_in_small_pieces_that_add_up_to_it() {
        let lines: Vec<String> =
            (0..61).map(|n| format!("line {n} with some more words")).collect();
        for text in [lines.join("\n"), "é".repeat(950), format!("a\n\n\n{}\nb", "x ".repeat(300))]
        {
            let pieces = plain(&text);
            assert_eq!(joined(&pieces), text);
            assert!(pieces.len() > 3);
            for piece in &pieces {
                let Piece::Typed(part) = piece else { panic!("{piece:?} is not typed") };
                assert!(part.chars().count() <= PIECE_CHARS, "{part:?}");
            }
        }
    }

    #[test]
    fn a_line_is_only_cut_when_it_is_longer_than_a_piece() {
        let line = "w".repeat(90);
        let text = format!("{line}\n{line}\n{line}");
        assert_eq!(
            plain(&text),
            [Piece::Typed(format!("{line}\n{line}\n")), Piece::Typed(line.clone())]
        );
    }

    #[test]
    fn what_a_keyboard_would_turn_into_something_else_is_made_safe_first() {
        let cases = [
            ("a\tb", "a    b"),
            ("one\r\ntwo\rthree", "one\ntwo\nthree"),
            ("stop\u{3} \u{1b}[31mred", "stop [31mred"),
            ("look in C:\\", "look in C:\\ "),
            ("C:\\\nnext", "C:\\\nnext"),
            ("see @src/main.rs", "see @src/main.rs"),
            ("# title\n/help\n! ls", "# title\n/help\n! ls"),
        ];
        for (text, want) in cases {
            assert_eq!(plain(text), [Piece::Typed(want.to_owned())], "{text:?}");
        }
    }

    #[test]
    fn a_slash_command_and_a_shell_line_are_still_pasted_whole() {
        for text in ["/compact keep the plan\nand the tests", "!git status"] {
            assert_eq!(plain(text), [Piece::Pasted(text.to_owned())]);
        }
        assert!(matches!(plain("/Users/me/notes.txt look")[..], [Piece::Typed(_)]));
    }

    #[test]
    fn only_the_path_of_a_picture_is_pasted_and_the_words_around_it_are_typed() {
        let picture = |path: &Path| path.extension().is_some_and(|ext| ext == "png");
        assert_eq!(
            pieces_with("see /p/a.png and\n'/p/my b.png' then /p/c.rs", &picture),
            [
                Piece::Typed("see ".into()),
                Piece::Pasted("/p/a.png".into()),
                Piece::Typed(" and\n".into()),
                Piece::Pasted("'/p/my b.png'".into()),
                Piece::Typed(" then /p/c.rs".into()),
            ]
        );
    }

    fn texts(typing: &mut Typing, tab: u64, at: &[f64]) -> Vec<Option<String>> {
        at.iter().map(|now| typing.next(tab, *now).map(|step| joined(&[step.piece]))).collect()
    }

    fn words(parts: &[&str]) -> Vec<Piece> {
        parts.iter().map(|part| Piece::Typed((*part).to_owned())).collect()
    }

    #[test]
    fn pieces_go_one_at_a_time_in_order_with_a_gap_between_them() {
        let mut typing = Typing::default();
        typing.push(1, words(&["a", "b", "c"]), 1.0);
        assert_eq!(
            texts(&mut typing, 1, &[1.0, 1.001, 1.006, 1.02, 1.04]),
            [Some("a".into()), None, Some("b".into()), Some("c".into()), None]
        );
        assert!(!typing.pending(1));
    }

    #[test]
    fn a_second_message_starts_after_the_first_and_another_tab_does_not_wait() {
        let mut typing = Typing::default();
        typing.push(1, words(&["one", "two"]), 1.0);
        typing.push(1, words(&["next"]), 1.0);
        typing.push(2, words(&["other"]), 1.0);
        assert_eq!(typing.next(1, 1.0).map(|s| s.last), Some(false));
        assert_eq!(typing.next(1, 1.1).map(|s| s.last), Some(true));
        assert_eq!(texts(&mut typing, 2, &[1.1]), [Some("other".into())]);
        typing.entered(1, 2.0);
        assert_eq!(texts(&mut typing, 1, &[2.1, 2.4]), [None, Some("next".into())]);
    }

    #[test]
    fn an_esc_goes_between_two_pieces_and_never_right_before_text() {
        let mut typing = Typing::default();
        assert!(!typing.cut_in(1, b"\x1b"), "nothing is being typed");
        typing.push(1, words(&["one", "two"]), 1.0);
        typing.next(1, 1.0);
        assert!(typing.cut_in(1, b"\x1b"));
        assert_eq!(typing.next(1, 1.01).map(|s| s.piece), Some(Piece::Keys(b"\x1b".to_vec())));
        assert_eq!(typing.next(1, 1.05), None);
        assert_eq!(texts(&mut typing, 1, &[1.2]), [Some("two".into())]);
    }

    #[test]
    fn a_wake_is_only_asked_for_a_tab_whose_enter_is_not_still_to_go() {
        let mut typing = Typing::default();
        assert_eq!(typing.next_due(|_| false), None);
        typing.push(1, words(&["one"]), 1.0);
        typing.push(2, words(&["one"]), 3.0);
        assert_eq!(typing.next_due(|_| false), Some(1.0));
        assert_eq!(typing.next_due(|tab| tab == 1), Some(3.0));
    }
}
