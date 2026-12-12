//! The tool calls an agent has open, as its hooks report them, and the notice for one that has run
//! for long (pure): ten minutes in, then every half hour. It only tells: nothing here stops a call
//! or sends anything.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::Value;
use stdusk_core::terminal::GridSnap;
use tidewatch_core::text::{clip, plural, squash};

const FIRST_SECS: f64 = 600.0;
const AGAIN_SECS: f64 = 1800.0;
const LOOK_EVERY_SECS: f64 = 10.0;
const MAX_WHAT: usize = 60;
const SPINNERS: [char; 6] = ['\u{b7}', '\u{2722}', '\u{2733}', '\u{2736}', '\u{273b}', '\u{273d}'];
const CALL_DOT: char = '\u{23fa}';
const KEY_HINT: &str = "(ctrl+b ";

#[derive(Clone, Debug, PartialEq)]
struct Step {
    call: String,
    key: String,
    since: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Seen {
    screen: Screen,
    looked_at: f64,
    changed_at: f64,
}

/// What the part of the screen above the spinner showed: the calls and their output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Screen {
    size: (usize, usize),
    text: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Steps {
    open: Vec<Step>,
    seen: Option<Seen>,
    put_away: Option<(String, f64)>,
}

/// A call that has run for long.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LongStep {
    pub(crate) what: String,
    /// One word of it, for a narrow place.
    pub(crate) short: String,
    pub(crate) is_command: bool,
    pub(crate) ran_secs: f64,
    /// How long its output has not changed, when the screen could be read.
    pub(crate) silent_secs: Option<f64>,
    /// The row with the buttons shows, until the owner acts on it.
    pub(crate) row: bool,
}

impl Steps {
    pub(crate) fn began(&mut self, key: &str, id: Option<&str>, now: f64) {
        let call = id.unwrap_or(key).to_owned();
        if self.open.is_empty() {
            self.seen = None;
        }
        self.open.push(Step { call, key: key.to_owned(), since: now });
    }

