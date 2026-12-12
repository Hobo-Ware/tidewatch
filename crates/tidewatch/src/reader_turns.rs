//! The Reader's turns: everything the agent did between two of the user's messages. Every text is
//! a message of its own, in order, and the calls between two texts are one quiet line of counts.
//! Pure, no egui: the grouping of rows, the counts and the words and times the view prints.

use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;

use crate::job_model::clock_label;
use crate::reader_rows::{Kind, Row, Rows, Tool, ToolKind};
use tidewatch_core::text::{clip, plural};

/// One chip of the summary row: how many calls of a kind, and how many of them failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chip {
    pub(crate) kind: ToolKind,
    pub(crate) count: usize,
    pub(crate) failed: usize,
}

fn noun(kind: ToolKind, count: usize) -> &'static str {
    let one = count == 1;
    match kind {
        ToolKind::Command if one => "command",
        ToolKind::Command => "commands",
        ToolKind::Edit if one => "edit",
        ToolKind::Edit => "edits",
        ToolKind::Read if one => "read",
        ToolKind::Read => "reads",
        ToolKind::Search if one => "search",
        ToolKind::Search => "searches",
        ToolKind::Agent if one => "agent",
        ToolKind::Agent => "agents",
        ToolKind::Other if one => "other tool",
        ToolKind::Other => "other tools",
    }
}

/// Whether the app says the agent is at work. Only the newest turn listens, and only while no user
/// message and no closing text of the CLI says it is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Run {
    #[default]
    Idle,
    Working,
}

/// The calls between two beats of a turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub(crate) steps: usize,
    pub(crate) commands: usize,
    pub(crate) edits: usize,
    /// Each file once, however often it was edited.
    pub(crate) files_edited: usize,
}

impl Work {
    fn add(&mut self, more: &Self) {
        self.steps += more.steps;
        self.commands += more.commands;
        self.edits += more.edits;
        self.files_edited += more.files_edited;
    }

    /// `ran 4 commands, edited 3 files, 2 other steps`: the quiet line between two updates.
    pub(crate) fn words(&self) -> String {
        let others = self.steps.saturating_sub(self.commands + self.edits);
        let mut parts = Vec::new();
        if self.commands > 0 {
            parts.push(format!("ran {}", plural(self.commands, "command", "commands")));
        }
        if self.files_edited > 0 {
            parts.push(format!("edited {}", plural(self.files_edited, "file", "files")));
        }
        if others > 0 {
            let noun =
                if parts.is_empty() { ("step", "steps") } else { ("other step", "other steps") };
            parts.push(plural(others, noun.0, noun.1));
        }
        parts.join(", ")
    }
}

/// One line of a turn's timeline: the work between two beats, as the calls `first..first + steps`
/// of the turn, or a beat drawn in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Work { first: usize, work: Work },
    Beat(usize),
}

/// What one beat of a turn's timeline is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Text,
    /// A question or notice that arrived inside the turn, at its place.
    Aside,
}

/// One text or aside of a turn, in the order the rows came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Beat {
    pub(crate) row: usize,
    pub(crate) at: Option<i64>,
    pub(crate) part: Part,
    /// The calls since the beat before, or since the turn began.
    pub(crate) work: Work,
}

/// One turn of the agent: the rows it wrote, as the indices into the Reader's rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    /// The first of its rows: the one the whole turn is drawn at.
    pub(crate) anchor: usize,
    /// The `seq` of that row; the key of the turn's height and of its open work lines.
    pub(crate) key: u64,
    pub(crate) texts: Vec<usize>,
    pub(crate) beats: Vec<Beat>,
    /// The calls after the last beat.
    pub(crate) trailing: Work,
    pub(crate) calls: Vec<usize>,
    /// The call the agent is on, or was on last: the newest one without a result, else the newest.
    pub(crate) current: Option<usize>,
    pub(crate) chips: Vec<Chip>,
    pub(crate) started_ms: Option<i64>,
    pub(crate) ended_ms: Option<i64>,
    /// A message of the user came after it, so the turn is over whatever the agent's status says.
    pub(crate) closed: bool,
    /// The agent is still at work on it.
    pub(crate) live: bool,
}

impl Group {
    /// Whether the agent edited a file in it.
    pub(crate) fn edited(&self) -> bool {
        self.trailing.edits > 0 || self.beats.iter().any(|beat| beat.work.edits > 0)
    }

    /// Which of `lines` is the first one written after `left_ms`, in a turn that began before it:
    /// a text, or the work that led to it.
    pub(crate) fn new_from(&self, lines: &[Line], left_ms: i64) -> Option<usize> {
        if self.started_ms.is_none_or(|at| at > left_ms) {
            return None;
        }
        let first = lines.iter().position(|line| {
            matches!(line, Line::Beat(at) if self.beats[*at].at.is_some_and(|at| at > left_ms))
        })?;
        let work = first > 0 && matches!(lines[first - 1], Line::Work { .. });
        Some(if work { first - 1 } else { first })
    }

