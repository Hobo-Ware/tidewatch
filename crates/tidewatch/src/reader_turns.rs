//! The Reader's turns: everything the agent did between two of the user's messages, folded into one
//! message with one row of counted chips instead of one line per tool call. Pure, no egui: the
//! grouping of rows, the chip counts and the words and times the view prints.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use jiff::tz::TimeZone;

use crate::job_model::clock_label;
use crate::reader_rows::{Kind, Row, Rows, Tool, ToolKind};
use tidewatch_core::end_block;
use tidewatch_core::prefs::Density;
use tidewatch_core::text::{clip, plural};

/// One chip of the summary row: how many calls of a kind, and how many of them failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chip {
    pub(crate) kind: ToolKind,
    pub(crate) count: usize,
    pub(crate) failed: usize,
}

impl Chip {
    /// `6 commands`, `1 edit`: the count and its noun, failures left out.
    pub(crate) fn counted(&self) -> String {
        format!("{} {}", self.count, noun(self.kind, self.count))
    }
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

/// A turn's timeline cut at its card: what the open fold shows above the card, and what comes
/// after it (the later texts, with the work before each).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Timeline {
    pub(crate) before: Vec<Line>,
    pub(crate) after: Vec<Line>,
}

/// What one beat of a turn's timeline is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// A status text the agent wrote on the way.
    Update,
    /// An older report of the turn, kept beside the card, with its first line.
    Earlier(String),
    /// The report of a finished turn.
    Card,
    /// Text the agent wrote after the card, in the same turn.
    Later,
    /// The newest text of a turn that still runs, in place of a card.
    Live,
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
    /// The `seq` of that row; the key of the turn's height and of its open list.
    pub(crate) key: u64,
    pub(crate) texts: Vec<usize>,
    /// The turn's texts and asides in order. The card is the newest text with an end block, else
    /// the last text the CLI marked as closing the turn, else the texts after the last call that
    /// did real work (calls that only report to Tidewatch do not count). A running turn has no
    /// card: its newest text is the live line.
    pub(crate) beats: Vec<Beat>,
    /// The calls after the last beat.
    pub(crate) trailing: Work,
    /// The texts the bubble shows, as a range of `texts`: the card and what came later, or the
    /// live line.
    shown: Range<usize>,
    /// The status updates, as indices into the Reader's rows.
    updates: Vec<usize>,
    pub(crate) calls: Vec<usize>,
    /// The call the agent is on, or was on last: the newest one without a result, else the newest.
    pub(crate) current: Option<usize>,
    pub(crate) chips: Vec<Chip>,
    pub(crate) started_ms: Option<i64>,
    pub(crate) ended_ms: Option<i64>,
    /// A message of the user came after it, so the turn is over whatever the agent's status says.
    pub(crate) closed: bool,
}

impl Group {
    /// How long the turn took, from its first line to its last.
    pub(crate) fn elapsed_ms(&self) -> Option<i64> {
        Some((self.ended_ms? - self.started_ms?).max(0))
    }

    /// The texts of the card and what came after it, or the live line, in order.
    pub(crate) fn answers(&self) -> &[usize] {
        &self.texts[self.shown.clone()]
    }

    /// The earlier reports, newest first.
    pub(crate) fn earlier(&self) -> impl Iterator<Item = &Beat> {
        self.beats.iter().rev().filter(|beat| matches!(beat.part, Part::Earlier(_)))
    }

    /// The report of a finished turn.
    pub(crate) fn card(&self) -> Option<&Beat> {
        self.beats.iter().find(|beat| beat.part == Part::Card)
    }

    /// The newest text of a turn that still runs.
    pub(crate) fn live(&self) -> Option<&Beat> {
        self.beats.iter().find(|beat| beat.part == Part::Live)
    }