    pub(crate) fn ended(&mut self, key: &str, id: Option<&str>) {
        let call = id.unwrap_or(key);
        if let Some(at) = self.open.iter().position(|step| step.call == call) {
            self.open.remove(at);
        }
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// The owner allowed the call `key`: the time it waited for that does not count.
    pub(crate) fn allowed(&mut self, key: &str, now: f64) {
        for step in self.open.iter_mut().filter(|step| step.key == key) {
            step.since = now;
        }
    }

    pub(crate) fn wants_a_look(&self, now: f64) -> bool {
        !self.open.is_empty()
            && self.seen.as_ref().is_none_or(|seen| now - seen.looked_at >= LOOK_EVERY_SECS)
    }

    pub(crate) fn looked(&mut self, screen: Screen, now: f64) {
        let changed_at = match &self.seen {
            None => now,
            Some(seen) if seen.screen.size == screen.size && seen.screen != screen => now,
            Some(seen) => seen.changed_at,
        };
        self.seen = Some(Seen { screen, looked_at: now, changed_at });
    }

    fn oldest(&self) -> Option<&Step> {
        self.open.iter().min_by(|a, b| a.since.total_cmp(&b.since))
    }

    pub(crate) fn long(&self, now: f64) -> Option<LongStep> {
        let step = self.oldest().filter(|step| now >= step.since + FIRST_SECS)?;
        let (what, short, is_command) = words(&step.key);
        let hidden =
            self.put_away.as_ref().is_some_and(|(call, until)| *call == step.call && now < *until);
        Some(LongStep {
            what,
            short,
            is_command,
            ran_secs: now - step.since,
            silent_secs: self.seen.as_ref().map(|seen| now - seen.changed_at.max(step.since)),
            row: !hidden,
        })
    }

    /// The owner acted on the row: it stays away until the notice is due again.
    pub(crate) fn put_away(&mut self, now: f64) {
        let until = self.oldest().map(|step| (step.call.clone(), next_mark(step.since, now)));
        self.put_away = until;
    }

    /// When the notice next shows by itself.
    pub(crate) fn next_due(&self, now: f64) -> Option<f64> {
        self.oldest().map(|step| next_mark(step.since, now))
    }
}

fn next_mark(since: f64, now: f64) -> f64 {
    let first = since + FIRST_SECS;
    if now < first {
        return first;
    }
    first + (((now - first) / AGAIN_SECS).floor() + 1.0) * AGAIN_SECS
}

/// What the call of a hook's tool key (`tool`, a line break, then the command or its input) is
/// called on screen: in full, in a word, and whether it is a shell command.
fn words(key: &str) -> (String, String, bool) {
    let (tool, call) = key.split_once('\n').unwrap_or((key, ""));
    let input: Option<Value> = serde_json::from_str(call)
        .ok()
        .filter(|input: &Value| input.is_object() || input.is_null());
    if input.is_none() && !call.trim().is_empty() {
        let command = squash(call);
        let command = past_the_folder(&command);
        let program = command
            .split(' ')
            .find(|word| !word.contains('=') && *word != "sudo")
            .unwrap_or(command);
        let program = program.rsplit('/').next().unwrap_or(program);
        return (clip(command, MAX_WHAT), clip(program, MAX_WHAT), true);
    }
    let described = input.as_ref().and_then(|input| input["description"].as_str()).map(squash);
    let name = tool.rsplit("__").next().unwrap_or(tool).to_owned();
    (clip(&described.unwrap_or_else(|| name.clone()), MAX_WHAT), name, false)
}

fn past_the_folder(command: &str) -> &str {
    command
        .strip_prefix("cd ")
        .and_then(|rest| rest.split_once(" && "))
        .map_or(command, |(_, rest)| rest)
}

fn span(secs: f64) -> String {
    let minutes = (secs.max(0.0) / 60.0).floor() as usize;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => plural(minutes, "minute", "minutes"),
        (hours, 0) => plural(hours, "hour", "hours"),
        (hours, minutes) => {
            format!("{} {}", plural(hours, "hour", "hours"), plural(minutes, "minute", "minutes"))
        }
    }
}

impl LongStep {
    pub(crate) fn sentence(&self) -> String {
        let ran = span(self.ran_secs);
        let silence = match self.silent_secs {
            Some(secs) if secs >= 60.0 => {
                let quiet = span(secs);
                let both_in_minutes = self.ran_secs < 3600.0;
                let quiet = quiet.strip_suffix(" minutes").filter(|_| both_in_minutes);
                let quiet = quiet.map_or_else(|| span(secs), str::to_owned);
                format!(" with no new output for {quiet}")
            }
            Some(_) => " and is still printing".to_owned(),
            None => String::new(),
        };
        format!("{} has run for {ran}{silence}.", self.what)
    }

    /// What `Ask what it is doing` puts in the reply box.
    pub(crate) fn question(&self) -> String {
        format!("{} What is it doing?", self.sentence())
    }

    /// What the chat list says.
    pub(crate) fn line(&self) -> String {
        format!("{} for {}", self.short, crate::job_model::duration_text(self.ran_secs as u64))
    }

    /// What the pill says instead of the turn's time.
    pub(crate) fn timer(&self) -> String {
        let kind = if self.is_command { "this command" } else { "this step" };
        let ran = crate::reader_turns::duration_label((self.ran_secs * 1000.0) as i64);
        format!("{kind} {ran}")
    }
}

impl Screen {
    /// Reads Claude Code's screen (2.1.346): everything above its spinner line, without the blinking
    /// dot of a running call and without the running times it draws in brackets.
    pub(crate) fn of(snap: &GridSnap) -> Self {
        let rows: Vec<String> = snap
            .cells
            .chunks(snap.cols.max(1))
            .map(|row| row.iter().map(|cell| cell.c).filter(|c| *c != '\0').collect())
            .collect();
        Self { size: (snap.cols, snap.rows), text: fingerprint(&rows) }
    }
}