    /// How long the turn took, from its first line to its last.
    pub(crate) fn elapsed_ms(&self) -> Option<i64> {
        Some((self.ended_ms? - self.started_ms?).max(0))
    }

    /// The turn's lines in row order: each text, each aside `in_place` turns up, and the work
    /// between them. The work of a beat that is not drawn goes into the next work line.
    pub(crate) fn timeline(&self, in_place: impl Fn(usize) -> bool) -> Vec<Line> {
        let mut out = Vec::new();
        let mut carry = (0, Work::default());
        let mut first = 0;
        let flush = |out: &mut Vec<Line>, carry: &mut (usize, Work)| {
            let (at, work) = std::mem::take(carry);
            if work.steps > 0 {
                out.push(Line::Work { first: at, work });
            }
        };
        for (at, beat) in self.beats.iter().enumerate() {
            if carry.1.steps == 0 {
                carry.0 = first;
            }
            carry.1.add(&beat.work);
            first += beat.work.steps;
            if beat.part == Part::Aside && !in_place(beat.row) {
                continue;
            }
            flush(&mut out, &mut carry);
            out.push(Line::Beat(at));
        }
        if carry.1.steps == 0 {
            carry.0 = first;
        }
        carry.1.add(&self.trailing);
        flush(&mut out, &mut carry);
        out
    }

    /// `2 commands so far` while the turn runs; `None` before the first call.
    pub(crate) fn so_far(&self) -> Option<String> {
        let commands = self.count(ToolKind::Command);
        if commands > 0 {
            return Some(format!("{commands} {} so far", noun(ToolKind::Command, commands)));
        }
        let calls = self.calls.len();
        (calls > 0).then(|| format!("{calls} {} so far", if calls == 1 { "tool" } else { "tools" }))
    }

    fn count(&self, kind: ToolKind) -> usize {
        self.chips.iter().find(|chip| chip.kind == kind).map_or(0, |chip| chip.count)
    }
}

pub(crate) fn fold_open(folds: &HashMap<u64, bool>, group: &Group) -> bool {
    folds.get(&group.key).copied().unwrap_or(false)
}

/// `Builder · 18:06 · 2m 10s` for a finished turn (its end time and how long it took),
/// `Builder · working` for one that runs.
pub(crate) fn head_label(profile: &str, group: &Group, live: bool, zone: &TimeZone) -> String {
    if live {
        return format!("{profile} \u{b7} working");
    }
    let end = group.ended_ms.or(group.started_ms).and_then(|at| clock_label(at, zone));
    let took = group.elapsed_ms().filter(|ms| *ms >= 1000).map(duration_label);
    [Some(profile.to_owned()), end, took].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
}

/// One step as the Everything timeline names it: the command itself, `edited Cargo.toml`, `read
/// a.rs`, an MCP tool by its name.
pub(crate) fn step_words(tool: &Tool, name: &str, argument: &str) -> String {
    let leaf = argument.rsplit('/').next().unwrap_or(argument);
    let words = match tool.kind {
        ToolKind::Command => argument.to_owned(),
        ToolKind::Edit => format!("edited {leaf}"),
        ToolKind::Read => format!("read {leaf}"),
        ToolKind::Search => format!("searched {argument}"),
        ToolKind::Agent => format!("agent {argument}"),
        ToolKind::Other => name.rsplit(':').next().unwrap_or(name).replace(['_', '-'], " "),
    };
    let words = words.trim();
    if words.is_empty() { name.to_owned() } else { clip(words, STEP_CHARS) }
}

const STEP_CHARS: usize = 48;

/// What the view does with a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// Drawn on its own: the user's messages, notices, questions and reviews.
    Plain,
    /// Part of a turn drawn at its anchor.
    Hidden,
    /// The anchor of turn `n`: draws the whole turn.
    Group(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) slots: Vec<Slot>,
    pub(crate) groups: Vec<Group>,
    /// The notices and questions that arrived inside a turn: their row, and the turn.
    pub(crate) asides: HashMap<usize, usize>,
    /// The newest row is the user's message and the agent has not answered yet.
    pub(crate) awaiting: bool,
}

#[cfg(test)]
pub(crate) fn layout(rows: &Rows) -> Layout {
    layout_while(rows, Run::Idle)
}