    /// `2 updates · 17 steps`, `1 update`, `3 steps`: what the fold row says; `None` with nothing
    /// to fold.
    pub(crate) fn fold_label(&self) -> Option<String> {
        let steps = (!self.calls.is_empty()).then(|| self.steps_label());
        let parts: Vec<String> = self.notes_label().into_iter().chain(steps).collect();
        (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
    }

    /// The timeline of the turn in row order. The work of a beat that is not drawn (an earlier
    /// report, an aside `in_place` turns down) goes into the next work line. A running turn has no
    /// card, so all of it is above.
    pub(crate) fn timeline(&self, in_place: impl Fn(usize) -> bool) -> Timeline {
        let mut out = Timeline::default();
        let card = self.beats.iter().position(|beat| beat.part == Part::Card);
        let mut carry = (0, Work::default());
        let mut first = 0;
        let flush = |line: &mut Vec<Line>, carry: &mut (usize, Work)| {
            let (at, work) = std::mem::take(carry);
            if work.steps > 0 {
                line.push(Line::Work { first: at, work });
            }
        };
        for (at, beat) in self.beats.iter().enumerate() {
            if carry.1.steps == 0 {
                carry.0 = first;
            }
            carry.1.add(&beat.work);
            first += beat.work.steps;
            let drawn = match &beat.part {
                Part::Update | Part::Later | Part::Card | Part::Live => true,
                Part::Aside => in_place(beat.row),
                Part::Earlier(_) => false,
            };
            if !drawn {
                continue;
            }
            let side =
                if card.is_some_and(|card| at > card) { &mut out.after } else { &mut out.before };
            flush(side, &mut carry);
            if !matches!(beat.part, Part::Card | Part::Live) {
                side.push(Line::Beat(at));
            }
        }
        if carry.1.steps == 0 {
            carry.0 = first;
        }
        carry.1.add(&self.trailing);
        let side = if card.is_some() { &mut out.after } else { &mut out.before };
        flush(side, &mut carry);
        out
    }

    /// The status updates folded under the chip, in order.
    pub(crate) fn notes(&self) -> &[usize] {
        &self.updates
    }

    /// `12 updates`, `1 update`; `None` when the turn has no note to fold.
    pub(crate) fn notes_label(&self) -> Option<String> {
        let count = self.notes().len();
        (count > 0).then(|| format!("{count} {}", if count == 1 { "update" } else { "updates" }))
    }

    /// `18 steps`, `1 step`: what the toggle chip says.
    pub(crate) fn steps_label(&self) -> String {
        let steps = self.calls.len();
        format!("{steps} {}", if steps == 1 { "step" } else { "steps" })
    }

    /// `5 commands · 2 edits · 3 reads`: the kinds of call in the turn, in the chip order.
    pub(crate) fn summary(&self) -> String {
        let parts: Vec<String> = self.chips.iter().map(Chip::counted).collect();
        parts.join(" \u{b7} ")
    }

    pub(crate) fn failed(&self) -> usize {
        self.chips.iter().map(|chip| chip.failed).sum()
    }

    fn count(&self, kind: ToolKind) -> usize {
        self.chips.iter().find(|chip| chip.kind == kind).map_or(0, |chip| chip.count)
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
}

#[cfg(test)]
impl Group {
    pub(crate) fn update_count(&self) -> usize {
        self.updates.len()
    }

    pub(crate) fn step_count(&self) -> usize {
        self.calls.len()
    }

    /// How many pages the old pager had: the earlier reports and the shown texts.
    pub(crate) fn page_count(&self) -> usize {
        self.earlier().count() + usize::from(!self.shown.is_empty())
    }

    /// The texts `back` pages before the newest: the shown texts, then each earlier report, newest
    /// first; the oldest past the start.
    pub(crate) fn page(&self, back: usize) -> &[usize] {
        let Some(last) = self.page_count().checked_sub(1) else { return &[] };
        match back.min(last) {
            0 => self.answers(),
            back => {
                self.earlier().nth(back - 1).map_or(&[], |beat| std::slice::from_ref(&beat.row))
            }
        }
    }

    /// `2 of 3` for the reply `back` pages before the newest; `None` with one reply or none.
    pub(crate) fn page_label(&self, back: usize) -> Option<String> {
        let count = self.page_count();
        (count > 1).then(|| format!("{} of {count}", count - back.min(count - 1)))
    }
}

/// Whether a turn's fold is open: what the owner set for it, else the density's default (closed
/// for Answers and while the turn runs).
pub(crate) fn fold_open(folds: &HashMap<u64, bool>, density: Density, group: &Group) -> bool {
    folds.get(&group.key).copied().unwrap_or(density != Density::Answers && group.live().is_none())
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
/// question inside it stays a row of its own. A notice right after a reply with an end block (a
/// background task finished, a wakeup) ends the turn, so what the agent does next gets its own time.
pub(crate) fn layout_while(rows: &Rows, run: Run) -> Layout {
    let mut out = Layout { slots: Vec::with_capacity(rows.len()), ..Layout::default() };
    let mut open: Option<usize> = None;
    let mut last_boundary = false;
    let mut worked = false;
    let mut reported = false;
    let mut marks: Vec<Vec<Mark>> = Vec::new();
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
                        shown: 0..0,
                        updates: Vec::new(),
                        calls: Vec::new(),
                        current: None,
                        chips: Vec::new(),
                        started_ms: at,
                        ended_ms: at,
                        closed: false,
                    });
                    worked = false;
                    reported = false;
                    edited.clear();
                    marks.push(Vec::new());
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
                    worked |= !tool.reports();
                    reported |= tool.reports();
                    add_call(group, index, tool, &mut edited);
                } else {
                    let has_block = end_block::parse(&row.text).is_some();
                    let between = match (std::mem::take(&mut worked), std::mem::take(&mut reported))
                    {
                        (true, _) => Between::Work,
                        (false, true) => Between::Report,
                        (false, false) => Between::Nothing,
                    };
                    replied = has_block;
                    marks[at_group].push(Mark {
                        beat: group.beats.len(),
                        between,
                        has_block,
                        end_turn: row.end_turn,
                    });
                    add_beat(group, index, at, &mut edited);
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
                    add_beat(&mut out.groups[group], index, at, &mut edited);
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
    let newest = out.groups.len().checked_sub(1);
    for (at, (group, marks)) in out.groups.iter_mut().zip(&marks).enumerate() {
        sort_texts(group, marks, &list, live && Some(at) == newest);
    }
    out
}

/// What `layout` knows of one text of a turn.
#[derive(Clone, Copy)]
struct Mark {
    /// Where the text sits in the turn's beats.
    beat: usize,
    between: Between,
    has_block: bool,
    end_turn: bool,
}

/// What came between a text and the text before it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Between {
    Nothing,
    /// Only calls that report to Tidewatch.
    Report,
    /// At least one call that did real work.
    Work,
}