fn is_spinner(row: &str) -> bool {
    row.trim_start().starts_with(SPINNERS) && row.contains('\u{2026}')
}

fn fingerprint(rows: &[String]) -> u64 {
    let end = rows.iter().rposition(|row| is_spinner(row)).unwrap_or(rows.len());
    let mut hasher = DefaultHasher::new();
    let lines = rows[..end].iter().map(|row| steady(row)).filter(|row| !row.is_empty());
    for line in lines {
        line.hash(&mut hasher);
    }
    hasher.finish()
}

fn steady(row: &str) -> String {
    let mut out = String::new();
    let mut rest = row;
    while let Some((before, after)) = rest.split_once('(') {
        out.push_str(before);
        match after.split_once(')') {
            Some((inside, tail)) if is_a_time(inside) => rest = tail,
            _ => {
                out.push('(');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    let line = out.replace(CALL_DOT, " ");
    let line = match line.rsplit_once(" \u{b7} ") {
        Some((before, time)) if time.split_whitespace().all(is_a_time) => before,
        _ => &line,
    };
    let line = line.trim();
    if line.starts_with(KEY_HINT) { String::new() } else { line.to_owned() }
}

fn is_a_time(text: &str) -> bool {
    let word = text.split(' ').next().unwrap_or_default();
    let digits = word.trim_end_matches(['h', 'm', 's']);
    digits.len() < word.len() && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PYTEST: &str = "Bash\npytest tests/import";

    fn running(since: f64) -> Steps {
        let mut steps = Steps::default();
        steps.began(PYTEST, Some("t1"), since);
        steps
    }

    fn screen(lines: &[&str]) -> Screen {
        let rows: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
        Screen { size: (80, 24), text: fingerprint(&rows) }
    }

    #[test]
    fn the_notice_is_due_at_ten_minutes_and_then_every_thirty() {
        let mut steps = running(100.0);
        assert_eq!((steps.long(699.0), steps.next_due(100.0)), (None, Some(700.0)));
        assert!(steps.long(700.0).unwrap().row);
        assert_eq!(steps.next_due(700.0), Some(2500.0));
        steps.put_away(720.0);
        let hidden = steps.long(2499.0).unwrap();
        assert!(!hidden.row, "the pill stays, the row waits");
        assert!(steps.long(2500.0).unwrap().row);
        assert_eq!(steps.next_due(2500.0), Some(4300.0));
    }

    #[test]
    fn a_call_that_ended_or_a_new_turn_takes_the_notice_away() {
        let mut steps = running(0.0);
        steps.began("Read\n{\"file_path\":\"a\"}", Some("t2"), 500.0);
        steps.ended(PYTEST, Some("t1"));
        assert_eq!(steps.long(700.0), None, "the other call is young");
        assert_eq!(steps.long(1100.0).unwrap().what, "Read");
        steps.clear();
        assert_eq!((steps.long(9999.0), steps.next_due(9999.0)), (None, None));
    }

    #[test]
    fn the_time_a_call_waited_for_the_owner_does_not_count() {
        let mut steps = running(0.0);
        steps.allowed(PYTEST, 900.0);
        assert_eq!(steps.long(1000.0), None);
        assert!(steps.long(1500.0).is_some());
    }

    #[test]
    fn the_silence_counts_from_the_last_new_output() {
        let mut steps = running(0.0);
        assert!(steps.wants_a_look(1.0));
        steps.looked(screen(&["one"]), 1.0);
        assert!(!steps.wants_a_look(5.0) && steps.wants_a_look(11.0));
        steps.looked(screen(&["one", "two"]), 180.0);
        steps.looked(screen(&["one", "two"]), 840.0);
        let long = steps.long(860.0).unwrap();
        assert_eq!(long.silent_secs, Some(680.0));
        assert_eq!(
            long.sentence(),
            "pytest tests/import has run for 14 minutes with no new output for 11."
        );
        assert_eq!(
            (long.line(), long.timer()),
            ("pytest for 14m".into(), "this command 14m 20s".into())
        );
        steps.looked(Screen { size: (90, 24), ..screen(&["one two"]) }, 850.0);
        assert_eq!(steps.long(860.0).unwrap().silent_secs, Some(680.0), "a resize is no output");
    }

    #[test]
    fn the_sentence_fits_what_is_known() {
        let long = |ran_secs, silent_secs| LongStep {
            ran_secs,
            silent_secs,
            ..running(0.0).long(600.0).unwrap()
        };
        let cases = [
            (long(600.0, None), "has run for 10 minutes."),
            (long(600.0, Some(20.0)), "has run for 10 minutes and is still printing."),
            (long(660.0, Some(70.0)), "has run for 11 minutes with no new output for 1 minute."),
            (
                long(4500.0, Some(1200.0)),
                "has run for 1 hour 15 minutes with no new output for 20 minutes.",
            ),
        ];
        for (long, want) in cases {
            assert_eq!(long.sentence(), format!("pytest tests/import {want}"));
        }
    }

    #[test]
    fn a_call_is_named_by_its_command_or_by_what_it_does() {
        let cases = [
            ("Bash\ncd /w/app && cargo test  --all", ("cargo test --all", "cargo", true)),
            ("Bash\nCI=1 ./scripts/run.sh fast", ("CI=1 ./scripts/run.sh fast", "run.sh", true)),
            ("Agent\n{\"description\":\"Map the code\"}", ("Map the code", "Agent", false)),
            ("mcp__docs__search\n{\"q\":\"x\"}", ("search", "search", false)),
            ("Bash\nnull", ("Bash", "Bash", false)),
        ];
        for (key, (what, short, command)) in cases {
            assert_eq!(words(key), (what.to_owned(), short.to_owned(), command), "{key}");
        }
    }

    #[test]
    fn a_silent_sleep_on_claudes_real_screen_stays_silent_until_it_prints() {
        let early = screen(&[
            "\u{276f} Run the bash command: sleep 22",
            "  Sleeping for 22 seconds \u{b7} 2s",
            "  \u{23bf}  $ sleep 22",
            "\u{273b} Ionizing\u{2026} (5s \u{b7} \u{2193} 106 tokens)",
        ]);
        let late = |more: &str| {
            screen(&[
                "\u{276f} Run the bash command: sleep 22",
                "\u{23fa} Sleeping for 22 seconds \u{b7} 1m 17s",
                "  \u{23bf}  $ sleep 22 (1m 17s)",
                more,
                "     (ctrl+b to run in background)",
                "\u{b7} Ionizing\u{2026} (1m 20s \u{b7} \u{2193} 106 tokens)",
            ])
        };
        assert_eq!(early, late(""));
        assert_ne!(early, late("     3 passed"));
    }

    #[test]
    fn a_spinner_a_blinking_dot_and_a_running_time_are_no_output() {
        let rows = |dot: &str, time: &str, spin: &str, line: &str| {
            screen(&[
                &format!("{dot} Bash(pytest tests/import)"),
                &format!("  \u{23bf}  {line} ({time})"),
                &format!("{spin} Fluttering\u{2026} ({time} \u{b7} 106 tokens)"),
                &format!("> tip of {time}"),
            ])
        };
        let first = rows("\u{23fa}", "12s", "\u{2736}", "12 passed");
        assert_eq!(first, rows(" ", "1m 3s \u{b7} timeout 10m", "\u{273b}", "12 passed"));
        assert_ne!(first, rows("\u{23fa}", "12s", "\u{2736}", "13 passed"));
    }
}