/// Groups `rows` into turns. A turn is every agent row between two user messages; a notice or a
/// question inside it stays a row of its own. A notice right after a text the CLI marked as closing
/// the turn (a background task finished, a wakeup) ends it, so what the agent does next gets its
/// own time.
pub(crate) fn layout_while(rows: &Rows, run: Run) -> Layout {
    let mut out = Layout { slots: Vec::with_capacity(rows.len()), ..Layout::default() };
    let mut open: Option<usize> = None;
    let mut last_boundary = false;
    let mut edited: Vec<&str> = Vec::new();
    let mut replied = false;
    let mut ended_by_cli = false;
    for (index, (row, at)) in rows.stamped().enumerate() {
        match &row.kind {
            Kind::User | Kind::Tidewatch(_) | Kind::Review(_) => {
                if let Some(group) = open.take() {
                    out.groups[group].closed = true;
                }
                out.slots.push(Slot::Plain);
                last_boundary = true;
            }
            Kind::Assistant | Kind::Tool(_) => {
                last_boundary = false;
                let at_group = *open.get_or_insert_with(|| {
                    out.groups.push(Group {
                        anchor: index,
                        key: row.seq,
                        texts: Vec::new(),
                        beats: Vec::new(),
                        trailing: Work::default(),
                        calls: Vec::new(),
                        current: None,
                        chips: Vec::new(),
                        started_ms: at,
                        ended_ms: at,
                        closed: false,
                        live: false,
                    });
                    edited.clear();
                    out.groups.len() - 1
                });
                let group = &mut out.groups[at_group];
                out.slots.push(if group.anchor == index {
                    Slot::Group(at_group)
                } else {
                    Slot::Hidden
                });
                group.ended_ms = at.or(group.ended_ms);
                ended_by_cli = row.end_turn;
                if let Kind::Tool(tool) = &row.kind {
                    replied &= tool.reports();
                    add_call(group, index, tool, &mut edited);
                } else {
                    replied = row.end_turn;
                    add_beat(group, (index, Part::Text), at, &mut edited);
                    group.texts.push(index);
                }
            }
            Kind::Notice | Kind::CommandOutput if std::mem::take(&mut replied) => {
                if let Some(group) = open.take() {
                    out.groups[group].closed = true;
                }
                last_boundary = false;
                out.slots.push(Slot::Plain);
            }
            Kind::Notice
            | Kind::SlashCommand
            | Kind::CommandOutput
            | Kind::Compacted
            | Kind::Question(_) => {
                last_boundary = false;
                if let Some(group) = open {
                    add_beat(&mut out.groups[group], (index, Part::Aside), at, &mut edited);
                    out.asides.insert(index, group);
                }
                out.slots.push(Slot::Plain);
            }
        }
    }
    out.awaiting = last_boundary;
    let live = run == Run::Working && !ended_by_cli && open.is_some();
    let list: Vec<&Row> = rows.iter().collect();
    settle(&mut out.groups, &list);
    if let Some(newest) = out.groups.last_mut() {
        newest.live = live;
    }
    out
}

fn add_beat(
    group: &mut Group,
    (row, part): (usize, Part),
    at: Option<i64>,
    edited: &mut Vec<&str>,
) {
    let work = std::mem::take(&mut group.trailing);
    group.beats.push(Beat { row, at, part, work });
    edited.clear();
}

fn add_call<'a>(group: &mut Group, index: usize, tool: &'a Tool, edited: &mut Vec<&'a str>) {
    group.calls.push(index);
    group.trailing.steps += 1;
    group.trailing.commands += usize::from(tool.kind == ToolKind::Command);
    group.trailing.edits += usize::from(tool.kind == ToolKind::Edit);
    if tool.kind == ToolKind::Edit && !edited.contains(&tool.label.as_str()) {
        edited.push(&tool.label);
        group.trailing.files_edited += 1;
    }
    match group.chips.iter_mut().find(|chip| chip.kind == tool.kind) {
        Some(chip) => {
            chip.count += 1;
            chip.failed += usize::from(tool.error);
        }
        None => {
            group.chips.push(Chip { kind: tool.kind, count: 1, failed: usize::from(tool.error) });
        }
    }
}

fn settle(groups: &mut [Group], list: &[&Row]) {
    let unfinished = |index: &&usize| matches!(&list[**index].kind, Kind::Tool(tool) if !tool.done);
    for group in groups {
        group.current = group.calls.iter().rev().find(unfinished).or(group.calls.last()).copied();
        group.chips.sort_by_key(|chip| ToolKind::ALL.iter().position(|kind| *kind == chip.kind));
    }
}

/// Flips turn `key` in the set of turns whose list is open.
pub(crate) fn toggle(open: &mut HashSet<u64>, key: u64) {
    if !open.remove(&key) {
        open.insert(key);
    }
}