fn add_beat(group: &mut Group, row: usize, at: Option<i64>, edited: &mut Vec<&str>) {
    let work = std::mem::take(&mut group.trailing);
    group.beats.push(Beat { row, at, part: Part::Aside, work });
    edited.clear();
}

/// Gives each text of a turn its part: the card (or the live line while the turn runs), what came
/// later, the earlier reports and the updates.
fn sort_texts(group: &mut Group, marks: &[Mark], list: &[&Row], live: bool) {
    let Some(last) = marks.len().checked_sub(1) else { return };
    let (card, after) = if live {
        (last, Part::Later)
    } else if let Some(at) = marks.iter().rposition(|mark| mark.has_block || mark.end_turn) {
        let block = marks.iter().rposition(|mark| mark.has_block);
        (block.map_or(at, |block| answer_start(marks, block)), Part::Later)
    } else {
        (marks.iter().rposition(|mark| mark.between == Between::Work).unwrap_or(0), Part::Card)
    };
    let block =
        if live { card } else { marks.iter().rposition(|mark| mark.has_block).unwrap_or(card) };
    for (at, mark) in marks.iter().enumerate() {
        let row = group.texts[at];
        let part = if at == card && live {
            Part::Live
        } else if (card..=block).contains(&at) {
            Part::Card
        } else if at > card {
            after.clone()
        } else if mark.has_block {
            Part::Earlier(first_line(&list[row].text).to_owned())
        } else {
            group.updates.push(row);
            Part::Update
        };
        group.beats[mark.beat].part = part;
    }
    group.shown = card..marks.len();
}

/// Where the answer ending in the end block at `block` starts: the text right before it when only
/// a report call stands between them, as when the agent answers, saves its progress report, then
/// closes with the block.
fn answer_start(marks: &[Mark], block: usize) -> usize {
    let Some(before) = block.checked_sub(1) else { return block };
    let joined = marks[block].between == Between::Report && !marks[before].has_block;
    if joined { before } else { block }
}