/// `34s`, `1m 12s`, `2m`, `1h 5m`.
pub(crate) fn duration_label(ms: i64) -> String {
    let secs = (ms.max(0) + 500) / 1000;
    let (hours, mins, secs) = (secs / 3600, secs % 3600 / 60, secs % 60);
    match (hours, mins, secs) {
        (0, 0, s) => format!("{s}s"),
        (0, m, 0) => format!("{m}m"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, 0, _) => format!("{h}h"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

/// `16:02` for one minute, `16:02 to 16:03` for a turn that spans two.
pub(crate) fn span_label(start: Option<i64>, end: Option<i64>, zone: &TimeZone) -> Option<String> {
    let from = clock_label(start?, zone)?;
    match end.and_then(|end| clock_label(end, zone)) {
        Some(to) if to != from => Some(format!("{from} to {to}")),
        _ => Some(from),
    }
}

/// What the permission card says a call asks for, in plain words.
pub(crate) fn permission_words(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Command => "Run a command",
        ToolKind::Edit => "Change a file",
        ToolKind::Read => "Read a file",
        ToolKind::Search => "Search",
        ToolKind::Agent => "Start a helper agent",
        ToolKind::Other => "Use a tool",
    }
}

/// What the live pill says before the command: `Running`, `Reading`...
pub(crate) fn live_verb(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Command | ToolKind::Agent | ToolKind::Other => "Running",
        ToolKind::Edit => "Editing",
        ToolKind::Read => "Reading",
        ToolKind::Search => "Searching",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidewatch_core::transcript::{Entry, Role, ToolCall, ToolPhase};

    fn text(role: Role, body: &str, ts: i64) -> Entry {
        Entry {
            role,
            text: body.into(),
            tool: None,
            ts: Some(ts),
            images: Vec::new(),
            end_turn: false,
        }
    }

    fn call(id: &str, name: &str, summary: &str, ts: i64) -> Entry {
        Entry {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolCall {
                name: name.into(),
                summary: summary.into(),
                id: Some(id.into()),
                phase: ToolPhase::Call,
                ask: None,
            }),
            ts: Some(ts),
            images: Vec::new(),
            end_turn: false,
        }
    }

    fn done(id: &str, name: &str, error: bool, ts: i64) -> Entry {
        Entry {
            role: Role::Tool,
            text: "out".into(),
            tool: Some(ToolCall {
                name: name.into(),
                summary: String::new(),
                id: Some(id.into()),
                phase: ToolPhase::Result { error },
                ask: None,
            }),
            ts: Some(ts),
            images: Vec::new(),
            end_turn: false,
        }
    }

    fn rows_of(entries: Vec<Entry>) -> Rows {
        let mut rows = Rows::default();
        rows.push_all(entries);
        rows
    }

    fn finished_call(entries: &mut Vec<Entry>, id: &str, name: &str, error: bool, ts: i64) {
        entries.push(call(id, name, "x", ts));
        entries.push(done(id, name, error, ts));
    }

    fn chips(group: &Group) -> Vec<(ToolKind, usize, usize)> {
        group.chips.iter().map(|chip| (chip.kind, chip.count, chip.failed)).collect()
    }

    #[test]
    fn one_turn_is_one_group_with_a_chip_per_kind_in_a_fixed_order() {
        let mut entries =
            vec![text(Role::User, "go", 1_000), text(Role::Assistant, "on it", 2_000)];
        for n in 0..6 {
            finished_call(&mut entries, &format!("b{n}"), "Bash", false, 3_000);
        }
        for n in 0..3 {
            finished_call(&mut entries, &format!("r{n}"), "Read", false, 4_000);
        }
        for n in 0..2 {
            finished_call(&mut entries, &format!("e{n}"), "Edit", false, 5_000);
        }
        entries.push(text(Role::Assistant, "done", 6_000));
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups.len(), 1);
        let group = &layout.groups[0];
        assert_eq!(
            chips(group),
            [(ToolKind::Command, 6, 0), (ToolKind::Edit, 2, 0), (ToolKind::Read, 3, 0)]
        );
        assert_eq!((group.texts.len(), group.calls.len()), (2, 11));
        assert_eq!(
            (group.started_ms, group.ended_ms, group.elapsed_ms()),
            (Some(2_000), Some(6_000), Some(4_000))
        );
        assert!(!group.closed);
        assert_eq!(layout.slots[0], Slot::Plain);
        assert_eq!(layout.slots[1], Slot::Group(0));
        assert!(layout.slots[2..].iter().all(|slot| *slot == Slot::Hidden));
    }

    #[test]
    fn a_failed_call_marks_its_chip_and_only_its_chip() {
        let mut entries = vec![text(Role::User, "go", 1)];
        finished_call(&mut entries, "a", "Bash", false, 2);
        finished_call(&mut entries, "b", "Bash", true, 3);
        finished_call(&mut entries, "c", "Read", false, 4);
        let layout = layout(&rows_of(entries));
        let group = &layout.groups[0];
        assert_eq!(chips(group), [(ToolKind::Command, 2, 1), (ToolKind::Read, 1, 0)]);
    }

    #[test]
    fn a_turn_in_progress_stays_open_and_names_the_call_it_is_on() {
        let mut entries = vec![text(Role::User, "go", 1)];
        finished_call(&mut entries, "a", "Bash", false, 2);
        entries.push(call("b", "Bash", "bun test", 3));
        let rows = rows_of(entries);
        let layout = layout(&rows);
        let group = &layout.groups[0];
        assert!(!group.closed);
        let current = rows.iter().nth(group.current.unwrap()).unwrap();
        assert!(
            matches!(&current.kind, Kind::Tool(tool) if tool.label == "Bash  bun test" && !tool.done)
        );
        assert_eq!(group.so_far().as_deref(), Some("2 commands so far"));
    }

    #[test]
    fn the_current_call_is_the_newest_one_when_every_call_has_its_result() {
        let mut entries = vec![text(Role::User, "go", 1)];
        finished_call(&mut entries, "a", "Bash", false, 2);
        finished_call(&mut entries, "b", "Read", false, 3);
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups[0].current, Some(layout.groups[0].calls[1]));
    }

    #[test]
    fn the_unfinished_call_wins_over_a_newer_finished_one() {
        let entries = vec![
            text(Role::User, "go", 1),
            call("a", "Bash", "sleep 9", 2),
            call("b", "Read", "a.rs", 3),
            done("b", "Read", false, 3),
        ];
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups[0].current, Some(layout.groups[0].calls[0]));
    }

    #[test]
    fn a_turn_with_no_calls_has_no_chips() {
        let layout =
            layout(&rows_of(vec![text(Role::User, "hi", 1), text(Role::Assistant, "hello", 2)]));
        let group = &layout.groups[0];
        assert_eq!((group.chips.len(), group.calls.len(), group.so_far()), (0, 0, None));
    }

    #[test]
    fn a_user_message_ends_a_turn_and_the_next_agent_row_starts_another() {
        let entries = vec![
            text(Role::User, "one", 1),
            text(Role::Assistant, "a", 2),
            call("a", "Bash", "ls", 3),
            text(Role::User, "two", 4),
            call("b", "Edit", "x", 5),
            text(Role::Assistant, "b", 6),
        ];
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups.len(), 2);
        assert!(layout.groups[0].closed);
        assert!(!layout.groups[1].closed);
        assert_eq!(layout.groups[1].anchor, 4);
        assert_eq!(
            layout.slots,
            [Slot::Plain, Slot::Group(0), Slot::Hidden, Slot::Plain, Slot::Group(1), Slot::Hidden]
        );
    }

    #[test]
    fn a_notice_or_question_inside_a_turn_stays_a_row_and_does_not_split_it() {
        let entries = vec![
            text(Role::User, "go", 1),
            call("a", "Bash", "ls", 2),
            text(Role::System, "API error", 3),
            call("b", "Bash", "ls", 4),
        ];
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups.len(), 1);
        assert_eq!(layout.groups[0].calls.len(), 2);
        assert_eq!(layout.slots, [Slot::Plain, Slot::Group(0), Slot::Plain, Slot::Hidden]);
    }

    #[test]
    fn a_message_sent_mid_turn_ends_that_turn_and_starts_another() {
        let entries = vec![
            text(Role::User, "go", 1),
            text(Role::Assistant, "working", 2),
            call("a", "Bash", "make", 3),
            text(Role::User, "also keep the old API", 4),
            done("a", "Bash", false, 5),
            text(Role::Assistant, "kept it", 6),
        ];
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups.len(), 2);
        assert!(layout.groups[0].closed);
        assert_eq!(layout.groups[0].calls.len(), 1);
        assert_eq!(layout.groups[0].ended_ms, Some(3));
        assert_eq!(layout.groups[1].texts.len(), 1);
        assert_eq!(layout.groups[1].started_ms, Some(6));
        assert!(!layout.awaiting);
    }

    #[test]
    fn a_compaction_marker_neither_splits_a_turn_nor_opens_a_user_turn() {
        let entries = vec![
            text(Role::User, "go", 1),
            text(Role::Assistant, "working", 2),
            text(Role::Compacted, "Conversation compacted", 3),
            text(Role::Assistant, "carrying on", 4),
        ];
        let layout = layout(&rows_of(entries));
        assert_eq!(layout.groups.len(), 1);
        assert_eq!(layout.groups[0].texts.len(), 2);
        assert_eq!(layout.slots, [Slot::Plain, Slot::Group(0), Slot::Plain, Slot::Hidden]);
        assert!(!layout.awaiting);
    }

    #[test]
    fn the_agent_has_not_answered_while_the_newest_row_is_the_users() {
        assert!(layout(&rows_of(vec![text(Role::User, "go", 1)])).awaiting);
        assert!(
            !layout(&rows_of(vec![text(Role::User, "go", 1), text(Role::Assistant, "ok", 2)]))
                .awaiting
        );
        assert!(!layout(&Rows::default()).awaiting);
    }

    #[test]
    fn lines_without_a_time_leave_the_turn_without_one() {
        let entry = |role, body: &str| Entry {
            role,
            text: body.into(),
            tool: None,
            ts: None,
            images: Vec::new(),
            end_turn: false,
        };
        let layout = layout(&rows_of(vec![entry(Role::User, "a"), entry(Role::Assistant, "b")]));
        assert_eq!(layout.groups[0].elapsed_ms(), None);
        assert_eq!(span_label(None, None, &TimeZone::UTC), None);
    }

    #[test]
    fn each_cli_s_tool_names_fall_into_a_kind() {
        let cases = [
            ("Bash", ToolKind::Command),
            ("bash", ToolKind::Command),
            ("exec", ToolKind::Command),
            ("shell", ToolKind::Command),
            ("run_shell_command", ToolKind::Command),
            ("Edit", ToolKind::Edit),
            ("MultiEdit", ToolKind::Edit),
            ("Write", ToolKind::Edit),
            ("apply_patch", ToolKind::Edit),
            ("Read", ToolKind::Read),
            ("read_file", ToolKind::Read),
            ("Grep", ToolKind::Search),
            ("Glob", ToolKind::Search),
            ("WebSearch", ToolKind::Search),
            ("Task", ToolKind::Agent),
            ("TodoWrite", ToolKind::Other),
            ("mcp__tidewatch__report_finding", ToolKind::Other),
        ];
        for (name, want) in cases {
            assert_eq!(ToolKind::of(name), want, "{name}");
        }
    }

    #[test]
    fn a_duration_reads_in_the_two_largest_units() {
        let cases = [
            (0, "0s"),
            (34_000, "34s"),
            (59_600, "1m"),
            (72_000, "1m 12s"),
            (120_000, "2m"),
            (3_900_000, "1h 5m"),
            (3_600_000, "1h"),
            (-5, "0s"),
        ];
        for (ms, want) in cases {
            assert_eq!(duration_label(ms), want, "{ms}");
        }
    }

    #[test]
    fn the_span_names_one_minute_or_two() {
        let zone = TimeZone::UTC;
        let at = |h: i64, m: i64, s: i64| Some(((h * 60 + m) * 60 + s) * 1000);
        assert_eq!(
            span_label(at(16, 2, 5), at(16, 3, 1), &zone).as_deref(),
            Some("16:02 to 16:03")
        );
        assert_eq!(span_label(at(16, 2, 5), at(16, 2, 50), &zone).as_deref(), Some("16:02"));
        assert_eq!(span_label(at(16, 2, 5), None, &zone).as_deref(), Some("16:02"));
    }

    fn timeline_turn() -> (Rows, Group) {
        let mut entries = vec![text(Role::User, "go", 1_000)];
        finished_call(&mut entries, "a", "Bash", false, 2_000);
        entries.push(text(Role::Assistant, "Tests pass.", 3_000));
        finished_call(&mut entries, "b", "Edit", false, 4_000);
        finished_call(&mut entries, "c", "Bash", true, 5_000);
        entries.push(text(Role::Assistant, "Opening the pull request.", 6_000));
        finished_call(&mut entries, "d", "Read", false, 7_000);
        entries.push(closing("Pushed.", 8_000));
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        (rows, group)
    }

    fn shape(group: &Group, in_place: impl Fn(usize) -> bool) -> Vec<String> {
        group
            .timeline(in_place)
            .iter()
            .map(|line| match line {
                Line::Work { first, work } => {
                    format!("work {first}+{} {}c {}e", work.steps, work.commands, work.edits)
                }
                Line::Beat(at) => format!("{:?} {}", group.beats[*at].part, group.beats[*at].row),
            })
            .collect()
    }

    #[test]
    fn every_text_of_a_turn_is_a_message_in_order_with_the_work_between_them() {
        let (rows, group) = timeline_turn();
        let list: Vec<&Row> = rows.iter().collect();
        let said: Vec<&str> = group.texts.iter().map(|row| list[*row].text.as_str()).collect();
        assert_eq!(said, ["Tests pass.", "Opening the pull request.", "Pushed."]);
        assert!(group.beats.iter().all(|beat| beat.part == Part::Text));
        assert_eq!(
            shape(&group, |_| true),
            ["work 0+1 1c 0e", "Text 2", "work 1+2 1c 1e", "Text 5", "work 3+1 0c 0e", "Text 7"]
        );
    }

    #[test]
    fn the_calls_after_the_last_text_close_the_timeline_as_one_work_line() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "On it.", 2)];
        finished_call(&mut entries, "a", "Bash", false, 3);
        finished_call(&mut entries, "b", "Bash", false, 4);
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        assert_eq!(shape(&group, |_| true), ["Text 1", "work 0+2 2c 0e"]);
    }

    #[test]
    fn a_turn_of_texts_only_has_no_work_line() {
        let rows = rows_of(vec![
            text(Role::User, "go", 1),
            text(Role::Assistant, "One.", 2),
            text(Role::Assistant, "Two.", 3),
        ]);
        let group = layout(&rows).groups[0].clone();
        assert_eq!(shape(&group, |_| true), ["Text 1", "Text 2"]);
    }

    #[test]
    fn an_aside_sits_at_its_place_and_the_work_of_one_kept_out_joins_the_next_line() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "Start.", 2)];
        finished_call(&mut entries, "a", "Bash", false, 3);
        entries.push(text(Role::System, "API error", 4));
        finished_call(&mut entries, "b", "Edit", false, 5);
        entries.push(text(Role::Assistant, "End.", 6));
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        assert_eq!(
            shape(&group, |_| true),
            ["Text 1", "work 0+1 1c 0e", "Aside 3", "work 1+1 0c 1e", "Text 5"]
        );
        assert_eq!(shape(&group, |_| false), ["Text 1", "work 0+2 1c 1e", "Text 5"]);
    }

    #[test]
    fn the_work_lines_stay_closed_until_the_owner_opens_a_turn() {
        let (_, group) = timeline_turn();
        let mut folds = HashMap::new();
        assert!(!fold_open(&folds, &group));
        folds.insert(group.key, true);
        assert!(fold_open(&folds, &group));
        folds.insert(group.key, false);
        assert!(!fold_open(&folds, &group));
    }

    #[test]
    fn only_the_newest_turn_is_live_while_the_agent_works_and_nothing_closed_it() {
        let mut entries = vec![text(Role::User, "one", 1), text(Role::Assistant, "a", 2)];
        entries.push(text(Role::User, "two", 3));
        entries.push(text(Role::Assistant, "b", 4));
        finished_call(&mut entries, "x", "Bash", false, 5);
        let rows = rows_of(entries);
        let live: Vec<bool> =
            layout_while(&rows, Run::Working).groups.iter().map(|group| group.live).collect();
        assert_eq!(live, [false, true]);
        let idle: Vec<bool> = layout(&rows).groups.iter().map(|group| group.live).collect();
        assert_eq!(idle, [false, false]);
        let mut closed = vec![text(Role::User, "go", 1), closing("All done.", 2)];
        closed.push(text(Role::User, "next", 3));
        let rows = rows_of(closed);
        assert!(layout_while(&rows, Run::Working).groups.iter().all(|group| !group.live));
        let rows = rows_of(vec![text(Role::User, "go", 1), closing("All done.", 2)]);
        assert!(!layout_while(&rows, Run::Working).groups[0].live, "the CLI closed it");
    }

    #[test]
    fn a_report_call_is_one_more_step_of_the_work_line() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "answer", 2)];
        finished_call(&mut entries, "a", REPORT, false, 3);
        entries.push(text(Role::Assistant, "Saved.", 4));
        let layout = layout(&rows_of(entries));
        let group = &layout.groups[0];
        assert_eq!(chips(group), [(ToolKind::Other, 1, 0)]);
        assert_eq!(shape(group, |_| true), ["Text 1", "work 0+1 0c 0e", "Text 3"]);
    }

    #[test]
    fn the_cli_s_closing_text_is_a_message_like_the_rest() {
        use tidewatch_core::transcript::{Parser, Source};
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":"go"}}"#,
            r#"{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"Here is the full answer."}]}}"#,
            r#"{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"text","text":"Saving the report."},{"type":"tool_use","id":"r1","name":"mcp__tidewatch__update_progress","input":{}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"r1","content":"saved"}]}}"#,
            r#"{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"Report saved."}]}}"#,
        ];
        let mut parser = Parser::new(Source::Claude);
        let rows = rows_of(lines.iter().flat_map(|line| parser.feed_line(line)).collect());
        let list: Vec<&Row> = rows.iter().collect();
        let group = layout(&rows).groups[0].clone();
        let said: Vec<&str> = group.texts.iter().map(|row| list[*row].text.as_str()).collect();
        assert_eq!(said, ["Here is the full answer.", "Saving the report.", "Report saved."]);
        assert!(group.beats.iter().all(|beat| beat.part == Part::Text));
    }

    #[test]
    fn the_header_says_working_while_live_and_the_end_time_and_duration_after() {
        let (_, group) = timeline_turn();
        let zone = TimeZone::UTC;
        assert_eq!(head_label("Agent", &group, true, &zone), "Agent \u{b7} working");
        let label = head_label("Agent", &group, false, &zone);
        assert!(label.starts_with("Agent \u{b7} ") && label.ends_with(" \u{b7} 6s"), "{label}");
    }

    #[test]
    fn a_step_is_named_by_its_command_or_its_verb_and_the_file() {
        let cases = [
            (
                ToolKind::Command,
                "Bash",
                "git switch -c release-0.4.0",
                "git switch -c release-0.4.0",
            ),
            (ToolKind::Edit, "Edit", "crates/app/Cargo.toml", "edited Cargo.toml"),
            (ToolKind::Read, "Read", "src/a.rs", "read a.rs"),
            (ToolKind::Search, "Grep", "fn main", "searched fn main"),
            (ToolKind::Other, "tidewatch:update_progress", "", "update progress"),
            (ToolKind::Other, "TodoWrite", "", "TodoWrite"),
        ];
        for (kind, name, argument, want) in cases {
            assert_eq!(step_words(&tool(kind, "", false), name, argument), want, "{name}");
        }
        let long = "cargo test --workspace --all-targets -- --nocapture --test-threads 1";
        assert!(
            step_words(&tool(ToolKind::Command, "", false), "Bash", long).chars().count()
                <= STEP_CHARS + 3
        );
    }

    #[test]
    fn the_work_line_counts_commands_and_edited_files_and_names_the_rest_as_steps() {
        let work =
            |steps, commands, edits, files_edited| Work { steps, commands, edits, files_edited };
        let cases = [
            (work(4, 4, 0, 0), "ran 4 commands"),
            (work(12, 9, 3, 3), "ran 9 commands, edited 3 files"),
            (work(1, 1, 0, 0), "ran 1 command"),
            (work(6, 2, 2, 1), "ran 2 commands, edited 1 file, 2 other steps"),
            (work(3, 0, 0, 0), "3 steps"),
        ];
        for (work, want) in cases {
            assert_eq!(work.words(), want, "{work:?}");
        }
    }

    const REPORT: &str = "mcp__tidewatch__update_progress";

    fn closing(body: &str, ts: i64) -> Entry {
        Entry { end_turn: true, ..text(Role::Assistant, body, ts) }
    }

    #[test]
    fn a_task_notification_is_neither_the_owners_message_nor_a_turn_of_its_own() {
        use tidewatch_core::transcript::{Parser, Source};
        let notice = r#"{"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n<summary>Background command finished</summary>\n</task-notification>"}}"#;
        let mut entries = vec![
            text(Role::User, "write the migration", 1),
            text(Role::Assistant, "Go for the write?", 2),
        ];
        finished_call(&mut entries, "r", REPORT, false, 3);
        entries.push(text(Role::Assistant, "Asked.", 4));
        entries.extend(Parser::new(Source::Claude).feed_line(notice));
        entries.push(text(Role::Assistant, "Short repeat of the question.", 6));
        let rows = rows_of(entries);
        let users = rows.iter().filter(|row| row.kind == Kind::User).count();
        assert_eq!(users, 1, "only the owner's own message");
        let layout = layout(&rows);
        assert_eq!(layout.groups.len(), 1, "the notice starts no turn of the owner's");
        assert!(!layout.groups[0].closed && !layout.awaiting);
        assert_eq!(layout.groups[0].texts.len(), 3);
    }

    #[test]
    fn a_notice_after_a_finished_reply_starts_a_turn_with_its_own_time_and_one_mid_work_does_not() {
        use tidewatch_core::transcript::{Parser, Source};
        let notice = r#"{"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n<summary>Background command finished</summary>\n</task-notification>"}}"#;
        let cases = [
            ("after a closing text", vec![closing("Done.", 2)], 2),
            (
                "after a report call",
                {
                    let mut e = vec![closing("Done.", 2)];
                    finished_call(&mut e, "r", REPORT, false, 3);
                    e
                },
                2,
            ),
            ("after a plain note", vec![text(Role::Assistant, "waiting on the build", 2)], 1),
            (
                "after a real call",
                {
                    let mut e = vec![closing("Done.", 2)];
                    finished_call(&mut e, "b", "Bash", false, 3);
                    e
                },
                1,
            ),
        ];
        for (what, before, groups) in cases {
            let mut entries = vec![text(Role::User, "go", 1)];
            entries.extend(before);
            entries.extend(Parser::new(Source::Claude).feed_line(notice));
            entries.push(text(Role::Assistant, "More.", 50));
            let layout = layout(&rows_of(entries));
            assert_eq!(layout.groups.len(), groups, "{what}");
            let last = layout.groups.last().unwrap();
            assert_eq!(last.ended_ms, Some(50), "{what}");
            if groups == 2 {
                assert!(layout.groups[0].closed && !last.closed, "{what}");
                assert_eq!(last.started_ms, Some(50), "{what}");
            }
        }
    }

    #[test]
    fn the_open_list_flips_per_turn() {
        let mut open = HashSet::new();
        toggle(&mut open, 3);
        assert!(open.contains(&3));
        toggle(&mut open, 5);
        toggle(&mut open, 3);
        assert_eq!(open.into_iter().collect::<Vec<_>>(), [5]);
    }

    fn tool(kind: ToolKind, label: &str, error: bool) -> Tool {
        Tool { kind, label: label.to_owned(), output: String::new(), error, done: true }
    }

    #[test]
    fn the_permission_words_name_the_kind_of_call() {
        assert_eq!(permission_words(ToolKind::Command), "Run a command");
        assert_eq!(permission_words(ToolKind::of("mcp:tool")), "Use a tool");
    }
}