/// The first line of a text that has words on it, trimmed.
fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default()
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
        assert_eq!(group.failed(), 1);
        assert_eq!(group.summary(), "2 commands \u{b7} 1 read");
        assert_eq!(group.steps_label(), "3 steps");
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
    fn the_chip_words_follow_the_count() {
        let chip = |kind, count, failed| Chip { kind, count, failed }.counted();
        let cases = [
            (chip(ToolKind::Command, 6, 0), "6 commands"),
            (chip(ToolKind::Command, 1, 0), "1 command"),
            (chip(ToolKind::Edit, 2, 0), "2 edits"),
            (chip(ToolKind::Read, 3, 0), "3 reads"),
            (chip(ToolKind::Search, 2, 0), "2 searches"),
            (chip(ToolKind::Search, 1, 0), "1 search"),
            (chip(ToolKind::Agent, 1, 0), "1 agent"),
            (chip(ToolKind::Other, 2, 0), "2 other tools"),
        ];
        for (got, want) in cases {
            assert_eq!(got, want);
        }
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
        entries.push(text(Role::Assistant, BLOCK, 6_000));
        finished_call(&mut entries, "d", "Read", false, 7_000);
        entries.push(text(Role::Assistant, "Pushed.", 8_000));
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        (rows, group)
    }

    #[test]
    fn the_timeline_puts_updates_and_work_above_the_card_and_later_texts_below_it() {
        let (_, group) = timeline_turn();
        let timeline = group.timeline(|_| true);
        let shape: Vec<String> = timeline
            .before
            .iter()
            .chain(&timeline.after)
            .map(|line| match line {
                Line::Work { work, .. } => {
                    format!("work {} {} {}", work.steps, work.commands, work.edits)
                }
                Line::Beat(at) => format!("beat {:?}", group.beats[*at].part),
            })
            .collect();
        assert_eq!(shape, ["work 1 1 0", "beat Update", "work 2 1 1", "work 1 0 0", "beat Later"]);
        assert_eq!(timeline.before.len(), 3);
        let Line::Work { first, work } = &timeline.before[2] else { panic!("{timeline:?}") };
        assert_eq!((*first, work.steps, work.commands, work.edits), (1, 2, 1, 1));
    }

    #[test]
    fn the_fold_follows_the_density_until_the_owner_sets_it_and_stays_shut_while_live() {
        let (_, group) = timeline_turn();
        let mut folds = HashMap::new();
        assert!(!fold_open(&folds, Density::Answers, &group));
        assert!(fold_open(&folds, Density::Updates, &group));
        assert!(fold_open(&folds, Density::Everything, &group));
        folds.insert(group.key, false);
        assert!(!fold_open(&folds, Density::Everything, &group));
        let mut entries =
            vec![text(Role::User, "go", 1_000), text(Role::Assistant, "Tests pass.", 2_000)];
        entries.push(call("a", "Bash", "x", 3_000));
        let rows = rows_of(entries);
        let live = layout_while(&rows, Run::Working).groups[0].clone();
        assert!(live.live().is_some());
        assert!(!fold_open(&HashMap::new(), Density::Everything, &live));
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
    fn the_fold_row_counts_the_updates_and_the_steps() {
        let (_, group) = timeline_turn();
        assert_eq!(group.fold_label().as_deref(), Some("1 update \u{b7} 4 steps"));
        let rows = rows_of(vec![text(Role::User, "go", 1), text(Role::Assistant, "Hi.", 2)]);
        assert_eq!(layout(&rows).groups[0].fold_label(), None);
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

    fn texts_turn(notes: usize, running: bool) -> (Rows, Group) {
        let mut entries = vec![text(Role::User, "go", 1)];
        for n in 0..notes {
            entries.push(text(Role::Assistant, &format!("note {n}"), 2 + n as i64));
            finished_call(&mut entries, &format!("c{n}"), "Bash", false, 2 + n as i64);
        }
        entries.push(text(Role::Assistant, "# Answer", 90));
        if !running {
            entries.push(text(Role::User, "thanks", 99));
        }
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        (rows, group)
    }

    #[test]
    fn a_turn_shows_its_last_text_and_folds_the_rest_whether_it_is_finished_or_running() {
        let cases = [
            (0, false, None, None),
            (0, true, None, None),
            (1, false, Some("1 update"), Some(1)),
            (1, true, Some("1 update"), Some(1)),
            (12, false, Some("12 updates"), Some(12)),
            (12, true, Some("12 updates"), Some(12)),
        ];
        for (notes, running, label, folded) in cases {
            let (rows, group) = texts_turn(notes, running);
            assert_eq!(group.closed, !running, "{notes} notes");
            assert_eq!(group.texts.len(), notes + 1, "{notes} notes");
            let list: Vec<&Row> = rows.iter().collect();
            assert_eq!(group.answers().len(), 1, "{notes} notes");
            assert_eq!(list[group.answers()[0]].text, "# Answer", "{notes} notes");
            assert_eq!(group.notes_label().as_deref(), label, "{notes} notes");
            assert_eq!(Some(group.notes().len()).filter(|n| *n > 0), folded, "{notes} notes");
            let order: Vec<&str> = group.notes().iter().map(|i| list[*i].text.as_str()).collect();
            let want: Vec<String> = (0..notes).map(|n| format!("note {n}")).collect();
            assert_eq!(order, want);
        }
    }

    #[test]
    fn a_turn_with_one_text_has_nothing_to_fold_and_one_with_none_has_no_answer() {
        let (_, group) = texts_turn(0, false);
        assert_eq!(
            (group.answers(), group.notes().len(), group.notes_label()),
            (&[1][..], 0, None)
        );
        let mut entries = vec![text(Role::User, "go", 1)];
        finished_call(&mut entries, "a", "Bash", false, 2);
        let layout = layout(&rows_of(entries));
        let group = &layout.groups[0];
        assert_eq!((group.answers(), group.notes().len(), group.notes_label()), (&[][..], 0, None));
    }

    fn said(steps: &[(&str, &str)], finished: bool) -> (Vec<String>, Vec<String>) {
        let mut entries = vec![text(Role::User, "go", 1)];
        for (n, (kind, what)) in steps.iter().enumerate() {
            let at = 2 + n as i64;
            match *kind {
                "text" => entries.push(text(Role::Assistant, what, at)),
                _ => finished_call(&mut entries, &format!("c{n}"), what, false, at),
            }
        }
        if finished {
            entries.push(text(Role::User, "thanks", 99));
        }
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        let list: Vec<&Row> = rows.iter().collect();
        let words = |indices: &[usize]| indices.iter().map(|i| list[*i].text.clone()).collect();
        (words(group.answers()), words(group.notes()))
    }

    const REPORT: &str = "mcp__tidewatch__update_progress";
    const BLOCK: &str =
        "Why.\n\n**Done**\n- checked\n\n**Needs you**\n- add it\n\n**Next**\n- run 15";
    const NOTHING_NEW: &str =
        "**Done**\n- Nothing new\n\n**Needs you**\n- nothing\n\n**Next**\n- wait";
    const BLOCK_TWO: &str = "**Done**\n- more\n\n**Needs you**\n- nothing\n\n**Next**\n- wait";

    #[test]
    fn only_a_real_work_call_turns_the_text_before_it_into_a_folded_note() {
        type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, Vec<&'a str>, Vec<&'a str>);
        let cases: [Case<'_>; 13] = [
            (
                "answer with end block, report, short reply with end block",
                vec![("text", BLOCK), ("call", REPORT), ("text", BLOCK_TWO)],
                vec![BLOCK_TWO],
                vec![],
            ),
            (
                "answer with end block, edit, short reply",
                vec![("text", BLOCK), ("call", "Edit"), ("text", "short reply")],
                vec![BLOCK, "short reply"],
                vec![],
            ),
            (
                "note, bash, answer with end block, edit, reply, bash, reply",
                vec![
                    ("text", "note"),
                    ("call", "Bash"),
                    ("text", BLOCK),
                    ("call", "Edit"),
                    ("text", "reply"),
                    ("call", "Bash"),
                    ("text", "last"),
                ],
                vec![BLOCK, "reply", "last"],
                vec!["note"],
            ),
            (
                "first end block, bash, second end block",
                vec![("text", BLOCK), ("call", "Bash"), ("text", BLOCK_TWO)],
                vec![BLOCK_TWO],
                vec![],
            ),
            (
                "answer, report, done block",
                vec![("text", "answer"), ("call", REPORT), ("text", "Done block")],
                vec!["answer", "Done block"],
                vec![],
            ),
            (
                "answer, bash, done block",
                vec![("text", "answer"), ("call", "Bash"), ("text", "Done block")],
                vec!["Done block"],
                vec!["answer"],
            ),
            (
                "answer, report only",
                vec![("text", "answer"), ("call", REPORT)],
                vec!["answer"],
                vec![],
            ),
            (
                "note, bash, answer, report, done block",
                vec![
                    ("text", "note"),
                    ("call", "Bash"),
                    ("text", "answer"),
                    ("call", REPORT),
                    ("text", "Done block"),
                ],
                vec!["answer", "Done block"],
                vec!["note"],
            ),
            (
                "answer, report, bash, done block",
                vec![
                    ("text", "answer"),
                    ("call", REPORT),
                    ("call", "Bash"),
                    ("text", "Done block"),
                ],
                vec!["Done block"],
                vec!["answer"],
            ),
            (
                "answer, two reports, done block",
                vec![
                    ("text", "answer"),
                    ("call", REPORT),
                    ("call", "mcp__tidewatch__get_progress"),
                    ("text", "Done block"),
                ],
                vec!["answer", "Done block"],
                vec![],
            ),
            (
                "answer, other mcp server, done block",
                vec![
                    ("text", "answer"),
                    ("call", "mcp__other__update_progress"),
                    ("text", "Done block"),
                ],
                vec!["Done block"],
                vec!["answer"],
            ),
            (
                "answer, ask_user, done block",
                vec![
                    ("text", "answer"),
                    ("call", "mcp__tidewatch__ask_user"),
                    ("text", "Done block"),
                ],
                vec!["Done block"],
                vec!["answer"],
            ),
            (
                "report first, then one answer",
                vec![("call", REPORT), ("text", "answer")],
                vec!["answer"],
                vec![],
            ),
        ];
        for (what, steps, answers, notes) in cases {
            for finished in [false, true] {
                let (got_answers, got_notes) = said(&steps, finished);
                assert_eq!(got_answers, answers, "{what}, finished {finished}");
                assert_eq!(got_notes, notes, "{what}, finished {finished}");
            }
        }
    }

    fn paged(steps: &[(&str, &str)]) -> (Vec<Vec<String>>, Vec<String>, Option<String>) {
        let mut entries = vec![text(Role::User, "go", 1)];
        for (n, (kind, what)) in steps.iter().enumerate() {
            let at = 2 + n as i64;
            match *kind {
                "text" => entries.push(text(Role::Assistant, what, at)),
                _ => finished_call(&mut entries, &format!("c{n}"), what, false, at),
            }
        }
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        let list: Vec<&Row> = rows.iter().collect();
        let words = |indices: &[usize]| -> Vec<String> {
            indices.iter().map(|i| list[*i].text.clone()).collect()
        };
        let pages = (0..group.page_count()).rev().map(|back| words(group.page(back))).collect();
        (pages, words(group.notes()), group.page_label(0))
    }

    #[test]
    fn a_text_with_an_end_block_is_a_reply_that_never_folds_and_the_rest_are_updates() {
        type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, Vec<Vec<&'a str>>, Vec<&'a str>);
        let cases: [Case<'_>; 6] = [
            ("one reply", vec![("text", BLOCK)], vec![vec![BLOCK]], vec![]),
            (
                "an update, then a reply",
                vec![("text", "reading"), ("call", "Bash"), ("text", BLOCK)],
                vec![vec![BLOCK]],
                vec!["reading"],
            ),
            (
                "three replies, the newest short",
                vec![
                    ("text", BLOCK),
                    ("call", "Bash"),
                    ("text", BLOCK_TWO),
                    ("call", "Edit"),
                    ("text", NOTHING_NEW),
                ],
                vec![vec![BLOCK], vec![BLOCK_TWO], vec![NOTHING_NEW]],
                vec![],
            ),
            (
                "reply, report call, reply",
                vec![("text", BLOCK), ("call", REPORT), ("text", BLOCK_TWO)],
                vec![vec![BLOCK], vec![BLOCK_TWO]],
                vec![],
            ),
            (
                "updates between two replies fold, the replies page",
                vec![
                    ("text", BLOCK),
                    ("call", "Bash"),
                    ("text", "still checking"),
                    ("call", "Bash"),
                    ("text", BLOCK_TWO),
                ],
                vec![vec![BLOCK], vec![BLOCK_TWO]],
                vec!["still checking"],
            ),
            (
                "the answer before a report call joins the end block, earlier text is an update",
                vec![
                    ("text", "Go?"),
                    ("call", "Bash"),
                    ("text", "a or b?"),
                    ("call", REPORT),
                    ("text", BLOCK),
                ],
                vec![vec!["a or b?", BLOCK]],
                vec!["Go?"],
            ),
        ];
        for (what, steps, want_pages, want_notes) in cases {
            let (pages, notes, label) = paged(&steps);
            assert_eq!(pages, want_pages, "{what}");
            assert_eq!(notes, want_notes, "{what}");
            let count = want_pages.len();
            assert_eq!(label, (count > 1).then(|| format!("{count} of {count}")), "{what}");
        }
    }

    #[test]
    fn golden_c2_a_short_report_after_a_report_call_keeps_the_full_one_as_an_earlier_page() {
        let (pages, notes, label) =
            paged(&[("text", BLOCK), ("call", REPORT), ("text", NOTHING_NEW)]);
        assert_eq!(pages, [vec![BLOCK.to_owned()], vec![NOTHING_NEW.to_owned()]]);
        assert_eq!((notes, label.as_deref()), (Vec::<String>::new(), Some("2 of 2")));
    }

    #[test]
    fn golden_c1_a_lead_in_right_before_the_report_is_an_update_not_part_of_the_card() {
        let (pages, notes, _) = paged(&[("text", "Let me write it up."), ("text", BLOCK)]);
        assert_eq!(pages, [vec![BLOCK.to_owned()]]);
        assert_eq!(notes, ["Let me write it up."]);
    }

    #[test]
    fn golden_the_answer_saved_then_closed_with_a_bare_block_is_the_card_not_an_update() {
        let answer =
            "There's no admin way to do this today.\n\n## What I'd build\n\n1. A Recut button";
        let mut entries = vec![text(Role::User, "can I retry it?", 1)];
        entries.push(text(Role::Assistant, answer, 2));
        finished_call(&mut entries, "r", REPORT, false, 3);
        entries.push(closing(NOTHING_NEW, 4));
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        assert_eq!(
            parts(&rows, &group),
            part_list(&[(answer, Part::Card), (NOTHING_NEW, Part::Card)])
        );
        assert_eq!((group.notes_label(), group.fold_label()), (None, Some("1 step".to_owned())));
    }

    #[test]
    fn real_work_between_the_answer_and_the_block_still_folds_the_answer() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "Checking.", 2)];
        finished_call(&mut entries, "b", "Bash", false, 3);
        finished_call(&mut entries, "r", REPORT, false, 4);
        entries.push(text(Role::Assistant, NOTHING_NEW, 5));
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        assert_eq!(
            parts(&rows, &group),
            part_list(&[("Checking.", Part::Update), (NOTHING_NEW, Part::Card)])
        );
    }

    fn closing(body: &str, ts: i64) -> Entry {
        Entry { end_turn: true, ..text(Role::Assistant, body, ts) }
    }

    fn parts(rows: &Rows, group: &Group) -> Vec<(String, Part)> {
        let list: Vec<&Row> = rows.iter().collect();
        group.beats.iter().map(|beat| (list[beat.row].text.clone(), beat.part.clone())).collect()
    }

    fn part_list(want: &[(&str, Part)]) -> Vec<(String, Part)> {
        want.iter().map(|(said, part)| ((*said).to_owned(), part.clone())).collect()
    }

    #[test]
    fn golden_c1_the_card_holds_only_the_report_and_text_after_it_is_later_with_its_own_time() {
        let mut after_work = vec![text(Role::User, "go", 1), text(Role::Assistant, BLOCK, 2)];
        finished_call(&mut after_work, "b", "Bash", false, 3);
        after_work.push(text(Role::Assistant, "CI is green, merging.", 4));
        let right_after = vec![
            text(Role::User, "go", 1),
            text(Role::Assistant, BLOCK, 2),
            text(Role::Assistant, "CI is green, merging.", 4),
        ];
        for (what, entries) in [("case 1", after_work), ("case 2", right_after)] {
            let rows = rows_of(entries);
            let group = layout(&rows).groups[0].clone();
            assert_eq!(
                parts(&rows, &group),
                part_list(&[(BLOCK, Part::Card), ("CI is green, merging.", Part::Later)]),
                "{what}"
            );
            let later: Vec<Option<i64>> = group
                .beats
                .iter()
                .filter(|beat| beat.part == Part::Later)
                .map(|beat| beat.at)
                .collect();
            assert_eq!(later, [Some(4)], "{what}");
            assert_eq!(group.notes_label(), None, "{what}");
        }
    }

    #[test]
    fn golden_c2_an_earlier_report_is_kept_with_its_time_and_first_line_beside_a_short_card() {
        for between in ["Bash", REPORT] {
            let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, BLOCK, 2)];
            finished_call(&mut entries, "b", between, false, 3);
            entries.push(text(Role::Assistant, NOTHING_NEW, 4));
            let rows = rows_of(entries);
            let group = layout(&rows).groups[0].clone();
            assert_eq!(
                parts(&rows, &group),
                part_list(&[(BLOCK, Part::Earlier("Why.".to_owned())), (NOTHING_NEW, Part::Card)]),
                "{between}"
            );
            assert_eq!(group.beats[0].at, Some(2), "{between}");
            assert_eq!(group.page_label(0).as_deref(), Some("2 of 2"), "{between}");
        }
    }

    #[test]
    fn golden_c3_with_no_end_block_the_card_is_the_last_text_claude_marked_end_turn() {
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
        let group = layout(&rows).groups[0].clone();
        assert_eq!(
            parts(&rows, &group),
            part_list(&[
                ("Here is the full answer.", Part::Update),
                ("Saving the report.", Part::Update),
                ("Report saved.", Part::Card),
            ])
        );
        let mut lead_in =
            vec![text(Role::User, "go", 1), text(Role::Assistant, "Let me write it up.", 2)];
        finished_call(&mut lead_in, "r", REPORT, false, 3);
        lead_in.push(closing("Final answer.", 4));
        let (rows, group) = {
            let rows = rows_of(lead_in);
            let group = layout(&rows).groups[0].clone();
            (rows, group)
        };
        let list: Vec<&Row> = rows.iter().collect();
        let shown: Vec<&str> = group.answers().iter().map(|i| list[*i].text.as_str()).collect();
        assert_eq!(shown, ["Final answer."]);
        assert_eq!(
            group.notes().iter().map(|i| list[*i].text.as_str()).collect::<Vec<_>>(),
            ["Let me write it up."]
        );
    }

    #[test]
    fn golden_c4_the_timeline_keeps_each_update_s_time_the_work_between_and_asides_in_place() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "Reading.", 2)];
        finished_call(&mut entries, "b1", "Bash", false, 3);
        finished_call(&mut entries, "b2", "Bash", false, 3);
        entries.push(call("e1", "Edit", "src/a.rs", 3));
        entries.push(done("e1", "Edit", false, 3));
        entries.push(call("e2", "Edit", "src/a.rs", 3));
        entries.push(done("e2", "Edit", false, 3));
        entries.push(call("e3", "Edit", "src/b.rs", 3));
        entries.push(done("e3", "Edit", false, 3));
        entries.push(text(Role::System, "API error, retrying", 4));
        entries.push(text(Role::Assistant, "Found it.", 5));
        finished_call(&mut entries, "r", "Read", false, 6);
        entries.push(text(Role::Assistant, BLOCK, 7));
        entries.push(text(Role::User, "thanks", 9));
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        assert_eq!(
            parts(&rows, &group),
            part_list(&[
                ("Reading.", Part::Update),
                ("API error, retrying", Part::Aside),
                ("Found it.", Part::Update),
                (BLOCK, Part::Card),
            ])
        );
        let times: Vec<Option<i64>> = group.beats.iter().map(|beat| beat.at).collect();
        assert_eq!(times, [Some(2), Some(4), Some(5), Some(7)]);
        let work: Vec<(usize, usize, usize)> = group
            .beats
            .iter()
            .map(|beat| (beat.work.steps, beat.work.commands, beat.work.files_edited))
            .collect();
        assert_eq!(work, [(0, 0, 0), (5, 2, 2), (0, 0, 0), (1, 0, 0)]);
        assert_eq!(group.trailing, Work::default());
    }

    #[test]
    fn golden_c5_a_turn_counts_its_updates_steps_and_how_long_it_took() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "Reading.", 2_000)];
        for n in 0..16 {
            finished_call(&mut entries, &format!("b{n}"), "Bash", false, 30_000);
        }
        entries.push(text(Role::Assistant, "Tests pass.", 60_000));
        finished_call(&mut entries, "e", "Edit", false, 100_000);
        entries.push(text(Role::Assistant, BLOCK, 132_000));
        let group = layout(&rows_of(entries)).groups[0].clone();
        assert_eq!((group.update_count(), group.step_count()), (2, 17));
        assert_eq!(group.elapsed_ms().map(duration_label).as_deref(), Some("2m 10s"));
    }

    #[test]
    fn golden_c6_a_running_turn_has_no_card_and_shows_its_newest_text_as_the_live_line() {
        let base = || {
            let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "Looking.", 2)];
            finished_call(&mut entries, "b", "Bash", false, 3);
            entries.push(text(Role::Assistant, BLOCK, 4));
            finished_call(&mut entries, "r", REPORT, false, 5);
            entries
        };
        let rows = rows_of(base());
        let running = layout_while(&rows, Run::Working).groups[0].clone();
        assert_eq!(
            parts(&rows, &running),
            part_list(&[("Looking.", Part::Update), (BLOCK, Part::Live)])
        );
        let list: Vec<&Row> = rows.iter().collect();
        assert_eq!(list[running.page(0)[0]].text, BLOCK);
        let idle = layout_while(&rows, Run::Idle).groups[0].clone();
        assert_eq!(idle.beats[1].part, Part::Card);
        let mut closed = base();
        closed.push(text(Role::User, "thanks", 9));
        let mut ended = base();
        ended.push(closing("All set.", 6));
        for (what, entries) in [("closed by the owner", closed), ("ended by the CLI", ended)] {
            let rows = rows_of(entries);
            let group = layout_while(&rows, Run::Working).groups[0].clone();
            assert!(group.beats.iter().all(|beat| beat.part != Part::Live), "{what}");
            assert!(group.beats.iter().any(|beat| beat.part == Part::Card), "{what}");
        }
    }

    #[test]
    fn paging_back_stops_at_the_oldest_reply_and_labels_where_it_is() {
        let steps = [
            ("text", BLOCK),
            ("call", "Bash"),
            ("text", BLOCK_TWO),
            ("call", "Bash"),
            ("text", NOTHING_NEW),
        ];
        let mut entries = vec![text(Role::User, "go", 1)];
        for (n, (kind, what)) in steps.iter().enumerate() {
            match *kind {
                "text" => entries.push(text(Role::Assistant, what, 2 + n as i64)),
                _ => finished_call(&mut entries, &format!("c{n}"), what, false, 2 + n as i64),
            }
        }
        let rows = rows_of(entries);
        let group = layout(&rows).groups[0].clone();
        let labels: Vec<_> = (0..5).map(|back| group.page_label(back)).collect();
        let want = ["3 of 3", "2 of 3", "1 of 3", "1 of 3", "1 of 3"];
        assert_eq!(labels, want.map(|label| Some(label.to_owned())));
        assert_eq!(group.page(9), group.page(2));
    }

    #[test]
    fn a_question_before_the_report_call_shows_with_the_done_block_as_one_answer() {
        let mut entries = vec![
            text(Role::User, "write the migration", 1),
            text(Role::Assistant, "Go for the write?\n\na) now\nb) tonight\nc) never", 2),
        ];
        finished_call(&mut entries, "r", REPORT, false, 3);
        entries.push(text(Role::Assistant, NOTHING_NEW, 4));
        entries.push(text(Role::User, "Run", 5));
        let rows = rows_of(entries);
        let layout = layout(&rows);
        let group = &layout.groups[0];
        let list: Vec<&Row> = rows.iter().collect();
        let shown: Vec<&str> = group.answers().iter().map(|i| list[*i].text.as_str()).collect();
        assert!(shown[0].starts_with("Go for the write?") && shown[1] == NOTHING_NEW);
        assert_eq!((shown.len(), group.notes().len(), group.notes_label()), (2, 0, None));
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
        entries.push(text(Role::Assistant, "**Done**\n- asked", 4));
        entries.extend(Parser::new(Source::Claude).feed_line(notice));
        entries.push(text(Role::Assistant, "Short repeat of the question.", 6));
        let rows = rows_of(entries);
        let users = rows.iter().filter(|row| row.kind == Kind::User).count();
        assert_eq!(users, 1, "only the owner's own message");
        let layout = layout(&rows);
        assert_eq!(layout.groups.len(), 1, "the notice starts no turn of the owner's");
        assert!(!layout.groups[0].closed && !layout.awaiting);
        assert_eq!(layout.groups[0].answers().len(), 3);
    }

    #[test]
    fn a_notice_after_a_finished_reply_starts_a_turn_with_its_own_time_and_one_mid_work_does_not() {
        use tidewatch_core::transcript::{Parser, Source};
        let notice = r#"{"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n<summary>Background command finished</summary>\n</task-notification>"}}"#;
        let cases = [
            ("after an end block", vec![text(Role::Assistant, BLOCK, 2)], 2),
            (
                "after a report call",
                {
                    let mut e = vec![text(Role::Assistant, BLOCK, 2)];
                    finished_call(&mut e, "r", REPORT, false, 3);
                    e
                },
                2,
            ),
            ("after a plain note", vec![text(Role::Assistant, "waiting on the build", 2)], 1),
            (
                "after a real call",
                {
                    let mut e = vec![text(Role::Assistant, BLOCK, 2)];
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
            entries.push(text(Role::Assistant, BLOCK_TWO, 50));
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
    fn a_report_call_counts_in_the_chips_though_it_does_not_split_the_answer() {
        let mut entries = vec![text(Role::User, "go", 1), text(Role::Assistant, "answer", 2)];
        finished_call(&mut entries, "a", REPORT, false, 3);
        entries.push(text(Role::Assistant, "Done block", 4));
        let layout = layout(&rows_of(entries));
        let group = &layout.groups[0];
        assert_eq!(chips(group), [(ToolKind::Other, 1, 0)]);
        assert_eq!(group.steps_label(), "1 step");
        assert_eq!(group.notes_label(), None);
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
